//! Compares texts as a person searches them, without their case and accents.

use std::{array, cell::RefCell, iter, ops::Range};

use icu_normalizer::properties::{
    CanonicalCompositionBorrowed, CanonicalDecompositionBorrowed, Decomposed,
};

/// Returns whether `text` has `query` in it, in any case and with or without accents, so "sao" finds
/// "São Paulo" and "strasse" finds "Straße". Every text has an empty query in it.
///
/// The marks of Japanese kana count, because は and ば are two letters. Korean is compared by the keys that
/// type it, so a word is found at each step on the way to it.
pub fn text_matches(text: &str, query: &str) -> bool {
    let Some(first) = query.as_bytes().first() else {
        return true;
    };
    if text.is_ascii() && query.is_ascii() {
        return text.as_bytes().windows(query.len()).any(|part| {
            part[0].eq_ignore_ascii_case(first) && part.eq_ignore_ascii_case(query.as_bytes())
        });
    }
    SEARCH.with_borrow_mut(|search| {
        if search.query != query {
            search.query = query.into();
            search.wanted = fold(query).collect();
        }
        search.letters.clear();
        // Most letters of most texts are plain ones, and they go in one piece.
        let mut rest = text;
        while !rest.is_empty() {
            let is_other = |letter: char| !letter.is_ascii();
            let (plain, other) = rest.split_at(rest.find(is_other).unwrap_or(rest.len()));
            let start = search.letters.len();
            search.letters.push_str(plain);
            search.letters[start..].make_ascii_lowercase();
            let is_plain = |letter: char| letter.is_ascii();
            let (other, after) = other.split_at(other.find(is_plain).unwrap_or(other.len()));
            search.letters.extend(fold(other));
            rest = after;
        }
        search.letters.contains(&search.wanted)
    })
}

/// The parts of `text` that [`text_matches`] finds `query` in, in bytes. Parts that touch are one. An empty
/// query has none.
pub fn text_match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let folded = Folded::new(text);
    let wanted: String = fold(query).collect();
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    while let Some(at) = folded.letters[from..].find(&wanted)
        && !wanted.is_empty()
    {
        let at = from + at;
        let range = folded.range(at..at + wanted.len());
        match found.last_mut() {
            Some(last) if range.start <= last.end => last.end = range.end,
            _ => found.push(range),
        }
        from = at
            + folded.letters[at..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
    }
    found
}

/// The start of `text` that is `query`, as [`text_match_ranges`] compares them.
pub fn text_prefix_range(text: &str, query: &str) -> Option<Range<usize>> {
    let folded = Folded::new(text);
    let wanted: String = fold(query).collect();
    let is_there = !wanted.is_empty() && folded.letters.starts_with(&wanted);
    is_there.then(|| folded.range(0..wanted.len()))
}

/// The letters of a text, with where they are in it.
struct Folded {
    letters: String,
    /// Where each letter begins, in `letters` and in the text.
    places: Vec<(usize, usize)>,
    len: usize,
}

impl Folded {
    fn new(text: &str) -> Self {
        let mut letters = String::with_capacity(text.len());
        let mut places = Vec::with_capacity(text.len());
        let mut chars = text.char_indices().peekable();
        while let Some((start, letter)) = chars.next() {
            let mark = chars.next_if(|(_, mark)| is_kana_mark(*mark));
            let end = mark.map_or(start + letter.len_utf8(), |(at, mark)| at + mark.len_utf8());
            for letter in fold(&text[start..end]) {
                places.push((letters.len(), start));
                letters.push(letter);
            }
        }
        Self {
            letters,
            places,
            len: text.len(),
        }
    }

    /// The part of the text with these letters. It has the accents after the last one, and the whole of a
    /// letter such as ß that is two here.
    fn range(&self, letters: Range<usize>) -> Range<usize> {
        let first = self.places.partition_point(|(at, _)| *at < letters.start);
        let after = self.places.partition_point(|(at, _)| *at < letters.end);
        let (_, last) = self.places[after - 1];
        let rest = self.places[after..].iter().map(|(_, start)| *start);
        let end = rest.into_iter().find(|start| *start > last);
        self.places[first].1..end.unwrap_or(self.len)
    }
}

/// A list looks for the same query in all of its rows.
#[derive(Default)]
struct Search {
    query: String,
    wanted: String,
    /// The letters of the last text, kept for its memory.
    letters: String,
}

