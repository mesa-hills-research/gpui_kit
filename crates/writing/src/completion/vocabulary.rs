//! Counts words and how often each follows one or two other words.
//!
//! [`Vocabulary`] learns from typing across textareas and saves the counts to a
//! file (`vocabulary.json` by default). [`LocalIndex`] counts words in one
//! textarea, including words and identifiers the vocabulary hasn't learned.
//!
//! # Case
//!
//! Case folding gives "Thanks" at the start of a sentence and "thanks" in the
//! middle the same entry and the same successors. It also converts typographic
//! apostrophes to straight ones. Each entry counts the original forms
//! separately so suggestions can reproduce spellings like "iPhone". Predictions
//! use the form the word took after the preceding word.
//!
//! # File
//!
//! `vocabulary.json` stores the following fields. The marker `<s>` stands for
//! the start of a sentence.
//!
//! - `version` identifies the file format.
//! - `words` maps each written form to its count.
//! - `bigrams` maps each folded word to the forms that followed it.
//! - `trigrams` does the same for pairs of folded words joined by a tab.
//! - `clause_ends` uses the same bigram and trigram keys to count how often
//!   punctuation like a comma followed each context.
//!
//! Versions before 3 omit `clause_ends` and ignore the field when reading.
//! Their files still load, but saving with an older version loses the clause
//! counts.
//!
//! When loading files that predate case folding, merge keys that differ only in
//! case and sum their counts. Rejoin contractions that older versions split,
//! like "doesn" from "doesn't". For unversioned files, keep the word counts but
//! discard the n-grams from the older tokenizer.
//!
//! # Saving
//!
//! The application decides when to save. Typical times include saving a
//! document, closing a window, and quitting. Applications can also save every
//! few minutes if the vocabulary has learned something new.
//!
//! Write a complete file beside the old one and replace it in one step so a
//! crash leaves one or the other intact. Near the size cap, discard the least
//! frequent entries to keep learning. Set aside a file that fails to parse
//! rather than overwriting it.
//!
//! Use [`Vocabulary::save_in_background`] to save without delaying typing.
//! Anything learned during that save goes into the next one. When a save must
//! finish before quitting, use [`Vocabulary::save`]. It waits for any
//! background save to finish and then runs on the calling thread.
//!
//! # Several processes at once
//!
//! Each process loads the file at startup and learns independently. When
//! saving, it locks `vocabulary.lock` beside the file and reads the latest
//! counts. It adds what it learned since its last save, replaces the file, and
//! adopts the merged counts. This combines contributions in any save order. A
//! process sees other processes' changes the next time it saves.
//!
//! A background save waits up to [`LOCK_WAIT`] for the lock. A save on the
//! calling thread uses [`BLOCKING_LOCK_WAIT`] because the user may be waiting.
//! If either times out, the unsaved counts carry over to the next save. On
//! other lock errors, the process logs a warning and saves without the lock.
//! Concurrent saves can then overwrite each other's changes.
//!
//! Loading needs no lock because a save replaces the file in one step. A crash
//! loses only what that process learned since its last save. If the file has
//! disappeared or become damaged, save the process's own vocabulary including
//! its new counts. Set aside damaged files as at load time.
//!
//! Prune the merged counts. If a process sees a pruned entry again, its next
//! save restores that entry with only the occurrences the process has seen
//! since its last save.

use super::{
    FIRST_NGRAM_VERSION, MODEL_VERSION, NON_DICTIONARY_MIN_LOCAL_FREQ,
    NON_DICTIONARY_MIN_SHARED_FREQ, VOCAB_MAX_BYTES, canonical_prediction_word, sentence_runs,
};
use crate::options::{make_private, private_file};
use crate::spelling::Dictionary;
use crate::text::hash_str;
use gpui::{App, BackgroundExecutor, Task};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs::{File, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The context that stands for the start of a sentence. No word is written
/// this way.
pub(crate) const SENTENCE_START: &str = "<s>";

/// How long a background save waits for another process to finish saving.
/// Saving a vocabulary at its size cap takes a second or two.
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// How long a save on the calling thread waits for another process to finish
/// saving. The user may be waiting too.
const BLOCKING_LOCK_WAIT: Duration = Duration::from_millis(500);

/// How long a save on the calling thread waits for a background save under
/// way to finish.
const BLOCKING_SAVE_WAIT: Duration = Duration::from_secs(1);

/// How often a save waiting for the lock tries it again.
const LOCK_RETRY: Duration = Duration::from_millis(20);

/// Fragments of "n't" contractions that earlier versions learned as separate
/// words. The lowercase form "don" can also stand alone.
const CONTRACTION_HALVES: &[&str] = &[
    "ain", "aren", "couldn", "didn", "doesn", "hadn", "hasn", "isn", "mightn", "mustn", "needn",
    "shan", "shouldn", "wasn", "weren", "wouldn",
];

/// Folds a word's case, and the typographic apostrophe to the plain one.
pub(crate) fn fold(word: &str) -> Cow<'_, str> {
    let folded = |character: char| {
        character != '\u{2019}' && character.to_lowercase().eq(std::iter::once(character))
    };
    if word.chars().all(folded) {
        return Cow::Borrowed(word);
    }
    Cow::Owned(
        word.chars()
            .flat_map(char::to_lowercase)
            .map(|character| {
                if character == '\u{2019}' {
                    '\''
                } else {
                    character
                }
            })
            .collect(),
    )
}

/// Restore a contraction split by an older version. For example, "doesn"
/// becomes "doesn't".
fn joined(word: &str) -> Cow<'_, str> {
    let lower = fold(word);
    if CONTRACTION_HALVES.contains(&lower.as_ref()) || word == "don" {
        Cow::Owned(format!("{word}'t"))
    } else {
        Cow::Borrowed(word)
    }
}

/// How often a word was seen, and in which forms.
#[derive(Clone, Debug, Default)]
pub(crate) struct Forms {
    count: u32,
    /// Forms other than the folded word itself, with their counts.
    cased: Vec<(Box<str>, u32)>,
}

impl Forms {
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Where `form` comes among the word's forms, in the order they were
    /// first seen, or last for a form it doesn't hold.
    fn position(&self, form: &str) -> usize {
        self.cased
            .iter()
            .position(|(cased, _)| &**cased == form)
            .unwrap_or(usize::MAX)
    }

    fn add(&mut self, form: &str, folded: &str, count: u32) {
        self.count = self.count.saturating_add(count);
        if form == folded {
            return;
        }
        match self.cased.iter_mut().find(|(cased, _)| &**cased == form) {
            Some((_, cased_count)) => *cased_count = cased_count.saturating_add(count),
            None => self.cased.push((form.into(), count)),
        }
    }

    /// Takes back `count` sightings of `form`.
    fn remove(&mut self, form: &str, folded: &str, count: u32) {
        self.count = self.count.saturating_sub(count);
        if form == folded {
            return;
        }
        if let Some(index) = self.cased.iter().position(|(cased, _)| &**cased == form) {
            let cased_count = &mut self.cased[index].1;
            *cased_count = cased_count.saturating_sub(count);
            if *cased_count == 0 {
                self.cased.swap_remove(index);
            }
        }
    }

    /// Adds the counts of `other`, the same word's.
    fn add_all(&mut self, other: &Forms) {
        self.count = self.count.saturating_add(other.count);
        for (form, count) in &other.cased {
            match self.cased.iter_mut().find(|(cased, _)| cased == form) {
                Some((_, cased_count)) => *cased_count = cased_count.saturating_add(*count),
                None => self.cased.push((form.clone(), *count)),
            }
        }
    }

    /// The form the word was most often written in. A tie goes to the folded
    /// form, then to the form seen first.
    pub fn best<'a>(&'a self, folded: &'a str) -> &'a str {
        let mut best = (folded, self.plain());
        for (form, count) in &self.cased {
            if *count > best.1 {
                best = (form, *count);
            }
        }
        best.0
    }

    /// The count of the folded form itself.
    fn plain(&self) -> u32 {
        self.count - self.cased.iter().map(|(_, count)| count).sum::<u32>()
    }

    /// Each form with its count, as saved.
    fn each<'a>(&'a self, folded: &'a str) -> impl Iterator<Item = (&'a str, u32)> {
        let plain = self.plain();
        (plain > 0)
            .then_some((folded, plain))
            .into_iter()
            .chain(self.cased.iter().map(|(form, count)| (&**form, *count)))
    }
}

/// The words that followed one context, by folded form, with counts, and how
/// often punctuation followed it instead.
#[derive(Clone, Debug, Default)]
pub(crate) struct Successors {
    /// The word counts and the clause ends added up.
    total: u32,
    counts: HashMap<Box<str>, u32>,
    /// Forms other than the folded word, with their counts.
    cased: HashMap<Box<str>, u32>,
    /// Count of clause-ending punctuation after this context. A comma, for
    /// example, counts as another kind of successor but never appears as a
    /// suggestion.
    clause_ends: u32,
}

impl Successors {
    /// How many times anything followed this context, clause ends included.
    pub fn total(&self) -> u32 {
        self.total
    }

    /// How many different words followed it, and one more for clause ends.
    pub fn types(&self) -> usize {
        self.counts.len() + usize::from(self.clause_ends > 0)
    }

    /// How many times the folded word followed it.
    pub fn count(&self, folded: &str) -> u32 {
        self.counts.get(folded).copied().unwrap_or(0)
    }

    /// How many times a clause ended after it.
    pub fn clause_ends(&self) -> u32 {
        self.clause_ends
    }

    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.counts.keys().map(|word| &**word)
    }

    /// Each folded word that followed the context, with its count.
    pub fn counts(&self) -> impl Iterator<Item = (&str, u32)> {
        self.counts.iter().map(|(word, &count)| (&**word, count))
    }

    fn add(&mut self, form: &str, folded: &str, count: u32) {
        self.total = self.total.saturating_add(count);
        let entry = self.counts.entry(folded.into()).or_default();
        *entry = entry.saturating_add(count);
        if form != folded {
            let entry = self.cased.entry(form.into()).or_default();
            *entry = entry.saturating_add(count);
        }
    }

    /// Takes back `count` times `form` followed the context.
    fn remove(&mut self, form: &str, folded: &str, count: u32) {
        self.total = self.total.saturating_sub(count);
        for (counts, key) in [(&mut self.counts, folded), (&mut self.cased, form)] {
            if let Some(entry) = counts.get_mut(key) {
                *entry = entry.saturating_sub(count);
                if *entry == 0 {
                    counts.remove(key);
                }
            }
            if form == folded {
                break;
            }
        }
    }

    fn add_clause_ends(&mut self, count: u32) {
        self.total = self.total.saturating_add(count);
        self.clause_ends = self.clause_ends.saturating_add(count);
    }

    /// Adds the counts of `other`, the same context's.
    fn add_all(&mut self, other: &Successors) {
        self.total = self.total.saturating_add(other.total);
        self.clause_ends = self.clause_ends.saturating_add(other.clause_ends);
        for (counts, others) in [
            (&mut self.counts, &other.counts),
            (&mut self.cased, &other.cased),
        ] {
            for (word, count) in others {
                let entry = counts.entry(word.clone()).or_default();
                *entry = entry.saturating_add(*count);
            }
        }
    }

    /// Return the most frequent form of the folded word after this context.
    /// Break ties in favor of the folded form, then the earliest entry in
    /// `forms` as in [`Forms::best`], then the first in byte order. Map
    /// iteration order has no effect.
    pub fn form<'a>(&'a self, folded: &'a str, forms: Option<&Forms>) -> &'a str {
        let order = |form: &str| forms.map_or(usize::MAX, |forms| forms.position(form));
        let mut plain = self.count(folded);
        let mut best: Option<(&str, u32)> = None;
        for (form, &count) in &self.cased {
            if fold(form) == folded {
                plain = plain.saturating_sub(count);
                if best.is_none_or(|(best_form, best_count)| {
                    count > best_count
                        || (count == best_count
                            && (order(form), &**form) < (order(best_form), best_form))
                }) {
                    best = Some((form, count));
                }
            }
        }
        match best {
            Some((form, count)) if count > plain => form,
            _ => folded,
        }
    }
}

