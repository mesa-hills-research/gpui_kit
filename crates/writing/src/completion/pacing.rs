//! Decides when to show a word suggestion.
//!
//! The model chooses a completion at the caret. The user's mode determines when
//! it appears:
//!
//! - **Off** offers nothing.
//! - **Eager** offers the model's suggestion after every keystroke.
//! - **Quiet** waits for a pause and shows fewer suggestions when the user
//!   keeps typing past them. This is the default.
//!
//! # Ignored suggestions
//!
//! An *offered* suggestion appears as ghost text after the caret. It stays
//! *pending* until the user accepts it, ignores it, refuses it, or leaves it
//! behind:
//!
//! - **Accepted.** Tab inserts the suggestion. This clears the count of ignored
//!   suggestions and restores the normal pause.
//! - **Typed along.** Typing the next letters of the first word keeps the
//!   suggestion pending. It stays visible without another pause so it won't
//!   blink between matching keystrokes. It stays pending even if the model has
//!   no suggestion for the new prefix.
//! - **Ignored.** The user types a different letter, ends the word early with a
//!   space or punctuation, or presses Enter. Typing the last letter instead of
//!   pressing Tab also counts as ignoring the suggestion.
//! - **Refused.** Escape dismisses the suggestion. This counts as
//!   [`ESCAPE_WEIGHT`] ignored suggestions.
//! - **Left.** Deleting, undoing, or typing elsewhere doesn't count against the
//!   suggestion. We detect a caret move only when the user next types
//!   elsewhere. Moving away and back before typing has no effect.
//!
//! The user may reject a word and still type it at the same position, for
//! example after correcting a typo with Backspace or pressing Escape by
//! mistake. Once the user finishes that word, undo the rejection. This
//! exception doesn't apply to typing the last letter instead of pressing Tab.
//!
//! Suppress an ignored or refused word for [`SUPPRESSION`] after the same
//! prefix or a longer one. For a prediction after a space, suppress it after
//! the same previous word. If the suppressed word is the model's best match,
//! show nothing.
//!
//! Each ignored suggestion extends the next pause by [`IGNORED_EXTRA_PAUSE`] up
//! to [`MAX_QUIET_PAUSE`]. The effect lasts for [`IGNORED_FADE_WORDS`] typed
//! words or [`IGNORED_FADE`], whichever comes first. Even if the user's pauses
//! are shorter than the maximum, suggestions return as they keep typing.
//!
//! This state lives in memory for the session.

use super::vocabulary::fold;
use super::{Edit, extract_prefix, previous_two_words, word_end};
use gpui_base::input::{Rope, SuggestionEvent};
use serde::{Deserialize, Deserializer, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long typing must pause before Quiet offers a suggestion. Typing a
/// familiar word leaves well under this between keys, and a hesitation lasts
/// longer.
pub(crate) const QUIET_PAUSE: Duration = Duration::from_millis(300);

/// How much longer Quiet waits for each suggestion ignored in a row, so that
/// someone who keeps typing past them sees fewer.
pub(crate) const IGNORED_EXTRA_PAUSE: Duration = Duration::from_millis(150);

/// The longest Quiet waits, however many suggestions were ignored. A real
/// hesitation still brings one up.
pub(crate) const MAX_QUIET_PAUSE: Duration = Duration::from_millis(1000);

/// How many words typed an ignored suggestion lengthens the pause for.
pub(crate) const IGNORED_FADE_WORDS: u64 = 20;

/// How long an ignored suggestion lengthens the pause for, at most.
pub(crate) const IGNORED_FADE: Duration = Duration::from_secs(2 * 60);

/// How long to suppress an ignored word after the same prefix.
pub(crate) const SUPPRESSION: Duration = Duration::from_secs(10 * 60);

/// How many ignored suggestions Escape counts as. Escape is a clear no.
pub(crate) const ESCAPE_WEIGHT: u32 = 2;

/// How often word suggestions appear.
///
/// Serializes as `"off"`, `"quiet"`, or `"eager"`. Older settings used a boolean
/// switch. `true` selects Quiet and `false` selects Off. Unknown names default
/// to Quiet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SuggestionMode {
    /// No suggestions.
    Off,
    /// Suggestions after a pause in typing, fewer for words typed past.
    #[default]
    Quiet,
    /// A suggestion after every keystroke.
    Eager,
}