thread_local! {
    static SEARCH: RefCell<Search> = RefCell::default();
}

/// The letters of a text without their case and accents.
pub(crate) fn fold(text: &str) -> impl Iterator<Item = char> + '_ {
    let mut chars = text.chars().peekable();
    let letters = iter::from_fn(move || {
        let letter = chars.next()?;
        if letter.is_ascii() {
            return Some(letters([letter.to_ascii_lowercase()]));
        }
        // The mark of a kana can be a character of its own, as in the file names of a Mac.
        let mark = chars.next_if(|mark| is_kana_mark(*mark));
        let kana = mark.and_then(|mark| CanonicalCompositionBorrowed::new().compose(letter, mark));
        Some(fold_letter(kana.unwrap_or(letter)))
    });
    letters.flatten()
}

/// Up to five letters.
type Letters = iter::Take<array::IntoIter<char, 5>>;

fn letters<const COUNT: usize>(letters: [char; COUNT]) -> Letters {
    let mut all = ['\0'; 5];
    all[..COUNT].copy_from_slice(&letters);
    all.into_iter().take(COUNT)
}

fn is_kana_mark(letter: char) -> bool {
    matches!(letter, '\u{3099}' | '\u{309a}')
}

fn fold_letter(letter: char) -> Letters {
    if matches!(letter, '가'..='힣' | '\u{1100}'..='\u{11ff}') {
        return korean_keys(letter);
    }
    let mut base = letter;
    let mut mark = None;
    // Each step takes one mark off.
    loop {
        match CanonicalDecompositionBorrowed::new().decompose(base) {
            Decomposed::Singleton(same) => base = same,
            Decomposed::Expansion(first, second) if !is_kana_mark(second) => {
                base = first;
                mark = Some(second).filter(|mark| !is_accent(*mark)).or(mark);
            }
            _ => break,
        }
    }
    if is_accent(base) {
        return letters([]);
    }
    let base = base.to_lowercase().next().unwrap_or(base);
    match (plain(base), mark) {
        ((first, None), None) => letters([first]),
        ((first, Some(second)), None) => letters([first, second]),
        ((first, _), Some(mark)) => letters([first, mark]),
    }
}

fn is_accent(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}')
}

/// Letters that a keyboard without them writes with others, and that Unicode doesn't take apart.
fn plain(letter: char) -> (char, Option<char>) {
    match letter {
        'ß' => ('s', Some('s')),
        'æ' => ('a', Some('e')),
        'œ' => ('o', Some('e')),
        'þ' => ('t', Some('h')),
        'ø' => ('o', None),
        'ł' => ('l', None),
        'đ' | 'ð' => ('d', None),
        'ħ' => ('h', None),
        'ŧ' => ('t', None),
        'ı' => ('i', None),
        'ς' => ('σ', None),
        _ => (letter, None),
    }
}

