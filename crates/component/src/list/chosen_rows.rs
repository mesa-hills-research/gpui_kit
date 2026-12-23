//! Which rows of a list are chosen, when it can have several. Rows are known by their keys, so a choice
//! stays with its row when others come or go. A row that isn't loaded has no key yet.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use gpui::SharedString;

/// The rows of a list, counted without the labels between them.
pub(crate) trait Rows {
    fn len(&self) -> usize;
    /// `None` for a row that isn't loaded.
    fn key(&self, ix: usize) -> Option<SharedString>;
    fn is_enabled(&self, ix: usize) -> bool;
}

/// Where a range starts.
#[derive(Clone, Debug)]
struct Anchor {
    key: SharedString,
    ix: usize,
    /// What stays chosen when a range is added.
    base: Vec<SharedString>,
}

/// A range that waits for the keys of rows that aren't loaded.
#[derive(Clone, Debug)]
pub(crate) struct Missing {
    /// From the first of the rows to the last.
    pub(super) rows: Range<usize>,
    choice: usize,
    len: usize,
    /// The rows of the range that were loaded, by their place.
    found: Vec<(usize, SharedString)>,
    before: Vec<SharedString>,
    after: Vec<SharedString>,
}

#[derive(Debug, Default)]
pub(crate) struct ChosenRows {
    keys: Vec<SharedString>,
    set: HashSet<SharedString>,
    /// Where the chosen rows were last seen, in their order, and how many rows there were. One without a
    /// place was never loaded here.
    places: Vec<(usize, SharedString)>,
    /// Whether every one of them has a place.
    is_placed: bool,
    /// Which rows were loaded then, as a number that's another one when others are. It's needed only while a
    /// chosen row has no place.
    loaded: Option<u64>,
    len: usize,
    anchor: Option<Anchor>,
    /// How often something was chosen, so an answer that comes late is recognized.
    choice: usize,
}