impl<'de> Deserialize<'de> for SuggestionMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Switch(bool),
            Name(String),
        }
        Ok(match Saved::deserialize(deserializer)? {
            Saved::Switch(true) => Self::Quiet,
            Saved::Switch(false) => Self::Off,
            Saved::Name(name) => match name.as_str() {
                "off" => Self::Off,
                "eager" => Self::Eager,
                // A mode this version doesn't know, from a later one.
                _ => Self::default(),
            },
        })
    }
}

/// The mode and the user's response history shared across textareas for this
/// session.
pub(crate) struct SuggestionPacing {
    mode: Cell<SuggestionMode>,
    /// Suggestions ignored since the last accepted one that still lengthen
    /// the pause.
    ignores: RefCell<Vec<Ignore>>,
    /// Words typed in the session, by the spaces typed. Enter comes as an
    /// edit, not a typed key, so a run of short lines fades by time.
    words: Cell<u64>,
    /// The number the next ignored suggestion gets.
    next_ignore: Cell<u64>,
    /// Lowercased ignored words, each with the lowercased leads it was
    /// ignored after and when that ends.
    suppressed: RefCell<HashMap<String, Vec<(String, Instant)>>>,
    /// What happened to the offers, for a replay to read.
    #[cfg(any(test, feature = "replay"))]
    log: RefCell<Vec<Paced>>,
}

/// Something the pacing did to an offer, as a replay sees it.
#[cfg(any(test, feature = "replay"))]
#[derive(Clone, Debug, PartialEq)]
pub enum Paced {
    /// The offer of `word` after `lead` was ignored, counting `weight`.
    Ignored {
        word: String,
        lead: String,
        weight: u32,
    },
    /// The model's `word` after `lead` wasn't shown, as it was ignored
    /// there before.
    Suppressed { word: String, lead: String },
    /// Turning `word` down counted for nothing, as the user wrote it anyway.
    Restored { word: String },
}

/// An ignored suggestion extends the pause according to its weight. Escape
/// counts as [`ESCAPE_WEIGHT`]. Record both the time and the word count when
/// the user ignored it.
struct Ignore {
    id: u64,
    weight: u32,
    at: Instant,
    words: u64,
}

/// What ignoring an offer did, so that it can be undone. That is the ignore
/// that lengthens the pause, and the suppression of the lowercased word
/// after the lowercased lead until a time.
#[derive(Clone, Debug, PartialEq)]
struct Ignored {
    id: u64,
    word: String,
    lead: String,
    until: Instant,
}

impl SuggestionPacing {
    pub fn new(mode: SuggestionMode) -> Self {
        Self {
            mode: Cell::new(mode),
            ignores: RefCell::new(Vec::new()),
            words: Cell::new(0),
            next_ignore: Cell::new(0),
            suppressed: RefCell::new(HashMap::new()),
            #[cfg(any(test, feature = "replay"))]
            log: RefCell::new(Vec::new()),
        }
    }

    /// What the pacing did since this was last called.
    #[cfg(any(test, feature = "replay"))]
    pub fn take_log(&self) -> Vec<Paced> {
        std::mem::take(&mut self.log.borrow_mut())
    }

    pub fn mode(&self) -> SuggestionMode {
        self.mode.get()
    }

    /// Switches every textarea to `mode` from its next keystroke.
    pub fn set_mode(&self, mode: SuggestionMode) {
        self.mode.set(mode);
    }

    /// How long typing must pause before Quiet offers a suggestion now.
    pub fn pause(&self) -> Duration {
        let weight: u32 = self
            .ignores
            .borrow()
            .iter()
            .map(|ignore| ignore.weight)
            .sum();
        let extra = IGNORED_EXTRA_PAUSE.saturating_mul(weight);
        (QUIET_PAUSE + extra).min(MAX_QUIET_PAUSE)
    }

