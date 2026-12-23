use gpui::{Point, UniformListScrollHandle};

super::number! {
    /// How many rows stay in sight on either side of the highlighted one when a key moves it. The
    /// default is 2.
    ///
    /// They take at most a third of the list on each side, so a short list shows fewer. When it's
    /// off, the highlighted row can be the first or last one in sight.
    pub struct ContextRows(usize);
}

/// Where a row starts and ends in a list's content, in logical pixels.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct RowSpan {
    pub start: f64,
    pub end: f64,
}

/// The part of a list's content that's in sight, in logical pixels. The content includes the list's
/// padding.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct RowsView {
    pub top: f64,
    pub height: f64,
    pub content: f64,
}

impl ContextRows {
    const DEFAULT: usize = 2;

    /// Returns where the list has to be scrolled to for a row that a key chose. `before` and
    /// `after` are the rows on either side of it, the nearest one first.
    #[doc(hidden)]
    pub fn scroll_top(
        self,
        view: RowsView,
        chosen: RowSpan,
        before: impl IntoIterator<Item = RowSpan>,
        after: impl IntoIterator<Item = RowSpan>,
    ) -> f64 {
        let count = self.0.unwrap_or(Self::DEFAULT);
        // A third on each side leaves a third to move in.
        let room = view.height / 3.;
        let mut before = before.into_iter().peekable();
        let mut first = chosen;
        for _ in 0..count {
            let Some(row) = before.next_if(|row| chosen.start - row.start <= room) else {
                break;
            };
            first = row;
        }
        let mut after = after.into_iter().peekable();
        let mut last = chosen;
        for _ in 0..count {
            let Some(row) = after.next_if(|row| row.end - chosen.end <= room) else {
                break;
            };
            last = row;
        }

        // The list's own padding shows at both ends.
        let from = before.peek().map_or(0., |_| first.start);
        let to = after.peek().map_or(view.content, |_| last.end);
        let top = if from < view.top {
            from
        } else if to > view.top + view.height {
            to - view.height
        } else {
            view.top
        };
        // Beside a tall row there may be no space for the others.
        top.max(chosen.end - view.height).min(chosen.start)
    }

    /// Scrolls a list of `count` rows of one height for the row at `ix`. `laid_out` is how many rows
    /// the list had when it was last drawn. Returns `false` if it hasn't been drawn yet.
    #[doc(hidden)]
    pub fn scroll_uniform_list(
        self,
        list: &UniformListScrollHandle,
        laid_out: usize,
        ix: usize,
        count: usize,
    ) -> bool {
        let mut state = list.0.borrow_mut();
        let Some(size) = state.last_item_size.filter(|_| !state.y_flipped) else {
            return false;
        };
        let row_height = f64::from(size.contents.height) / laid_out as f64;
        if ix >= count || !(row_height.is_finite() && row_height > 0.) {
            return false;
        }
        // The rows are inside the list's padding, and the offset doesn't count it.
        let height = f64::from(state.base_handle.bounds().size.height);
        let padding = (height - f64::from(size.item.height)).max(0.) / 2.;

        let row = |ix: usize| RowSpan {
            start: padding + row_height * ix as f64,
            end: padding + row_height * (ix + 1) as f64,
        };
        let offset = state.base_handle.offset();
        let top = self.scroll_top(
            RowsView {
                top: -f64::from(offset.y),
                height,
                content: row_height * count as f64 + 2. * padding,
            },
            row(ix),
            (0..ix).rev().map(row),
            (ix + 1..count).map(row),
        );
        state.deferred_scroll_to_item = None;
        state.base_handle.set_offset(Point {
            x: offset.x,
            y: (-top).into(),
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::{Setting, paths};
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct File {
        #[serde(default)]
        context_rows: Option<usize>,
        list: List,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct List {
        #[serde(default)]
        top: f64,
        height: f64,
        content: f64,
        rows: Vec<Row>,
    }

    #[derive(Clone, Copy, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Row {
        y: f64,
        height: f64,
    }

    #[derive(Deserialize)]
    struct Step {
        select: usize,
    }

    #[test]
    fn paths() {
        paths::play(
            "context-rows",
            |file: File| file,
            |file, step: Step| {
                let rows = file.context_rows.map_or(true.into(), Setting::from);
                let rows: ContextRows = rows.resolve(Setting::Inherit).unwrap();
                let list = &mut file.list;
                let spans: Vec<RowSpan> = list
                    .rows
                    .iter()
                    .map(|row| RowSpan {
                        start: row.y,
                        end: row.y + row.height,
                    })
                    .collect();
                let view = RowsView {
                    top: list.top,
                    height: list.height,
                    content: list.content,
                };
                let (before, rest) = spans.split_at(step.select);
                list.top = rows.scroll_top(
                    view,
                    rest[0],
                    before.iter().rev().copied(),
                    rest[1..].iter().copied(),
                );
                json!({ "top": list.top })
            },
        );
    }
}
