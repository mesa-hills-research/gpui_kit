//! Choosing several rows of a list or a table by mouse and by key.

use std::{mem, ops::Range};

use gpui::{App, Context, Keystroke, Modifiers, SharedString, Task, Window};

use super::chosen_rows::{ChosenRows, Missing, Rows};

/// What a view keeps while several of its rows can be chosen.
pub(crate) struct Choosing {
    chosen: ChosenRows,
    /// The key of the row that the keys are at, to find it again when others come or go.
    cursor_key: Option<SharedString>,
    /// How many rows there were when a key chose the current one before it was loaded.
    awaits_cursor: Option<usize>,
    /// Whether the application chose other rows since the last frame. The keys go on from one of them.
    finds_chosen: bool,
    load_keys: Task<()>,
}

impl Default for Choosing {
    fn default() -> Self {
        Self {
            chosen: ChosenRows::default(),
            cursor_key: None,
            awaits_cursor: None,
            finds_chosen: false,
            load_keys: Task::ready(()),
        }
    }
}

impl Choosing {
    pub(crate) fn is_chosen(&self, key: &SharedString) -> bool {
        self.chosen.contains(key)
    }

    /// The view moved its cursor to another row.
    pub(crate) fn cursor_moved(&mut self) {
        self.cursor_key = None;
        self.finds_chosen = false;
    }
}

/// Whether a key does something in a list with these modifiers. Shift and Ctrl choose several rows.
pub(crate) fn takes_modifiers(modifiers: Modifiers, multiple: bool) -> bool {
    let others = Modifiers {
        shift: false,
        ..modifiers
    };
    let is_choice = others == Modifiers::default() || others == Modifiers::secondary_key();
    !modifiers.modified() || multiple && is_choice
}

