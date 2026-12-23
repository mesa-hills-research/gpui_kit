//! A minimal Markdown viewer for debugging table rendering.
//!
//! Cycle between the three table layouts:
//! - wrap (default): Columns shrink to fit the frame and cells wrap.
//! - adaptive (`overflow-x: scroll` on `style.table`): Columns fit their
//!   contents. As the frame narrows, cells wrap until the columns reach their
//!   minimum width. The table then scrolls horizontally.
//! - nowrap (adaptive with `white-space: nowrap` on `style.table_cell`): Cells
//!   stay on one line and the table scrolls as soon as the content overflows.
//!
//! Edit `src/report.md` to change the Markdown source.
//!
//! Run: `cargo run -p markdown_table`

use sitka_gpui::assets::Assets;
use sitka_gpui::component::{
    button::Button,
    text::{TextView, TextViewStyle},
    *,
};
use sitka_gpui::*;

const SOURCE: &str = include_str!("report.md");

/// Set `MD_FILE=<path>` to try a file other than the bundled `report.md`
/// without recompiling.
fn source() -> SharedString {
    match std::env::var("MD_FILE") {
        Ok(path) => std::fs::read_to_string(&path)
            .unwrap_or_else(|err| format!("Failed to read `{path}`: {err}"))
            .into(),
        Err(_) => SOURCE.into(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum TableMode {
    Wrap,
    Adaptive,
    Nowrap,
}

impl TableMode {
    /// `TABLE_MODE=wrap|adaptive|nowrap` picks the initial mode.
    fn initial() -> Self {
        match std::env::var("TABLE_MODE").as_deref() {
            Ok("wrap") => Self::Wrap,
            Ok("nowrap") => Self::Nowrap,
            _ => Self::Adaptive,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Wrap => Self::Adaptive,
            Self::Adaptive => Self::Nowrap,
            Self::Nowrap => Self::Wrap,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Wrap => "Table: wrap",
            Self::Adaptive => "Table: scroll (adaptive)",
            Self::Nowrap => "Table: scroll (nowrap)",
        }
    }

    fn style(self) -> TextViewStyle {
        if self == Self::Wrap {
            return TextViewStyle::default();
        }

        let mut table = StyleRefinement::default();
        table.overflow.x = Some(Overflow::Scroll);
        let style = TextViewStyle::default().table(table);

        if self == Self::Nowrap {
            let mut cell = StyleRefinement::default();
            cell.text.white_space = Some(WhiteSpace::Nowrap);
            style.table_cell(cell)
        } else {
            style
        }
    }
}

struct Example {
    mode: TableMode,
}

impl Render for Example {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new("toggle")
                            .label(self.mode.label())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mode = this.mode.next();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                TextView::markdown("report", source())
                    .style(self.mode.style())
                    .p_4()
                    .scrollable(true)
                    .selectable(true),
            )
    }
}

fn main() {
    let app = sitka_gpui::application().with_assets(Assets);

    app.run(move |cx| {
        // This must be called before using any GPUI Component features.
        sitka_gpui::init(cx);

        // `WIN_W=<px>` overrides the window width, to check how the table
        // adapts at different frame widths.
        let width = std::env::var("WIN_W")
            .ok()
            .and_then(|w| w.parse().ok())
            .unwrap_or(900.);
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(width), px(700.)), cx)),
            ..Default::default()
        };

        sitka_gpui::open_window(window_options, cx, |_, cx| {
            cx.new(|_| Example {
                mode: TableMode::initial(),
            })
        })
        .expect("Failed to open window");
    });
}
