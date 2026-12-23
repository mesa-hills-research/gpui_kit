use std::sync::LazyLock;

use regex::Regex;

/// Returns the number in a text from elsewhere, such as `$1,234.50`, as a number field writes it. `None` if
/// it has no number, or more than one.
///
/// Of two kinds of marks, the last one starts the fraction, and a mark that comes twice groups the digits.
/// `decimal_comma` says that a single comma before three digits starts a fraction, as in most of Europe.
///
/// Several spaces, a tab, or a line break end the number, so two cells of a spreadsheet never become one.
pub(super) fn number_in(text: &str, decimal_comma: bool) -> Option<String> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        let pattern =
            r"^[^0-9.,\-−–]*([\-−–]?)[^0-9.,]*([.,]?[0-9](?:[.,'’ \u{a0}\u{202f}]?[0-9])*)[^0-9]*$";
        Regex::new(pattern).expect("a valid pattern")
    });
    static GROUPED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("^[0-9]{1,3},[0-9]{3}$").expect("a valid pattern"));

    let found = NUMBER.captures(text)?;
    let (minus, digits) = (&found[1], &found[2]);
    let mut marks = digits.rmatches(['.', ',']);
    let fraction = marks.next().filter(|last| {
        if marks.clone().next().is_some() {
            marks.all(|mark| mark != *last)
        } else {
            *last == "." || decimal_comma || !GROUPED.is_match(digits)
        }
    });
    let (whole, fraction) = match fraction.and_then(|mark| digits.rsplit_once(mark)) {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    if !is_one_number(whole) || fraction.is_some_and(|digits| !digits.bytes().all(is_digit)) {
        return None;
    }
    let mut number = String::from(if minus.is_empty() { "" } else { "-" });
    number.extend(whole.chars().filter(char::is_ascii_digit));
    if let Some(fraction) = fraction {
        number.push('.');
        number.push_str(fraction);
    }
    Some(number)
}

fn is_digit(byte: u8) -> bool {
    byte.is_ascii_digit()
}

/// Whether the digits before a fraction are one number. They can be in groups of three with one kind of mark
/// between. Marks other than spaces can group two digits as well, as in India, but not at the end.
fn is_one_number(whole: &str) -> bool {
    let is_mark = |c: char| !c.is_ascii_digit();
    let mut marks = whole.matches(is_mark);
    let Some(mark) = marks.next() else {
        return true;
    };
    let is_space = |mark: &str| mark.chars().all(char::is_whitespace);
    if !marks.all(|next| next == mark || is_space(next) && is_space(mark)) {
        return false;
    }
    let groups: Vec<_> = whole.split(is_mark).map(str::len).collect();
    let [first, between @ .., last] = &groups[..] else {
        return false;
    };
    let fits = |len: &usize| *len == 3 || *len == 2 && !is_space(mark);
    (1..=3).contains(first) && between.iter().all(fits) && *last == 3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(texts: &[&str]) -> Vec<Option<String>> {
        texts.iter().map(|text| number_in(text, false)).collect()
    }

    fn all(numbers: &[&str]) -> Vec<Option<String>> {
        numbers.iter().map(|n| Some(n.to_string())).collect()
    }

    #[test]
    fn finds_the_number_among_what_surrounds_it() {
        assert_eq!(
            found(&[" 42 ", "42\n", "$42", "42 kg", "−7", "-$5", "$ -5", "–3.50"]),
            all(&["42", "42", "42", "42", "-7", "-5", "-5", "-3.50"])
        );
    }

    #[test]
    fn tells_grouped_digits_from_a_fraction() {
        assert_eq!(
            found(&[
                "1,234",
                "$1,234.50",
                "1.234,50 €",
                "1,234,567",
                "1.234.567",
                "1 234,5",
                "1'234.5"
            ]),
            all(&[
                "1234", "1234.50", "1234.50", "1234567", "1234567", "1234.5", "1234.5"
            ])
        );
        assert_eq!(
            found(&["1.234", "0,5", "12,50", ",5", ".5", "1234,567"]),
            all(&["1.234", "0.5", "12.50", ".5", ".5", "1234.567"])
        );
        assert_eq!(number_in("1,234", true).as_deref(), Some("1.234"));
        assert_eq!(
            found(&["1 234", "1\u{a0}234\u{a0}567,5", "12\u{202f}345 €"]),
            all(&["1234", "1234567.5", "12345"])
        );
    }

    #[test]
    fn finds_nothing_without_exactly_one_number() {
        let none = ["", "none", "2026-12-22", "3 of 4", "2–3", "-", "1e5"];
        assert_eq!(found(&none), vec![None; none.len()]);
        let apart = [
            "4\n2", "4\n234", "12\t345", "1  234", "5 5", "1 2345", "1 234 5",
        ];
        assert_eq!(found(&apart), vec![None; apart.len()]);
        let several = [
            "1,2,3",
            "1.5.2",
            "192.168.1.1",
            "1234 567",
            "1,234.5.6",
            "1.234'567",
            "0.123 456",
        ];
        assert_eq!(found(&several), vec![None; several.len()]);
        assert_eq!(found(&["12,34,567"]), all(&["1234567"]));
    }
}
