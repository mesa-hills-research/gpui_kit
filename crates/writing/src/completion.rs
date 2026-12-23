//! Personal, on-device word suggestions.
//!
//! # Design
//!
//! An n-gram model learns from the user's typing as they write. The model stays
//! on their computer. It makes suggestions as follows:
//!
//! 1. The model estimates a calibrated probability for each completion or,
//!    after a space, each possible next word. It uses the preceding one or two
//!    words in the sentence and accounts for sentence starts. A suggestion
//!    needs a probability of at least one half so it is right more often than
//!    not. See [`model`]. In Quiet, a second estimate must also rate the first
//!    word as more likely right than wrong. It accounts for unseen words,
//!    whether the word appears in the document, and how much remains to type.
//!    See [`policy`].
//!
//! 2. A suggestion can include more words as long as the probability of
//!    getting the whole suggestion right stays high. The model chooses the
//!    length that saves the most keystrokes on average. Tab accepts the
//!    entire suggestion. The shortcut set by [`accept_word_bindings`]
//!    accepts just the next word.
//!
//! 3. "Thanks" and "thanks" count as one word. A completion
//!    keeps the letters already typed and finishes the word in the form the
//!    user usually writes. See [`vocabulary`].
//!
//! 4. In prose the model filters out words that look like code. In code it
//!    suggests only words in the current document and stops after one word.
//!    See [`crate::classify`].
//!
//! The local index adds words from the current document, including pasted names
//! and code identifiers. After each edit it recounts the affected sentences. To
//! avoid counting text twice, it adds only occurrences the shared vocabulary
//! doesn't already include (see [`local`]).
//!
//! # Learning
//!
//! The persistent vocabulary learns a sentence on the first keystroke after its
//! terminator. Line breaks count as terminators, so a blank line is enough to
//! learn the line before it. The sentence must be typed prose. Sentences
//! containing pasted, undone, redone, or programmatically inserted text are
//! skipped (see [`typed`]).
//!
//! Each sentence is learned once even if the surrounding text changes. The
//! initial text of a textarea is not learned again (see [`learned`]).
//!
//! An apostrophe between two letters stays inside a word, so contractions
//! such as "don't" are one word. One-character English words `a`, `A`, and
//! `I` are preserved. Other rejected tokens break the n-gram sequence so
//! words on either side never become falsely adjacent.
//!
//! # Spelling hygiene
//!
//! With a dictionary loaded, the model requires repeated use before suggesting
//! an unrecognized word in prose. It counts committed occurrences and
//! occurrences in the document. This keeps one-off typos out while allowing
//! jargon.
//!
//! # Pacing
//!
//! The user's [`SuggestionMode`] controls when suggestions appear. Quiet is the
//! default. It waits for a pause in typing and offers words less often if the
//! user keeps typing past them. See [`pacing`].

mod learned;
pub(crate) mod local;
mod model;
pub(crate) mod pacing;
pub(crate) mod policy;
mod typed;
pub(crate) mod vocabulary;

pub use pacing::SuggestionMode;
pub(crate) use pacing::SuggestionPacing;

use crate::text::floor_char_boundary;
use gpui::{App, BackgroundExecutor, Entity, KeyBinding, Subscription, Task, Window};
use gpui_base::input::{
    AcceptSuggestionWord, EditOrigin, Rope, RopeExt as _, Suggestion, SuggestionEvent,
    SuggestionProvider, SuggestionRequest, TextChange, TextEdit, TextareaState,
};
use learned::{LearnedSentences, typed_copies};
use local::{Held, LocalIndex, WordTally, tally};
use model::generate_suggestion;
use pacing::Pacer;
use policy::{ConfidenceGate, SuggestionPolicy, Ungated};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use typed::TypedText;
use vocabulary::{Counts, Vocabulary};

/// Current persisted model schema and tokenization version. Version 3 adds
/// the clause ends to version 2's n-grams.
const MODEL_VERSION: u32 = 3;

/// The first version whose n-grams this one reads. Earlier files keep only
/// their words.
const FIRST_NGRAM_VERSION: u32 = 2;

/// Minimum length of an ordinary learnable word.
const MIN_WORD_LEN: usize = 2;

/// Maximum length of a learnable word.
const MAX_WORD_LEN: usize = 60;

/// The default size cap of the saved vocabulary.
pub(crate) const VOCAB_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// The most occurrences of one word the open document adds to the
/// vocabulary's count, so one long document doesn't swamp it.
const LOCAL_COUNT_CAP: u32 = 50;

/// Maximum continuation words appended after completing a typed prefix.
const PREFIX_CONTINUATION_LIMIT: usize = 2;

/// Maximum continuation words appended after an empty-prefix prediction.
const EMPTY_PREDICTION_CONTINUATION_LIMIT: usize = 1;