/// The FNV hash of the places of the rows that are loaded.
fn which_are_loaded(rows: &impl Rows) -> u64 {
    let loaded = (0..rows.len()).filter(|ix| rows.key(*ix).is_some());
    loaded.fold(0xcbf2_9ce4_8422_2325, |hash, ix| {
        (hash ^ ix as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

impl ChosenRows {
    pub(super) fn keys(&self) -> &[SharedString] {
        &self.keys
    }

    pub(super) fn contains(&self, key: &SharedString) -> bool {
        self.set.contains(key)
    }

    /// The application chose these. Returns whether they're others than before.
    pub(super) fn set(&mut self, keys: impl IntoIterator<Item = SharedString>) -> bool {
        let keys: Vec<_> = keys.into_iter().collect();
        let set: HashSet<_> = keys.iter().cloned().collect();
        // It may only repeat what it was told, and the next range starts where it did.
        if set == self.set {
            return false;
        }
        self.anchor = None;
        self.choose(keys);
        true
    }

    /// Chooses no row.
    pub(super) fn none(&mut self) {
        self.set([]);
    }

    fn choose(&mut self, keys: impl IntoIterator<Item = SharedString>) {
        self.choice += 1;
        self.is_placed = false;
        self.loaded = None;
        self.set.clear();
        self.keys.clear();
        for key in keys {
            if self.set.insert(key.clone()) {
                self.keys.push(key);
            }
        }
    }

    /// Leaves out the rows that have left the list. Call it whenever the rows may have changed. Returns
    /// whether any had.
    pub(super) fn follow(&mut self, rows: &impl Rows) -> bool {
        // This runs in every frame, and all of 100,000 rows can be chosen. It may only not be loaded any more.
        let is_in_place = |(ix, key): &(usize, SharedString)| {
            *ix < rows.len() && rows.key(*ix).is_none_or(|now| now == *key)
        };
        if self.len == rows.len()
            && self.places.iter().all(is_in_place)
            && (self.is_placed || self.loaded == Some(which_are_loaded(rows)))
        {
            return false;
        }
        let left = self.present(&self.keys, rows);
        let has_left = left.len() < self.keys.len();
        // Nor does it come back with the next range.
        if let Some(anchor) = self.anchor.take() {
            let is_here = !self
                .present(std::slice::from_ref(&anchor.key), rows)
                .is_empty();
            let base = self.present(&anchor.base, rows);
            self.anchor = is_here.then_some(Anchor { base, ..anchor });
        }
        if has_left {
            let choice = self.choice;
            self.choose(left);
            self.choice = choice;
        }
        self.see(rows);
        has_left
    }

    /// The rows that have to be found again, which are the chosen ones and those that the next range needs.
    fn watched(&self) -> HashSet<&SharedString> {
        let anchor = self.anchor.iter();
        let anchor = anchor.flat_map(|anchor| anchor.base.iter().chain([&anchor.key]));
        self.keys.iter().chain(anchor).collect()
    }

    /// Notes where the chosen rows are. Call it after a choice.
    pub(super) fn see(&mut self, rows: &impl Rows) {
        let mut missing: HashSet<_> = self.watched().into_iter().cloned().collect();
        let mut places = Vec::with_capacity(missing.len());
        for ix in 0..rows.len() {
            if missing.is_empty() {
                break;
            }
            if let Some(key) = rows.key(ix).filter(|key| missing.remove(key)) {
                places.push((ix, key));
            }
        }
        // A row that isn't loaded any more keeps its place, as long as no others came or went.
        if self.len == rows.len() && !missing.is_empty() {
            places.extend(self.places.drain(..).filter(|(_, key)| missing.remove(key)));
            places.sort_by_key(|(ix, _)| *ix);
        }
        self.places = places;
        self.is_placed = missing.is_empty();
        self.loaded = (!self.is_placed).then(|| which_are_loaded(rows));
        self.len = rows.len();
    }

    /// The keys without those of rows that have left the list. One that isn't found stays if its row is only
    /// not loaded any more, or if it was never loaded here and may be one of those that aren't yet. In
    /// doubt it's gone, because a choice that nobody sees can do harm.
    pub(super) fn present(&self, keys: &[SharedString], rows: &impl Rows) -> Vec<SharedString> {
        let wanted: HashSet<_> = keys.iter().collect();
        let mut found = HashSet::new();
        let mut has_missing = false;
        for ix in 0..rows.len() {
            if found.len() == wanted.len() {
                break;
            }
            match rows.key(ix) {
                Some(key) if wanted.contains(&key) => found.insert(key),
                Some(_) => continue,
                None => {
                    has_missing = true;
                    continue;
                }
            };
        }
        if found.len() == wanted.len() {
            return keys.to_vec();
        }
        let places: HashMap<_, _> = self.places.iter().map(|(ix, key)| (key, ix)).collect();
        let is_unloaded = |key: &SharedString| match places.get(key) {
            Some(ix) => self.len == rows.len() && rows.key(**ix).is_none(),
            None => has_missing,
        };
        let is_here = |key: &&SharedString| found.contains(*key) || is_unloaded(key);
        keys.iter().filter(is_here).cloned().collect()
    }

    /// Chooses one row alone.
    pub(super) fn one(&mut self, ix: usize, rows: &impl Rows) {
        let Some(key) = rows.key(ix) else {
            return;
        };
        self.anchor = Some(Anchor {
            key: key.clone(),
            ix,
            base: vec![key.clone()],
        });
        self.choose([key]);
    }

    /// Adds a row or takes it away.
    pub(super) fn toggle(&mut self, ix: usize, rows: &impl Rows) {
        let Some(key) = rows.key(ix) else {
            return;
        };
        let mut keys = self.present(&self.keys, rows);
        if self.contains(&key) {
            keys.retain(|other| *other != key);
        } else {
            keys.push(key.clone());
        }
        self.anchor = Some(Anchor {
            key,
            ix,
            base: keys.clone(),
        });
        self.choose(keys);
    }

    /// Chooses the rows from the last one that was chosen by itself to `ix`, and with `adds` keeps the
    /// others. `cursor` is the row that the keys are at. Without a row to start at, it does the same as
    /// without Shift.
    pub(super) fn extend(
        &mut self,
        ix: usize,
        adds: bool,
        cursor: Option<usize>,
        rows: &impl Rows,
    ) -> Option<Missing> {
        let Some((from, mut base)) = self.start(cursor, rows) else {
            if adds {
                self.toggle(ix, rows);
            } else {
                self.one(ix, rows);
            }
            return None;
        };
        // What a range replaces doesn't come back with the next one.
        if !adds {
            base.clear();
        }
        self.anchor = rows.key(from).map(|key| Anchor {
            key,
            ix: from,
            base: base.clone(),
        });
        self.range(from, ix, &base, rows)
    }

    /// Chooses every row.
    pub(super) fn all(&mut self, rows: &impl Rows) -> Option<Missing> {
        self.anchor = None;
        let last = rows.len().checked_sub(1)?;
        self.range(0, last, &[], rows)
    }

    /// The row that a range starts at, and what stays chosen beside it.
    fn start(&self, cursor: Option<usize>, rows: &impl Rows) -> Option<(usize, Vec<SharedString>)> {
        if let Some(anchor) = &self.anchor {
            let is_at = |ix: &usize| rows.key(*ix).as_ref() == Some(&anchor.key);
            let ix = Some(anchor.ix)
                .filter(|ix| *ix < rows.len() && is_at(ix))
                .or_else(|| (0..rows.len()).find(is_at));
            return ix.map(|ix| (ix, anchor.base.clone()));
        }
        let cursor = cursor.filter(|ix| *ix < rows.len())?;
        let key = rows.key(cursor)?;
        self.contains(&key).then(|| (cursor, self.keys.clone()))
    }

    /// Chooses the rows between two others, and those in `base`. The range stops in front of the first row
    /// that isn't loaded. The answer to the returned question chooses the rest.
    fn range(
        &mut self,
        from: usize,
        to: usize,
        base: &[SharedString],
        rows: &impl Rows,
    ) -> Option<Missing> {
        let mut missing: Option<Range<usize>> = None;
        let mut found = Vec::new();
        for ix in from.min(to)..=from.max(to).min(rows.len().saturating_sub(1)) {
            match rows.key(ix) {
                Some(key) if rows.is_enabled(ix) => found.push((ix, key)),
                Some(_) => {}
                None => missing = Some(missing.map_or(ix, |missing| missing.start)..ix + 1),
            }
        }
        let base = self.present(base, rows);
        let Some(missing) = missing else {
            self.choose(
                base.into_iter()
                    .chain(found.into_iter().map(|(_, key)| key)),
            );
            return None;
        };
        let keys = |is_wanted: &dyn Fn(usize) -> bool| {
            let wanted = found.iter().filter(|(ix, _)| is_wanted(*ix));
            wanted.map(|(_, key)| key.clone()).collect::<Vec<_>>()
        };
        let before = keys(&|ix| ix < missing.start);
        let after = keys(&|ix| ix >= missing.end);
        let sure = if from <= to { &before } else { &after };
        self.choose(base.iter().chain(sure).cloned());
        Some(Missing {
            rows: missing,
            choice: self.choice,
            len: rows.len(),
            before: base.into_iter().chain(before).collect(),
            after,
            found,
        })
    }

    /// The keys of the rows that weren't loaded are here. Returns whether they count, which they don't when
    /// something else was chosen since or rows came or went.
    pub(super) fn answer(
        &mut self,
        missing: Missing,
        keys: Vec<SharedString>,
        rows: &impl Rows,
    ) -> bool {
        let is_in_place = |(ix, key): &(usize, SharedString)| {
            // It may have been unloaded meanwhile.
            rows.key(*ix).is_none_or(|now| now == *key)
        };
        if self.choice != missing.choice
            || rows.len() != missing.len
            || !missing.found.iter().all(is_in_place)
        {
            return false;
        }
        let disabled: HashSet<_> = (missing.rows.clone())
            .filter(|ix| !rows.is_enabled(*ix))
            .filter_map(|ix| rows.key(ix))
            .collect();
        let keys = keys.into_iter().filter(|key| !disabled.contains(key));
        let anchor = self.anchor.take();
        let all = missing.before.into_iter().chain(keys).chain(missing.after);
        self.choose(all);
        self.anchor = anchor;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows named by one character each. `.` isn't loaded, and an uppercase one is disabled.
    impl Rows for &str {
        fn len(&self) -> usize {
            str::len(self)
        }
        fn key(&self, ix: usize) -> Option<SharedString> {
            let row = self.get(ix..=ix)?;
            (row != ".").then(|| row.to_owned().into())
        }
        fn is_enabled(&self, ix: usize) -> bool {
            !self.as_bytes()[ix].is_ascii_uppercase()
        }
    }

    fn keys(chosen: &ChosenRows) -> String {
        chosen.keys().concat()
    }

    #[test]
    fn a_range_goes_from_the_last_row_chosen_by_itself() {
        let rows = "abcdefgh";
        let mut chosen = ChosenRows::default();
        chosen.one(2, &rows);
        chosen.extend(5, false, Some(2), &rows);
        assert_eq!(keys(&chosen), "cdef");
        // The next range replaces it, in the other direction too.
        chosen.extend(0, false, Some(5), &rows);
        assert_eq!(keys(&chosen), "abc");
        // A row that's added is where the next range starts, and the others stay with `adds`.
        chosen.toggle(5, &rows);
        assert_eq!(keys(&chosen), "abcf");
        chosen.extend(7, true, Some(5), &rows);
        assert_eq!(keys(&chosen), "abcfgh");
        chosen.extend(6, true, Some(7), &rows);
        assert_eq!(keys(&chosen), "abcfg");
        chosen.toggle(1, &rows);
        assert_eq!(keys(&chosen), "acfg");
    }

    #[test]
    fn disabled_rows_are_left_out() {
        let mut chosen = ChosenRows::default();
        chosen.one(0, &"aBcD");
        chosen.extend(3, false, Some(0), &"aBcD");
        assert_eq!(keys(&chosen), "ac");
        chosen.all(&"aBcD");
        assert_eq!(keys(&chosen), "ac");
    }

    #[test]
    fn a_choice_follows_its_row() {
        let mut chosen = ChosenRows::default();
        chosen.one(1, &"abcd");
        chosen.toggle(3, &"abcd");
        // Rows came above, and `b` left.
        let rows = "xyacde";
        chosen.extend(5, true, Some(4), &rows);
        assert_eq!(keys(&chosen), "de");
        assert_eq!(chosen.present(&["b".into(), "a".into()], &rows), ["a"]);
    }

    #[test]
    fn a_row_that_left_is_not_chosen_any_more() {
        let mut chosen = ChosenRows::default();
        let rows = "abcdefg.";
        chosen.one(1, &rows);
        chosen.toggle(2, &rows);
        chosen.see(&rows);
        assert!(!chosen.follow(&rows));
        // Another row that isn't loaded doesn't bring it back.
        assert!(chosen.follow(&"acdefg."));
        assert_eq!(keys(&chosen), "c");
        assert!(!chosen.follow(&rows));
        assert_eq!(keys(&chosen), "c");
        // It's still there when only its place isn't loaded any more.
        assert!(!chosen.follow(&"ab..efg."));
        assert!(!chosen.follow(&rows));
        assert_eq!(keys(&chosen), "c");
        // The same ones again change nothing, and the next range starts where it did.
        chosen.toggle(1, &rows);
        assert!(!chosen.set(["b", "c"].map(SharedString::from)));
        chosen.extend(3, false, None, &rows);
        assert_eq!(keys(&chosen), "bcd");
        // The application may choose one that was never loaded here.
        chosen.set(["h".into()]);
        assert!(!chosen.follow(&rows));
        assert_eq!(keys(&chosen), "h");
        assert!(chosen.follow(&"abcdefgx"));
        assert_eq!(keys(&chosen), "");
    }

    /// A key that was never loaded here has no place until it is, and then its row can leave.
    #[test]
    fn a_row_gets_its_place_when_it_is_loaded() {
        let mut chosen = ChosenRows::default();
        chosen.set(["c".into()]);
        for (rows, is_left) in [
            ("ab..", false),
            ("ab..", false),
            ("..cd", false),
            ("..xd", true),
        ] {
            assert_eq!(chosen.follow(&rows), is_left, "{rows}");
        }
    }

    #[test]
    fn a_row_that_left_does_not_come_back_with_a_range() {
        let rows = "abcdefg.";
        let mut chosen = ChosenRows::default();
        for ix in [1, 3, 5] {
            chosen.toggle(ix, &rows);
            chosen.see(&rows);
        }
        // `b` leaves, and then Ctrl+Shift adds a range from `f`.
        let rows = "acdefg.";
        assert!(chosen.follow(&rows));
        chosen.extend(5, true, Some(4), &rows);
        chosen.see(&rows);
        assert_eq!(keys(&chosen), "dfg");
        // The start of the range leaves, so the next one doesn't start there, also when it's back.
        assert!(chosen.follow(&"acdeg."));
        chosen.extend(5, false, None, &rows);
        assert_eq!(keys(&chosen), "g");
    }

    #[test]
    fn a_late_answer_does_not_count_when_rows_have_moved() {
        let rows = "ab...f";
        let answer = || ["c", "d", "e"].map(SharedString::from).to_vec();
        let mut chosen = ChosenRows::default();
        chosen.one(0, &rows);
        let missing = chosen.extend(5, false, Some(0), &rows).unwrap();
        assert!(!chosen.answer(missing.clone(), answer(), &"xab..f"));
        // A disabled one among them is left out.
        let answer = ["c", "D", "e"].map(SharedString::from).to_vec();
        assert!(chosen.answer(missing, answer, &"ab.D.f"));
        assert_eq!(keys(&chosen), "abcef");
    }

    #[test]
    fn a_range_waits_for_the_keys_of_rows_that_are_not_loaded() {
        let rows = "ab...fg";
        let mut chosen = ChosenRows::default();
        chosen.one(0, &rows);
        let missing = chosen.extend(6, false, Some(0), &rows).unwrap();
        assert_eq!(missing.rows, 2..5);
        assert_eq!(keys(&chosen), "ab");
        let answer = || ["c", "d", "e"].map(SharedString::from).to_vec();
        assert!(chosen.answer(missing.clone(), answer(), &rows));
        assert_eq!(keys(&chosen), "abcdefg");
        // The same answer doesn't count twice, nor after another choice.
        assert!(!chosen.answer(missing, answer(), &rows));
        let missing = chosen.all(&rows).unwrap();
        chosen.one(1, &rows);
        assert!(!chosen.answer(missing, answer(), &rows));
        assert_eq!(keys(&chosen), "b");
        // From the end, the rows after them are sure.
        chosen.one(6, &rows);
        chosen.extend(0, false, Some(6), &rows);
        assert_eq!(keys(&chosen), "fg");
        // The list has other rows by now.
        let missing = chosen.all(&rows).unwrap();
        assert!(!chosen.answer(missing, answer(), &"ab....fg"));
    }

    #[test]
    fn after_the_application_chose_a_range_starts_at_the_cursor() {
        let rows = "abcdef";
        let mut chosen = ChosenRows::default();
        chosen.set(["b", "d"].map(SharedString::from));
        chosen.extend(4, false, Some(3), &rows);
        assert_eq!(keys(&chosen), "de");
        // Without a chosen row there, Shift changes nothing.
        chosen.set(["b".into()]);
        chosen.extend(4, false, Some(3), &rows);
        assert_eq!(keys(&chosen), "e");
        // An empty list has nothing to choose.
        assert!(chosen.all(&"").is_none());
        chosen.extend(3, false, Some(3), &"a");
    }
}