    fn accepted(&self) {
        self.ignores.borrow_mut().clear();
    }

    /// Count words completed by typing `text` at `now`. Remove the extra delay
    /// for each ignored suggestion that has reached its word or time limit.
    fn typed(&self, text: &str, now: Instant) {
        let ended = text
            .chars()
            .filter(|character| character.is_whitespace())
            .count();
        let words = self.words.get() + ended as u64;
        self.words.set(words);
        self.ignores.borrow_mut().retain(|ignore| {
            words - ignore.words < IGNORED_FADE_WORDS
                && now.duration_since(ignore.at) < IGNORED_FADE
        });
    }

    fn ignored(&self, offer: &Offer, weight: u32, now: Instant) -> Ignored {
        #[cfg(any(test, feature = "replay"))]
        self.log.borrow_mut().push(Paced::Ignored {
            word: offer.word.clone(),
            lead: offer.lead.clone(),
            weight,
        });
        let id = self.next_ignore.get();
        self.next_ignore.set(id + 1);
        self.ignores.borrow_mut().push(Ignore {
            id,
            weight,
            at: now,
            words: self.words.get(),
        });
        let mut suppressed = self.suppressed.borrow_mut();
        suppressed.retain(|_, leads| {
            leads.retain(|(_, until)| *until > now);
            !leads.is_empty()
        });
        let ignored = Ignored {
            id,
            word: offer.word.to_lowercase(),
            lead: offer.lead.to_lowercase(),
            until: now + SUPPRESSION,
        };
        suppressed
            .entry(ignored.word.clone())
            .or_default()
            .push((ignored.lead.clone(), ignored.until));
        ignored
    }

    /// Undoes `ignored`, so it no longer lengthens the pause or keeps its word
    /// from being offered.
    fn restore(&self, ignored: &Ignored) {
        #[cfg(any(test, feature = "replay"))]
        self.log.borrow_mut().push(Paced::Restored {
            word: ignored.word.clone(),
        });
        self.ignores
            .borrow_mut()
            .retain(|ignore| ignore.id != ignored.id);
        let mut suppressed = self.suppressed.borrow_mut();
        if let Some(leads) = suppressed.get_mut(&ignored.word) {
            if let Some(index) = leads
                .iter()
                .position(|(lead, until)| *lead == ignored.lead && *until == ignored.until)
            {
                leads.remove(index);
            }
            if leads.is_empty() {
                suppressed.remove(&ignored.word);
            }
        }
    }

    /// Whether `word` was ignored after `lead`, or after the start of it,
    /// recently enough that it isn't offered.
    fn is_suppressed(&self, lead: &str, word: &str, now: Instant) -> bool {
        let lead = lead.to_lowercase();
        self.suppressed
            .borrow()
            .get(&word.to_lowercase())
            .is_some_and(|leads| {
                leads
                    .iter()
                    .any(|(ignored_after, until)| *until > now && lead.starts_with(ignored_after))
            })
    }
}

/// A suggestion on screen, or being typed along.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    /// The original prefix or, for a next-word prediction, the previous word
    /// and a space.
    lead: String,
    /// Its first word, whole.
    word: String,
    /// Caret position for continuing the suggestion.
    caret: usize,
    /// What is left to type of `word`.
    rest: String,
    /// The remaining text that Tab would insert.
    ghost: String,
}

impl Offer {
    /// The offer that `suggestion`, shown at `offset` in `text`, makes.
    fn new(text: &str, offset: usize, suggestion: &str) -> Option<Self> {
        let prefix = extract_prefix(text, offset);
        let word = format!("{prefix}{suggestion}");
        let rest = word[prefix.len()..word_end(&word, 0)].to_string();
        if rest.is_empty() {
            return None;
        }
        let lead = if prefix.is_empty() {
            format!("{} ", previous_two_words(text, offset).0?)
        } else {
            prefix.to_string()
        };
        Some(Self {
            lead,
            word: format!("{prefix}{rest}"),
            caret: offset,
            rest,
            ghost: suggestion.to_string(),
        })
    }