/// Committed occurrences required before a non-dictionary word is suggested.
const NON_DICTIONARY_MIN_SHARED_FREQ: u32 = 3;

/// In-document occurrences required before a non-dictionary word is suggested.
const NON_DICTIONARY_MIN_LOCAL_FREQ: u32 = 2;

/// Backward scan bound when extracting a committed sentence.
const SENTENCE_SCAN_BYTES: usize = 1024;

/// Backward scan bound when locating the most recent terminator.
const TERMINATOR_SEARCH_BYTES: usize = 4096;

/// Backward scan bound when extracting previous-word context.
const CONTEXT_BYTES: usize = 512;

/// The largest text whose words are counted on the UI thread, in about
/// seven milliseconds. A larger one is counted on another thread, and its
/// words join the suggestions when that is done.
const LOCAL_COUNT_ON_UI_BYTES: usize = 64 * 1024;

/// Returns the VS Code shortcuts for accepting the next word of a suggestion in
/// any text input. Use Cmd+Right on macOS and Ctrl+Right elsewhere.
///
/// Register these bindings after `sitka_gpui::init` so they run first. When there
/// is no suggestion, [`AcceptSuggestionWord`] passes the key to the next
/// binding. The keymap then controls how the caret moves (for example, to the
/// end of the word).
pub fn accept_word_bindings() -> Vec<KeyBinding> {
    let key = if cfg!(target_os = "macos") {
        "cmd-right"
    } else {
        "ctrl-right"
    };
    vec![KeyBinding::new(key, AcceptSuggestionWord, Some("Input"))]
}

/// One edit of the text, with the byte range it replaced in the text as it
/// stood just before, the text that replaced it, and where that came from.
#[derive(Clone, Debug)]
pub(crate) struct Edit<'a> {
    pub range: Range<usize>,
    pub text: &'a str,
    pub origin: EditOrigin,
}

impl<'a> From<&'a TextEdit> for Edit<'a> {
    fn from(edit: &'a TextEdit) -> Self {
        Self {
            range: edit.range(),
            text: edit.text(),
            origin: edit.origin(),
        }
    }
}

/// The model's suggestion and the portion the pacing rules allow the user to
/// see now.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Answer {
    pub model: Option<String>,
    pub shown: Option<String>,
}

/// Canonicalizes safe single-character prediction tokens.
fn canonical_prediction_word(word: &str) -> &str {
    if word.eq_ignore_ascii_case("a") {
        "a"
    } else if word.eq_ignore_ascii_case("i") {
        "I"
    } else {
        word
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '-'
}

/// Check whether `ch` at byte `index` of `text` belongs to a word. Besides word
/// characters, count straight and typographic apostrophes between letters. This
/// keeps contractions and possessives like "don't", "I'm", and "Sam's" intact.
fn is_word_char_at(text: &str, index: usize, ch: char) -> bool {
    if is_word_char(ch) {
        return true;
    }
    (ch == '\'' || ch == '\u{2019}')
        && text[..index]
            .chars()
            .next_back()
            .is_some_and(char::is_alphabetic)
        && text[index + ch.len_utf8()..]
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
}

/// The end of the word that starts at byte `start` of `text`.
fn word_end(text: &str, start: usize) -> usize {
    text[start..]
        .char_indices()
        .find(|&(index, character)| !is_word_char_at(text, start + index, character))
        .map_or(text.len(), |(index, _)| start + index)
}

fn is_sentence_terminator(ch: char) -> bool {
    ch == '.' || ch == '!' || ch == '?' || ch == '\n'
}

/// Returns whether a token belongs in the learned word and n-gram stream.
fn is_learnable_word(word: &str) -> bool {
    let character_count = word.chars().count();

    if character_count == 1 {
        return matches!(word, "a" | "A" | "I");
    }

    (MIN_WORD_LEN..=MAX_WORD_LEN).contains(&character_count)
        && word.chars().any(|character| character.is_alphabetic())
}

/// Commits a token to the current n-gram sequence or breaks the sequence when
/// the token is not learnable.
fn commit_extracted_word<'a>(
    text: &'a str,
    start: usize,
    end: usize,
    sequences: &mut Vec<Vec<&'a str>>,
    current: &mut Vec<&'a str>,
) {
    let word = &text[start..end];

    if is_learnable_word(word) {
        current.push(word);
    } else if !current.is_empty() {
        sequences.push(std::mem::take(current));
    }
}

