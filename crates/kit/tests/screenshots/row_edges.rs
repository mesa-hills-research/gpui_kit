//! The background of a selected or highlighted row is as far from the left edge of its list as from the
//! right one, with the border counted. A scrollbar lies over the rows and changes nothing.
use super::*;
use sitka_gpui::component::Side;
use sitka_gpui::component::{
    combobox::{Combobox, ComboboxState},
    command::{Command, CommandItem, CommandState},
    select::{SearchableVec, Select, SelectState},
    sidebar::{Sidebar, SidebarMenu, SidebarMenuItem},
    table::{Column, DataTable, TableDelegate, TableState},
    tree::{Tree, TreeItem, TreeState},
};

const WIDTH: f32 = 220.;

struct Numbers(usize);

impl ListDelegate for Numbers {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.0
    }
    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        Some(ListItem::new(ix.row).child(format!("Row {}", ix.row)))
    }
    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

impl TableDelegate for Numbers {
    fn columns_count(&self, _: &App) -> usize {
        1
    }
    fn rows_count(&self, _: &App) -> usize {
        self.0
    }
    fn column(&self, _: usize, _: &App) -> Column {
        Column::new("name", "Name").width(px(100.))
    }
    fn render_td(
        &mut self,
        row: usize,
        _: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        format!("Row {row}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    List,
    PaddedList,
    Select,
    Combobox,
    Command,
    Menu,
    Tree,
    LeftSidebar,
    RightSidebar,
    CollapsedSidebar,
    Table,
}

const KINDS: [Kind; 11] = [
    Kind::List,
    Kind::PaddedList,
    Kind::Select,
    Kind::Combobox,
    Kind::Command,
    Kind::Menu,
    Kind::Tree,
    Kind::LeftSidebar,
    Kind::RightSidebar,
    Kind::CollapsedSidebar,
    Kind::Table,
];

impl Kind {
    fn width(self) -> f32 {
        if self == Kind::CollapsedSidebar {
            48.
        } else {
            WIDTH
        }
    }
}

struct Page {
    kind: Kind,
    count: usize,
    list: Entity<ListState<Numbers>>,
    select: Entity<SelectState<SearchableVec<String>>>,
    combobox: Entity<ComboboxState<SearchableVec<String>>>,
    command: Entity<CommandState>,
    menu: Entity<PopupMenu>,
    tree: Entity<TreeState>,
    table: Entity<TableState<Numbers>>,
}

impl Page {
    fn new(kind: Kind, count: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let names = || (0..count).map(|ix| format!("Row {ix}")).collect::<Vec<_>>();
        let second = Some(IndexPath::new(1));
        let list = cx.new(|cx| ListState::new(Numbers(count), window, cx));
        list.update(cx, |list, cx| list.set_selected_index(second, window, cx));
        let table = cx.new(|cx| TableState::new(Numbers(count), window, cx));
        table.update(cx, |table, cx| table.set_selected_row(1, cx));
        let tree = cx.new(|cx| {
            let item = |ix| TreeItem::new(format!("{ix}"), format!("Row {ix}"));
            TreeState::new(cx).items((0..count).map(item).collect::<Vec<_>>())
        });
        tree.update(cx, |tree, cx| tree.set_selected_index(Some(1), cx));
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            let menu = menu.scrollable(true).max_h(px(180.)).min_w(px(WIDTH));
            names()
                .into_iter()
                .fold(menu, |menu, name| menu.item(PopupMenuItem::new(name)))
        });
        if kind == Kind::Menu {
            menu.focus_handle(cx).focus(window, cx);
        }
        Self {
            kind,
            count,
            list,
            select: cx.new(|cx| SelectState::new(SearchableVec::new(names()), second, window, cx)),
            combobox: cx.new(|cx| {
                let names = SearchableVec::new(names());
                ComboboxState::new(names, vec![IndexPath::new(1)], window, cx)
            }),
            command: cx.new(|cx| CommandState::new(window, cx)),
            menu,
            tree,
            table,
        }
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let names = (0..self.count).map(|ix| SharedString::from(format!("Row {ix}")));
        let sidebar = |side| {
            let items = names.clone().enumerate().map(|(ix, name)| {
                let item = SidebarMenuItem::new(name).icon(IconName::File);
                item.active(ix == 1)
            });
            Sidebar::new("sidebar")
                .side(side)
                .collapsed(self.kind == Kind::CollapsedSidebar)
                .w(px(WIDTH))
                .child(SidebarMenu::new().children(items))
                .into_any_element()
        };
        let content = match self.kind {
            Kind::List => List::new(&self.list).into_any_element(),
            Kind::PaddedList => List::new(&self.list).p(px(8.)).into_any_element(),
            Kind::Select => Select::new(&self.select)
                .menu_max_h(px(150.))
                .into_any_element(),
            Kind::Combobox => Combobox::new(&self.combobox)
                .menu_max_h(px(150.))
                .into_any_element(),
            Kind::Command => Command::new(&self.command)
                .max_h(px(120.))
                .items(names.clone().map(|name| CommandItem::new().label(name)))
                .into_any_element(),
            Kind::Menu => self.menu.clone().into_any_element(),
            Kind::Tree => Tree::new(&self.tree, |ix, entry, _, _, _| {
                ListItem::new(ix).child(entry.item().label.clone())
            })
            .into_any_element(),
            Kind::LeftSidebar | Kind::CollapsedSidebar => sidebar(Side::Left),
            Kind::RightSidebar => sidebar(Side::Right),
            Kind::Table => DataTable::new(&self.table).into_any_element(),
        };
        // No component has this color, so the edges are plain to see.
        div()
            .size_full()
            .p(px(20.))
            .bg(sitka_gpui::hsla(0.8, 1., 0.5, 1.))
            .child(
                div()
                    .w(px(WIDTH))
                    .h(px(200.))
                    .bg(cx.theme().background)
                    .child(content),
            )
    }
}

