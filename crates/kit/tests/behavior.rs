//! The details of behavior that an application can change, in windows with real input. The rules have
//! tests of their own beside them in `crates/base/src/behavior`. These check that each component
//! follows them, and that a component with the detail turned off behaves as it did without it.

mod common;
#[path = "behavior/context_rows.rs"]
mod context_rows;
#[path = "behavior/drag_distance.rs"]
mod drag_distance;
#[path = "behavior/drag_to_choose.rs"]
mod drag_to_choose;
#[path = "behavior/edge_scroll.rs"]
mod edge_scroll;
#[path = "behavior/filled_rows.rs"]
mod filled_rows;
#[path = "behavior/held_arrow.rs"]
mod held_arrow;
#[path = "behavior/hold_to_repeat.rs"]
mod hold_to_repeat;
#[path = "behavior/loading_delay.rs"]
mod loading_delay;
#[path = "behavior/page_keys.rs"]
mod page_keys;
#[path = "behavior/pointer.rs"]
mod pointer;
#[path = "behavior/type_ahead.rs"]
mod type_ahead;

use std::{cell::Cell, rc::Rc, time::Duration};

use sitka_gpui::component::{
    IndexPath,
    behavior::{Behavior, ContextRows, DragToChoose, FillGaps, PointerSlack, Setting, TypeAhead},
    button::Button,
    combobox::{Combobox, ComboboxEvent, ComboboxState},
    command::{Command, CommandItem, CommandState},
    list::{List, ListDelegate, ListItem, ListState},
    menu::{DropdownMenu as _, PopupMenuItem},
    searchable_list::SearchableVec,
    select::{Select, SelectEvent, SelectState},
    table::{Column, DataTable, TableDelegate, TableState},
    tree::{Tree, TreeItem, TreeState},
};
use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Focusable as _, InputEvent,
    KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Role, ScrollDelta, ScrollWheelEvent, SharedString, TestAppContext, Window,
    base::test_support::{ElementSnapshot, snapshots},
    div, point,
    prelude::*,
    px, size,
    test::{TestSupportExt as _, TestWindowExt as _},
};

/// The components with rows that a key can highlight.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Component {
    List,
    Menu,
    Select,
    Combobox,
    Command,
    Table,
    Tree,
}

const COMPONENTS: [Component; 7] = [
    Component::List,
    Component::Menu,
    Component::Select,
    Component::Combobox,
    Component::Command,
    Component::Table,
    Component::Tree,
];

/// The settings of the component itself. `Behavior` has the application's.
#[derive(Clone, Copy, Default)]
struct Own {
    context_rows: Setting<ContextRows>,
    fill_gaps: Setting<FillGaps>,
    pointer_slack: Setting<PointerSlack>,
    type_ahead: Setting<TypeAhead>,
    drag_to_choose: Setting<DragToChoose>,
}

const ROWS: usize = 40;

fn label(ix: usize) -> String {
    format!("Row {ix}")
}

struct Rows {
    count: usize,
    current: Option<IndexPath>,
    chosen: Rc<Cell<Option<usize>>>,
}

impl ListDelegate for Rows {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.count
    }

    fn item_text(&self, ix: IndexPath, _: &App) -> Option<SharedString> {
        Some(label(ix.row).into())
    }

    fn confirm(&mut self, _: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.chosen.set(self.current.map(|ix| ix.row));
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        Some(ListItem::new(ix.row).child(label(ix.row)))
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.current = ix;
    }
}

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        2
    }

    fn rows_count(&self, _: &App) -> usize {
        self.count
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        Column::new(format!("column-{ix}"), "Name").width(px(100.))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        _: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        label(row_ix)
    }
}

type Options = SearchableVec<String>;

/// Shows one component with [`ROWS`] rows.
struct Scene {
    component: Component,
    own: Own,
    list: Entity<ListState<Rows>>,
    select: Entity<SelectState<Options>>,
    combobox: Entity<ComboboxState<Options>>,
    command: Entity<CommandState>,
    table: Entity<TableState<Rows>>,
    tree: Entity<TreeState>,
    /// The row that was chosen last.
    chosen: Rc<Cell<Option<usize>>>,
}

