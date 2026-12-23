//! Lets a screen reader say new messages, once each and one after another. Text that comes in piece by
//! piece is said when it pauses or ends, and then only what's new.

use std::time::Duration;

use gpui::{A11ySubtreeBuilder, Context, SharedString, Task, accesskit::Live};
use gpui_base::push_announcement;

use super::{ItemText, MessageScrollerState};

/// How long a text has to stay the same before it's said.
const STILL: Duration = Duration::from_secs(1);
/// How long what's said stays in the accessibility tree. Then someone who reads through the window doesn't
/// find it again.
const SAID: Duration = Duration::from_secs(1);

/// A row that isn't finished.
struct OpenRow {
    id: u64,
    /// The text that has been said.
    said: SharedString,
    /// The text of the last frame.
    seen: SharedString,
}

#[derive(Default)]
pub(super) struct News {
    open: Vec<OpenRow>,
    /// Says the open rows when their texts have stood still.
    wait: Option<Task<()>>,
    /// What a screen reader is told now.
    told: Vec<(u64, SharedString)>,
    next: u64,
}

impl News {
    /// Rows came at the end.
    pub(super) fn expect(&mut self, ids: &[u64]) {
        self.open.extend(ids.iter().map(|id| OpenRow {
            id: *id,
            said: SharedString::default(),
            seen: SharedString::default(),
        }));
    }

    pub(super) fn clear(&mut self) {
        self.open.clear();
        self.wait = None;
    }

    /// The text of a row that isn't finished.
    pub(super) fn unfinished_text(&self, id: u64) -> Option<SharedString> {
        let row = self.open.iter().find(|row| row.id == id)?;
        Some(row.seen.clone()).filter(|text| !text.is_empty())
    }

    pub(super) fn nodes(&self) -> Vec<(u64, SharedString)> {
        self.told.clone()
    }
}

/// Adds what a screen reader is told to the tree.
pub(super) fn push(news: Vec<(u64, SharedString)>, builder: &mut A11ySubtreeBuilder) {
    for (id, text) in news {
        push_announcement(builder, ("news", id), &text, Live::Polite);
    }
}

/// The part of `text` that comes after `said`, or all of it if it's another text now.
fn unsaid<'a>(text: &'a str, said: &str) -> &'a str {
    text.strip_prefix(said).unwrap_or(text).trim()
}

impl MessageScrollerState {
    /// Looks at the open rows as they're drawn, and says them once their texts stand still.
    pub(super) fn follow_news(&mut self, text: Option<ItemText>, cx: &mut Context<Self>) {
        let Some(text) = text.filter(|_| self.has_reader) else {
            self.news.clear();
            return;
        };
        let mut moves = false;
        let rows = &self.rows;
        self.news.open.retain_mut(|row| {
            let Some(index) = rows.index_of(row.id) else {
                return false;
            };
            let now = text(index, cx);
            if row.seen != now {
                row.seen = now;
                moves = true;
            }
            true
        });
        if moves {
            self.news.wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STILL).await;
                this.update(cx, |this, cx| this.say_news(cx)).ok();
            }));
        }
    }

    fn say_news(&mut self, cx: &mut Context<Self>) {
        let last = self.rows.ids.last().copied();
        let first = self.news.next;
        let News {
            open, told, next, ..
        } = &mut self.news;
        open.retain_mut(|row| {
            let text = unsaid(&row.seen, &row.said);
            if !text.is_empty() {
                told.push((*next, SharedString::from(text.to_owned())));
                *next += 1;
            }
            row.said = row.seen.clone();
            // Only the last row can still grow.
            Some(row.id) == last
        });
        let end = self.news.next;
        if first == end {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAID).await;
            this.update(cx, |this, cx| {
                this.news.told.retain(|(id, _)| *id >= end);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_text_is_said() {
        assert_eq!(unsaid("Well, yes", "Well,"), "yes");
        assert_eq!(unsaid("Well,", "Well,"), "");
        assert_eq!(unsaid("Another", "Well,"), "Another");
        assert_eq!(unsaid(" Well ", ""), "Well");
    }
}