/// Words and n-grams with their counts.
#[derive(Clone, Default)]
pub(crate) struct Counts {
    /// Every word by folded form, in order, for looking words up by prefix.
    words: BTreeMap<Box<str>, Forms>,
    /// The sum of the word counts.
    total: u64,
    /// What followed each folded word, or the start of a sentence.
    bigrams: HashMap<Box<str>, Successors>,
    /// Successors of each pair of folded words. A tab separates the words in
    /// the key.
    trigrams: HashMap<Box<str>, Successors>,
}

impl Counts {
    pub fn word(&self, folded: &str) -> Option<&Forms> {
        self.words.get(folded)
    }

    pub fn word_count(&self, folded: &str) -> u32 {
        self.word(folded).map_or(0, Forms::count)
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    /// How many different words there are.
    pub fn types(&self) -> usize {
        self.words.len()
    }

    /// The words that start with `folded_prefix`, in order.
    pub fn words_with_prefix<'a>(
        &'a self,
        folded_prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a Forms)> {
        self.words
            .range::<str, _>((
                std::ops::Bound::Included(folded_prefix),
                std::ops::Bound::Unbounded,
            ))
            .take_while(move |(word, _)| word.starts_with(folded_prefix))
            .map(|(word, forms)| (&**word, forms))
    }

    /// Return the successors of `context` (one or two folded words).
    pub fn successors(&self, context: &[String]) -> Option<&Successors> {
        match context {
            [word] => self.bigrams.get(word.as_str()),
            [first, second] => self.trigrams.get(trigram_key(first, second).as_str()),
            _ => None,
        }
    }

    fn add_word(&mut self, form: &str, count: u32) {
        let folded = fold(form);
        self.words
            .entry(folded.as_ref().into())
            .or_default()
            .add(form, &folded, count);
        self.total += u64::from(count);
    }

    /// Counts a run of words in one sentence. One that opens the sentence is
    /// counted after the sentence start too.
    pub fn add_run(&mut self, starts_sentence: bool, run: &[&str]) {
        let forms: Vec<&str> = run
            .iter()
            .map(|word| canonical_prediction_word(word))
            .collect();
        let folded: Vec<Cow<'_, str>> = forms.iter().map(|form| fold(form)).collect();
        for form in &forms {
            self.add_word(form, 1);
        }
        let mut sequence: Vec<&str> = Vec::with_capacity(run.len() + 1);
        if starts_sentence {
            sequence.push(SENTENCE_START);
        }
        let offset = sequence.len();
        sequence.extend(folded.iter().map(|word| word.as_ref()));
        for (index, form) in forms.iter().enumerate() {
            let position = index + offset;
            if position >= 1 {
                self.bigrams
                    .entry(sequence[position - 1].into())
                    .or_default()
                    .add(form, &folded[index], 1);
            }
            if position >= 2 {
                self.trigrams
                    .entry(trigram_key(sequence[position - 2], sequence[position - 1]).into())
                    .or_default()
                    .add(form, &folded[index], 1);
            }
        }
    }

    /// Takes back a run counted with [`Self::add_run`] in the middle of a
    /// sentence. Words and contexts left with no count go.
    pub fn remove_run(&mut self, run: &[&str]) {
        let forms: Vec<&str> = run
            .iter()
            .map(|word| canonical_prediction_word(word))
            .collect();
        let folded: Vec<Cow<'_, str>> = forms.iter().map(|form| fold(form)).collect();
        for (form, folded) in forms.iter().zip(&folded) {
            if let Some(entry) = self.words.get_mut(folded.as_ref()) {
                entry.remove(form, folded, 1);
                if entry.count == 0 {
                    self.words.remove(folded.as_ref());
                }
            }
            self.total = self.total.saturating_sub(1);
        }
        let remove = |ngrams: &mut HashMap<Box<str>, Successors>, key: &str, index: usize| {
            if let Some(successors) = ngrams.get_mut(key) {
                successors.remove(forms[index], &folded[index], 1);
                if successors.total == 0 {
                    ngrams.remove(key);
                }
            }
        };
        for index in 1..forms.len() {
            remove(&mut self.bigrams, &folded[index - 1], index);
            if index >= 2 {
                let key = trigram_key(&folded[index - 2], &folded[index - 1]);
                remove(&mut self.trigrams, &key, index);
            }
        }
    }

    /// Count a clause break such as a comma after a run recorded by
    /// [`Self::add_run`]. Record it after the final word and after the final
    /// pair of words.
    pub fn add_clause_end(&mut self, starts_sentence: bool, run: &[&str]) {
        let mut sequence: Vec<Cow<'_, str>> = Vec::with_capacity(2);
        if starts_sentence && run.len() == 1 {
            sequence.push(Cow::Borrowed(SENTENCE_START));
        }
        let last_two = &run[run.len().saturating_sub(2)..];
        sequence.extend(
            last_two
                .iter()
                .map(|word| fold(canonical_prediction_word(word))),
        );
        let Some(last) = sequence.last() else {
            return;
        };
        self.bigrams
            .entry(last.as_ref().into())
            .or_default()
            .add_clause_ends(1);
        if let [first, second] = sequence.as_slice() {
            self.trigrams
                .entry(trigram_key(first, second).into())
                .or_default()
                .add_clause_ends(1);
        }
    }

    /// Adds the counts of `other`.
    fn add(&mut self, other: &Counts) {
        for (word, forms) in &other.words {
            self.words.entry(word.clone()).or_default().add_all(forms);
        }
        self.total += other.total;
        for (ngrams, others) in [
            (&mut self.bigrams, &other.bigrams),
            (&mut self.trigrams, &other.trigrams),
        ] {
            for (context, successors) in others {
                ngrams
                    .entry(context.clone())
                    .or_default()
                    .add_all(successors);
            }
        }
    }

    /// Drop entries of `level` seen at most `floor` times until the file
    /// shrinks by about `bytes`. The order favors no particular word. Return
    /// the estimated bytes removed, or zero if no entries qualify.
    fn prune(&mut self, level: Level, floor: u32, bytes: usize) -> usize {
        match level {
            Level::Words => {
                let mut rare: Vec<(u64, Box<str>)> = self
                    .words
                    .iter()
                    .filter(|(_, forms)| forms.count <= floor)
                    .map(|(word, _)| (hash_str(word), word.clone()))
                    .collect();
                rare.sort_unstable();
                let mut dropped = 0;
                for (_, word) in rare {
                    if dropped >= bytes {
                        break;
                    }
                    if let Some(forms) = self.words.remove(&word) {
                        dropped += forms
                            .each(&word)
                            .map(|(form, count)| entry_bytes(form, count))
                            .sum::<usize>();
                        self.total -= u64::from(forms.count);
                    }
                }
                dropped
            }
            Level::Bigrams => prune_successors(&mut self.bigrams, floor, bytes),
            Level::Trigrams => prune_successors(&mut self.trigrams, floor, bytes),
        }
    }

    /// Load counts with folded keys and rejoined contractions.
    fn from_saved(saved: SavedVocabulary) -> Self {
        let mut counts = Self::default();
        for (form, count) in saved.words {
            counts.add_word(&joined(&form), count);
        }
        for (key, successors) in saved.bigrams {
            let key: Box<str> = fold(&joined(&key)).as_ref().into();
            let entry = counts.bigrams.entry(key).or_default();
            for (form, count) in successors {
                let form = joined(&form);
                entry.add(&form, &fold(&form), count);
            }
        }
        for (key, successors) in saved.trigrams {
            let Some((first, second)) = key.split_once('\t') else {
                continue;
            };
            let key = trigram_key(&fold(&joined(first)), &fold(&joined(second)));
            let entry = counts.trigrams.entry(key.into()).or_default();
            for (form, count) in successors {
                let form = joined(&form);
                entry.add(&form, &fold(&form), count);
            }
        }
        for (key, count) in saved.clause_ends {
            let entry = match key.split_once('\t') {
                Some((first, second)) => {
                    let key = trigram_key(&fold(&joined(first)), &fold(&joined(second)));
                    counts.trigrams.entry(key.into()).or_default()
                }
                None => {
                    let key: Box<str> = fold(&joined(&key)).as_ref().into();
                    counts.bigrams.entry(key).or_default()
                }
            };
            entry.add_clause_ends(count);
        }
        counts
    }
}

/// The kinds of entries in [`Counts`].
#[derive(Clone, Copy)]
enum Level {
    Words,
    Bigrams,
    Trigrams,
}

/// About how many bytes `"form":count,` takes in the file.
fn entry_bytes(form: &str, count: u32) -> usize {
    form.len() + 4 + count.checked_ilog10().unwrap_or(0) as usize + 1
}

/// Drops successors seen `floor` times or fewer, and the contexts left with
/// none, until about `bytes` of the file are gone, in an order that favours
/// no word. Returns about how many bytes it dropped.
fn prune_successors(map: &mut HashMap<Box<str>, Successors>, floor: u32, bytes: usize) -> usize {
    // A successor, or a context's clause ends when the word is none.
    let mut rare: Vec<(u64, Box<str>, Option<Box<str>>)> = Vec::new();
    for (context, successors) in map.iter() {
        for (word, &count) in &successors.counts {
            if count <= floor {
                rare.push((
                    hash_str(context) ^ hash_str(word),
                    context.clone(),
                    Some(word.clone()),
                ));
            }
        }
        if successors.clause_ends > 0 && successors.clause_ends <= floor {
            rare.push((hash_str(context), context.clone(), None));
        }
    }
    rare.sort_unstable();
    let mut dropped = 0;
    for (_, context, word) in rare {
        if dropped >= bytes {
            break;
        }
        let Some(successors) = map.get_mut(&context) else {
            continue;
        };
        match word {
            Some(word) => {
                let count = successors.count(&word);
                let cased: Vec<Box<str>> = successors
                    .cased
                    .keys()
                    .filter(|form| fold(form) == *word)
                    .cloned()
                    .collect();
                // The plain form and each cased one are an entry each.
                dropped += entry_bytes(&word, count) * (1 + cased.len());
                for form in cased {
                    successors.cased.remove(&form);
                }
                successors.counts.remove(&word);
                successors.total -= count;
            }
            None => {
                dropped += entry_bytes(&context, successors.clause_ends);
                successors.total -= successors.clause_ends;
                successors.clause_ends = 0;
            }
        }
        if successors.total == 0 {
            map.remove(&context);
            dropped += context.len() + 6;
        }
    }
    dropped
}

