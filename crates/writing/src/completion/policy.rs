//! Group suggestion decisions in one trait so a replay can compare policies.
//! Eager uses [`Ungated`]. Quiet uses [`ConfidenceGate`] to withhold a
//! suggestion's first word if it's more likely wrong than right.

use super::local::LocalIndex;
use super::model::{ADD_WORD_THRESHOLD, SHOW_THRESHOLD};
use super::vocabulary::{Successors, Vocabulary};
use super::{EMPTY_PREDICTION_CONTINUATION_LIMIT, PREFIX_CONTINUATION_LIMIT};
use crate::classify::{TextContext, classify_context, is_prose_shaped};

/// A word that may be offered, and how likely it is to be the one.
pub(crate) struct Candidate<'a> {
    /// The probability that it is the word coming.
    pub probability: f64,
    /// For a completion, the words that fit the prefix. None for a next
    /// word.
    pub fitting: Option<Fitting<'a>>,
    /// For a next word, what the words before the caret say about it. None
    /// for a completion.
    pub predicted: Option<Predicted<'a>>,
}

/// A completion's word, the known words that fit its prefix, and what the
/// writer's vocabulary and the document hold.
pub(crate) struct Fitting<'a> {
    /// The word, folded.
    pub word: &'a str,
    /// How many known words fit the prefix.
    pub words: usize,
    /// How many times they were seen, all together.
    pub count: f64,
    /// How many different words the vocabulary holds.
    pub known: usize,
    /// How many times it saw them, all together.
    pub seen: f64,
    /// How many characters the prefix has.
    pub prefix_chars: usize,
    /// Whether the text around the caret is prose.
    pub prose: bool,
    /// What followed the longest run of the words before the caret that
    /// anything followed.
    pub context: Option<&'a Successors>,
    /// The document's words.
    pub local: &'a LocalIndex,
}

impl Fitting<'_> {
    /// How many characters the completion adds to the word.
    pub fn rest_chars(&self) -> usize {
        self.word.chars().count().saturating_sub(self.prefix_chars)
    }

    /// Whether the word followed the words before the caret before.
    pub fn followed_context(&self) -> bool {
        self.context
            .is_some_and(|context| context.count(self.word) > 0)
    }

    /// Whether the document holds the word.
    pub fn in_document(&self) -> bool {
        self.local.counts().word_count(self.word) > 0
    }
}

/// A predicted next word and what supports it.
pub(crate) struct Predicted<'a> {
    /// The word, folded.
    pub word: &'a str,
    /// What followed the longest run of the words before the caret that
    /// anything followed, and how many words long that run is.
    pub context: &'a Successors,
    pub context_words: usize,
    /// The document's words.
    pub local: &'a LocalIndex,
}

impl Predicted<'_> {
    /// How many times the word followed the words before the caret.
    pub fn context_count(&self) -> u32 {
        self.context.count(self.word)
    }

    /// Whether the document holds the word.
    pub fn in_document(&self) -> bool {
        self.local.counts().word_count(self.word) > 0
    }
}

/// A word that may be offered in prose, with how often it was seen.
pub(crate) struct Word<'a> {
    /// The form it would show in.
    pub form: &'a str,
    /// Its count in the shared vocabulary.
    pub shared_count: u32,
    /// Its count in the document.
    pub local_count: u32,
    vocabulary: &'a Vocabulary,
}

impl<'a> Word<'a> {
    pub fn new(
        form: &'a str,
        shared_count: u32,
        local_count: u32,
        vocabulary: &'a Vocabulary,
    ) -> Self {
        Self {
            form,
            shared_count,
            local_count,
            vocabulary,
        }
    }

    /// Whether it is a dictionary word, or one written often enough not to
    /// be a one-off typo.
    pub fn is_trusted(&self) -> bool {
        self.vocabulary
            .is_trusted(self.form, self.shared_count, self.local_count)
    }
}

/// What decides which suggestion shows. Each method has today's rule as
/// its default.
pub(crate) trait SuggestionPolicy {
    /// Whether the words before the caret weigh in, or word frequency alone.
    fn uses_context(&self) -> bool {
        true
    }

    /// Whether a completion of the word being typed may show.
    fn shows_completion(&self, candidate: &Candidate<'_>) -> bool {
        candidate.probability >= SHOW_THRESHOLD
    }

    /// Whether a next word predicted after a space may show.
    fn shows_prediction(&self, candidate: &Candidate<'_>) -> bool {
        candidate.probability >= SHOW_THRESHOLD
    }

    /// How many words may follow the first, after a completion or after a
    /// prediction.
    fn words_after(&self, completing: bool) -> usize {
        if completing {
            PREFIX_CONTINUATION_LIMIT
        } else {
            EMPTY_PREDICTION_CONTINUATION_LIMIT
        }
    }