/// The keys that type a syllable, or a part of one. The last consonant of a syllable is the first of the
/// next one until its vowel is typed, so 각 comes before 가고.
fn korean_keys(letter: char) -> Letters {
    const CONSONANTS: [char; 19] = [
        'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ',
        'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
    ];
    const VOWELS: [&str; 21] = [
        "ㅏ", "ㅐ", "ㅑ", "ㅒ", "ㅓ", "ㅔ", "ㅕ", "ㅖ", "ㅗ", "ㅗㅏ", "ㅗㅐ", "ㅗㅣ", "ㅛ", "ㅜ",
        "ㅜㅓ", "ㅜㅔ", "ㅜㅣ", "ㅠ", "ㅡ", "ㅡㅣ", "ㅣ",
    ];
    const LAST: [&str; 28] = [
        "", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ",
        "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ",
        "ㅎ",
    ];
    let code = letter as usize;
    // Each part can be a character of its own, too.
    let part = |start: usize, count: usize| code.checked_sub(start).filter(|ix| *ix < count);
    let (consonant, vowel, last) = match part('가' as usize, 19 * 21 * 28) {
        Some(ix) => (Some(ix / (21 * 28)), Some(ix / 28 % 21), Some(ix % 28)),
        None => (part(0x1100, 19), part(0x1161, 21), part(0x11a7, 28)),
    };
    let mut keys = ['\0'; 5];
    let mut count = 0;
    let consonant = consonant.map(|ix| CONSONANTS[ix]).into_iter();
    let vowel = vowel.map_or("", |ix| VOWELS[ix]).chars();
    let last = last.map_or("", |ix| LAST[ix]).chars();
    for key in consonant.chain(vowel).chain(last) {
        keys[count] = key;
        count += 1;
    }
    if count == 0 {
        return letters([letter]);
    }
    keys.into_iter().take(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_goes_by_the_letters() {
        for (text, query) in [
            ("São Paulo", "sao"),
            ("São Paulo", "SÃO"),
            ("Sao", "são"),
            // An accent can be a character of its own, as in the file names of a Mac.
            ("Cafe\u{301}", "café"),
            ("Café", "cafe\u{301}"),
            ("İstanbul", "istan"),
            ("Iğdır", "igdir"),
            ("Łódź", "lodz"),
            ("Tromsø", "tromso"),
            ("Ærø", "aero"),
            ("Straße", "strasse"),
            ("STRASSE", "straße"),
            ("Đà Nẵng", "da nang"),
            ("ΟΔΟΣ", "οδος"),
            ("οδός", "ΟΔΟΣ"),
            ("Ёлка", "елка"),
            // One character for another, and that one has an accent.
            ("5 \u{212b}", "5 a"),
            ("\u{1f71}λφα", "αλφα"),
            ("北京", "京"),
            ("がくせい", "が"),
            ("か\u{3099}くせい", "が"),
            ("サーバー", "バ"),
            ("강남", "남"),
            // As a Mac writes a file name.
            ("\u{1100}\u{1161}\u{11bc}\u{1102}\u{1161}\u{11b7}", "강남"),
            // The marks of other scripts count, in one character or two.
            ("\u{915}\u{93c}", "\u{958}"),
            ("anything", ""),
        ] {
            assert!(text_matches(text, query), "{query:?} in {text:?}");
        }
        for (text, query) in [
            ("São Paulo", "so"),
            ("", "a"),
            ("ab", "abc"),
            ("がくせい", "か"),
            ("バス", "ハ"),
            ("강남", "간"),
            ("강남", "ㄷ"),
            ("北京", "東"),
        ] {
            assert!(!text_matches(text, query), "{query:?} in {text:?}");
        }
    }

    #[test]
    fn a_match_covers_whole_letters() {
        let found = |text: &str, query: &str| -> Vec<String> {
            let ranges = text_match_ranges(text, query).into_iter();
            ranges.map(|range| text[range].to_string()).collect()
        };
        assert_eq!(found("São Paulo", "sao"), ["São"]);
        assert_eq!(found("Hello Hello", "LL"), ["ll", "ll"]);
        // Two matches that share a letter are one.
        assert_eq!(found("banana", "ana"), ["anana"]);
        assert_eq!(found("Straße", "ras"), ["raß"]);
        assert_eq!(found("Straße", "se"), ["ße"]);
        assert_eq!(found("Cafe\u{301}s", "cafe"), ["Cafe\u{301}"]);
        assert_eq!(found("か\u{3099}くせい", "が"), ["か\u{3099}"]);
        assert_eq!(found("강남", "가"), ["강"]);
        assert!(found("São Paulo", "").is_empty());
        assert!(found("", "a").is_empty());

        assert_eq!(text_prefix_range("Élan vital", "ela"), Some(0..4));
        assert_eq!(text_prefix_range("hellohello", "hello"), Some(0..5));
        assert_eq!(text_prefix_range("Say hello", "hello"), None);
        assert_eq!(text_prefix_range("Say hello", ""), None);
    }

    /// The results would go away in the middle of a word if a step on the way weren't in it.
    #[test]
    fn a_korean_word_is_found_while_it_is_typed() {
        for (word, steps) in [
            ("강남", "ㄱ 가 강 강ㄴ 강나 강남"),
            ("가고 싶다", "ㄱ 가 각 가고"),
            ("하세요", "ㅎ 하 핫 하세 하셍 하세요"),
            ("서울", "ㅅ 서 성 서우 서울"),
            ("닭이", "ㄷ 다 달 닭 닭ㅇ 닭이"),
            ("값이", "ㄱ 가 갑 값 값ㅇ 값이"),
            ("과일", "ㄱ 고 과 광 과이 과일"),
            ("의사", "ㅇ 으 의 읫 의사"),
        ] {
            for step in steps.split(' ') {
                assert!(text_matches(word, step), "{step} in {word}");
            }
        }
        assert!(!text_matches("각오", "가고"));
        assert!(!text_matches("강남", "간"));
    }
}