/// Extracts learnable words grouped into contiguous n-gram sequences.
fn extract_sentences_and_words(text: &str, cursor_offset: Option<usize>) -> Vec<Vec<&str>> {
    let mut sequences = Vec::new();
    let mut current = Vec::new();
    let mut word_start = None;

    for (index, character) in text.char_indices() {
        if is_word_char_at(text, index, character) {
            if word_start.is_none() {
                word_start = Some(index);
            }
            continue;
        }

        if let Some(start) = word_start.take() {
            let skip = cursor_offset.is_some_and(|cursor| cursor >= start && cursor <= index);

            if skip {
                if !current.is_empty() {
                    sequences.push(std::mem::take(&mut current));
                }
            } else {
                commit_extracted_word(text, start, index, &mut sequences, &mut current);
            }
        }

        if is_sentence_terminator(character) && !current.is_empty() {
            sequences.push(std::mem::take(&mut current));
        }
    }

    if let Some(start) = word_start {
        let end = text.len();
        let skip = cursor_offset.is_some_and(|cursor| cursor >= start && cursor <= end);

        if skip {
            if !current.is_empty() {
                sequences.push(std::mem::take(&mut current));
            }
        } else {
            commit_extracted_word(text, start, end, &mut sequences, &mut current);
        }
    }

    if !current.is_empty() {
        sequences.push(current);
    }

    sequences
}

/// The words of `text`, as byte ranges.
fn word_tokens(text: &str) -> Vec<Range<usize>> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        if is_word_char_at(text, index, character) {
            start.get_or_insert(index);
        } else if let Some(start) = start.take() {
            tokens.push(start..index);
        }
    }
    if let Some(start) = start {
        tokens.push(start..text.len());
    }
    tokens
}

/// Check for a clause break between words or after the last word of a sentence.
/// Any non-whitespace character breaks a clause. Examples include commas,
/// colons, dashes, brackets, quotes, and slashes.
fn is_clause_break(gap: &str) -> bool {
    gap.chars().any(|character| !character.is_whitespace())
}

/// Words written one after another in a sentence, with nothing but spaces
/// between them.
struct Run<'a> {
    /// Whether the run opens the sentence.
    opens: bool,
    words: Vec<&'a str>,
    /// Whether punctuation such as a comma follows the last word of the run.
    clause_end: bool,
}

/// Group a sentence's learnable words into runs. An unlearnable token like a
/// number ends the run. So does punctuation between words. For example,
/// "Apples, oranges" never teaches the model that "oranges" follows "apples".
fn sentence_runs(sentence: &str) -> Vec<Run<'_>> {
    let tokens = word_tokens(sentence);
    let mut runs = Vec::new();
    let mut current = Vec::new();
    let mut current_opens = false;
    for (index, range) in tokens.iter().enumerate() {
        let word = &sentence[range.clone()];
        if is_learnable_word(word) {
            if current.is_empty() {
                current_opens = index == 0;
            }
            current.push(word);
        } else if !current.is_empty() {
            runs.push(Run {
                opens: current_opens,
                words: std::mem::take(&mut current),
                clause_end: false,
            });
        }
        let gap_end = tokens
            .get(index + 1)
            .map_or(sentence.len(), |next| next.start);
        if !current.is_empty() && is_clause_break(&sentence[range.end..gap_end]) {
            runs.push(Run {
                opens: current_opens,
                words: std::mem::take(&mut current),
                clause_end: true,
            });
        }
    }
    if !current.is_empty() {
        runs.push(Run {
            opens: current_opens,
            words: current,
            clause_end: false,
        });
    }
    runs
}

fn extract_prefix(text: &str, offset: usize) -> &str {
    if offset == 0 || offset > text.len() {
        return "";
    }

    let before = &text[..offset];
    let start = before
        .char_indices()
        .rev()
        .take_while(|&(index, character)| is_word_char_at(before, index, character))
        .last()
        .map(|(index, _)| index)
        .unwrap_or(offset);

    &text[start..offset]
}

/// Returns the previous word and the word before it without crossing a
/// sentence boundary.
fn previous_two_words(text: &str, from: usize) -> (Option<&str>, Option<&str>) {
    if from == 0 || from > text.len() {
        return (None, None);
    }

    let before = &text[..from];
    let sentence_start = before
        .rfind(|character: char| is_sentence_terminator(character))
        .map(|index| index + 1)
        .unwrap_or(0);

    let mut area = &before[sentence_start..];

    if area.len() > CONTEXT_BYTES {
        let mut boundary = area.len() - CONTEXT_BYTES;
        while !area.is_char_boundary(boundary) {
            boundary += 1;
        }
        area = &area[boundary..];
    }

    let mut last = None;
    let mut previous = None;
    let mut current = None;

    for (index, character) in area.char_indices() {
        if is_word_char_at(area, index, character) {
            if current.is_none() {
                current = Some(index);
            }
        } else if let Some(start) = current.take() {
            previous = last;
            last = Some((start, index));
        }
    }

    if let Some(start) = current {
        previous = last;
        last = Some((start, area.len()));
    }

    (
        last.map(|(start, end)| &area[start..end]),
        previous.map(|(start, end)| &area[start..end]),
    )
}

