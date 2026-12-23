//! A DataTable where several rows can be chosen.
use super::*;
use sitka_gpui::component::table::{Column, ColumnFixed, DataTable, TableDelegate, TableState};

struct Files {
    has_fixed: bool,
}

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        2
    }
    fn rows_count(&self, _: &App) -> usize {
        5
    }
    fn column(&self, ix: usize, _: &App) -> Column {
        let column = Column::new(["name", "size"][ix], ["Name", "Size"][ix]).width(px(100.));
        match (ix, self.has_fixed) {
            (0, true) => column.fixed(ColumnFixed::Left),
            _ => column,
        }
    }
    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        match col {
            0 => format!("File {}", row + 1),
            _ => format!("{} KB", 12 * (row + 1)),
        }
    }
    fn row_key(&self, row: usize, _: &App) -> Option<SharedString> {
        Some(row.to_string().into())
    }
    fn is_row_enabled(&self, row: usize, _: &App) -> bool {
        row != 4
    }
}

struct Folders([Entity<TableState<Files>>; 2]);

impl Render for Folders {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tables = self.0.each_ref();
        page(cx).children(tables.map(|table| {
            let table = DataTable::new(table).checkboxes(true);
            div().h(px(210.)).flex_none().child(table)
        }))
    }
}

/// The chosen rows are checked and filled, and the one that the keys are at has an outline. The second
/// table has a fixed column.
#[test]
fn chosen_rows_are_checked() {
    for (mode, name) in [
        (ThemeMode::Light, "table-choice"),
        (ThemeMode::Dark, "table-choice-dark"),
    ] {
        let mut app = app(mode);
        app.update(|cx| cx.set_reduce_motion(true));
        let window = open(&mut app, (300., 470.), SCALE, |window, cx| {
            Folders([false, true].map(|has_fixed| {
                let table =
                    cx.new(|cx| TableState::new(Files { has_fixed }, window, cx).multiple(true));
                table.update(cx, |table, cx| {
                    table.set_chosen_keys(["1", "2", "4"], cx);
                    table.set_selected_row(3, cx);
                });
                table
            }))
        });
        app.capture(window).unwrap();
        act(&mut app, window, |window, cx| {
            // The mark of the keys shows in the table that has the focus.
            window.press("tab", cx);
        });
        app.run_until_parked();
        goldens().assert(name, &app.capture(window).unwrap());
    }
}