/// A view where several rows can be chosen. Rows are counted without the labels between them. The cursor is
/// the row that the keys are at.
pub(crate) trait ChoosesRows: Sized + 'static {
    type Rows<'a>: Rows
    where
        Self: 'a;

    fn rows<'a>(&'a self, cx: &'a App) -> Self::Rows<'a>;

    /// `None` while only one row can be chosen.
    fn choosing(&self) -> Option<&Choosing>;

    fn choosing_mut(&mut self) -> &mut Option<Choosing>;

    fn cursor(&self, cx: &App) -> Option<usize>;

    /// Moves the cursor for the person, and leaves the view where it's scrolled to.
    fn move_cursor(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>);

    /// Puts the cursor at another row without the person, because the row has another place now or the
    /// application chose others.
    fn follow_cursor(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>);

    /// Scrolls to the cursor, which may be out of sight.
    fn reveal_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// Tells the application which rows are chosen.
    fn tell_chosen(&mut self, keys: &[SharedString], window: &mut Window, cx: &mut Context<Self>);

    /// Asks the application for the keys of rows that aren't loaded.
    fn ask_keys(
        &mut self,
        rows: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<Vec<SharedString>>>;

    /// Lets several rows be chosen, or only one.
    fn choose_several(&mut self, multiple: bool, cx: &mut Context<Self>) {
        if self.choosing().is_some() != multiple {
            *self.choosing_mut() = multiple.then(Choosing::default);
            cx.notify();
        }
    }

    /// The keys of the chosen rows, without those of rows that are gone.
    fn present_keys(&self, cx: &App) -> Vec<SharedString> {
        let Some(Choosing { chosen, .. }) = self.choosing() else {
            return Vec::new();
        };
        chosen.present(chosen.keys(), &self.rows(cx))
    }

    /// The application chose these.
    fn choose_keys(&mut self, keys: Vec<SharedString>, cx: &mut Context<Self>) {
        if let Some(choosing) = self.choosing_mut()
            && choosing.chosen.set(keys)
        {
            choosing.awaits_cursor = None;
            choosing.finds_chosen = true;
            cx.notify();
        }
    }

    /// Changes the choice, tells the application, and asks for the keys of rows that aren't loaded.
    fn change_choice(
        &mut self,
        change: impl FnOnce(&mut ChosenRows, &Self::Rows<'_>) -> Option<Missing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut choosing) = self.choosing_mut().take() else {
            return;
        };
        let rows = self.rows(cx);
        choosing.chosen.follow(&rows);
        let missing = change(&mut choosing.chosen, &rows);
        choosing.chosen.see(&rows);
        drop(rows);
        choosing.awaits_cursor = None;
        *self.choosing_mut() = Some(choosing);
        self.report_choice(window, cx);

        let Some(missing) = missing else {
            return;
        };
        let Some(keys) = self.ask_keys(missing.rows.clone(), window, cx) else {
            return;
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let keys = keys.await;
            _ = this.update_in(cx, |this, window, cx| {
                let Some(mut choosing) = this.choosing_mut().take() else {
                    return;
                };
                let rows = this.rows(cx);
                choosing.chosen.follow(&rows);
                let counts = choosing.chosen.answer(missing, keys, &rows);
                choosing.chosen.see(&rows);
                drop(rows);
                *this.choosing_mut() = Some(choosing);
                if counts {
                    this.report_choice(window, cx);
                }
            });
        });
        if let Some(choosing) = self.choosing_mut() {
            choosing.load_keys = task;
        }
    }

    fn report_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.present_keys(cx);
        self.tell_chosen(&keys, window, cx);
        cx.notify();
    }

    /// Goes to a row and chooses what a key or a press with these modifiers does.
    fn choose_row(
        &mut self,
        row: usize,
        modifiers: Modifiers,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.cursor(cx);
        self.move_cursor(row, window, cx);
        let adds = modifiers.secondary();
        self.change_choice(
            |chosen, rows| {
                if modifiers.shift {
                    return chosen.extend(row, adds, from, rows);
                }
                match adds {
                    false => chosen.one(row, rows),
                    // Ctrl and an arrow only moves.
                    true if by_key => {}
                    true => chosen.toggle(row, rows),
                }
                None
            },
            window,
            cx,
        );
        let waits = modifiers == Modifiers::default() && self.rows(cx).key(row).is_none();
        let count = self.rows(cx).len();
        if let Some(choosing) = self.choosing_mut() {
            choosing.awaits_cursor = waits.then_some(count);
        }
    }

    /// The keys that are there only when several rows can be chosen. Returns whether this is one.
    fn on_choice_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        if self.choosing().is_none() || !takes_modifiers(modifiers, true) {
            return false;
        }
        match keystroke.key.as_str() {
            "space" => {
                let Some(row) = self.cursor(cx).filter(|row| self.rows(cx).is_enabled(*row)) else {
                    return false;
                };
                let adds = modifiers.secondary();
                self.change_choice(
                    |chosen, rows| {
                        if modifiers.shift {
                            return chosen.extend(row, adds, Some(row), rows);
                        }
                        chosen.toggle(row, rows);
                        None
                    },
                    window,
                    cx,
                );
                self.reveal_cursor(window, cx);
            }
            "a" if modifiers == Modifiers::secondary_key() => {
                self.change_choice(|chosen, rows| chosen.all(rows), window, cx)
            }
            _ => return false,
        }
        true
    }

    /// Leaves no row chosen, and tells the application if some were.
    fn choose_none(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.present_keys(cx).is_empty() {
            let none = |chosen: &mut ChosenRows, _: &Self::Rows<'_>| {
                chosen.none();
                None
            };
            self.change_choice(none, window, cx);
        }
    }

    /// Escape goes back from several chosen rows to the one with the cursor. Returns whether it did.
    fn choose_cursor_alone(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(row) = self.cursor(cx).filter(|row| self.rows(cx).is_enabled(*row)) else {
            return false;
        };
        if self.present_keys(cx).len() < 2 {
            return false;
        }
        let one = |chosen: &mut ChosenRows, rows: &Self::Rows<'_>| {
            chosen.one(row, rows);
            None
        };
        self.change_choice(one, window, cx);
        self.reveal_cursor(window, cx);
        true
    }

    /// Keeps the choice and the cursor at their rows when others come or go. Call it when the view renders.
    fn follow_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut choosing) = self.choosing_mut().take() else {
            return;
        };
        let rows = self.rows(cx);
        let has_left = choosing.chosen.follow(&rows);
        let cursor = self.cursor(cx);
        let key = cursor.and_then(|row| rows.key(row));

        let is_chosen = key.as_ref().is_some_and(|key| choosing.is_chosen(key));
        let first = choosing.chosen.keys().first();
        let wanted = mem::take(&mut choosing.finds_chosen) && !is_chosen;
        let find =
            |key: &SharedString| (0..rows.len()).find(|row| rows.key(*row).as_ref() == Some(key));
        let goes_to = first.filter(|_| wanted).and_then(find);

        // The row at that place is another one once some came or went.
        choosing.awaits_cursor = choosing.awaits_cursor.filter(|count| *count == rows.len());
        let is_here = cursor.is_some_and(|row| rows.is_enabled(row)) && key.is_some();
        let arrived = cursor.filter(|_| is_here && choosing.awaits_cursor.is_some());
        if arrived.is_some() {
            choosing.awaits_cursor = None;
        }

        let moved = choosing
            .cursor_key
            .as_ref()
            .filter(|_| key != choosing.cursor_key);
        let moved = moved.filter(|_| cursor.is_some()).and_then(find);
        // When it's gone, the keys go on from the one that took its place.
        match goes_to {
            Some(row) => choosing.cursor_key = rows.key(row),
            None if moved.is_none() => choosing.cursor_key = key,
            None => {}
        }
        drop(rows);
        *self.choosing_mut() = Some(choosing);

        if has_left {
            cx.defer_in(window, |this, window, cx| this.report_choice(window, cx));
        }
        if let Some(row) = arrived {
            cx.defer_in(window, move |this, window, cx| {
                this.choose_row(row, Modifiers::default(), true, window, cx)
            });
        }
        if let Some(row) = goes_to.or(moved) {
            self.follow_cursor(row, window, cx);
        }
    }
}