/// Checks whether any non-whitespace content exists after the cursor on the
/// current line.
fn has_text_after_cursor_on_line(text: &str, offset: usize) -> bool {
    if offset >= text.len() {
        return false;
    }

    text[offset..]
        .chars()
        .take_while(|&character| character != '\n')
        .any(|character| !character.is_whitespace())
}

fn is_closing_punctuation(character: char) -> bool {
    matches!(
        character,
        ')' | ']' | '}' | '\'' | '"' | '\u{2019}' | '\u{201D}'
    )
}

/// Checks whether a closing enclosure appears before the prefix start.
fn has_closing_punctuation_before(text: &str, prefix_start: usize) -> bool {
    if prefix_start == 0 {
        return false;
    }

    for character in text[..prefix_start].chars().rev() {
        if character.is_whitespace() {
            continue;
        }

        return is_closing_punctuation(character);
    }

    false
}

/// A word suggestion provider for one textarea. Suggestions use the vocabulary
/// shared through [`crate::Writing`] and appear as ghost text after the caret.
///
/// Create one per textarea with [`crate::Writing::word_suggestions`] and
/// install it with `TextareaState::suggestion_provider`. Keep the subscription
/// returned by [`Self::follow`] so Tab and Escape affect the timing of later
/// suggestions:
///
/// ```ignore
/// let suggestions = writing.word_suggestions();
/// let textarea = cx.new(|cx| {
///     TextareaState::new(window, cx)
///         .suggestion_provider(suggestions.clone())
///         .suggestion_options(SuggestionOptions::default().menu(false).inline(true))
/// });
/// let _pacing = suggestions.follow(&textarea, cx);
/// ```
pub struct WordSuggestions {
    vocabulary: Rc<RefCell<Vocabulary>>,
    local_index: RefCell<LocalIndex>,
    /// The document's words being counted on another thread.
    counting: RefCell<Option<Counting>>,
    /// The vocabulary's generation the document's extra counts were worked
    /// out at.
    vocabulary_generation: Cell<u64>,
    learned: RefCell<LearnedSentences>,
    /// The words this document taught the shared vocabulary.
    taught: RefCell<WordTally>,
    /// The words the document opened with.
    opened: RefCell<WordTally>,
    typed: RefCell<TypedText>,
    /// The length of the text after the last change they heard, or that it
    /// opened with.
    known_len: Cell<Option<usize>>,
    pacer: Pacer,
    /// The replay's policy. `None` uses the crate's default policy for the
    /// current mode.
    policy: Option<Rc<dyn SuggestionPolicy>>,
}

impl WordSuggestions {
    pub(crate) fn new(vocabulary: Rc<RefCell<Vocabulary>>, pacing: Rc<SuggestionPacing>) -> Self {
        Self::with_policy(vocabulary, pacing, None)
    }

    /// Create suggestions using `policy` or the default policy for the current
    /// mode.
    pub(crate) fn with_policy(
        vocabulary: Rc<RefCell<Vocabulary>>,
        pacing: Rc<SuggestionPacing>,
        policy: Option<Rc<dyn SuggestionPolicy>>,
    ) -> Self {
        Self {
            vocabulary,
            local_index: RefCell::new(LocalIndex::new()),
            counting: RefCell::new(None),
            vocabulary_generation: Cell::new(0),
            learned: RefCell::new(LearnedSentences::default()),
            taught: RefCell::new(WordTally::new()),
            opened: RefCell::new(WordTally::new()),
            typed: RefCell::new(TypedText::default()),
            known_len: Cell::new(None),
            pacer: Pacer::new(pacing),
            policy,
        }
    }

    /// Records the initial text of the textarea (for example, a document read
    /// from disk). Suggestions don't learn from this text because the user
    /// didn't type it in this session.
    pub fn opened_with(&self, text: &str) {
        self.known_len.set(Some(text.len()));
        self.learned.borrow_mut().opened_with(text);
        *self.opened.borrow_mut() = tally(text);
        self.with_held(|held| self.local_index.borrow_mut().update_all_extra(held));
    }

    /// Mark existing text as untyped after missing edits, for example while
    /// another provider was active or before this one was installed. If
    /// `before` is unknown, the change didn't fit the text. The caller marks
    /// all text as untyped after applying the change.
    fn missed_edits(&self, before: Option<usize>) {
        if let Some(before) = before {
            self.typed.borrow_mut().untyped_all(before);
        }
        *self.learned.borrow_mut() = LearnedSentences::default();
    }

    /// Reset the document's learning history when the user clears it. For
    /// example, after sending a chat message, typing the same sentence again
    /// will teach it again.
    fn forget_cleared_text(&self) {
        *self.learned.borrow_mut() = LearnedSentences::default();
        *self.taught.borrow_mut() = WordTally::new();
        *self.opened.borrow_mut() = WordTally::new();
    }