    /// Whether a word joins the suggestion, given the probability that the
    /// whole suggestion with it is right.
    fn adds_word(&self, probability: f64) -> bool {
        probability >= ADD_WORD_THRESHOLD
    }

    /// Whether `word` may be offered in prose.
    fn admits(&self, word: &Word) -> bool {
        is_prose_shaped(word.form) && word.is_trusted()
    }

    /// Whether the text around byte `offset` of `text` is code.
    fn is_code(&self, text: &str, offset: usize) -> bool {
        classify_context(text, offset) == TextContext::Code
    }
}

/// Eager's policy skips the confidence gate.
pub(crate) struct Ungated;

impl SuggestionPolicy for Ungated {}

/// Use word frequency alone. Complete a prefix with the most frequent matching
/// word if it accounts for at least half the matching occurrences. With
/// `always`, show it regardless of its share. This policy neither predicts the
/// next word nor extends the completion with more words.
#[cfg(any(test, feature = "replay"))]
pub(crate) struct FrequencyOnly {
    pub always: bool,
}

/// In prose, show a completion if its probability is at least one half after
/// allowing for unseen words. `long_bar` sets a lower threshold for completions
/// that add at least the configured number of characters.
///
/// Normalizing over known words that match the prefix leaves no probability for
/// a new word. This makes a small vocabulary overconfident. The gate estimates
/// the probability of a new word using the Witten–Bell approach for unseen
/// continuations.
///
/// Let `n` be the number of distinct matches times `scale`, and `count` their
/// total occurrences. The writer's new-word rate is the number of distinct
/// words in the vocabulary divided by their total occurrences. Use 1 for an
/// empty vocabulary and cap the rate at 1. The estimate is
/// `(n + prior * rate) / (count + n + prior)`.
pub(crate) struct CompletionGate {
    pub prior: f64,
    pub scale: f64,
    #[cfg_attr(not(any(test, feature = "replay")), allow(dead_code))]
    pub long_bar: Option<(usize, f64)>,
}

impl CompletionGate {
    /// Starting point for [`CompletionConfidence`]. The prior gives the
    /// writer's new-word rate the weight of two observations. Each distinct
    /// match contributes one count toward an unseen word, as in Witten–Bell
    /// estimation.
    pub const QUIET: Self = Self {
        prior: 2.0,
        scale: 1.0,
        long_bar: None,
    };

    /// Returns the probability of `candidate` after allowing for a new word.
    pub fn chance(&self, candidate: &Candidate<'_>, fitting: &Fitting<'_>) -> f64 {
        let rate = if fitting.seen > 0.0 {
            (fitting.known as f64 / fitting.seen).min(1.0)
        } else {
            1.0
        };
        let words = self.scale * fitting.words as f64;
        let new = (words + self.prior * rate) / (fitting.count + words + self.prior);
        candidate.probability * (1.0 - new)
    }
}

#[cfg(any(test, feature = "replay"))]
impl SuggestionPolicy for CompletionGate {
    fn shows_completion(&self, candidate: &Candidate<'_>) -> bool {
        let Some(fitting) = candidate.fitting.as_ref().filter(|fitting| fitting.prose) else {
            return candidate.probability >= SHOW_THRESHOLD;
        };
        let bar = match self.long_bar {
            Some((chars, bar)) if fitting.rest_chars() >= chars => bar,
            _ => SHOW_THRESHOLD,
        };
        self.chance(candidate, fitting) >= bar
    }
}

/// An estimate of the probability that a prose completion is correct. Start
/// with the completion gate's log odds and adjust for evidence the gate omits.
/// The weights come from replays of real writing.
pub(crate) struct CompletionConfidence;

impl CompletionConfidence {
    /// The amount to subtract from every completion's log odds. The gate is
    /// accurate on average because the words that earn bonuses below raise the
    /// average.
    const BELOW_CHANCE: f64 = 0.4;
    /// Add to the log odds for a word in the document. The shared vocabulary
    /// alone misses this evidence of the writer's recent usage.
    const IN_DOCUMENT: f64 = 0.7;
    /// The penalty per character beyond `CALIBRATED_REST` for words outside the
    /// document. The gate is accurate with two characters left. With more
    /// letters to go, the writer is more likely to mean another word.
    const PER_CHAR: f64 = 0.17;
    const CALIBRATED_REST: usize = 2;
    /// Add to the log odds if the word has followed this context before.
    /// Frequency alone misses that evidence.
    const FOLLOWED_CONTEXT: f64 = 0.6;