impl Scene {
    fn new(component: Component, own: Own, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let options = || SearchableVec::new((0..ROWS).map(label).collect::<Vec<_>>());
        let entry = |ix| TreeItem::new(ix_id(ix), label(ix));
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let choose = |value: Option<&String>, chosen: &Cell<Option<usize>>| {
            chosen.set(value.and_then(|value| (0..ROWS).find(|ix| label(*ix) == *value)));
        };
        let select = cx.new(|cx| SelectState::new(options(), None, window, cx));
        cx.subscribe(&select, move |this, _, event: &SelectEvent<Options>, _| {
            let SelectEvent::Confirm(value) = event;
            choose(value.as_ref(), &this.chosen);
        })
        .detach();
        let combobox = cx.new(|cx| ComboboxState::new(options(), vec![], window, cx));
        cx.subscribe(
            &combobox,
            move |this, _, event: &ComboboxEvent<Options>, _| {
                if let ComboboxEvent::Change(values) = event {
                    choose(values.last(), &this.chosen);
                }
            },
        )
        .detach();
        let rows = || Rows {
            count: ROWS,
            current: None,
            chosen: chosen.clone(),
        };
        let (list_rows, table_rows) = (rows(), rows());
        Self {
            component,
            own,
            chosen,
            list: cx.new(|cx| ListState::new(list_rows, window, cx)),
            select,
            combobox,
            command: cx.new(|cx| CommandState::new(window, cx)),
            table: cx.new(|cx| TableState::new(table_rows, window, cx)),
            tree: cx.new(|cx| TreeState::new(cx).items((0..ROWS).map(entry).collect::<Vec<_>>())),
        }
    }
}

fn ix_id(ix: usize) -> SharedString {
    format!("row-{ix}").into()
}

impl Render for Scene {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let own = self.own;
        let chosen = self.chosen.clone();
        let content = match self.component {
            Component::List => List::new(&self.list)
                .type_ahead(own.type_ahead)
                .context_rows(own.context_rows)
                .fill_gaps(own.fill_gaps)
                .pointer_slack(own.pointer_slack)
                .into_any_element(),
            Component::Menu => Button::new("open")
                .label("Open")
                .dropdown_menu(move |menu, _, _| {
                    let menu = menu
                        .type_ahead(own.type_ahead)
                        .drag_to_choose(own.drag_to_choose)
                        .context_rows(own.context_rows)
                        .fill_gaps(own.fill_gaps)
                        .pointer_slack(own.pointer_slack)
                        .scrollable(true)
                        .max_h(px(300.));
                    (0..ROWS).fold(menu, |menu, ix| {
                        let chosen = chosen.clone();
                        let item = PopupMenuItem::new(label(ix));
                        menu.item(item.on_click(move |_, _, _| chosen.set(Some(ix))))
                    })
                })
                .into_any_element(),
            Component::Select => Select::new(&self.select)
                .drag_to_choose(own.drag_to_choose)
                .type_ahead(own.type_ahead)
                .menu_max_h(px(300.))
                .context_rows(own.context_rows)
                .fill_gaps(own.fill_gaps)
                .pointer_slack(own.pointer_slack)
                .into_any_element(),
            Component::Combobox => Combobox::new(&self.combobox)
                .drag_to_choose(own.drag_to_choose)
                .menu_max_h(px(300.))
                .context_rows(own.context_rows)
                .fill_gaps(own.fill_gaps)
                .pointer_slack(own.pointer_slack)
                .into_any_element(),
            Component::Command => Command::new(&self.command)
                .context_rows(own.context_rows)
                .fill_gaps(own.fill_gaps)
                .pointer_slack(own.pointer_slack)
                .items((0..ROWS).map(|ix| CommandItem::new().label(label(ix))))
                .on_confirm(move |index, _, _| chosen.set(Some(index.row)))
                .max_h(px(300.))
                .into_any_element(),
            Component::Table => DataTable::new(&self.table)
                .context_rows(own.context_rows)
                .into_any_element(),
            Component::Tree => Tree::new(&self.tree, |ix, entry, _, _, _| {
                ListItem::new(ix).child(entry.item().label.clone())
            })
            .context_rows(own.context_rows)
            .pointer_slack(own.pointer_slack)
            .type_ahead(own.type_ahead)
            .into_any_element(),
        };
        div().size_full().p(px(50.)).child(
            div()
                .id("frame")
                .test_support()
                .w(px(240.))
                .h(px(300.))
                .child(content),
        )
    }
}

/// A menu says that its highlighted row has the focus, and the other lists that it's selected.
fn is_highlighted(row: &ElementSnapshot) -> bool {
    row.active() || row.selected() == Some(true)
}

/// Drives one window's keyboard, pointer, and clock.
struct Driver<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    scene: Entity<Scene>,
    pointer: Point<Pixels>,
}

impl<'a> Driver<'a> {
    /// Opens a window with `component` in it, ready for the arrow keys.
    fn open(cx: &'a mut TestAppContext, component: Component, own: Own) -> Self {
        let mut driver = Self::closed(cx, component, own);
        driver.show();
        driver
    }

    /// Opens a window with `component` in it. A list in a popup is closed.
    fn closed(cx: &'a mut TestAppContext, component: Component, own: Own) -> Self {
        cx.update(|cx| {
            if cx.try_global::<sitka_gpui::component::Theme>().is_none() {
                sitka_gpui::init(cx);
            }
        });
        let size = size(px(600.), px(700.));
        let (window, scene) = common::open_window(cx, Some(size), |window, cx| {
            cx.new(|cx| Scene::new(component, own, window, cx))
        });
        let mut driver = Self {
            cx,
            window: window.into(),
            scene,
            pointer: Point::default(),
        };
        driver.settle();
        driver
    }