    /// Pass `f` a function that estimates how many occurrences of a folded word
    /// the shared vocabulary already contains. Count all occurrences this
    /// document taught it. Add the occurrences present when the document
    /// opened, capped at the vocabulary's count of the word.
    fn with_held<R>(&self, f: impl FnOnce(Held) -> R) -> R {
        let vocabulary = self.vocabulary.borrow();
        let taught = self.taught.borrow();
        let opened = self.opened.borrow();
        f(&|folded: &str| {
            let opened = opened.get(folded).copied().unwrap_or(0);
            taught.get(folded).copied().unwrap_or(0)
                + opened.min(vocabulary.counts().word_count(folded))
        })
    }

    /// Brings the count of the document's words to `text`, with the word at
    /// `caret` left out. The first count of a large text runs on `executor`,
    /// and the words join once it is done. Without one it runs here.
    pub(crate) fn count_words(
        &self,
        text: &Rope,
        caret: usize,
        executor: Option<&BackgroundExecutor>,
    ) {
        let mut counting = self.counting.borrow_mut();
        let counted = counting
            .as_ref()
            .and_then(|counting| counting.result.try_recv().ok());
        if let Some(counts) = counted
            && let Some(finished) = counting.take()
        {
            finished.install(counts, &mut self.local_index.borrow_mut(), self);
        }
        if counting.is_some() {
            return;
        }
        let mut index = self.local_index.borrow_mut();
        let caret = Some(caret);
        let generation = self.vocabulary.borrow().generation();
        if self.vocabulary_generation.replace(generation) != generation {
            // What the vocabulary holds of the document's words may have
            // changed.
            self.with_held(|held| index.update_all_extra(held));
        }
        if index
            .text()
            .is_some_and(|counted| counted.len() == text.len())
        {
            self.with_held(|held| index.move_caret(caret, held));
        } else if let Some(executor) = executor.filter(|_| text.len() > LOCAL_COUNT_ON_UI_BYTES) {
            index.clear();
            *counting = Some(Counting::start(text.clone(), caret, executor));
        } else {
            self.with_held(|held| index.build(text, caret, held));
        }
    }

    /// Handles a suggestion accepted with Tab or dismissed with Escape.
    /// [`Self::follow`] forwards events from the textarea to this method.
    pub fn suggestion_event(&self, event: &SuggestionEvent, cx: &App) {
        self.pacer.event(event, cx.background_executor().now());
    }

    /// Forwards [`SuggestionEvent`]s from `textarea` to
    /// [`Self::suggestion_event`] for the lifetime of the subscription.
    pub fn follow(self: &Rc<Self>, textarea: &Entity<TextareaState>, cx: &mut App) -> Subscription {
        let this = self.clone();
        cx.subscribe(textarea, move |_, event: &SuggestionEvent, cx| {
            this.suggestion_event(event, cx)
        })
    }

    /// What a request for the suggestions at `offset` in `text` offers.
    #[cfg(test)]
    pub(crate) fn suggest_in(&self, text: &Rope, offset: usize, now: Instant) -> Option<String> {
        self.answer_in(text, offset, now).shown
    }

    /// What a request for the suggestions at `offset` in `text` finds.
    pub(crate) fn answer_in(&self, text: &Rope, offset: usize, now: Instant) -> Answer {
        let excerpt = Excerpt::around(text, offset);
        self.suggest(text, &excerpt, excerpt.offset_in(offset), now)
    }

    /// What a request at `offset` in `text`, made at `now`, finds, once the
    /// count of the document's words is up to date. What [`Self::suggestions`]
    /// offers.
    pub(crate) fn request(
        &self,
        text: &Rope,
        offset: usize,
        now: Instant,
        executor: Option<&BackgroundExecutor>,
    ) -> Answer {
        if self.pacer.mode() == SuggestionMode::Off {
            return Answer::default();
        }
        self.count_words(text, offset, executor);
        self.answer_in(text, offset, now)
    }

    /// Hears that the user typed `text` at byte `offset`, and returns
    /// whether it asks for suggestions. What [`Self::is_trigger`] does.
    pub(crate) fn typed_key(&self, offset: usize, text: &str, now: Instant) -> bool {
        let triggers = self.pacer.mode() != SuggestionMode::Off
            && text.chars().any(|character| {
                character.is_alphanumeric()
                    || character == '_'
                    || character == '-'
                    || character == ' '
                    || is_sentence_terminator(character)
            });
        self.pacer.typed(offset, text, triggers, now);
        triggers
    }