/// Move the unreadable file to the first unused name in the same directory. Try
/// `vocabulary.damaged.json`, then `vocabulary.damaged-2.json`, and so on.
fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    for number in 1.. {
        let name = match number {
            1 => format!("{stem}.damaged.json"),
            number => format!("{stem}.damaged-{number}.json"),
        };
        let kept = path.with_file_name(name);
        if !kept.exists() {
            std::fs::rename(path, &kept)?;
            // It holds what the user wrote, whatever mode an older version
            // gave it. Failing to change that doesn't undo the move.
            let _ = make_private(&kept);
            return Ok(kept);
        }
    }
    unreachable!()
}

/// Write `data` to a temporary file beside `path`, then replace `path` with the
/// complete file.
fn write_whole(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let written = (|| {
        let mut file = private_file()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temporary)?;
        // One left by a crashed process keeps the mode it was created with.
        make_private(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        replace(&temporary, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Rename `from` over `to`. On Windows as elsewhere, this replaces an existing
/// file even while another process loads it. The standard library opens files
/// with read, write, and delete sharing. If a normal replacement fails, it
/// falls back to a POSIX-style replacement.
///
/// A virus scanner, backup tool, or sync client can briefly hold either file
/// open without delete sharing. Retry these failures for about 600 ms in total.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let mut waits = REPLACE_WAITS.iter();
    loop {
        match std::fs::rename(from, to) {
            Err(error) if is_held_elsewhere(&error) => match waits.next() {
                Some(&wait) => std::thread::sleep(wait),
                None => return Err(error),
            },
            result => return result,
        }
    }
}

/// How long a refused replace waits before each new try.
const REPLACE_WAITS: [Duration; 6] = [
    Duration::from_millis(10),
    Duration::from_millis(20),
    Duration::from_millis(40),
    Duration::from_millis(80),
    Duration::from_millis(160),
    Duration::from_millis(320),
];

/// Check for temporary rename failures caused by another program holding a file
/// open. On Windows these include access denied, sharing violations, and lock
/// violations. Elsewhere an open file does not prevent a rename.
fn is_held_elsewhere(error: &io::Error) -> bool {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    cfg!(windows)
        && matches!(
            error.raw_os_error(),
            Some(ACCESS_DENIED | SHARING_VIOLATION | LOCK_VIOLATION)
        )
}

/// Return the path to `vocabulary.lock` beside the vocabulary at `path`. The
/// lock file stays in place between saves.
fn lock_path(path: &Path) -> PathBuf {
    path.with_extension("lock")
}

/// A save holds this lock while reading and writing the vocabulary. Drop it to
/// unlock immediately. Closing the file also releases the lock, but Windows can
/// take longer to release it that way.
struct FileLock(File);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Takes the lock on the vocabulary at `path`, waiting up to `wait` while
/// another process holds it. The lock is released when the returned lock is
/// dropped or the process ends, however it ends.
fn lock(path: &Path, wait: Duration) -> io::Result<FileLock> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path(path))?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(FileLock(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(LOCK_RETRY);
            }
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "another process was saving it for over {} ms",
                        wait.as_millis()
                    ),
                ));
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Why the vocabulary file couldn't be read.
enum ReadError {
    /// It couldn't be opened or read.
    Unreadable(io::Error),
    /// The file failed to parse, for example because it was truncated.
    Damaged(serde_json::Error),
}

/// Read the vocabulary file at `path`. Return `None` if it doesn't exist.
fn read_file(path: &Path) -> Result<Option<(SavedVocabulary, u64)>, ReadError> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ReadError::Unreadable(error)),
    };
    let hash = hash_bytes(&data);
    #[cfg(test)]
    tests::PARSES.with(|parses| parses.set(parses.get() + 1));
    serde_json::from_slice(&data)
        .map(|saved| Some((saved, hash)))
        .map_err(ReadError::Damaged)
}

/// The hash of the file at `path`, if it can be read.
fn file_hash(path: &Path) -> Option<u64> {
    std::fs::read(path).ok().map(|data| hash_bytes(&data))
}

/// Hash the file's bytes to detect later changes.
fn hash_bytes(data: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

/// The key of the trigram context `first second`.
fn trigram_key(first: &str, second: &str) -> String {
    let mut key = String::with_capacity(first.len() + 1 + second.len());
    key.push_str(first);
    key.push('\t');
    key.push_str(second);
    key
}

/// `vocabulary.json` as read.
#[derive(Default, Deserialize)]
struct SavedVocabulary {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    words: HashMap<String, u32>,
    #[serde(default)]
    bigrams: HashMap<String, HashMap<String, u32>>,
    #[serde(default)]
    trigrams: HashMap<String, HashMap<String, u32>>,
    #[serde(default)]
    clause_ends: HashMap<String, u32>,
}

impl SavedVocabulary {
    /// For files from before version 2, keep the words but drop the n-grams
    /// produced by the older tokenizer. Return whether the file needed this
    /// migration.
    fn migrate(&mut self) -> bool {
        let migrated = self.version < FIRST_NGRAM_VERSION;
        if migrated {
            self.bigrams.clear();
            self.trigrams.clear();
            self.clause_ends.clear();
        }
        migrated
    }
}

/// `vocabulary.json` as written, straight from the counts.
struct Saving<'a>(&'a Counts);

impl Serialize for Saving<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(5))?;
        map.serialize_entry("version", &MODEL_VERSION)?;
        map.serialize_entry("words", &SavingWords(&self.0.words))?;
        map.serialize_entry("bigrams", &SavingNgrams(&self.0.bigrams))?;
        map.serialize_entry("trigrams", &SavingNgrams(&self.0.trigrams))?;
        map.serialize_entry("clause_ends", &SavingClauseEnds(self.0))?;
        map.end()
    }
}

/// The clause ends after each bigram and trigram context, by its key.
struct SavingClauseEnds<'a>(&'a Counts);

impl Serialize for SavingClauseEnds<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for (key, successors) in self.0.bigrams.iter().chain(&self.0.trigrams) {
            if successors.clause_ends > 0 {
                map.serialize_entry(&**key, &successors.clause_ends)?;
            }
        }
        map.end()
    }
}

struct SavingWords<'a>(&'a BTreeMap<Box<str>, Forms>);

impl Serialize for SavingWords<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for (folded, forms) in self.0 {
            for (form, count) in forms.each(folded) {
                map.serialize_entry(form, &count)?;
            }
        }
        map.end()
    }
}

/// N-grams by context. Omit contexts followed only by clause breaks because
/// [`SavingClauseEnds`] stores them.
struct SavingNgrams<'a>(&'a HashMap<Box<str>, Successors>);

impl Serialize for SavingNgrams<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for (key, successors) in self.0 {
            if !successors.counts.is_empty() {
                map.serialize_entry(&**key, &SavingSuccessors(successors))?;
            }
        }
        map.end()
    }
}

struct SavingSuccessors<'a>(&'a Successors);

impl Serialize for SavingSuccessors<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let successors = self.0;
        let mut cased_counts: HashMap<Cow<'_, str>, u32> = HashMap::new();
        for (form, &count) in &successors.cased {
            *cased_counts.entry(fold(form)).or_default() += count;
        }
        let mut map = serializer.serialize_map(None)?;
        for (folded, &count) in &successors.counts {
            let plain = count.saturating_sub(cased_counts.get(&**folded).copied().unwrap_or(0));
            if plain > 0 {
                map.serialize_entry(&**folded, &plain)?;
            }
        }
        for (form, count) in &successors.cased {
            map.serialize_entry(&**form, count)?;
        }
        map.end()
    }
}

/// `counts` as `vocabulary.json` holds them.
fn to_json(counts: &Counts) -> serde_json::Result<Vec<u8>> {
    #[cfg(test)]
    tests::WRITES.with(|writes| writes.set(writes.get() + 1));
    serde_json::to_vec(&Saving(counts))
}

/// Serialize `counts` as `vocabulary.json` within `cap` bytes. If the file
/// exceeds the cap, prune the rarest entries until the file fits in seven
/// eighths of the cap. This leaves room to grow.
///
/// Start with trigrams seen once, then bigrams seen once, then words seen once.
/// Repeat for entries seen twice and so on. Use estimated byte sizes to remove
/// only as many entries as needed at each step without favoring any word. This
/// keeps a file just over the cap close to the target size. Serialize again
/// only when the estimate says the counts fit.
fn pruned_json(counts: &mut Counts, cap: u64) -> serde_json::Result<Vec<u8>> {
    let mut data = to_json(counts)?;
    if data.len() as u64 <= cap {
        return Ok(data);
    }
    let before = data.len();
    let target = (cap / 8 * 7) as usize;
    // Past the highest count there is nothing left to drop.
    let highest = counts.words.values().map(Forms::count).max().unwrap_or(0);
    let mut floor = 1;
    // What is still over the target, by the estimate of what was dropped.
    // Asking for a little more covers what the estimate misses, so the file
    // is written again about once.
    let mut over = data.len() - target;
    loop {
        for level in [Level::Trigrams, Level::Bigrams, Level::Words] {
            if over == 0 {
                break;
            }
            over = over.saturating_sub(counts.prune(level, floor, over + over / 32));
        }
        // All entries seen at most `floor` times are gone. Raise the threshold.
        if over > 0 && floor < highest {
            floor += 1;
            continue;
        }
        data = to_json(counts)?;
        if data.len() <= target || over > 0 {
            break;
        }
        over = data.len() - target;
    }
    log::info!(
        "The word suggestions' vocabulary reached {before} bytes. It dropped the entries seen \
         {floor} times or fewer and is now {} bytes.",
        data.len()
    );
    Ok(data)
}

/// Merges new counts into the vocabulary file under lock. This can run off the
/// UI thread.
struct SaveJob {
    path: PathBuf,
    cap: u64,
    lock_wait: Duration,
    /// What was learned since the last save.
    learned: Counts,
    /// The whole vocabulary, to write in place of a file gone or damaged,
    /// or of the file as this process last read or wrote it. A background
    /// save copies it only once a save has found it needed.
    whole: Option<Counts>,
    /// The hash of the file as this process last read or wrote it.
    known: Option<u64>,
}

/// What a [`SaveJob`] did.
enum Saved {
    /// It wrote the file. These are its counts and the hash of its bytes.
    Written(Counts, u64),
    /// The file is missing or damaged and the job lacks a complete vocabulary
    /// to replace it.
    NeedsWhole,
}

