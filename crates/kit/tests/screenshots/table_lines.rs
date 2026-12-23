//! The lines and rows of a DataTable at different scales and font sizes.
use super::*;
use sitka_gpui::component::table::{Column, ColumnFixed, DataTable, TableDelegate, TableState};

struct Files;

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        3
    }
    fn rows_count(&self, _: &App) -> usize {
        3
    }
    fn column(&self, ix: usize, _: &App) -> Column {
        let column = Column::new(format!("column-{ix}"), ["Name", "Kind", "Size"][ix]);
        match ix {
            0 => column.width(px(100.)).fixed(ColumnFixed::Left),
            _ => column.width(px(90.)),
        }
    }
    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        [
            ["Report", "Text", "12 KB"],
            ["Photo", "Image", "3 MB"],
            ["Song", "Audio", "8 MB"],
        ][row][col]
    }
}

struct Page(Entity<TableState<Files>>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(DataTable::new(&self.0))
    }
}

/// The line beside the columns that stay is one pixel wide on every screen.
#[test]
fn the_line_beside_the_fixed_columns_is_a_whole_pixel() {
    for scale in [1., 2., 3.] {
        let mut app = app(ThemeMode::Light);
        let window = open(&mut app, (320., 200.), scale, |window, cx| {
            Page(cx.new(|cx| TableState::new(Files, window, cx)))
        });
        app.capture(window).unwrap();
        let screenshot = app.capture(window).unwrap();
        let line = app.update(|cx| rgb(cx.theme().border));
        // The page's padding, the table's border, and the first column. Below that, the header, and
        // the middle of the first row.
        let edge = 16. + 1. + 100.;
        for y in [16. + 1. + 8., 16. + 1. + 32. + 8.] {
            let is_line = |x: &u32| {
                let y = (y * scale) as u32;
                let [r, g, b, _] = screenshot.image.get_pixel(*x, y).0;
                [r, g, b] == line
            };
            let near = ((edge - 4.) * scale) as u32..((edge + 4.) * scale) as u32;
            let width = near.filter(is_line).count();
            assert_eq!(width, scale as usize, "at {scale}x and {y} px");
        }
    }
}

/// The rows grow with the font, so the text isn't cut off.
#[test]
fn table_rows_grow_with_the_font() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| Theme::update(cx, |theme| theme.font_size = px(24.)));
    let window = open(&mut app, (420., 260.), SCALE, |window, cx| {
        Page(cx.new(|cx| TableState::new(Files, window, cx)))
    });
    app.capture(window).unwrap();
    goldens().assert("table-large-font", &app.capture(window).unwrap());
}