    /// Process the `edits` that produced `text`, as in [`Self::did_change`].
    pub(crate) fn heard(&self, edits: &[Edit], text: &Rope, now: Instant) {
        // What is written while suggestions are off is never learned.
        let learning = self.pacer.mode() != SuggestionMode::Off;
        let before = len_before(edits, text.len());
        if before != Some(self.known_len.get().unwrap_or(0)) {
            self.missed_edits(before);
        }
        self.known_len.set(Some(text.len()));
        self.typed.borrow_mut().changed(edits, learning);
        if before.is_none() {
            self.typed.borrow_mut().untyped_all(text.len());
        }
        if text.len() == 0 {
            self.forget_cleared_text();
        }
        self.count_edits(
            edits.iter().map(|edit| (edit.range.clone(), edit.text)),
            text.len(),
        );
        if let Some(caret) = self.pacer.changed(edits, now) {
            self.learn_before(text, caret);
        }
        self.pacer.follow(edits, text);
    }

    /// What decides which suggestion shows. Quiet holds back a suggestion
    /// more likely wrong than right, and Eager offers it. The gate decides
    /// only whether a suggestion first shows, so one the user is typing
    /// along stays as the prefix narrows.
    fn policy(&self) -> &dyn SuggestionPolicy {
        match &self.policy {
            Some(policy) => &**policy,
            None if self.pacer.mode() == SuggestionMode::Quiet && !self.pacer.is_typing_along() => {
                &ConfidenceGate
            }
            None => &Ungated,
        }
    }

    /// Hears that Tab took the suggestion, or a word of it.
    #[cfg(any(test, feature = "replay"))]
    pub(crate) fn accepted(&self) {
        self.pacer.accepted();
    }

    /// Hears that Escape closed the suggestion.
    #[cfg(any(test, feature = "replay"))]
    pub(crate) fn dismissed(&self, now: Instant) {
        self.pacer.dismissed(now);
    }

    /// Follows `edits`, ranges and the text that replaced them, in the
    /// count of the document's words. The text is `len` bytes long after
    /// them.
    pub(crate) fn count_edits<'a>(
        &self,
        edits: impl IntoIterator<Item = (Range<usize>, &'a str)>,
        len: usize,
    ) {
        if let Some(counting) = self.counting.borrow_mut().as_mut() {
            counting.edits.extend(
                edits
                    .into_iter()
                    .map(|(range, text)| (range, text.to_string())),
            );
            return;
        }
        let mut index = self.local_index.borrow_mut();
        if index.text().is_none() {
            return;
        }
        self.with_held(|held| {
            for (range, text) in edits {
                index.edit(range, text, held);
            }
        });
        // An edit went unreported. Recount on the next request.
        if index.text().map(Rope::len) != Some(len) {
            index.clear();
        }
    }

    /// Learns the sentence before `caret` in `text`, after a typed key.
    pub(crate) fn learn_before(&self, text: &Rope, caret: usize) {
        let excerpt = Excerpt::around(text, caret);
        self.learn_preceding_sentence(text, &excerpt, excerpt.offset_in(caret));
    }

    /// Find a suggestion for `offset` in the `excerpt` of `whole`, if any.
    /// Learn the sentence the caret just left, ask the model for a suggestion,
    /// and use pacing to decide whether to show it now.
    fn suggest(&self, whole: &Rope, excerpt: &Excerpt, offset: usize, now: Instant) -> Answer {
        self.learn_preceding_sentence(whole, excerpt, offset);

        let text = excerpt.text.as_str();
        let model = {
            let vocabulary = self.vocabulary.borrow();
            let local = self.local_index.borrow();

            generate_suggestion(&vocabulary, &local, text, offset, self.policy())
        };
        let caret = excerpt.start + offset;
        let shown = self.pacer.offer(text, offset, caret, model.clone(), now);
        Answer { model, shown }
    }

    /// Learns the most recently finished prose sentence before `offset` in
    /// `excerpt` of `whole`, when the user typed all of it and it isn't
    /// learned already.
    fn learn_preceding_sentence(&self, whole: &Rope, excerpt: &Excerpt, offset: usize) {
        let Some((range, terminator_offset)) = preceding_sentence(&excerpt.text, offset) else {
            return;
        };
        self.learn_sentence_in(whole, excerpt, range, terminator_offset);
    }