impl SaveJob {
    /// Lock the file, read the counts, and merge newly learned entries. Prune
    /// to the cap and write the result beside the old file before replacing it.
    /// A crash leaves one complete file. On error, the job keeps both the new
    /// counts and the full vocabulary.
    fn run(&mut self) -> io::Result<Saved> {
        let path = &self.path;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let lock = match lock(path, self.lock_wait) {
            Ok(lock) => Some(lock),
            Err(error) if error.kind() == io::ErrorKind::TimedOut => return Err(error),
            // A file system that can't lock files saves as if one process
            // ran.
            Err(error) => {
                log::warn!(
                    "Couldn't lock the word suggestions' vocabulary {} ({error}). It is saved \
                     without the lock.",
                    path.display()
                );
                None
            }
        };
        // The file hasn't changed since this process last read or wrote it. Its
        // in-memory vocabulary already includes the file's counts and
        // everything learned since. Write it directly to avoid another read and
        // a second copy.
        if let Some(whole) = self.whole.as_mut()
            && self.known.is_some()
            && file_hash(path) == self.known
        {
            let data = pruned_json(whole, self.cap)?;
            write_whole(path, &data)?;
            drop(lock);
            let whole = self.whole.take().expect("a whole vocabulary");
            return Ok(Saved::Written(whole, hash_bytes(&data)));
        }
        let mut merged = match read_file(path) {
            Ok(Some((mut saved, _))) => {
                saved.migrate();
                let mut counts = Counts::from_saved(saved);
                counts.add(&self.learned);
                Some(counts)
            }
            // The file is missing or damaged. Replace it with this process's
            // vocabulary because there's nothing to merge.
            Ok(None) if self.whole.is_some() => None,
            Err(ReadError::Damaged(error)) if self.whole.is_some() => {
                match set_aside(path) {
                    Ok(kept) => log::warn!(
                        "The word suggestions' vocabulary {} is damaged ({error}). It was kept as \
                         {}, and this session's vocabulary took its place.",
                        path.display(),
                        kept.display()
                    ),
                    Err(move_error) if move_error.kind() == io::ErrorKind::NotFound => {}
                    Err(move_error) => {
                        return Err(io::Error::other(format!(
                            "it is damaged ({error}), and couldn't be moved aside ({move_error})"
                        )));
                    }
                }
                None
            }
            Ok(None) | Err(ReadError::Damaged(_)) => return Ok(Saved::NeedsWhole),
            Err(ReadError::Unreadable(error)) => return Err(error),
        };
        let counts = match &mut merged {
            Some(merged) => merged,
            None => self.whole.as_mut().expect("a whole vocabulary"),
        };
        let data = pruned_json(counts, self.cap)?;
        write_whole(path, &data)?;
        drop(lock);
        let written = hash_bytes(&data);
        drop(data);
        Ok(Saved::Written(
            match merged {
                Some(merged) => merged,
                None => self.whole.take().expect("a whole vocabulary"),
            },
            written,
        ))
    }
}

/// A save begun on the UI thread, to run on another.
struct BackgroundSave {
    job: SaveJob,
    result: mpsc::Sender<io::Result<Saved>>,
}

impl BackgroundSave {
    fn run(mut self) {
        let _ = self.result.send(self.job.run());
    }
}

/// A save running in the background.
struct InFlight {
    /// The counts taken for this save. Restore them to the unsaved counts on
    /// failure.
    learned: Counts,
    /// Where its result arrives.
    result: mpsc::Receiver<io::Result<Saved>>,
}

/// Free `counts` on `executor`. At the vocabulary size cap this takes a fifth
/// of a second, so keep it off the UI thread.
fn drop_in_background(counts: Option<Counts>, executor: &BackgroundExecutor) {
    if let Some(counts) = counts {
        executor.spawn(async move { drop(counts) }).detach();
    }
}

/// Logs a save that failed. Its learning stays for the next save.
fn log_failed_save(path: &Path, error: &io::Error) {
    log::error!(
        "Couldn't save the word suggestions' vocabulary {}: {error}. What was learned since \
         the last save is kept for the next one.",
        path.display()
    );
}

/// A vocabulary file as read, on any thread, for [`Vocabulary::install`].
pub(crate) struct LoadedVocabulary {
    counts: Counts,
    /// Save path. Use `None` to avoid overwriting a file we couldn't read.
    file: Option<PathBuf>,
    /// Whether the file is from an earlier version, to write again.
    dirty: bool,
    /// The hash of the file as read.
    hash: Option<u64>,
}

impl LoadedVocabulary {
    /// Reads the vocabulary saved at `path`, to save there from then on.
    ///
    /// If the file fails to parse, for example because it was truncated, rename
    /// it in the same directory and start learning from scratch. If the file
    /// can't be read or moved, leave it untouched and skip saving for the rest
    /// of the session.
    pub fn read(path: PathBuf) -> Self {
        let mut loaded = Self {
            counts: Counts::default(),
            file: None,
            dirty: false,
            hash: None,
        };
        match read_file(&path) {
            Ok(saved) => {
                if let Some((mut saved, hash)) = saved {
                    loaded.dirty = saved.migrate();
                    loaded.counts = Counts::from_saved(saved);
                    loaded.hash = Some(hash);
                }
                loaded.file = Some(path);
            }
            Err(ReadError::Unreadable(error)) => log::error!(
                "Couldn't read the word suggestions' vocabulary {}: {error}. It won't be saved \
                 over this session.",
                path.display()
            ),
            Err(ReadError::Damaged(error)) => match set_aside(&path) {
                Ok(kept) => {
                    log::warn!(
                        "The word suggestions' vocabulary {} is damaged ({error}). It was kept as {}, \
                         and a new one started.",
                        path.display(),
                        kept.display()
                    );
                    loaded.file = Some(path);
                }
                // Another process starting at the same time moved it first.
                Err(move_error) if move_error.kind() == io::ErrorKind::NotFound => {
                    loaded.file = Some(path);
                }
                Err(move_error) => log::error!(
                    "The word suggestions' vocabulary {} is damaged ({error}), and couldn't be moved \
                     aside ({move_error}). It won't be saved over this session.",
                    path.display()
                ),
            },
        }
        loaded
    }
}

/// All textareas in the application share this persistent vocabulary of words
/// learned from typing.
pub(crate) struct Vocabulary {
    counts: Counts,
    /// Counts learned since the last save or since a background save began. The
    /// next save adds them to the file.
    unsaved: Counts,
    dictionary: Rc<Dictionary>,
    /// Whether to save new counts or rewrite an older file format.
    dirty: bool,
    /// Save path. `None` in tests or to avoid overwriting a file we couldn't
    /// read.
    file: Option<PathBuf>,
    /// How long a save waits for another process to finish saving.
    lock_wait: Duration,
    /// The background save under way.
    in_flight: Option<InFlight>,
    /// Whether another save was asked for while one ran.
    save_again: bool,
    /// Whether the last background save found the file gone or damaged, so
    /// the next one sends the whole vocabulary.
    needs_whole: bool,
    /// How many times counts it didn't learn itself arrived from its file.
    generation: u64,
    /// The hash of its file as it last read or wrote it, to tell whether
    /// another process saved since.
    file_hash: Option<u64>,
    /// The most bytes its file may take. See [`Self::set_cap`].
    cap: u64,
    /// How many background saves began.
    #[cfg(test)]
    background_saves: usize,
}

impl Vocabulary {
    /// Creates an empty vocabulary with no loaded dictionary.
    pub fn new() -> Self {
        Self {
            counts: Counts::default(),
            unsaved: Counts::default(),
            dictionary: Rc::new(Dictionary::empty()),
            dirty: false,
            file: None,
            lock_wait: LOCK_WAIT,
            in_flight: None,
            save_again: false,
            needs_whole: false,
            generation: 0,
            file_hash: None,
            cap: VOCAB_MAX_BYTES,
            #[cfg(test)]
            background_saves: 0,
        }
    }

    /// Creates an empty vocabulary that trusts the words of `dictionary`.
    pub fn with_dictionary(dictionary: Rc<Dictionary>) -> Self {
        Self {
            dictionary,
            ..Self::new()
        }
    }

    /// Loads the vocabulary saved at `path` on this thread, as
    /// [`LoadedVocabulary::read`] and [`Self::install`] do.
    #[cfg(test)]
    pub fn load_from(path: PathBuf, dictionary: Rc<Dictionary>) -> Self {
        let mut vocabulary = Self::with_dictionary(dictionary);
        vocabulary.install(LoadedVocabulary::read(path));
        vocabulary
    }

    /// Takes the vocabulary read from its file, with what this one learned
    /// while it was read added, and saves to that file from then on.
    pub fn install(&mut self, loaded: LoadedVocabulary) {
        let mut counts = loaded.counts;
        counts.add(&self.counts);
        self.counts = counts;
        self.file = loaded.file;
        self.file_hash = loaded.hash;
        self.dirty |= loaded.dirty;
        self.generation += 1;
    }

    /// Saves its file in at most `cap` bytes, pruning the rarest entries to
    /// fit. See [`crate::WritingOptions::with_vocabulary_cap`].
    pub(crate) fn set_cap(&mut self, cap: u64) {
        self.cap = cap;
    }

    /// Return a generation number that changes when loading or saving brings in
    /// counts from outside this process.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Takes the counts of a file. One saved before version 2 keeps its
    /// words and drops its n-grams.
    #[cfg(test)]
    fn read(&mut self, mut saved: SavedVocabulary) {
        let migrated = saved.migrate();
        self.counts = Counts::from_saved(saved);
        self.dirty = migrated;
    }

    /// The vocabulary as `vocabulary.json` holds it.
    #[cfg(test)]
    fn to_json(&self) -> serde_json::Result<Vec<u8>> {
        to_json(&self.counts)
    }

    /// Save new counts on this thread. Wait for any background save first so
    /// its counts apply only once. Use this when quitting to ensure the save
    /// finishes.
    ///
    /// It waits at most [`BLOCKING_SAVE_WAIT`] for a background save and
    /// [`BLOCKING_LOCK_WAIT`] for another process's save. Past either, what
    /// it learned since its last save stays unsaved.
    pub fn save(&mut self) {
        self.save_within(self.cap);
    }

    /// Saves in at most `cap` bytes, pruning to fit. What a save couldn't
    /// write stays for the next one.
    fn save_within(&mut self, cap: u64) {
        let replaced = self.finish_background_save(Some(BLOCKING_SAVE_WAIT));
        drop(replaced);
        if self.in_flight.is_some() {
            log::warn!(
                "A background save of the word suggestions' vocabulary is still running. What was \
                 learned since it began isn't saved."
            );
            return;
        }
        if !self.dirty {
            return;
        }
        let Some(path) = self.file.clone() else {
            return;
        };
        let mut job = SaveJob {
            path,
            cap,
            lock_wait: self.lock_wait.min(BLOCKING_LOCK_WAIT),
            learned: std::mem::take(&mut self.unsaved),
            whole: Some(std::mem::take(&mut self.counts)),
            known: self.file_hash,
        };
        match job.run() {
            Ok(Saved::Written(counts, hash)) => {
                self.counts = counts;
                self.file_hash = Some(hash);
                self.generation += 1;
                self.dirty = false;
                self.needs_whole = false;
            }
            result => {
                if let Err(error) = result {
                    log_failed_save(&job.path, &error);
                }
                self.unsaved = job.learned;
                self.counts = job.whole.take().unwrap_or_default();
            }
        }
    }