    /// Where the control is that opens the popup.
    fn trigger(&mut self) -> Point<Pixels> {
        let frame = self.update(|window, _| window.find("frame").bounds());
        frame.origin + point(px(20.), px(16.))
    }

    fn show(&mut self) {
        let driver = self;
        let component = driver
            .scene
            .read_with(driver.cx, |scene, _| scene.component);
        match component {
            Component::Menu | Component::Select | Component::Combobox => {
                let trigger = driver.trigger();
                driver.click(trigger);
            }
            _ => {
                let scene = driver.scene.clone();
                driver.update(|window, cx| {
                    let focus = {
                        let scene = scene.read(cx);
                        match component {
                            Component::List => scene.list.focus_handle(cx),
                            Component::Command => scene.command.focus_handle(cx),
                            Component::Table => scene.table.focus_handle(cx),
                            _ => {
                                return scene
                                    .tree
                                    .clone()
                                    .update(cx, |tree, cx| tree.focus(window, cx));
                            }
                        }
                    };
                    focus.focus(window, cx);
                });
                driver.settle();
            }
        }
    }

    fn update<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap()
    }

    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
        self.update(|window, cx| window.render_frame(cx));
    }

    fn send(&mut self, event: impl InputEvent) {
        let event = event.to_platform_input();
        self.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
        self.settle();
    }

    fn wait(&mut self, ms: u64) {
        self.cx
            .background_executor
            .advance_clock(Duration::from_millis(ms));
        self.settle();
    }

    fn move_to(&mut self, position: Point<Pixels>) {
        self.pointer = position;
        self.send(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        });
    }

    /// Moves the pointer with a button down, 8 px at a time.
    fn drag_to(&mut self, button: MouseButton, to: Point<Pixels>) {
        let from = self.pointer;
        let steps = ((to - from).magnitude() / 8.).ceil().max(1.) as usize;
        for step in 1..=steps {
            self.pointer = from + (to - from) * (step as f32 / steps as f32);
            self.send(MouseMoveEvent {
                position: self.pointer,
                pressed_button: Some(button),
                modifiers: Default::default(),
            });
        }
    }

    fn mouse_down(&mut self, position: Point<Pixels>) {
        self.button_down(MouseButton::Left, position);
    }

    fn mouse_up(&mut self, position: Point<Pixels>) {
        self.button_up(MouseButton::Left, position);
    }

    fn button_down(&mut self, button: MouseButton, position: Point<Pixels>) {
        self.send(MouseDownEvent {
            button,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
    }

    fn button_up(&mut self, button: MouseButton, position: Point<Pixels>) {
        self.send(MouseUpEvent {
            button,
            position,
            modifiers: Default::default(),
            click_count: 1,
        });
    }

    fn click(&mut self, position: Point<Pixels>) {
        self.move_to(position);
        self.mouse_down(position);
        self.mouse_up(position);
    }

    fn wheel(&mut self, position: Point<Pixels>, y: f32) {
        self.send(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(y))),
            ..Default::default()
        });
    }

    fn key_down(&mut self, key: &str, is_held: bool) {
        self.send(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held,
            prefer_character_input: false,
        });
    }

    fn key_up(&mut self, key: &str) {
        self.send(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
    }

    fn press(&mut self, key: &str) {
        self.key_down(key, false);
        self.key_up(key);
    }

    /// The rows that are drawn, from the top down.
    fn rows(&mut self) -> Vec<ElementSnapshot> {
        let mut rows = self.update(|window, _| snapshots(window));
        rows.retain(|row| {
            matches!(
                row.role(),
                Some(
                    Role::ListItem
                        | Role::MenuItem
                        | Role::ListBoxOption
                        | Role::Row
                        | Role::TreeItem
                )
            )
        });
        rows.sort_by_key(|row| row.bounds().top());
        rows
    }

    #[track_caller]
    fn highlighted(&mut self) -> Bounds<Pixels> {
        let rows = self.rows();
        let row = rows.iter().find(|row| is_highlighted(row));
        row.expect("a highlighted row in sight").bounds()
    }

    /// How many rows are in sight above the highlighted one, and how many below it.
    #[track_caller]
    fn around(&mut self) -> (usize, usize) {
        let mut rows = self.rows();
        rows.retain(ElementSnapshot::visible);
        let row = rows.iter().position(is_highlighted);
        let row = row.expect("a highlighted row in sight");
        (row, rows.len() - row - 1)
    }

    /// The row that was chosen since the last call.
    fn chosen(&mut self) -> Option<usize> {
        self.scene
            .read_with(self.cx, |scene, _| scene.chosen.take())
    }

    fn behavior(&mut self, change: impl FnOnce(&mut Behavior)) {
        self.cx.update(|cx| change(Behavior::global_mut(cx)));
    }
}