    /// Learns the last sentence of `text` as if it ended with a terminator. The
    /// usual rules apply. The user must have written the entire sentence, it
    /// must be prose rather than code and it must not have been learned
    /// already.
    ///
    /// Normally the user must type past the terminator for a sentence to be
    /// learned. A message sent with Enter often has no final terminator, so the
    /// last sentence would be missed. In a chat composer, call this method when
    /// sending the message before clearing the text.
    pub fn learn_rest(&self, text: &Rope) {
        if self.pacer.mode() == SuggestionMode::Off {
            return;
        }
        let excerpt = Excerpt::around(text, text.len());
        let rest = &excerpt.text;
        // No further back than a sentence a terminator ends is read.
        let floor = floor_char_boundary(rest, rest.len().saturating_sub(SENTENCE_SCAN_BYTES));
        let start = rest[floor..]
            .rfind(is_sentence_terminator)
            .map_or(floor, |terminator| floor + terminator + 1);
        let unfinished = rest[start..].trim();
        if unfinished.is_empty() {
            // A trailing terminator completes the last sentence.
            self.learn_preceding_sentence(text, &excerpt, rest.len());
            return;
        }
        let sentence_start = start + rest[start..].len() - rest[start..].trim_start().len();
        let range = sentence_start..sentence_start + unfinished.len();
        self.learn_sentence_in(text, &excerpt, range.clone(), range.end);
    }

    /// Learn the sentence at `range` in this `excerpt` of `whole`. Use
    /// `terminator_offset` to classify it. Learn only prose the user wrote in
    /// full and the vocabulary hasn't learned yet.
    fn learn_sentence_in(
        &self,
        whole: &Rope,
        excerpt: &Excerpt,
        range: Range<usize>,
        terminator_offset: usize,
    ) {
        let text = excerpt.text.as_str();
        let sentence = &text[range.clone()];
        let in_whole = excerpt.start + range.start..excerpt.start + range.end;

        {
            let typed = self.typed.borrow();
            if typed.overlaps_untyped(in_whole.clone())
                || self
                    .learned
                    .borrow_mut()
                    .is_learned(sentence, in_whole.end, |limit| {
                        // Only scan the entire text when a known sentence
                        // appears at a different position.
                        typed_copies(&whole.to_string(), sentence, &typed, limit)
                    })
            {
                return;
            }
        }

        if self.policy().is_code(text, terminator_offset) {
            return;
        }

        let words = self.vocabulary.borrow_mut().learn_sentence(sentence);
        if words.is_empty() {
            return;
        }

        {
            let mut taught = self.taught.borrow_mut();
            for word in &words {
                *taught.entry(word.as_str().into()).or_default() += 1;
            }
        }
        self.learned.borrow_mut().learned(sentence, in_whole.end);
        // The index counted the sentence as the document's own.
        self.with_held(|held| {
            self.local_index
                .borrow_mut()
                .update_extra(words.iter().map(String::as_str), held)
        });
    }
}

/// Bytes to keep before the caret's line in an [`Excerpt`]. This covers all
/// lookback for a suggestion. Finding the start of the sentence to learn takes
/// at most [`TERMINATOR_SEARCH_BYTES`] plus [`SENTENCE_SCAN_BYTES`].
/// Classifying code and prose uses a few kilobytes above a line.
const EXCERPT_BEFORE_BYTES: usize = 16 * 1024;

/// How much of the text after the caret's line an [`Excerpt`] holds.
const EXCERPT_AFTER_BYTES: usize = 2 * 1024;

/// The most an [`Excerpt`] holds before the caret, however long its lines.
const EXCERPT_MAX_BEFORE_BYTES: usize = 2 * EXCERPT_BEFORE_BYTES;

/// The most an [`Excerpt`] holds after the caret, however long its lines.
const EXCERPT_MAX_AFTER_BYTES: usize = 4 * EXCERPT_AFTER_BYTES;

/// Text around the caret copied from the textarea's rope. Copy whole lines from
/// [`EXCERPT_BEFORE_BYTES`] before the caret's line to [`EXCERPT_AFTER_BYTES`]
/// after it. Suggestions read only this excerpt. Starting at a line boundary
/// also starts a sentence because the preceding line break ends one.
///
/// For very long lines like pasted minified code, keep at most
/// [`EXCERPT_MAX_BEFORE_BYTES`] before the caret and
/// [`EXCERPT_MAX_AFTER_BYTES`] after it. A keystroke then avoids copying the
/// entire line. Suggestions and sentence learning look back less than this. The
/// classifier uses only the retained text.
struct Excerpt {
    text: String,
    /// Where `text` starts in the whole text.
    start: usize,
}

impl Excerpt {
    fn around(text: &Rope, offset: usize) -> Self {
        let offset = offset.min(text.len());
        let row = text.offset_to_point(offset).row;
        let line_start = text.line_start_offset(row);
        let line_end = text.line_end_offset(row);
        let start = text.line_start_offset(
            text.offset_to_point(line_start.saturating_sub(EXCERPT_BEFORE_BYTES))
                .row,
        );
        let end = text.line_end_offset(
            text.offset_to_point((line_end + EXCERPT_AFTER_BYTES).min(text.len()))
                .row,
        );
        let start =
            start.max(text.floor_char_boundary(offset.saturating_sub(EXCERPT_MAX_BEFORE_BYTES)));
        let end =
            end.min(text.ceil_char_boundary((offset + EXCERPT_MAX_AFTER_BYTES).min(text.len())));
        Self {
            text: text.slice(start..end).to_string(),
            start,
        }
    }