    /// Saves as [`save`](Self::save) does, with the file's work on a
    /// background thread, so the UI never waits for it. The task finishes
    /// when the save does.
    ///
    /// The save takes what was learned up to now. Learning while it runs
    /// stays unsaved for the next save, and once it is done the vocabulary is
    /// the file as written plus that learning. A save asked for while one
    /// runs follows it, once however often it was asked for. A save that
    /// fails puts its learning back, so the next save adds it.
    ///
    /// Keep, detach, or drop the task. A save already in progress finishes even
    /// if you drop the task. The next save then picks up the result.
    pub fn save_in_background(vocabulary: &Rc<RefCell<Self>>, cx: &App) -> Task<()> {
        let Some(running) = Self::start_background_save(vocabulary, cx.background_executor())
        else {
            return Task::ready(());
        };
        let vocabulary = vocabulary.clone();
        cx.spawn(async move |cx| {
            let mut running = running;
            loop {
                running.await;
                let (replaced, again) = {
                    let mut this = vocabulary.borrow_mut();
                    let replaced = this.finish_background_save(None);
                    (replaced, std::mem::take(&mut this.save_again))
                };
                drop_in_background(replaced, cx.background_executor());
                if !again {
                    return;
                }
                match Self::start_background_save(&vocabulary, cx.background_executor()) {
                    Some(next) => running = next,
                    None => return,
                }
            }
        })
    }

    /// Starts a save of the unsaved learning on `executor`, once a save
    /// under way has finished.
    fn start_background_save(
        vocabulary: &Rc<RefCell<Self>>,
        executor: &BackgroundExecutor,
    ) -> Option<Task<()>> {
        let (replaced, save) = {
            let mut this = vocabulary.borrow_mut();
            let replaced = this.finish_background_save(None);
            (replaced, this.begin_background_save())
        };
        drop_in_background(replaced, executor);
        let save = save?;
        Some(executor.spawn(async move { save.run() }))
    }

    /// Takes the unsaved learning for a save on another thread. With a save
    /// under way, or nothing to save, there is none, and a save under way
    /// notes that another is wanted.
    fn begin_background_save(&mut self) -> Option<BackgroundSave> {
        if self.in_flight.is_some() {
            self.save_again = true;
            return None;
        }
        if !self.dirty {
            return None;
        }
        let path = self.file.clone()?;
        let learned = std::mem::take(&mut self.unsaved);
        let job = SaveJob {
            path,
            cap: self.cap,
            lock_wait: self.lock_wait,
            learned: learned.clone(),
            whole: self.needs_whole.then(|| self.counts.clone()),
            known: self.file_hash,
        };
        let (sender, result) = mpsc::channel();
        self.in_flight = Some(InFlight { learned, result });
        self.dirty = false;
        #[cfg(test)]
        {
            self.background_saves += 1;
        }
        Some(BackgroundSave {
            job,
            result: sender,
        })
    }