    /// Whether typing `text` at the caret continues the word without
    /// finishing it.
    fn is_continued_by(&self, text: &str) -> bool {
        !text.is_empty() && text.len() < self.rest.len() && self.rest.starts_with(text)
    }

    fn advance(&mut self, text: &str) {
        self.caret += text.len();
        self.rest.drain(..text.len());
        if self.ghost.starts_with(text) {
            self.ghost.drain(..text.len());
        } else {
            self.ghost.clear();
        }
    }
}

/// Tracks one textarea's suggestions and the user's responses.
///
/// The textarea reports typing through [`Self::typed`] and asks for
/// [`Self::debounce`] for the same keystroke. It reports edits later through
/// [`Self::changed`] and sends Tab and Escape through [`Self::event`].
pub(super) struct Pacer {
    shared: Rc<SuggestionPacing>,
    offer: RefCell<Option<Offer>>,
    /// The suggestion turned down last, followed until its word is finished.
    rejected: RefCell<Option<Rejection>>,
    /// The keystroke just typed, until the change report for it arrives.
    typed: RefCell<Option<Keystroke>>,
    /// Whether the last keystroke typed along the pending suggestion.
    typing_along: Cell<bool>,
}

/// A rejection by Escape or by a keystroke that departs from the suggested
/// word. Track the word's starting position, its folded form, and the effect of
/// the rejection.
struct Rejection {
    start: usize,
    word: String,
    ignored: Ignored,
}

/// Text the user typed, as the textarea reported it.
struct Keystroke {
    offset: usize,
    text: String,
    /// Whether Eager would ask for a suggestion after it.
    triggers: bool,
}

impl Pacer {
    pub fn new(shared: Rc<SuggestionPacing>) -> Self {
        Self {
            shared,
            offer: RefCell::new(None),
            rejected: RefCell::new(None),
            typed: RefCell::new(None),
            typing_along: Cell::new(false),
        }
    }

    pub fn mode(&self) -> SuggestionMode {
        self.shared.mode()
    }

    /// Whether the last keystroke typed along the suggestion on screen.
    pub fn is_typing_along(&self) -> bool {
        self.typing_along.get()
    }

    /// Whether the mode is Quiet. In another mode it forgets what it was
    /// following, so that Quiet starts afresh when it comes back.
    fn is_quiet(&self) -> bool {
        if self.mode() == SuggestionMode::Quiet {
            return true;
        }
        self.offer.take();
        self.rejected.take();
        self.typed.take();
        self.typing_along.set(false);
        false
    }

    /// The user typed `text` at byte `offset`. `triggers` when Eager would
    /// ask for a suggestion after it.
    pub fn typed(&self, offset: usize, text: &str, triggers: bool, now: Instant) {
        self.typing_along.set(false);
        if !self.is_quiet() {
            return;
        }
        self.shared.typed(text, now);
        *self.typed.borrow_mut() = Some(Keystroke {
            offset,
            text: text.to_string(),
            triggers,
        });
        let Some(mut offer) = self.offer.take() else {
            return;
        };
        if offset != offer.caret {
            // The caret moved away before this keystroke.
            return;
        }
        if offer.is_continued_by(text) {
            offer.advance(text);
            *self.offer.borrow_mut() = Some(offer);
            self.typing_along.set(true);
        } else {
            let ignored = self.shared.ignored(&offer, 1, now);
            // Typing the word's last letters finishes it rather than
            // leaving it.
            if !text.starts_with(offer.rest.as_str()) {
                self.reject(&offer, ignored);
            }
        }
    }

    /// How long typing must pause before suggestions are requested, for the
    /// keystroke [`Self::typed`] just reported.
    pub fn debounce(&self) -> Duration {
        if self.is_quiet() && !self.typing_along.get() {
            self.shared.pause()
        } else {
            Duration::ZERO
        }
    }