    /// Where byte `offset` of the whole text is in the excerpt, on a
    /// character boundary.
    fn offset_in(&self, offset: usize) -> usize {
        let offset = offset.saturating_sub(self.start).min(self.text.len());
        floor_char_boundary(&self.text, offset)
    }
}

/// The length of the text before `edits`, worked back from its length
/// `len` after them, as they apply one after another. `None` when the edits
/// don't fit any text.
fn len_before(edits: &[Edit], len: usize) -> Option<usize> {
    let mut len = len;
    for edit in edits.iter().rev() {
        len = len.checked_sub(edit.text.len())?;
        if edit.range.start > len {
            return None;
        }
        len += edit.range.len();
    }
    Some(len)
}

/// A count of the document's words on another thread, and the edits made
/// since it began.
struct Counting {
    text: Rope,
    caret: Option<usize>,
    result: mpsc::Receiver<Counts>,
    /// The edits since, as ranges and the text that replaced them.
    edits: Vec<(Range<usize>, String)>,
    _task: Task<()>,
}

impl Counting {
    fn start(text: Rope, caret: Option<usize>, executor: &BackgroundExecutor) -> Self {
        let (sender, result) = mpsc::channel();
        let counted = text.clone();
        let task = executor.spawn(async move {
            let _ = sender.send(local::count(&counted, caret));
        });
        Self {
            text,
            caret,
            result,
            edits: Vec::new(),
            _task: task,
        }
    }

    /// Install the computed `counts` in `index`, then replay the edits made
    /// since counting began.
    fn install(self, counts: Counts, index: &mut LocalIndex, suggestions: &WordSuggestions) {
        suggestions.with_held(|held| {
            index.install(counts, self.text, self.caret, held);
            for (range, text) in self.edits {
                index.edit(range, &text, held);
            }
        });
    }
}

/// The last finished sentence before `offset`, as its trimmed byte range and
/// the offset of the terminator after it.
///
/// A sentence ends at `.`, `!`, `?`, or a line break. Skip empty spans between
/// terminators so a line followed by a blank line still counts as finished.
fn preceding_sentence(text: &str, offset: usize) -> Option<(Range<usize>, usize)> {
    let search_floor = floor_char_boundary(text, offset.saturating_sub(TERMINATOR_SEARCH_BYTES));
    let mut end = offset;
    loop {
        let terminator = search_floor + text[search_floor..end].rfind(is_sentence_terminator)?;
        let scan_floor = floor_char_boundary(text, terminator.saturating_sub(SENTENCE_SCAN_BYTES));
        let start = text[scan_floor..terminator]
            .rfind(is_sentence_terminator)
            .map_or(scan_floor, |index| scan_floor + index + 1);
        let segment = &text[start..terminator];
        let sentence = segment.trim();
        if !sentence.is_empty() {
            let sentence_start = start + segment.len() - segment.trim_start().len();
            return Some((sentence_start..sentence_start + sentence.len(), terminator));
        }
        end = terminator;
    }
}

/// Offers one word, or a short run of words, to continue the text at the
/// caret. The textarea shows it as ghost text that Tab accepts.
impl SuggestionProvider for WordSuggestions {
    fn suggestions(
        &self,
        request: &SuggestionRequest,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<Suggestion>>> {
        let executor = cx.background_executor();
        let answer = self.request(
            request.text(),
            request.offset(),
            executor.now(),
            Some(executor),
        );
        Task::ready(Ok(answer.shown.into_iter().map(Suggestion::new).collect()))
    }

    fn is_trigger(&self, offset: usize, text: &str, cx: &mut App) -> bool {
        self.typed_key(offset, text, cx.background_executor().now())
    }

    /// Quiet waits for typing to pause, longer after ignored suggestions,
    /// but not while the user types along the suggestion on screen. Eager
    /// never waits.
    fn debounce(&self) -> Duration {
        self.pacer.debounce()
    }

    /// Notes which inserted text the user didn't type, in every mode.
    ///
    /// A suggestion request learns the preceding sentence. Eager requests a
    /// suggestion after each triggering keystroke. Quiet waits for a pause, so
    /// it learns here after the same keystrokes instead. Both modes learn after
    /// typing but never after a paste, an undo, or another edit the user didn't
    /// type.
    fn did_change(&self, change: &TextChange, cx: &mut App) {
        let edits: Vec<Edit> = change.edits().iter().map(Edit::from).collect();
        self.heard(&edits, change.text(), cx.background_executor().now());
    }
}

#[cfg(test)]
mod tests;