    /// Takes in the result of the background save under way, when it has
    /// one, waiting for it if `wait`. A save written becomes the vocabulary,
    /// with the learning since it began on top, and the vocabulary it
    /// replaces is returned, since freeing it takes a while. One that failed,
    /// or never ran, puts its learning back.
    fn finish_background_save(&mut self, wait: Option<Duration>) -> Option<Counts> {
        let in_flight = self.in_flight.take()?;
        let result = match wait {
            Some(wait) => match in_flight.result.recv_timeout(wait) {
                Ok(result) => Some(result),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    self.in_flight = Some(in_flight);
                    return None;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => None,
            },
            None => match in_flight.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => {
                    self.in_flight = Some(in_flight);
                    return None;
                }
                Err(mpsc::TryRecvError::Disconnected) => None,
            },
        };
        match result {
            Some(Ok(Saved::Written(mut counts, hash))) => {
                counts.add(&self.unsaved);
                self.file_hash = Some(hash);
                self.needs_whole = false;
                self.generation += 1;
                Some(std::mem::replace(&mut self.counts, counts))
            }
            result => {
                match result {
                    Some(Ok(Saved::NeedsWhole)) => {
                        self.needs_whole = true;
                        self.save_again = true;
                    }
                    Some(Err(error)) => {
                        if let Some(path) = &self.file {
                            log_failed_save(path, &error);
                        }
                    }
                    _ => {}
                }
                let mut learned = in_flight.learned;
                learned.add(&self.unsaved);
                self.unsaved = learned;
                self.dirty = true;
                None
            }
        }
    }

    pub(crate) fn counts(&self) -> &Counts {
        &self.counts
    }

    /// Learns the words of one sentence and what follows what. Returns the
    /// folded words it learned.
    pub(crate) fn learn_sentence(&mut self, sentence: &str) -> Vec<String> {
        let mut learned = Vec::new();
        for run in sentence_runs(sentence) {
            for counts in [&mut self.counts, &mut self.unsaved] {
                counts.add_run(run.opens, &run.words);
                if run.clause_end {
                    counts.add_clause_end(run.opens, &run.words);
                }
            }
            learned.extend(
                run.words
                    .iter()
                    .map(|word| fold(canonical_prediction_word(word)).into_owned()),
            );
            self.dirty = true;
        }
        learned
    }

    /// Check whether to offer `word` in prose. It must be in the dictionary or
    /// occur often enough to rule out a one-off typo.
    pub(crate) fn is_trusted(&self, word: &str, shared_count: u32, local_count: u32) -> bool {
        !self.dictionary.is_loaded()
            || self.dictionary.is_correct(word)
            || shared_count >= NON_DICTIONARY_MIN_SHARED_FREQ
            || local_count >= NON_DICTIONARY_MIN_LOCAL_FREQ
    }

    /// Each word form with its count.
    #[cfg(test)]
    pub(crate) fn word_counts(&self) -> Vec<(String, u32)> {
        let mut words: Vec<(String, u32)> = self
            .counts
            .words
            .iter()
            .flat_map(|(folded, forms)| forms.each(folded))
            .map(|(form, count)| (form.to_string(), count))
            .collect();
        words.sort();
        words
    }

    /// Counts `word` as seen once more.
    #[cfg(test)]
    pub(crate) fn learn_word(&mut self, word: &str) {
        self.counts.add_word(word, 1);
        self.unsaved.add_word(word, 1);
        self.dirty = true;
    }

    /// Counts `second` as having followed `first` once more.
    #[cfg(test)]
    pub(crate) fn learn_bigram(&mut self, first: &str, second: &str) {
        for counts in [&mut self.counts, &mut self.unsaved] {
            counts
                .bigrams
                .entry(fold(first).as_ref().into())
                .or_default()
                .add(second, &fold(second), 1);
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn load(json: &str) -> Vocabulary {
        let mut vocabulary = Vocabulary::new();
        vocabulary.read(serde_json::from_str(json).unwrap());
        vocabulary
    }

    fn bigram(vocabulary: &Vocabulary, first: &str, second: &str) -> u32 {
        vocabulary
            .counts
            .successors(&[first.to_string()])
            .map_or(0, |successors| successors.count(second))
    }

    fn trigram(vocabulary: &Vocabulary, first: &str, second: &str, third: &str) -> u32 {
        vocabulary
            .counts
            .successors(&[first.to_string(), second.to_string()])
            .map_or(0, |successors| successors.count(third))
    }

    /// Checks how ties between capitalized forms are resolved when the folded
    /// form is absent. The first spelling recorded for the word wins both on
    /// its own and after a context, regardless of map order.
    #[test]
    fn forms_written_as_often_give_the_one_written_first() {
        let mut word = Forms::default();
        for form in ["Hello", "HELLO", "HeLLo"] {
            word.add(form, "hello", 1);
        }
        assert_eq!(word.best("hello"), "Hello");
        let shown: Vec<String> = (0..64)
            .map(|round| {
                let mut successors = Successors::default();
                let forms = ["HeLLo", "HELLO", "Hello"];
                for index in 0..forms.len() {
                    let form = forms[(index + round) % forms.len()];
                    successors.add(form, "hello", 2);
                }
                successors.form("hello", Some(&word)).to_string()
            })
            .collect();
        assert!(shown.iter().all(|form| form == "Hello"), "{shown:?}");
    }

    #[test]
    fn folding_lowercases_and_straightens_apostrophes() {
        assert_eq!(fold("thanks"), "thanks");
        assert!(matches!(fold("thanks"), Cow::Borrowed(_)));
        assert_eq!(fold("Thanks"), "thanks");
        assert_eq!(fold("We’ll"), "we'll");
        assert_eq!(fold("ÉCOLE"), "école");
    }

    /// Counts punctuation between two words as a clause ending after the first
    /// word, not a transition to the second. Saving and reloading should
    /// preserve the count.
    #[test]
    fn punctuation_ends_a_run_and_counts_as_a_clause_end() {
        let mut vocabulary = Vocabulary::new();
        vocabulary.learn_sentence("Apples, oranges and pears");
        vocabulary.learn_sentence("Sadly the apples, again");
        vocabulary.learn_sentence("We want better UI/UX design");
        let ends = |vocabulary: &Vocabulary, context: &[&str]| {
            let context: Vec<String> = context.iter().map(|word| word.to_string()).collect();
            vocabulary
                .counts
                .successors(&context)
                .map_or(0, Successors::clause_ends)
        };
        assert_eq!(bigram(&vocabulary, "apples", "oranges"), 0);
        assert_eq!(bigram(&vocabulary, "apples", "again"), 0);
        assert_eq!(bigram(&vocabulary, "oranges", "and"), 1);
        assert_eq!(bigram(&vocabulary, "ui", "ux"), 0);
        assert_eq!(bigram(&vocabulary, "ux", "design"), 1);
        assert_eq!(ends(&vocabulary, &["apples"]), 2);
        assert_eq!(ends(&vocabulary, &["<s>", "apples"]), 1);
        assert_eq!(ends(&vocabulary, &["the", "apples"]), 1);
        assert_eq!(ends(&vocabulary, &["better", "ui"]), 1);
        // The end of a sentence isn't a clause end.
        assert_eq!(ends(&vocabulary, &["design"]), 0);
        assert_eq!(
            vocabulary
                .counts
                .successors(&["apples".into()])
                .unwrap()
                .total(),
            2
        );

        let saved = String::from_utf8(vocabulary.to_json().unwrap()).unwrap();
        assert!(saved.contains(r#""version":3"#), "{saved}");
        let reloaded = load(&saved);
        assert_eq!(ends(&reloaded, &["apples"]), 2);
        assert_eq!(ends(&reloaded, &["<s>", "apples"]), 1);
        assert_eq!(ends(&reloaded, &["the", "apples"]), 1);
        assert_eq!(bigram(&reloaded, "oranges", "and"), 1);
        assert_eq!(
            reloaded
                .counts
                .successors(&["apples".into()])
                .unwrap()
                .total(),
            2
        );
    }

    /// Checks that a context followed only by a clause ending survives a round
    /// trip. Save its clause count without an empty map of successors.
    #[test]
    fn a_context_only_clause_ends_followed_saves_no_successors() {
        let mut vocabulary = Vocabulary::new();
        vocabulary.learn_sentence("Thanks, team");
        let json = String::from_utf8(vocabulary.to_json().unwrap()).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(saved["bigrams"].get("thanks"), None, "{json}");
        assert_eq!(saved["trigrams"].get("<s>\tthanks"), None, "{json}");
        assert_eq!(saved["clause_ends"]["thanks"], 1, "{json}");
        assert_eq!(saved["clause_ends"]["<s>\tthanks"], 1, "{json}");
        let reloaded = load(&json);
        let thanks = reloaded.counts.successors(&["thanks".into()]).unwrap();
        assert_eq!((thanks.clause_ends(), thanks.total()), (1, 1));
        assert_eq!(bigram(&reloaded, "<s>", "thanks"), 1);
    }

    /// Loads a file from before case folding. Counts should merge without loss
    /// even for keys that differ only in case and contractions split in two.
    #[test]
    fn an_earlier_vocabulary_loads_with_its_counts_merged() {
        let vocabulary = load(
            r#"{"version":2,
                "words":{"Thanks":4,"thanks":3,"for":7,"the":6,"It":2,"it":3,"doesn":5,"Doesn":1,"don":2,"Don":4,"can":2,"I":3},
                "bigrams":{"Thanks":{"for":4},"thanks":{"for":3},"it":{"doesn":3},"It":{"doesn":2},"I":{"don":2,"can":1},"<s>":{"Don":4}},
                "trigrams":{"Thanks\tfor":{"the":4},"thanks\tfor":{"the":2},"I\tcan":{"See":1,"see":2}}}"#,
        );
        assert!(!vocabulary.dirty);
        let words = vocabulary.word_counts();
        let count = |word: &str| {
            words
                .iter()
                .find(|(form, _)| form == word)
                .map_or(0, |(_, count)| *count)
        };
        assert_eq!((count("Thanks"), count("thanks")), (4, 3));
        assert_eq!(vocabulary.counts.word_count("thanks"), 7);
        assert_eq!(vocabulary.counts.word_count("it"), 5);
        assert_eq!(bigram(&vocabulary, "thanks", "for"), 7);
        assert_eq!(trigram(&vocabulary, "thanks", "for", "the"), 6);
        assert_eq!(trigram(&vocabulary, "i", "can", "see"), 3);

        // The halves of "doesn't" and "don't" join, the name "Don" and the
        // word "can" stay.
        assert_eq!(
            (count("doesn't"), count("Doesn't"), count("doesn")),
            (5, 1, 0)
        );
        assert_eq!((count("don't"), count("Don"), count("don")), (2, 4, 0));
        assert_eq!(count("can"), 2);
        assert_eq!(bigram(&vocabulary, "it", "doesn't"), 5);
        assert_eq!(bigram(&vocabulary, "i", "don't"), 2);
        assert_eq!(
            vocabulary.counts.total(),
            4 + 3 + 7 + 6 + 2 + 3 + 5 + 1 + 2 + 4 + 2 + 3
        );

        // Saved and loaded again, it is the same.
        let saved = String::from_utf8(vocabulary.to_json().unwrap()).unwrap();
        let reloaded = load(&saved);
        assert_eq!(reloaded.word_counts(), vocabulary.word_counts());
        assert_eq!(bigram(&reloaded, "thanks", "for"), 7);
        assert_eq!(trigram(&reloaded, "i", "can", "see"), 3);
        assert_eq!(
            reloaded
                .counts
                .successors(&["i".into(), "can".into()])
                .unwrap()
                .form("see", None),
            "see"
        );
    }

    /// Loads an unversioned file. Keep the word counts but discard n-grams from
    /// the old tokenizer. The next save should use the current format.
    #[test]
    fn a_file_without_a_version_keeps_only_its_words() {
        let vocabulary = load(
            r#"{"words":{"Thanks":40,"for":90},"bigrams":{"Thanks":{"for":38}},"trigrams":{"Thanks\tfor":{"the":20}}}"#,
        );
        assert!(vocabulary.dirty);
        assert_eq!(vocabulary.counts.word_count("thanks"), 40);
        assert_eq!(bigram(&vocabulary, "thanks", "for"), 0);
        assert_eq!(trigram(&vocabulary, "thanks", "for", "the"), 0);
        let saved: serde_json::Value =
            serde_json::from_slice(&vocabulary.to_json().unwrap()).unwrap();
        assert_eq!(saved["version"], 3);
        assert_eq!(saved["words"]["Thanks"], 40);
        assert_eq!(saved["bigrams"], serde_json::json!({}));
        assert_eq!(saved["clause_ends"], serde_json::json!({}));
    }

    /// A folder for one test's files, removed afterwards.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "sitka-gpui-writing-vocabulary-{}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join("vocabulary.json")
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        fn load(&self) -> Vocabulary {
            Vocabulary::load_from(self.file(), Rc::new(Dictionary::empty()))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saving_replaces_the_file_whole() {
        let scratch = Scratch::new("save");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        vocabulary.save();
        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save();
        assert_eq!(scratch.names(), ["vocabulary.json", "vocabulary.lock"]);
        let reloaded = scratch.load();
        assert_eq!(reloaded.counts.word_count("grow"), 2);
        assert!(!reloaded.dirty);
    }

    /// Checks that a damaged file survives beside its replacement. A crash can
    /// leave a partial file.
    #[test]
    fn a_damaged_file_is_kept() {
        let scratch = Scratch::new("damaged");
        let damaged = br#"{"version":2,"words":{"Ferns":3,"gr"#;
        std::fs::write(scratch.file(), damaged).unwrap();
        let mut vocabulary = scratch.load();
        assert_eq!(vocabulary.counts.total(), 0);
        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save();
        assert_eq!(
            scratch.names(),
            [
                "vocabulary.damaged.json",
                "vocabulary.json",
                "vocabulary.lock"
            ]
        );
        assert_eq!(
            std::fs::read(scratch.0.join("vocabulary.damaged.json")).unwrap(),
            damaged
        );
        assert_eq!(scratch.load().counts.word_count("mosses"), 1);

        std::fs::write(scratch.file(), "not a vocabulary").unwrap();
        scratch.load();
        assert_eq!(
            scratch.names(),
            [
                "vocabulary.damaged-2.json",
                "vocabulary.damaged.json",
                "vocabulary.lock"
            ]
        );
    }

    /// One that can't be read at all is left alone, and not saved over.
    #[test]
    fn an_unreadable_file_is_left_alone() {
        let scratch = Scratch::new("unreadable");
        std::fs::create_dir(scratch.file()).unwrap();
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save();
        assert!(scratch.file().is_dir());
        assert_eq!(scratch.names(), ["vocabulary.json"]);
    }

    /// Checks that only the user can read the saved vocabulary even if a crash
    /// left a temporary file with different permissions. The same restriction
    /// applies to a damaged file moved aside.
    #[cfg(unix)]
    #[test]
    fn files_left_by_others_become_the_users_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let open_to_all = |path: &Path| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap()
        };
        let scratch = Scratch::new("modes");
        let mut temporary = scratch.file().into_os_string();
        temporary.push(format!(".{}.tmp", std::process::id()));
        std::fs::write(&temporary, "left by a crash").unwrap();
        open_to_all(Path::new(&temporary));
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        vocabulary.save();
        assert_eq!(mode(&scratch.file()), 0o600);

        std::fs::write(scratch.file(), "not a vocabulary").unwrap();
        open_to_all(&scratch.file());
        scratch.load();
        assert_eq!(mode(&scratch.0.join("vocabulary.damaged.json")), 0o600);
    }

    /// Tests pruning at the size limit. The vocabulary should drop the rarest
    /// entries first, starting with trigrams, and keep learning.
    #[test]
    fn a_vocabulary_past_its_cap_drops_its_rarest_entries() {
        let scratch = Scratch::new("cap");
        let mut vocabulary = scratch.load();
        for _ in 0..5 {
            vocabulary.learn_sentence("Thanks for the update");
        }
        for number in 0..200 {
            vocabulary.learn_sentence(&format!("Notes on topic{number} today"));
        }
        let cap = vocabulary.to_json().unwrap().len() as u64 / 2;
        vocabulary.save_within(cap);
        let saved = std::fs::metadata(scratch.file()).unwrap().len();
        assert!(saved <= cap / 8 * 7, "{saved} bytes, cap {cap}");

        let reloaded = scratch.load();
        assert_eq!(trigram(&reloaded, "thanks", "for", "the"), 5);
        assert_eq!(bigram(&reloaded, "notes", "on"), 200);
        let topics_kept = (0..200)
            .filter(|number| trigram(&reloaded, "notes", "on", &format!("topic{number}")) > 0)
            .count();
        assert!(
            topics_kept < 100,
            "most trigrams seen once go: {topics_kept} kept"
        );
        assert_eq!(reloaded.counts.word_count("topic7"), 1);

        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save_within(cap);
        assert_eq!(scratch.load().counts.word_count("mosses"), 1);
    }

    /// Checks that a vocabulary just over the limit shrinks to seven eighths of
    /// the limit without dropping every entry seen only once. Each surviving
    /// entry keeps its count.
    #[test]
    fn a_vocabulary_just_over_its_cap_keeps_most_of_itself() {
        let scratch = Scratch::new("just-over");
        let mut vocabulary = scratch.load();
        for number in 0..400 {
            vocabulary.learn_sentence(&format!("Notes on topic{number} today and more"));
        }
        let size = vocabulary.to_json().unwrap().len() as u64;
        let cap = size - size / 20;
        vocabulary.save_within(cap);
        let saved = std::fs::metadata(scratch.file()).unwrap().len();
        assert!(saved <= cap / 8 * 7, "{saved} bytes, cap {cap}");
        assert!(
            saved >= cap / 8 * 6,
            "{saved} bytes kept of {size}: too much dropped"
        );
        let reloaded = scratch.load();
        assert_eq!(bigram(&reloaded, "notes", "on"), 400);
        assert_eq!(reloaded.counts.word_count("notes"), 400);
    }

    thread_local! {
        /// How many vocabulary files this thread parsed.
        pub(super) static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// How many times this thread wrote counts out as a file's bytes.
        pub(super) static WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Tests saving at quit. Skip parsing if the file hasn't changed since this
    /// process last saved it. If another process saved in the meantime, merge
    /// the new counts.
    #[test]
    fn a_blocking_save_parses_the_file_only_after_another_process_saved() {
        let parses = || PARSES.with(std::cell::Cell::get);
        let scratch = Scratch::new("unchanged");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        vocabulary.save();
        let before = parses();
        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save();
        assert_eq!(parses(), before, "the file was parsed again");
        assert_eq!(
            saved(&scratch),
            learned_from(["Ferns grow slowly", "Mosses grow faster"])
        );

        let mut other = scratch.load();
        other.learn_sentence("Lichens grow nowhere");
        other.save();
        vocabulary.learn_sentence("Ferns need shade");
        let before = parses();
        vocabulary.save();
        assert_eq!(parses(), before + 1);
        let all = [
            "Ferns grow slowly",
            "Mosses grow faster",
            "Lichens grow nowhere",
            "Ferns need shade",
        ];
        assert_eq!(saved(&scratch), learned_from(all));
        let worked_from: serde_json::Value =
            serde_json::from_slice(&vocabulary.to_json().unwrap()).unwrap();
        assert_eq!(worked_from, learned_from(all));
    }

    /// Exercises pruning far over the size limit. Even when several levels and
    /// counts need pruning, one extra serialization should suffice to check the
    /// size estimate.
    #[test]
    fn a_deep_prune_writes_the_counts_out_once() {
        let mut vocabulary = Vocabulary::new();
        for number in 0..400 {
            vocabulary.learn_sentence(&format!(
                "Notes on topic{number} for day{} today",
                number % 7
            ));
        }
        for _ in 0..3 {
            vocabulary.learn_sentence("Thanks for the update");
        }
        let size = vocabulary.to_json().unwrap().len() as u64;
        let cap = size / 5;
        let mut counts = vocabulary.counts.clone();
        let writes = || WRITES.with(std::cell::Cell::get);
        let before = writes();
        let data = pruned_json(&mut counts, cap).unwrap();
        assert!(
            data.len() as u64 <= cap / 8 * 7,
            "{} bytes, cap {cap}",
            data.len()
        );
        assert!(
            counts.bigrams.len() < vocabulary.counts.bigrams.len(),
            "bigrams dropped too"
        );
        assert_eq!(writes() - before, 2, "once to measure, once pruned");
    }

    /// The file `scratch` holds.
    fn saved(scratch: &Scratch) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(scratch.file()).unwrap()).unwrap()
    }

    /// The file one vocabulary would save after learning `sentences`.
    fn learned_from<'a>(sentences: impl IntoIterator<Item = &'a str>) -> serde_json::Value {
        let mut vocabulary = Vocabulary::new();
        for sentence in sentences {
            vocabulary.learn_sentence(sentence);
        }
        serde_json::from_slice(&vocabulary.to_json().unwrap()).unwrap()
    }

    /// Compares both save orders for two vocabularies sharing a file. Their
    /// counts should add up either way.
    #[test]
    fn vocabularies_on_one_file_add_up_their_learning() {
        let first_learns = [
            "Ferns grow slowly",
            "Mosses grow faster",
            "Ferns grow slowly",
        ];
        let second_learns = [
            "Ferns grow slowly",
            "ferns need shade",
            "Lichens grow nowhere",
        ];
        for first_saves_first in [true, false] {
            let scratch = Scratch::new(&format!("merge-{first_saves_first}"));
            let mut earlier = scratch.load();
            earlier.learn_sentence("Ferns grow slowly");
            earlier.save();

            let mut first = scratch.load();
            let mut second = scratch.load();
            for sentence in first_learns {
                first.learn_sentence(sentence);
            }
            for sentence in second_learns {
                second.learn_sentence(sentence);
            }
            let (one, other) = if first_saves_first {
                (&mut first, &mut second)
            } else {
                (&mut second, &mut first)
            };
            one.save();
            other.save();
            let mut all = vec!["Ferns grow slowly"];
            all.extend(first_learns);
            all.extend(second_learns);
            assert_eq!(saved(&scratch), learned_from(all.iter().copied()));
            // The one that saved last works from the sum.
            let worked_from: serde_json::Value =
                serde_json::from_slice(&other.to_json().unwrap()).unwrap();
            assert_eq!(worked_from, learned_from(all.iter().copied()));

            // A save adds only what was learned since the last one.
            one.learn_sentence("Mosses grow faster");
            one.save();
            other.save();
            all.push("Mosses grow faster");
            assert_eq!(saved(&scratch), learned_from(all.iter().copied()));
        }
    }

    /// Retries a save after a lock timeout. The next save should include all
    /// pending changes.
    #[test]
    fn a_save_kept_from_the_lock_keeps_its_learning() {
        let scratch = Scratch::new("locked");
        let mut vocabulary = scratch.load();
        vocabulary.lock_wait = Duration::from_millis(100);
        vocabulary.learn_sentence("Ferns grow slowly");
        let held = lock(&scratch.file(), Duration::ZERO).unwrap();
        let started = Instant::now();
        vocabulary.save();
        assert!(started.elapsed() >= Duration::from_millis(100));
        assert!(vocabulary.dirty);
        assert!(!scratch.file().exists());

        drop(held);
        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save();
        assert!(!vocabulary.dirty);
        assert_eq!(
            saved(&scratch),
            learned_from(["Ferns grow slowly", "Mosses grow faster"])
        );
    }

    /// A lock is free for another process as soon as its save drops it.
    #[test]
    fn a_dropped_lock_is_free_at_once() {
        let scratch = Scratch::new("dropped-lock");
        let held = lock(&scratch.file(), Duration::ZERO).unwrap();
        assert!(lock(&scratch.file(), Duration::ZERO).is_err());
        drop(held);
        assert!(lock(&scratch.file(), Duration::ZERO).is_ok());
    }

    /// Checks which errors trigger another attempt to replace a file. Only on
    /// Windows can an open file block replacement this way.
    #[test]
    fn a_replace_tries_again_only_while_another_program_holds_a_file() {
        for code in [5, 32, 33] {
            assert_eq!(
                is_held_elsewhere(&io::Error::from_raw_os_error(code)),
                cfg!(windows),
                "{code}"
            );
        }
        assert!(!is_held_elsewhere(&io::Error::from(
            io::ErrorKind::NotFound
        )));
        assert!(!is_held_elsewhere(&io::Error::from_raw_os_error(2)));
    }

    /// Checks that a synchronous save waits only briefly for another process's
    /// lock because it can block the user interface.
    #[test]
    fn a_blocking_save_waits_briefly_for_the_lock() {
        let scratch = Scratch::new("brief");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        let held = lock(&scratch.file(), Duration::ZERO).unwrap();
        let started = Instant::now();
        vocabulary.save();
        let waited = started.elapsed();
        assert!(
            (BLOCKING_LOCK_WAIT..LOCK_WAIT).contains(&waited),
            "{waited:?}"
        );
        assert!(vocabulary.dirty);
        drop(held);
    }

    /// Starts a synchronous save while a background save is still running. If
    /// the background save outlasts the short wait, write nothing. The next
    /// save should include all pending changes.
    #[test]
    fn a_blocking_save_waits_briefly_for_a_background_save() {
        let scratch = Scratch::new("in-flight");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        let (sender, result) = mpsc::channel();
        vocabulary.in_flight = Some(InFlight {
            learned: Counts::default(),
            result,
        });
        let started = Instant::now();
        vocabulary.save();
        let waited = started.elapsed();
        assert!(
            (BLOCKING_SAVE_WAIT..2 * BLOCKING_SAVE_WAIT).contains(&waited),
            "{waited:?}"
        );
        assert!(vocabulary.dirty && vocabulary.in_flight.is_some());
        assert!(!scratch.file().exists());

        drop(sender);
        vocabulary.save();
        assert!(!vocabulary.dirty);
        assert_eq!(saved(&scratch), learned_from(["Ferns grow slowly"]));
    }

    /// Checks that a crash loses only the words learned since the last save.
    #[test]
    fn a_crash_loses_only_what_that_process_learned_since_its_last_save() {
        let scratch = Scratch::new("crash");
        let mut first = scratch.load();
        let mut second = scratch.load();
        first.learn_sentence("Ferns grow slowly");
        first.save();
        second.learn_sentence("Mosses grow faster");
        second.save();
        first.learn_sentence("Lichens grow nowhere");
        drop(first);
        second.learn_sentence("Ferns need shade");
        second.save();
        assert_eq!(
            saved(&scratch),
            learned_from([
                "Ferns grow slowly",
                "Mosses grow faster",
                "Ferns need shade"
            ])
        );
    }

    /// Tests saving to a missing or damaged file. Set a damaged file aside as
    /// on load. In both cases, write the current vocabulary in its place.
    #[test]
    fn a_file_damaged_or_gone_by_a_save_gives_way_to_this_vocabulary() {
        let scratch = Scratch::new("damaged-at-save");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        vocabulary.save();
        vocabulary.learn_sentence("Mosses grow faster");
        std::fs::write(scratch.file(), "not a vocabulary").unwrap();
        vocabulary.save();
        assert_eq!(
            scratch.names(),
            [
                "vocabulary.damaged.json",
                "vocabulary.json",
                "vocabulary.lock"
            ]
        );
        assert_eq!(
            std::fs::read(scratch.0.join("vocabulary.damaged.json")).unwrap(),
            b"not a vocabulary"
        );
        assert_eq!(
            saved(&scratch),
            learned_from(["Ferns grow slowly", "Mosses grow faster"])
        );

        std::fs::remove_file(scratch.file()).unwrap();
        vocabulary.learn_sentence("Lichens grow nowhere");
        vocabulary.save();
        assert_eq!(
            saved(&scratch),
            learned_from([
                "Ferns grow slowly",
                "Mosses grow faster",
                "Lichens grow nowhere"
            ])
        );
    }

    /// Checks that saving preserves word counts but drops n-grams if an earlier
    /// version wrote the file in the meantime. Loading uses the same rule.
    #[test]
    fn a_file_from_an_earlier_version_is_migrated_as_it_merges() {
        let scratch = Scratch::new("migrate-at-save");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        std::fs::write(
            scratch.file(),
            r#"{"words":{"Ferns":4},"bigrams":{"Ferns":{"grow":4}}}"#,
        )
        .unwrap();
        vocabulary.save();
        let reloaded = scratch.load();
        assert_eq!(reloaded.counts.word_count("ferns"), 5);
        assert_eq!(bigram(&reloaded, "ferns", "grow"), 1);
        assert!(!reloaded.dirty);
    }

    /// Tests saving an entry another process pruned. The entry should return
    /// with only the count added since the saving process last wrote the file.
    #[test]
    fn a_pruned_entry_comes_back_with_the_new_count() {
        let scratch = Scratch::new("prune-and-merge");
        let mut first = scratch.load();
        let mut second = scratch.load();
        for _ in 0..5 {
            first.learn_sentence("Thanks for the update");
        }
        for number in 0..200 {
            first.learn_sentence(&format!("Notes on topic{number} today"));
        }
        let cap = first.to_json().unwrap().len() as u64 / 2;
        first.save_within(cap);
        assert_eq!(bigram(&scratch.load(), "on", "topic7"), 0);

        second.learn_sentence("Notes on topic7 today");
        second.save();
        let reloaded = scratch.load();
        assert_eq!(bigram(&reloaded, "on", "topic7"), 1);
        assert_eq!(reloaded.counts.word_count("topic7"), 2);
        assert_eq!(bigram(&reloaded, "notes", "on"), 201);
    }

    /// Loads a vocabulary from the scratch file and shares it the way `Writing`
    /// does.
    fn shared(scratch: &Scratch) -> Rc<RefCell<Vocabulary>> {
        Rc::new(RefCell::new(scratch.load()))
    }

    /// Starts a background save as an application would when saving a file.
    fn save_in_background(vocabulary: &Rc<RefCell<Vocabulary>>, cx: &mut TestAppContext) {
        cx.update(|cx| Vocabulary::save_in_background(vocabulary, cx).detach());
    }

    /// Returns the JSON that a full save of `vocabulary` would produce.
    fn held(vocabulary: &Rc<RefCell<Vocabulary>>) -> serde_json::Value {
        serde_json::from_slice(&vocabulary.borrow().to_json().unwrap()).unwrap()
    }

    /// Checks that the next save writes words learned during a background save
    /// exactly once. Until then the vocabulary combines those words with the
    /// saved file, including changes from other processes.
    #[gpui::test]
    fn learning_during_a_background_save_counts_once(cx: &mut TestAppContext) {
        let scratch = Scratch::new("background");
        let vocabulary = shared(&scratch);
        vocabulary.borrow_mut().learn_sentence("Ferns grow slowly");
        save_in_background(&vocabulary, cx);
        vocabulary.borrow_mut().learn_sentence("Mosses grow faster");
        let mut other = scratch.load();
        other.learn_sentence("Lichens grow nowhere");
        other.save();
        cx.run_until_parked();

        assert_eq!(
            saved(&scratch),
            learned_from(["Lichens grow nowhere", "Ferns grow slowly"])
        );
        let all = [
            "Lichens grow nowhere",
            "Ferns grow slowly",
            "Mosses grow faster",
        ];
        assert_eq!(held(&vocabulary), learned_from(all));
        assert!(vocabulary.borrow().dirty);

        save_in_background(&vocabulary, cx);
        cx.run_until_parked();
        assert_eq!(saved(&scratch), learned_from(all));
        assert_eq!(held(&vocabulary), learned_from(all));
        assert!(!vocabulary.borrow().dirty);
    }

    /// A background save that fails puts its learning back, and the next
    /// save adds it.
    #[gpui::test]
    fn a_failed_background_save_keeps_its_learning(cx: &mut TestAppContext) {
        let scratch = Scratch::new("background-failed");
        let vocabulary = shared(&scratch);
        vocabulary.borrow_mut().lock_wait = Duration::from_millis(50);
        vocabulary.borrow_mut().learn_sentence("Ferns grow slowly");
        let held_lock = lock(&scratch.file(), Duration::ZERO).unwrap();
        save_in_background(&vocabulary, cx);
        vocabulary.borrow_mut().learn_sentence("Mosses grow faster");
        cx.run_until_parked();
        assert!(!scratch.file().exists());
        assert!(vocabulary.borrow().dirty);
        assert!(vocabulary.borrow().in_flight.is_none());

        drop(held_lock);
        save_in_background(&vocabulary, cx);
        cx.run_until_parked();
        let both = ["Ferns grow slowly", "Mosses grow faster"];
        assert_eq!(saved(&scratch), learned_from(both));
        assert_eq!(held(&vocabulary), learned_from(both));
    }

    /// Saves asked for while one runs make one more save after it.
    #[gpui::test]
    fn saves_asked_for_during_a_save_make_one_more(cx: &mut TestAppContext) {
        let scratch = Scratch::new("background-again");
        let vocabulary = shared(&scratch);
        vocabulary.borrow_mut().learn_sentence("Ferns grow slowly");
        save_in_background(&vocabulary, cx);
        vocabulary.borrow_mut().learn_sentence("Mosses grow faster");
        save_in_background(&vocabulary, cx);
        vocabulary
            .borrow_mut()
            .learn_sentence("Lichens grow nowhere");
        save_in_background(&vocabulary, cx);
        cx.run_until_parked();

        assert_eq!(vocabulary.borrow().background_saves, 2);
        let all = [
            "Ferns grow slowly",
            "Mosses grow faster",
            "Lichens grow nowhere",
        ];
        assert_eq!(saved(&scratch), learned_from(all));
        assert!(!vocabulary.borrow().dirty);
    }

    /// Tests recovery when a background save finds the file missing. The next
    /// save should rewrite the whole file.
    #[gpui::test]
    fn a_background_save_writes_the_whole_vocabulary_over_a_gone_file(cx: &mut TestAppContext) {
        let scratch = Scratch::new("background-gone");
        let vocabulary = shared(&scratch);
        vocabulary.borrow_mut().learn_sentence("Ferns grow slowly");
        vocabulary.borrow_mut().save();
        std::fs::remove_file(scratch.file()).unwrap();
        vocabulary.borrow_mut().learn_sentence("Mosses grow faster");
        save_in_background(&vocabulary, cx);
        cx.run_until_parked();

        assert_eq!(vocabulary.borrow().background_saves, 2);
        let both = ["Ferns grow slowly", "Mosses grow faster"];
        assert_eq!(saved(&scratch), learned_from(both));
        assert_eq!(held(&vocabulary), learned_from(both));
        assert!(!vocabulary.borrow().needs_whole);
    }

    /// Checks that saving on the UI thread at quit waits for a background save
    /// to avoid counting its changes twice.
    #[test]
    fn a_save_at_quit_waits_for_a_background_save() {
        let scratch = Scratch::new("quit-during-save");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        let save = vocabulary.begin_background_save().unwrap();
        let running = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            save.run();
        });
        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save();
        running.join().unwrap();
        let both = ["Ferns grow slowly", "Mosses grow faster"];
        assert_eq!(saved(&scratch), learned_from(both));
        assert!(!vocabulary.dirty);
    }

    /// Drops a background save before it runs. Its pending changes should
    /// return to the vocabulary.
    #[test]
    fn a_background_save_that_never_ran_keeps_its_learning() {
        let scratch = Scratch::new("never-ran");
        let mut vocabulary = scratch.load();
        vocabulary.learn_sentence("Ferns grow slowly");
        drop(vocabulary.begin_background_save().unwrap());
        vocabulary.learn_sentence("Mosses grow faster");
        vocabulary.save();
        let both = ["Ferns grow slowly", "Mosses grow faster"];
        assert_eq!(saved(&scratch), learned_from(both));
    }

    /// The environment variable that gives [`other_process`] its task. The
    /// first line contains the file path and the second contains the command.
    const PROCESS_TASK: &str = "SITKA_GPUI_WRITING_VOCABULARY_TEST_PROCESS";

    /// What [`other_process`] prints once it holds the lock.
    const LOCKED: &str = "the other process holds the lock";

    /// A child process running [`other_process`]. If the test ends first, it
    /// kills the child.
    struct OtherProcess(Option<std::process::Child>);

    impl OtherProcess {
        fn spawn(file: &Path, task: &str) -> Self {
            let tests = module_path!().split_once("::").unwrap().1;
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([&format!("{tests}::other_process"), "--exact", "--ignored"])
                .args(["--nocapture", "--test-threads=1"])
                .env(PROCESS_TASK, format!("{}\n{task}", file.display()))
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            Self(Some(child))
        }

        /// Waits for it to finish, and checks that it succeeded.
        fn finish(mut self) {
            let output = self.0.take().unwrap().wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    impl Drop for OtherProcess {
        fn drop(&mut self) {
            if let Some(child) = &mut self.0 {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    /// Retries saves for up to a minute. A synchronous save waits half a second
    /// for another process's lock. On a busy machine the lock may stay held
    /// longer, so each retry includes any unwritten changes.
    fn save_until_saved(vocabulary: &mut Vocabulary) {
        let deadline = Instant::now() + Duration::from_secs(60);
        vocabulary.save();
        while vocabulary.dirty {
            assert!(
                Instant::now() < deadline,
                "no save got the file in a minute"
            );
            std::thread::sleep(LOCK_RETRY);
            vocabulary.save();
        }
    }

    /// Runs the child process for tests that share a vocabulary file.
    /// `learn N sentence` learns the sentence and saves it N times, then
    /// retries until the changes are on disk. `crash` learns and saves one
    /// sentence, learns another, and holds the lock until killed.
    #[test]
    #[ignore = "run as a process of its own by the tests with several processes"]
    fn other_process() {
        let Ok(task) = std::env::var(PROCESS_TASK) else {
            return;
        };
        let (file, task) = task.split_once('\n').unwrap();
        let file = PathBuf::from(file);
        let mut vocabulary = Vocabulary::load_from(file.clone(), Rc::new(Dictionary::empty()));
        if let Some(task) = task.strip_prefix("learn ") {
            let (times, sentence) = task.split_once(' ').unwrap();
            for _ in 0..times.parse().unwrap() {
                vocabulary.learn_sentence(sentence);
                vocabulary.save();
            }
            save_until_saved(&mut vocabulary);
        } else {
            assert_eq!(task, "crash");
            vocabulary.learn_sentence("Ferns grow slowly");
            vocabulary.save();
            vocabulary.learn_sentence("Mosses grow faster");
            let _held = lock(&file, Duration::ZERO).unwrap();
            println!("{LOCKED}");
            io::stdout().flush().unwrap();
            io::stdin().read_line(&mut String::new()).unwrap();
        }
    }

    /// Checks that concurrent saves to one file add up the counts from all
    /// processes, including changes delayed by lock contention.
    #[test]
    fn processes_on_one_file_add_up_their_learning() {
        let scratch = Scratch::new("processes");
        let others = ["Ferns grow slowly", "Mosses grow faster"]
            .map(|sentence| OtherProcess::spawn(&scratch.file(), &format!("learn 50 {sentence}")));
        let mut vocabulary = scratch.load();
        for _ in 0..50 {
            vocabulary.learn_sentence("Ferns need shade");
            vocabulary.save();
        }
        save_until_saved(&mut vocabulary);
        for other in others {
            other.finish();
        }
        let all = [
            "Ferns grow slowly",
            "Mosses grow faster",
            "Ferns need shade",
        ];
        assert_eq!(saved(&scratch), learned_from(all.repeat(50)));
    }

    /// Kills a process while it holds the lock. The lock should be available
    /// again and only changes since the last save should be lost.
    #[test]
    fn a_process_killed_holding_the_lock_leaves_it_free() {
        let scratch = Scratch::new("killed");
        let mut other = OtherProcess::spawn(&scratch.file(), "crash");
        let output = other.0.as_mut().unwrap().stdout.take().unwrap();
        let (locked, has_locked) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in io::BufRead::lines(io::BufReader::new(output)) {
                if line.is_ok_and(|line| line.contains(LOCKED)) {
                    let _ = locked.send(());
                }
            }
        });
        has_locked
            .recv_timeout(Duration::from_secs(60))
            .expect("the other process took the lock");

        let mut vocabulary = scratch.load();
        vocabulary.lock_wait = Duration::from_millis(100);
        vocabulary.learn_sentence("Lichens grow nowhere");
        vocabulary.save();
        assert!(vocabulary.dirty, "the other process holds the lock");

        drop(other);
        vocabulary.save();
        assert!(!vocabulary.dirty);
        assert_eq!(
            saved(&scratch),
            learned_from(["Ferns grow slowly", "Lichens grow nowhere"])
        );
    }

    /// A word predicted after another shows the form it took after that one.
    #[test]
    fn successors_keep_their_forms() {
        let mut counts = Counts::default();
        counts.add_run(true, &["Thanks", "for", "the", "US", "visit"]);
        counts.add_run(false, &["for", "the", "US", "trip"]);
        counts.add_run(false, &["the", "us"]);
        let after_the = counts.successors(&["the".into()]).unwrap();
        assert_eq!(
            (after_the.count("us"), after_the.form("us", None)),
            (3, "US")
        );
        let start = counts.successors(&[SENTENCE_START.into()]).unwrap();
        assert_eq!(
            (start.count("thanks"), start.form("thanks", None)),
            (1, "Thanks")
        );
        assert_eq!(counts.word("thanks").unwrap().best("thanks"), "Thanks");
        assert_eq!(counts.word("us").unwrap().best("us"), "US");
    }
}