    /// Returns the estimated probability that `candidate` is correct.
    pub fn chance(candidate: &Candidate<'_>, fitting: &Fitting<'_>) -> f64 {
        let mut odds = logit(CompletionGate::QUIET.chance(candidate, fitting)) - Self::BELOW_CHANCE;
        if fitting.in_document() {
            odds += Self::IN_DOCUMENT;
        } else {
            let beyond = fitting.rest_chars().saturating_sub(Self::CALIBRATED_REST);
            odds -= Self::PER_CHAR * beyond as f64;
        }
        if fitting.followed_context() {
            odds += Self::FOLLOWED_CONTEXT;
        }
        sigmoid(odds)
    }
}

/// An estimate of the probability that a next-word prediction is correct.
/// Adjust the model's log odds for evidence it omits. The weights come from
/// replays of real writing.
pub(crate) struct PredictionConfidence;

impl PredictionConfidence {
    /// The penalty in log odds for a word seen at least twice after this
    /// context. Apply an extra penalty if the context consists of only the
    /// preceding word. This happens when nothing followed the preceding pair.
    /// With one observation the model already backs off to shorter contexts and
    /// its probability is accurate.
    const OVERCONFIDENCE: f64 = 0.5;
    const BIGRAM_ONLY: f64 = 0.35;
    /// Subtract from the log odds for a word absent from the document. It may
    /// come from an earlier document on another subject.
    const NOT_IN_DOCUMENT: f64 = 0.7;

    /// Returns the estimated probability that `candidate` is correct.
    pub fn chance(candidate: &Candidate<'_>, predicted: &Predicted<'_>) -> f64 {
        let mut odds = logit(candidate.probability);
        if predicted.context_count() >= 2 {
            odds -= Self::OVERCONFIDENCE;
            if predicted.context_words < 2 {
                odds -= Self::BIGRAM_ONLY;
            }
        }
        if !predicted.in_document() {
            odds -= Self::NOT_IN_DOCUMENT;
        }
        sigmoid(odds)
    }
}

fn logit(p: f64) -> f64 {
    let p = p.clamp(1e-9, 1.0 - 1e-9);
    (p / (1.0 - p)).ln()
}

fn sigmoid(odds: f64) -> f64 {
    1.0 / (1.0 + (-odds).exp())
}

/// The rules Quiet uses to show a new suggestion. Both the model probability
/// and the adjusted probability must reach one half. For prose completions use
/// [`CompletionConfidence`]. For next-word predictions use
/// [`PredictionConfidence`].
///
/// The threshold is independent of word length. A suggestion held back now can
/// still appear after the next keystroke, so the trade-off is one saved
/// keystroke against one wrong suggestion.
pub(crate) struct ConfidenceGate;

impl SuggestionPolicy for ConfidenceGate {
    fn shows_completion(&self, candidate: &Candidate<'_>) -> bool {
        // Score only candidates that meet the model threshold. The adjustments
        // could lift a candidate above it, but the replays used to set the
        // weights contain no examples below the threshold.
        candidate.probability >= SHOW_THRESHOLD
            && candidate
                .fitting
                .as_ref()
                .filter(|fitting| fitting.prose)
                .is_none_or(|fitting| {
                    CompletionConfidence::chance(candidate, fitting) >= SHOW_THRESHOLD
                })
    }

    fn shows_prediction(&self, candidate: &Candidate<'_>) -> bool {
        // The adjustments can only reduce the probability. Skip candidates
        // already below the model threshold.
        candidate.probability >= SHOW_THRESHOLD
            && candidate.predicted.as_ref().is_none_or(|predicted| {
                PredictionConfidence::chance(candidate, predicted) >= SHOW_THRESHOLD
            })
    }
}

#[cfg(any(test, feature = "replay"))]
impl SuggestionPolicy for FrequencyOnly {
    fn uses_context(&self) -> bool {
        false
    }

    fn shows_completion(&self, candidate: &Candidate<'_>) -> bool {
        self.always || candidate.probability >= SHOW_THRESHOLD
    }

    fn shows_prediction(&self, _: &Candidate<'_>) -> bool {
        false
    }

