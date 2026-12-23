use std::time::Duration;

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::Keystroke;

use crate::search_text::fold;

super::number! {
    /// Whether letters find a row by its text, and how long after a letter the next one adds to it. The
    /// default is 1,000 ms.
    ///
    /// Letters go to the next row that starts with them, with or without its accents. The same letter
    /// again goes to the next match.
    /// When it's off, letters go on to the application.
    pub struct TypeAhead(Duration);
}

impl TypeAhead {
    /// Chromium, the menus of Firefox, Radix UI, and React Aria wait as long.
    const DEFAULT: Duration = Duration::from_millis(1000);

    fn pause(self) -> Duration {
        self.0.unwrap_or(Self::DEFAULT)
    }
}

/// The letters typed to find a row.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct TypedText {
    /// Each letter without its case and accent.
    letters: Vec<String>,
    typed_at: Option<Instant>,
}

impl TypedText {
    /// Whether a search is under way. A space belongs to it then and doesn't press the row.
    pub fn is_searching(&self, now: Instant, type_ahead: TypeAhead) -> bool {
        self.typed_at
            .is_some_and(|last| now.duration_since(last) < type_ahead.pause())
    }

    /// Adds a letter and returns the row to go to from `current`, or `None` if no row matches.
    ///
    /// `text` returns the text of the row at an index below `count`, or `None` for one that can't be
    /// chosen.
    pub fn type_letter<T: AsRef<str>>(
        &mut self,
        letter: char,
        now: Instant,
        type_ahead: TypeAhead,
        current: Option<usize>,
        count: usize,
        text: impl Fn(usize) -> Option<T>,
    ) -> Option<usize> {
        if !self.is_searching(now, type_ahead) {
            self.letters.clear();
        }
        self.letters
            .push(fold(letter.encode_utf8(&mut [0; 4])).collect());
        self.typed_at = Some(now);

        let first = self.letters.first()?;
        let is_repeated = self.letters.iter().all(|letter| letter == first);
        let start = if is_repeated {
            first.clone()
        } else {
            self.letters.concat()
        };
        // One letter goes on from the current row. Several may still fit it.
        let from = current.map_or(0, |ix| ix + usize::from(is_repeated));
        (0..count).map(|n| (from + n) % count).find(|ix| {
            text(*ix).is_some_and(|text| {
                let mut letters = fold(text.as_ref());
                start.chars().all(|letter| letters.next() == Some(letter))
            })
        })
    }
}

/// The letter that a key types, if it types one and is no shortcut.
#[doc(hidden)]
pub fn typed_letter(keystroke: &Keystroke) -> Option<char> {
    let modifiers = keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
        return None;
    }
    if keystroke.key == "space" {
        return Some(' ');
    }
    let text = keystroke.key_char.as_ref().unwrap_or(&keystroke.key);
    let mut letters = text.chars();
    let letter = letters.next().filter(|letter| !letter.is_control())?;
    letters.next().is_none().then_some(letter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::paths;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct File {
        type_ahead: Option<u64>,
        rows: Vec<String>,
        current: Option<usize>,
    }

    #[derive(Deserialize)]
    struct Step {
        at: u64,
        #[serde(rename = "type")]
        letter: char,
    }

    #[test]
    fn paths() {
        let start = Instant::now();
        paths::play(
            "type-ahead",
            |file: File| (file, TypedText::default()),
            |(file, typed), step: Step| {
                let now = start + Duration::from_millis(step.at);
                let type_ahead = TypeAhead(file.type_ahead.map(Duration::from_millis));
                let (count, text) = (file.rows.len(), |ix: usize| Some(&file.rows[ix]));
                let current = file.current;
                let row = typed.type_letter(step.letter, now, type_ahead, current, count, text);
                file.current = row.or(current);
                json!({ "row": file.current })
            },
        );
    }

    #[test]
    fn rows_that_cannot_be_chosen_are_passed_over() {
        let rows = ["Save", "Save as", "Send"];
        let text = |ix: usize| (ix != 1).then(|| rows[ix]);
        let mut typed = TypedText::default();
        let now = Instant::now();
        let mut find = |letter, current| {
            typed.type_letter(letter, now, TypeAhead::default(), current, rows.len(), text)
        };
        assert_eq!(find('s', Some(0)), Some(2));
        assert_eq!(find('a', Some(2)), Some(0));
        assert_eq!(
            TypedText::default().type_letter('s', now, TypeAhead::default(), None, 0, text,),
            None
        );
    }

    /// ß stands for two letters, and it's still one that was typed.
    #[test]
    fn a_letter_that_stands_for_two() {
        let rows = ["Sauna", "Ssam", "Straße"];
        let mut typed = TypedText::default();
        let mut find = |letter| {
            let now = Instant::now();
            typed.type_letter(letter, now, TypeAhead::default(), Some(0), 3, |ix| {
                Some(rows[ix])
            })
        };
        assert_eq!(find('ß'), Some(1));
        let mut typed = TypedText::default();
        let found = "strass".chars().map(|letter| {
            let now = Instant::now();
            typed.type_letter(letter, now, TypeAhead::default(), Some(0), 3, |ix| {
                Some(rows[ix])
            })
        });
        assert_eq!(found.last(), Some(Some(2)));
    }

    #[test]
    fn a_shortcut_types_no_letter() {
        let letter = |keys: &str| typed_letter(&Keystroke::parse(keys).unwrap());
        assert_eq!(letter("s"), Some('s'));
        assert_eq!(letter("shift-s"), Some('s'));
        assert_eq!(letter("space"), Some(' '));
        assert_eq!(letter("ctrl-s"), None);
        assert_eq!(letter("alt-s"), None);
        assert_eq!(letter("down"), None);
        assert_eq!(letter("escape"), None);
    }
}