    /// Resolve a pending suggestion after Enter, Tab, deletion, or undo.
    ///
    /// In Quiet mode, return the new caret position if `edits` includes a
    /// keystroke that would trigger an Eager request. This lets Quiet learn the
    /// preceding sentence at the same point.
    pub fn changed(&self, edits: &[Edit], now: Instant) -> Option<usize> {
        let mut typed = self.typed.take();
        if !self.is_quiet() {
            return None;
        }
        let mut learn_at = None;
        for edit in edits {
            let range = edit.range.clone();
            // Edits after the keystroke move the caret it left.
            if let Some(caret) = learn_at.as_mut()
                && range.end <= *caret
            {
                *caret = *caret - range.len() + edit.text.len();
            }
            if let Some(keystroke) = typed.take_if(|keystroke| {
                range.start == keystroke.offset && edit.text.starts_with(&keystroke.text)
            }) {
                if keystroke.triggers {
                    learn_at = Some(keystroke.offset + keystroke.text.len());
                }
                continue;
            }
            let Some(offer) = self.offer.take() else {
                continue;
            };
            let inserted_at_caret = range == (offer.caret..offer.caret) && !edit.text.is_empty();
            // Tab taking the suggestion inserts it, and its event follows.
            if inserted_at_caret && !offer.ghost.starts_with(edit.text) {
                let ignored = self.shared.ignored(&offer, 1, now);
                self.reject(&offer, ignored);
            }
        }
        learn_at
    }

    /// Settles the pending suggestion by Tab or Escape.
    pub fn event(&self, event: &SuggestionEvent, now: Instant) {
        match event {
            SuggestionEvent::Accepted { .. } => self.accepted(),
            SuggestionEvent::Dismissed { .. } => self.dismissed(now),
            _ => {
                self.is_quiet();
            }
        }
    }

    /// Settles the pending suggestion as taken with Tab, whole or a word.
    pub fn accepted(&self) {
        if !self.is_quiet() {
            return;
        }
        self.offer.take();
        self.shared.accepted();
    }

    /// Settles the pending suggestion as closed with Escape.
    pub fn dismissed(&self, now: Instant) {
        if !self.is_quiet() {
            return;
        }
        if let Some(offer) = self.offer.take() {
            let ignored = self.shared.ignored(&offer, ESCAPE_WEIGHT, now);
            self.reject(&offer, ignored);
        }
    }

    /// Follows `offer`, just turned down, until its word is finished.
    fn reject(&self, offer: &Offer, ignored: Ignored) {
        let start = offer.caret - (offer.word.len() - offer.rest.len());
        *self.rejected.borrow_mut() = Some(Rejection {
            start,
            word: fold(&offer.word).into_owned(),
            ignored,
        });
    }

    /// Track the last rejected suggestion through the `edits` that produced
    /// `text`. If the user finishes the suggested word at that position, undo
    /// the rejection. Stop tracking if an edit starts before the word and
    /// extends into it.
    pub fn follow(&self, edits: &[Edit], text: &Rope) {
        if !self.is_quiet() {
            return;
        }
        let mut slot = self.rejected.borrow_mut();
        let Some(rejection) = slot.as_mut() else {
            return;
        };
        for edit in edits {
            let range = &edit.range;
            // Text typed at the word's start is the word's own first letters.
            let before = range.end < rejection.start
                || (range.end == rejection.start && range.start < rejection.start);
            if before {
                rejection.start = rejection.start - range.len() + edit.text.len();
            } else if range.start < rejection.start {
                *slot = None;
                return;
            }
        }
        if rejection.start > text.len() {
            *slot = None;
            return;
        }
        let mut written = String::new();
        let mut characters = text.chars_at(rejection.start).peekable();
        loop {
            let Some(character) = characters.next() else {
                // The word may still be being written.
                return;
            };
            let in_word = character.is_alphanumeric() || character == '_' || character == '-';
            let apostrophe = (character == '\'' || character == '\u{2019}')
                && written.chars().next_back().is_some_and(char::is_alphabetic);
            if in_word || (apostrophe && characters.peek().is_some_and(|next| next.is_alphabetic()))
            {
                written.push(character);
                if written.len() > rejection.word.len() + 64 {
                    break;
                }
            } else if apostrophe && characters.peek().is_none() {
                return;
            } else {
                break;
            }
        }
        let Some(rejection) = slot.take() else {
            return;
        };
        if fold(&written) == rejection.word {
            self.shared.restore(&rejection.ignored);
        }
    }

