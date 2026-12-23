use std::rc::Rc;

use gpui::{App, Pixels, Size};

use crate::{IndexPath, list::page_from};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowEntry {
    Entry(IndexPath),
    SectionHeader(usize),
    SectionFooter(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct MeasuredEntrySize {
    pub(crate) item_size: Size<Pixels>,
    pub(crate) section_header_size: Size<Pixels>,
    pub(crate) section_footer_size: Size<Pixels>,
}

impl RowEntry {
    #[inline]
    #[allow(unused)]
    pub(crate) fn is_section_header(&self) -> bool {
        matches!(self, RowEntry::SectionHeader(_))
    }

    pub(crate) fn eq_index_path(&self, path: &IndexPath) -> bool {
        match self {
            RowEntry::Entry(index_path) => index_path == path,
            RowEntry::SectionHeader(_) | RowEntry::SectionFooter(_) => false,
        }
    }

    #[allow(unused)]
    pub(crate) fn index(&self) -> IndexPath {
        match self {
            RowEntry::Entry(index_path) => *index_path,
            RowEntry::SectionHeader(ix) => IndexPath::default().section(*ix),
            RowEntry::SectionFooter(ix) => IndexPath::default().section(*ix),
        }
    }

    #[inline]
    #[allow(unused)]
    pub(crate) fn is_section_footer(&self) -> bool {
        matches!(self, RowEntry::SectionFooter(_))
    }

    #[inline]
    pub(crate) fn is_entry(&self) -> bool {
        matches!(self, RowEntry::Entry(_))
    }

    #[inline]
    #[allow(unused)]
    pub(crate) fn section_ix(&self) -> Option<usize> {
        match self {
            RowEntry::SectionHeader(ix) | RowEntry::SectionFooter(ix) => Some(*ix),
            _ => None,
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct RowsCache {
    /// Only have section's that have rows.
    pub(crate) entities: Rc<Vec<RowEntry>>,
    pub(crate) items_count: usize,
    /// The sections, the item is number of rows in each section.
    pub(crate) sections: Rc<Vec<usize>>,
    pub(crate) entries_sizes: Rc<Vec<Size<Pixels>>>,
    measured_size: MeasuredEntrySize,
}

impl RowsCache {
    pub(crate) fn get(&self, flatten_ix: usize) -> Option<RowEntry> {
        self.entities.get(flatten_ix).cloned()
    }

    /// Returns the number of flattened rows (Includes header, item, footer).
    pub(crate) fn len(&self) -> usize {
        self.entities.len()
    }

    /// Return the number of items in the cache.
    pub(crate) fn items_count(&self) -> usize {
        self.items_count
    }

    /// Returns the index of the  Entry with given path in the flattened rows.
    pub(crate) fn position_of(&self, path: &IndexPath) -> Option<usize> {
        self.entities
            .iter()
            .position(|p| p.is_entry() && p.eq_index_path(path))
    }

    /// Returns the flattened position of the first item row, skipping section
    /// headers and footers.
    pub(crate) fn first_entry_position(&self) -> Option<usize> {
        self.entities.iter().position(RowEntry::is_entry)
    }

    /// Returns the nearest enabled row before `path`, going around to the last one. Without a
    /// current row that's the last enabled one, and without an enabled row it's `None`.
    pub(crate) fn prev(
        &self,
        path: Option<IndexPath>,
        is_enabled: impl Fn(IndexPath) -> bool,
    ) -> Option<IndexPath> {
        let end = path
            .and_then(|path| self.position_of(&path))
            .unwrap_or(self.entities.len());
        let (before, rest) = self.entities.split_at(end);
        before
            .iter()
            .rev()
            .chain(rest.iter().rev())
            .filter(|entry| entry.is_entry())
            .map(RowEntry::index)
            .find(|path| is_enabled(*path))
    }

    /// Returns the nearest enabled row after `path`, going around to the first one. Without a
    /// current row that's the first enabled one, and without an enabled row it's `None`.
    pub(crate) fn next(
        &self,
        path: Option<IndexPath>,
        is_enabled: impl Fn(IndexPath) -> bool,
    ) -> Option<IndexPath> {
        let start = path
            .and_then(|path| self.position_of(&path))
            .map_or(0, |position| position + 1);
        let (rest, after) = self.entities.split_at(start);
        after
            .iter()
            .chain(rest)
            .filter(|entry| entry.is_entry())
            .map(RowEntry::index)
            .find(|path| is_enabled(*path))
    }

    /// Returns the enabled row that Page Down or Page Up goes to from `path`, in a list of `height`. See
    /// [`page_from`]. Without a current row, it's counted from the first one.
    pub(crate) fn page(
        &self,
        path: Option<IndexPath>,
        is_down: bool,
        height: Pixels,
        is_enabled: impl Fn(IndexPath) -> bool,
    ) -> Option<IndexPath> {
        let from = path.and_then(|path| self.position_of(&path));
        let from = from.or_else(|| self.first_entry_position())?;
        let path = |line: usize| self.get(line).filter(RowEntry::is_entry);
        let line = page_from(
            from,
            is_down,
            height,
            &self.entries_sizes,
            |line| path(line).is_some(),
            |line| path(line).is_some_and(|entry| is_enabled(entry.index())),
        )?;
        path(line).map(|entry| entry.index())
    }

    pub(crate) fn prepare_if_needed<F>(
        &mut self,
        sections_count: usize,
        measured_size: MeasuredEntrySize,
        cx: &App,
        rows_count_f: F,
    ) where
        F: Fn(usize, &App) -> usize,
    {
        let mut new_sections = vec![];
        for section_ix in 0..sections_count {
            new_sections.push(rows_count_f(section_ix, cx));
        }

        let need_update = new_sections != *self.sections || self.measured_size != measured_size;

        if !need_update {
            return;
        }

        let mut entries_sizes = vec![];
        let mut total_items_count = 0;
        self.measured_size = measured_size;
        self.sections = Rc::new(new_sections);
        self.entities = Rc::new(
            self.sections
                .iter()
                .enumerate()
                .flat_map(|(section, items_count)| {
                    total_items_count += items_count;
                    let mut children = vec![];
                    if *items_count == 0 {
                        return children;
                    }

                    children.push(RowEntry::SectionHeader(section));
                    entries_sizes.push(measured_size.section_header_size);
                    for row in 0..*items_count {
                        children.push(RowEntry::Entry(IndexPath {
                            section,
                            row,
                            ..Default::default()
                        }));
                        entries_sizes.push(measured_size.item_size);
                    }
                    children.push(RowEntry::SectionFooter(section));
                    entries_sizes.push(measured_size.section_footer_size);
                    children
                })
                .collect(),
        );
        self.entries_sizes = Rc::new(entries_sizes);
        self.items_count = total_items_count;
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use gpui::{px, size};

    use crate::{
        IndexPath,
        list::cache::{RowEntry, RowsCache},
    };

    fn build_entities(sections: &[usize]) -> Vec<RowEntry> {
        sections
            .iter()
            .enumerate()
            .flat_map(|(section, items_count)| {
                let mut children = vec![];
                if *items_count == 0 {
                    return children;
                }

                children.push(RowEntry::SectionHeader(section));
                for row in 0..*items_count {
                    children.push(RowEntry::Entry(IndexPath {
                        section,
                        row,
                        ..Default::default()
                    }));
                }
                children.push(RowEntry::SectionFooter(section));
                children
            })
            .collect()
    }

    #[test]
    fn first_entry_position_skips_section_headers() {
        let mut row_cache = RowsCache::default();
        row_cache.entities = Rc::new(build_entities(&[2]));

        assert_eq!(row_cache.first_entry_position(), Some(1));
    }

    #[test]
    fn test_prev_next() {
        let mut row_cache = RowsCache::default();
        // section 0
        //  row 0
        //  row 1
        // section 1
        //  row 0
        //  row 1
        //  row 2
        //  row 3
        // section 2
        //  row 0
        //  row 1
        //  row 2
        row_cache.sections = Rc::new(vec![2, 4, 3]);
        row_cache.entities = Rc::new(build_entities(&[2, 4, 3]));

        assert_eq!(
            row_cache.next(Some(IndexPath::new(0).section(0)), |_| true),
            Some(IndexPath::new(1).section(0))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(1).section(0)), |_| true),
            Some(IndexPath::new(0).section(1))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(0).section(1)), |_| true),
            Some(IndexPath::new(1).section(1))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(3).section(1)), |_| true),
            Some(IndexPath::new(0).section(2))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(0).section(2)), |_| true),
            Some(IndexPath::new(1).section(2))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(1).section(2)), |_| true),
            Some(IndexPath::new(2).section(2))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(2).section(2)), |_| true),
            Some(IndexPath::new(0).section(0))
        );

        assert_eq!(
            row_cache.prev(Some(IndexPath::new(0).section(0)), |_| true),
            Some(IndexPath::new(2).section(2))
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(1).section(0)), |_| true),
            Some(IndexPath::new(0).section(0))
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(0).section(1)), |_| true),
            Some(IndexPath::new(1).section(0))
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(1).section(1)), |_| true),
            Some(IndexPath::new(0).section(1))
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(3).section(1)), |_| true),
            Some(IndexPath::new(2).section(1))
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(0).section(2)), |_| true),
            Some(IndexPath::new(3).section(1))
        );
    }

    #[test]
    fn test_prev_next_with_empty_sections() {
        let mut row_cache = RowsCache::default();
        // Sections 1 and 3 are empty. Navigation should skip both.
        row_cache.sections = Rc::new(vec![2, 0, 3, 0, 1]);
        row_cache.entities = Rc::new(build_entities(&[2, 0, 3, 0, 1]));

        // Move forward through the nonempty sections.
        assert_eq!(
            row_cache.next(Some(IndexPath::new(0).section(0)), |_| true),
            Some(IndexPath::new(1).section(0))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(1).section(0)), |_| true),
            Some(IndexPath::new(0).section(2)) // Skip section 1 (empty)
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(0).section(2)), |_| true),
            Some(IndexPath::new(1).section(2))
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(2).section(2)), |_| true),
            Some(IndexPath::new(0).section(4)) // Skip section 3 (empty)
        );
        assert_eq!(
            row_cache.next(Some(IndexPath::new(0).section(4)), |_| true),
            Some(IndexPath::new(0).section(0)) // Wrap around to first item
        );

        // Move backward through the nonempty sections.
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(0).section(0)), |_| true),
            Some(IndexPath::new(0).section(4)) // Wrap around to last item, skip empty sections
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(0).section(2)), |_| true),
            Some(IndexPath::new(1).section(0)) // Skip section 1 (empty)
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(0).section(4)), |_| true),
            Some(IndexPath::new(2).section(2)) // Skip section 3 (empty)
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(1).section(2)), |_| true),
            Some(IndexPath::new(0).section(2))
        );
        assert_eq!(
            row_cache.prev(Some(IndexPath::new(2).section(2)), |_| true),
            Some(IndexPath::new(1).section(2))
        );
    }
    #[test]
    fn a_page_keeps_one_row_in_sight() {
        let row = |section, row| IndexPath::new(row).section(section);
        let mut rows = RowsCache::default();
        rows.entities = Rc::new(build_entities(&[4, 20]));
        let height = |entry: &RowEntry| match entry {
            RowEntry::Entry(_) => size(px(0.), px(20.)),
            RowEntry::SectionHeader(_) => size(px(0.), px(30.)),
            RowEntry::SectionFooter(_) => size(px(0.), px(0.)),
        };
        rows.entries_sizes = Rc::new(rows.entities.iter().map(height).collect());
        let page = |path, is_down| rows.page(path, is_down, px(100.), |_| true);

        // Five rows fit, so the fifth from here is the last one that still leaves the first in sight.
        assert_eq!(page(Some(row(1, 3)), true), Some(row(1, 7)));
        assert_eq!(page(Some(row(1, 7)), false), Some(row(1, 3)));
        // A label takes its room.
        assert_eq!(page(Some(row(0, 2)), true), Some(row(1, 0)));
        assert_eq!(page(Some(row(1, 1)), false), Some(row(0, 3)));
        // It stops at both ends.
        assert_eq!(page(Some(row(1, 18)), true), Some(row(1, 19)));
        assert_eq!(page(Some(row(1, 19)), true), Some(row(1, 19)));
        assert_eq!(page(Some(row(0, 1)), false), Some(row(0, 0)));
        // Without a current row, it's counted from the first.
        assert_eq!(page(None, true), page(Some(row(0, 0)), true));
        assert_eq!(page(None, false), Some(row(0, 0)));
        // In a list shorter than its rows, it still goes on.
        let short = |is_down| rows.page(Some(row(1, 3)), is_down, px(10.), |_| true);
        assert_eq!(
            (short(true), short(false)),
            (Some(row(1, 4)), Some(row(1, 2)))
        );

        // A disabled row is passed over, in the same direction first.
        let odd = |path: IndexPath| path.row % 2 == 1;
        let page = |path, is_down| rows.page(Some(path), is_down, px(100.), odd);
        assert_eq!(page(row(1, 4), true), Some(row(1, 9)));
        assert_eq!(page(row(1, 10), false), Some(row(1, 5)));
        let first = |path: IndexPath| path == row(0, 0);
        assert_eq!(
            rows.page(Some(row(0, 0)), true, px(100.), first),
            Some(row(0, 0))
        );
        assert_eq!(rows.page(None, true, px(100.), |_| false), None);
        assert_eq!(
            RowsCache::default().page(None, true, px(100.), |_| true),
            None
        );
    }

    #[test]
    fn prev_and_next_pass_over_disabled_rows() {
        let row = |section, row| IndexPath::new(row).section(section);
        let mut row_cache = RowsCache::default();
        row_cache.entities = Rc::new(build_entities(&[2, 2]));

        let enabled = |path| path == row(0, 1) || path == row(1, 1);
        assert_eq!(row_cache.next(None, enabled), Some(row(0, 1)));
        assert_eq!(row_cache.next(Some(row(0, 1)), enabled), Some(row(1, 1)));
        assert_eq!(row_cache.next(Some(row(1, 1)), enabled), Some(row(0, 1)));
        assert_eq!(row_cache.prev(None, enabled), Some(row(1, 1)));
        assert_eq!(row_cache.prev(Some(row(1, 1)), enabled), Some(row(0, 1)));
        assert_eq!(row_cache.prev(Some(row(0, 1)), enabled), Some(row(1, 1)));

        // The only enabled row stays the current one.
        let one = |path| path == row(1, 0);
        assert_eq!(row_cache.next(Some(row(1, 0)), one), Some(row(1, 0)));
        assert_eq!(row_cache.prev(Some(row(1, 0)), one), Some(row(1, 0)));
        assert_eq!(row_cache.next(Some(row(1, 0)), |_| false), None);
        assert_eq!(row_cache.prev(None, |_| false), None);
    }
}
