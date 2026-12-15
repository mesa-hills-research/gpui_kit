//! Tracks which sentences in a textarea the vocabulary has learned.
//!
//! Identify a sentence by the hash of its trimmed text and count how often the
//! vocabulary learned it. Editing earlier text can move a sentence without
//! making it new. If the vocabulary has learned a sentence *n* times, it learns
//! it again only when the document contains more than *n* typed copies.
//!
//! Treat the initial text as learned even if the vocabulary has never seen it.
//! Reopening a document then teaches nothing. Editing a sentence changes its
//! identity, so the vocabulary learns it when the user finishes it. Clearing
//! the text resets this record. For example, sending the same chat message
//! again teaches it again.

use super::is_sentence_terminator;
use super::typed::TypedText;
use crate::text::hash_str;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct LearnedSentences {
    /// How many copies of each sentence, by hash, count as learned.
    counts: HashMap<u64, u32>,
    /// The end and hash of the sentence the last check found learned. The
    /// next keystrokes check the same one, and skip counting its copies.
    last_known: Option<(usize, u64)>,
}

impl LearnedSentences {
    /// Mark every sentence in the initial `text` as learned. Include the last
    /// sentence even if it lacks a terminator.
    pub fn opened_with(&mut self, text: &str) {
        for sentence in text.split(is_sentence_terminator) {
            let sentence = sentence.trim();
            if !sentence.is_empty() {
                *self.counts.entry(hash_str(sentence)).or_default() += 1;
            }
        }
    }

    /// Check whether the vocabulary has already learned `sentence` ending at
    /// byte `end`. Call `copies` only for a previously learned sentence last
    /// seen at another position. Like [`typed_copies`], it counts finished
    /// copies the user typed, up to a limit.
    pub fn is_learned(
        &mut self,
        sentence: &str,
        end: usize,
        copies: impl FnOnce(usize) -> usize,
    ) -> bool {
        let hash = hash_str(sentence);
        let learned = self.counts.get(&hash).copied().unwrap_or(0);
        if learned == 0 {
            return false;
        }
        if self.last_known == Some((end, hash)) {
            return true;
        }
        if copies(learned as usize + 1) > learned as usize {
            return false;
        }
        self.last_known = Some((end, hash));
        true
    }

    /// Record that the vocabulary learned `sentence` ending at byte `end`.
    pub fn learned(&mut self, sentence: &str, end: usize) {
        let hash = hash_str(sentence);
        *self.counts.entry(hash).or_default() += 1;
        self.last_known = Some((end, hash));
    }
}

/// How many finished, typed copies of `sentence` `text` holds, counting up to
/// `limit`.
pub(super) fn typed_copies(text: &str, sentence: &str, typed: &TypedText, limit: usize) -> usize {
    text.match_indices(sentence)
        .filter(|&(start, _)| {
            let end = start + sentence.len();
            starts_sentence(&text[..start])
                && ends_sentence(&text[end..])
                && !typed.overlaps_untyped(start..end)
        })
        .take(limit)
        .count()
}

/// Whether text ending with `before` is at the start of a sentence.
fn starts_sentence(before: &str) -> bool {
    for character in before.chars().rev() {
        if is_sentence_terminator(character) {
            return true;
        }
        if !character.is_whitespace() {
            return false;
        }
    }
    true
}

/// Check whether `after` begins with spaces followed by a sentence terminator.
fn ends_sentence(after: &str) -> bool {
    after
        .chars()
        .find(|character| is_sentence_terminator(*character) || !character.is_whitespace())
        .is_some_and(is_sentence_terminator)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn learned_at(learned: &mut LearnedSentences, text: &str, sentence: &str) -> bool {
        let start = text.rfind(sentence).unwrap();
        learned.is_learned(sentence, start + sentence.len(), |limit| {
            typed_copies(text, sentence, &TypedText::default(), limit)
        })
    }

    #[test]
    fn a_sentence_is_known_by_its_content_and_copies() {
        let mut learned = LearnedSentences::default();
        let text = "Ferns grow slowly. Mosses grow.";
        assert!(!learned_at(&mut learned, text, "Ferns grow slowly"));
        learned.learned(&text[0..17], 17);
        assert!(learned_at(&mut learned, text, "Ferns grow slowly"));

        // Moved by an edit above, it is the same sentence.
        let edited = "A\nFerns grow slowly. Mosses grow.";
        assert!(learned_at(&mut learned, edited, "Ferns grow slowly"));

        // A second typed copy is new, and a copy inside a longer sentence
        // isn't one.
        let twice = "Ferns grow slowly. Ferns grow slowly! Mosses";
        assert!(!learned_at(&mut learned, twice, "Ferns grow slowly"));
        let inside = "Ferns grow slowly. Old Ferns grow slowly too.";
        assert!(learned_at(&mut learned, inside, "Ferns grow slowly"));
    }

    #[test]
    fn the_text_a_document_opens_with_counts_as_learned() {
        let mut learned = LearnedSentences::default();
        learned.opened_with("Ferns grow slowly.\n\nMosses grow faster. Lichens wait");
        let text = "Ferns grow slowly.\n\nMosses grow faster. Lichens wait.";
        assert!(learned_at(&mut learned, text, "Mosses grow faster"));
        assert!(learned_at(&mut learned, text, "Lichens wait"));
        assert!(!learned_at(
            &mut learned,
            "Lichens wait patiently.",
            "Lichens wait patiently"
        ));
    }
}