    /// Choose how much of the model's `suggestion` to show at `offset` in
    /// `text`. The corresponding position in the full text is `caret`.
    pub fn offer(
        &self,
        text: &str,
        offset: usize,
        caret: usize,
        suggestion: Option<String>,
        now: Instant,
    ) -> Option<String> {
        if !self.is_quiet() {
            return suggestion;
        }
        let typing_along = self.typing_along.replace(false);
        let mut pending = self.offer.borrow_mut();
        let Some(suggestion) = suggestion else {
            // While the user types along a suggestion it stays pending, even
            // when the model has nothing to add at this letter.
            if !typing_along {
                *pending = None;
            }
            return None;
        };
        let Some(mut offer) = Offer::new(text, offset, &suggestion) else {
            *pending = None;
            return Some(suggestion);
        };
        offer.caret = caret;
        if typing_along {
            // Keep showing the suggestion being typed along. Should the model
            // change its mind mid-word, the new word waits for a pause.
            return match pending.as_mut() {
                Some(typed_along)
                    if typed_along.caret == caret && typed_along.word == offer.word =>
                {
                    typed_along.ghost = offer.ghost;
                    Some(suggestion)
                }
                _ => None,
            };
        }
        if self.shared.is_suppressed(&offer.lead, &offer.word, now) {
            #[cfg(any(test, feature = "replay"))]
            self.shared.log.borrow_mut().push(Paced::Suppressed {
                word: offer.word.clone(),
                lead: offer.lead.clone(),
            });
            *pending = None;
            return None;
        }
        *pending = Some(offer);
        Some(suggestion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_ignored_suggestion_lengthens_the_pause_up_to_the_cap() {
        let pacing = SuggestionPacing::new(SuggestionMode::Quiet);
        let offer = Offer::new("he", 2, "llo").unwrap();
        let now = Instant::now();
        let mut pauses = vec![pacing.pause()];
        for _ in 0..7 {
            pacing.ignored(&offer, 1, now);
            pauses.push(pacing.pause());
        }
        let ms = |ms| Duration::from_millis(ms);
        assert_eq!(
            pauses,
            [
                ms(300),
                ms(450),
                ms(600),
                ms(750),
                ms(900),
                ms(1000),
                ms(1000),
                ms(1000)
            ]
        );
        pacing.accepted();
        assert_eq!(pacing.pause(), QUIET_PAUSE);
        pacing.ignored(&offer, ESCAPE_WEIGHT, now);
        assert_eq!(pacing.pause(), ms(600));
    }

    /// Ignored suggestions lengthen the pause for the next twenty words or
    /// two minutes, whichever ends first.
    #[test]
    fn ignored_suggestions_lengthen_the_pause_for_a_stretch_of_words_or_time() {
        let shared = Rc::new(SuggestionPacing::new(SuggestionMode::Quiet));
        let pacer = Pacer::new(shared.clone());
        let offer = Offer::new("he", 2, "llo").unwrap();
        let ms = |ms| Duration::from_millis(ms);
        let now = Instant::now();
        shared.ignored(&offer, 1, now);
        pacer.typed(0, "a b ", true, now);
        shared.ignored(&offer, 1, now);
        shared.ignored(&offer, 1, now);
        assert_eq!(shared.pause(), ms(750));
        for _ in 0..IGNORED_FADE_WORDS - 3 {
            pacer.typed(0, " ", true, now);
        }
        assert_eq!(shared.pause(), ms(750), "nineteen words on from the first");
        pacer.typed(0, " ", true, now);
        assert_eq!(shared.pause(), ms(600), "twenty words on from the first");
        pacer.typed(0, "  ", true, now);
        assert_eq!(shared.pause(), QUIET_PAUSE);

        shared.ignored(&offer, ESCAPE_WEIGHT, now);
        pacer.typed(0, "a", true, now + IGNORED_FADE - Duration::from_secs(1));
        assert_eq!(shared.pause(), ms(600));
        pacer.typed(0, "a", true, now + IGNORED_FADE);
        assert_eq!(shared.pause(), QUIET_PAUSE);
    }

    #[test]
    fn a_word_is_suppressed_after_its_prefix_and_longer_ones_until_it_expires() {
        let pacing = SuggestionPacing::new(SuggestionMode::Quiet);
        let now = Instant::now();
        let offer = Offer::new("say hel", 7, "lo world").unwrap();
        assert_eq!(offer.lead, "hel");
        assert_eq!(offer.word, "hello");
        pacing.ignored(&offer, 1, now);

        assert!(pacing.is_suppressed("hel", "hello", now));
        assert!(pacing.is_suppressed("hell", "hello", now));
        assert!(pacing.is_suppressed("Hel", "Hello", now), "in any case");
        assert!(
            !pacing.is_suppressed("he", "hello", now),
            "a shorter prefix"
        );
        assert!(!pacing.is_suppressed("hel", "help", now), "another word");
        let later = now + SUPPRESSION;
        assert!(pacing.is_suppressed("hel", "hello", later - Duration::from_secs(1)));
        assert!(!pacing.is_suppressed("hel", "hello", later));
    }

    #[test]
    fn a_prediction_is_suppressed_after_the_same_previous_word() {
        let pacing = SuggestionPacing::new(SuggestionMode::Quiet);
        let now = Instant::now();
        let offer = Offer::new("Say hello ", 10, "world again").unwrap();
        assert_eq!(offer.lead, "hello ");
        assert_eq!(offer.word, "world");
        assert_eq!(offer.rest, "world");
        assert_eq!(offer.ghost, "world again");
        pacing.ignored(&offer, 1, now);

        assert!(pacing.is_suppressed("hello ", "world", now));
        assert!(!pacing.is_suppressed("goodbye ", "world", now));
        assert!(!pacing.is_suppressed("w", "world", now), "completing it");
    }

    #[test]
    fn typing_continues_an_offer_until_the_word_is_finished() {
        let mut offer = Offer::new("hel", 3, "lo world").unwrap();
        assert!(offer.is_continued_by("l"));
        assert!(!offer.is_continued_by("lo"), "that finishes the word");
        assert!(!offer.is_continued_by("x"));
        assert!(!offer.is_continued_by(" "));
        assert!(!offer.is_continued_by(""));
        offer.advance("l");
        assert_eq!((offer.caret, offer.rest.as_str()), (4, "o"));
        assert_eq!(offer.ghost, "o world");
        assert!(!offer.is_continued_by("o"));
    }

    #[test]
    fn an_offer_continues_through_a_contraction() {
        let mut offer = Offer::new("I do", 4, "n't know").unwrap();
        assert_eq!((offer.word.as_str(), offer.rest.as_str()), ("don't", "n't"));
        assert!(offer.is_continued_by("n"));
        offer.advance("n");
        assert!(offer.is_continued_by("'"));
        assert!(!offer.is_continued_by("'t"), "that finishes the word");
    }

    #[test]
    fn modes_load_from_names_and_from_the_old_switch() {
        fn load(json: &str) -> SuggestionMode {
            serde_json::from_str(json).unwrap()
        }
        assert_eq!(load("true"), SuggestionMode::Quiet);
        assert_eq!(load("false"), SuggestionMode::Off);
        assert_eq!(load(r#""off""#), SuggestionMode::Off);
        assert_eq!(load(r#""quiet""#), SuggestionMode::Quiet);
        assert_eq!(load(r#""eager""#), SuggestionMode::Eager);
        assert_eq!(load(r#""someday""#), SuggestionMode::Quiet);
        for mode in [
            SuggestionMode::Off,
            SuggestionMode::Quiet,
            SuggestionMode::Eager,
        ] {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(load(&json), mode, "{json}");
        }
        assert_eq!(
            serde_json::to_string(&SuggestionMode::Quiet).unwrap(),
            r#""quiet""#
        );
    }
}