    fn words_after(&self, _: bool) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::completion::vocabulary::Counts;
    use gpui_base::input::Rope;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.0005
    }

    /// Compares completion confidence with hand calculations. The vocabulary
    /// has 100 distinct words in 500 observations. Only "building" matches the
    /// prefix and it appears three times. The estimated probability of a new
    /// word is (1 + 2 × 0.2) / (3 + 1 + 2) = 0.233.
    #[test]
    fn completion_confidence_weighs_each_completion() {
        let outside = LocalIndex::new();
        let mut holding = LocalIndex::new();
        holding.build(&Rope::from("the building is here"), None, &|_| 0);
        let mut counts = Counts::default();
        counts.add_run(false, &["in", "building"]);
        let followed = counts.successors(&["in".to_string()]);
        let candidate = |probability, prefix_chars, local, context| Candidate {
            probability,
            fitting: Some(Fitting {
                word: "building",
                words: 1,
                count: 3.0,
                known: 100,
                seen: 500.0,
                prefix_chars,
                prose: true,
                context,
                local,
            }),
            predicted: None,
        };
        let chance = |probability, prefix_chars, local, context| {
            let candidate = candidate(probability, prefix_chars, local, context);
            CompletionConfidence::chance(&candidate, candidate.fitting.as_ref().unwrap())
        };

        // At p = 1 the gate gives 0.767. Adjust the log odds to 1.19 - 0.4 =
        // 0.79. The word is absent from the document. After four letters,
        // four remain, so subtract 0.17 × 2 to get 0.45 (probability 0.611).
        // After one letter, seven remain. Subtract 0.85 to get -0.06
        // (probability 0.485).
        assert!(close(chance(1.0, 4, &outside, None), 0.6105));
        assert!(close(chance(1.0, 1, &outside, None), 0.4849));
        // At p = 0.6 the gate gives 0.46. Adjust the log odds to -0.16 - 0.4 =
        // -0.56. Two letters left cost nothing extra outside the document
        // (probability 0.363). Inside the document, add 0.7 to get 0.14
        // (probability 0.535).
        assert!(close(chance(0.6, 6, &outside, None), 0.3635));
        assert!(close(chance(0.6, 6, &holding, None), 0.5349));
        // At p = 0.8 the gate gives 0.613. Adjust the log odds to 0.46 - 0.4 =
        // 0.06. With four letters left and the word outside the document, the
        // score falls to -0.28 (probability 0.431). If it has followed this
        // context before, add 0.6 to get 0.32 (probability 0.580).
        assert!(close(chance(0.8, 4, &outside, None), 0.4308));
        assert!(close(chance(0.8, 4, &outside, followed), 0.5797));

        // Quiet requires both probabilities to reach one half. At p = 0.45 the
        // document and context raise the estimate to 0.564, but the model
        // probability is still too low.
        let shows = |probability, prefix_chars, local, context| {
            ConfidenceGate.shows_completion(&candidate(probability, prefix_chars, local, context))
        };
        assert!(shows(1.0, 4, &outside, None));
        assert!(!shows(1.0, 1, &outside, None));
        assert!(close(chance(0.45, 6, &holding, followed), 0.5644));
        assert!(!shows(0.45, 6, &holding, followed));
    }

    /// Compares prediction confidence with hand calculations.
    #[test]
    fn prediction_confidence_weighs_each_prediction() {
        let outside = LocalIndex::new();
        let mut holding = LocalIndex::new();
        holding.build(&Rope::from("the building is here"), None, &|_| 0);
        let mut counts = Counts::default();
        counts.add_run(false, &["in", "the"]);
        for _ in 0..3 {
            counts.add_run(false, &["on", "the"]);
            counts.add_run(false, &["at", "building"]);
        }
        let after = |word: &str| counts.successors(&[word.to_string()]).unwrap();
        let candidate = |probability, word, context, context_words, local| Candidate {
            probability,
            fitting: None,
            predicted: Some(Predicted {
                word,
                context,
                context_words,
                local,
            }),
        };
        let chance = |probability, word, context, context_words, local| {
            let candidate = candidate(probability, word, context, context_words, local);
            PredictionConfidence::chance(&candidate, candidate.predicted.as_ref().unwrap())
        };

        // "the" is in the document and has followed this two-word context once.
        // Its probability stays at 0.6 (log odds 0.41).
        assert!(close(chance(0.6, "the", after("in"), 2, &holding), 0.6));
        // After three occurrences the log odds fall to 0.41 - 0.5 = -0.09
        // (probability 0.476). At p = 0.7 they fall from 0.85 to 0.35
        // (probability 0.586).
        assert!(close(chance(0.6, "the", after("on"), 2, &holding), 0.4764));
        assert!(close(chance(0.7, "the", after("on"), 2, &holding), 0.5860));
        // "building" is absent from the document and has followed this one-word
        // context three times. Its log odds are 0.41 - 0.5 - 0.35 - 0.7 = -1.14
        // (probability 0.241).
        assert!(close(
            chance(0.6, "building", after("at"), 1, &outside),
            0.2415
        ));
        // At p = 0.9 the log odds start at 2.20. The word is absent from the
        // document and has followed this two-word context three times. That
        // leaves 2.20 - 0.5 - 0.7 = 1.0 (probability 0.731).
        assert!(close(chance(0.9, "the", after("on"), 2, &outside), 0.7305));

        let shows = |probability, word, context, context_words, local| {
            ConfidenceGate.shows_prediction(&candidate(
                probability,
                word,
                context,
                context_words,
                local,
            ))
        };
        assert!(shows(0.9, "the", after("on"), 2, &outside));
        assert!(!shows(0.6, "the", after("on"), 2, &holding));
    }
}