/// The space beside the lit row, from the left and the right edge of the list, in logical pixels.
///
/// The row is found by its color in a column without text. What's there most is the list itself.
fn gaps(screenshot: &Screenshot, list_width: f32, scale: f32) -> (f32, f32) {
    let pixel = |x: u32, y: u32| {
        let [r, g, b, _] = screenshot.image.get_pixel(x, y).0;
        [r, g, b]
    };
    let (width, height) = screenshot.image.dimensions();
    let from_right = if list_width == WIDTH { 40. } else { 13. };
    let column = ((20. + list_width - from_right) * scale) as u32;
    let mut runs: Vec<([u8; 3], u32, u32)> = Vec::new();
    for y in 0..height {
        match (pixel(column, y), runs.last_mut()) {
            (color, Some((last, _, end))) if color == *last => *end = y + 1,
            (color, _) => runs.push((color, y, y + 1)),
        }
    }
    let page = pixel(0, 0);
    runs.retain(|run| run.0 != page);
    let list = {
        let height_of = |color: [u8; 3]| -> u32 {
            let same = runs.iter().filter(|run| run.0 == color);
            same.map(|(_, start, end)| end - start).sum()
        };
        let colors = runs.iter().map(|run| run.0);
        colors.max_by_key(|color| height_of(*color))
    };
    runs.retain(|run| Some(run.0) != list);
    let row = runs.iter().max_by_key(|(_, start, end)| end - start);
    let (color, start, end) = *row.expect("a lit row");

    // Below the text, and above the round corners.
    let y = start + (end - start) * 3 / 4;
    let is_row = |x: &u32| pixel(*x, y) == color;
    // The border of the list can have the color of the row.
    let first = (0..=column).rev().take_while(is_row).last().unwrap() as f32;
    let last = (column..width).take_while(is_row).last().unwrap() as f32;
    let (left, right) = (20. * scale, (20. + list_width) * scale);
    ((first - left) / scale, (right - last - 1.) / scale)
}

#[test]
fn a_row_is_as_far_from_both_edges_of_its_list() {
    for kind in KINDS {
        for scale in [1., 2.] {
            for (count, name) in [(4, "short"), (40, "long")] {
                let mut app = app(ThemeMode::Light);
                app.update(|cx| {
                    cx.set_reduce_motion(true);
                });
                let window = open(&mut app, (300., 260.), scale, |window, cx| {
                    Page::new(kind, count, window, cx)
                });
                app.capture(window).unwrap();
                match kind {
                    Kind::Select | Kind::Combobox => act(&mut app, window, |window, cx| {
                        window.click("input", cx);
                    }),
                    Kind::Menu => act(&mut app, window, |window, cx| {
                        window.press("down", cx);
                    }),
                    _ => {}
                }
                app.run_until_parked();
                app.capture(window).unwrap();
                let screenshot = app.capture(window).unwrap();
                let expected = match kind {
                    Kind::List | Kind::Tree => 0.,
                    Kind::Table => 1.,
                    Kind::Select | Kind::Combobox | Kind::Menu => 4.,
                    Kind::Command => 5.,
                    Kind::PaddedList => 8.,
                    Kind::LeftSidebar | Kind::RightSidebar => 12.,
                    Kind::CollapsedSidebar => 8.,
                };
                let found = gaps(&screenshot, kind.width(), scale);
                let case = format!("{kind:?}, {name}, {scale}x");
                assert_eq!(found, (expected, expected), "{case}");
            }
        }
    }
}
