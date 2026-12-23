use super::*;

use sitka_gpui::component::{
    behavior::{DragDistance, EdgeScroll},
    dock::{DockArea, DockLayout, DockSkin, Panel, PanelEvent, panel_handle},
    slider::{Slider, SliderState},
    tab::{Tab, TabBar},
    table::TableEvent,
};
use sitka_gpui::{
    Axis, Div, EventEmitter, ExternalPaths, FileDropEvent, FocusHandle, PlatformInput,
    ScrollHandle, Stateful,
};

/// What scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    List,
    Tree,
    TableRows,
    TableColumns,
    Tabs,
    Dock,
}

pub(super) const PLACES: [Place; 6] = [
    Place::List,
    Place::Tree,
    Place::TableRows,
    Place::TableColumns,
    Place::Tabs,
    Place::Dock,
];

/// The ones that take a drag of the application's.
const LISTS: [Place; 4] = [Place::List, Place::Tree, Place::TableRows, Place::Tabs];

impl Place {
    fn axis(self) -> Axis {
        match self {
            Self::List | Self::Tree | Self::TableRows => Axis::Vertical,
            Self::TableColumns | Self::Tabs | Self::Dock => Axis::Horizontal,
        }
    }
}

const COUNT: usize = 60;

/// The number of a row or a tab that's dragged.
#[derive(Clone)]
struct Dragged(usize);

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(label(self.0))
    }
}

/// Something else that's dragged.
#[derive(Clone)]
struct Foreign;

impl Render for Foreign {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("Foreign")
    }
}

/// Where a row or a column was dropped.
type Dropped = Rc<Cell<Option<(usize, usize)>>>;

fn draggable<E: StatefulInteractiveElement>(row: E, ix: usize, dropped: &Dropped) -> E {
    let dropped = dropped.clone();
    row.on_drag(Dragged(ix), |drag, _, _, cx| {
        cx.stop_propagation();
        cx.new(|_| drag.clone())
    })
    .on_drop(move |drag: &Dragged, _, _| dropped.set(Some((drag.0, ix))))
}

struct Draggable {
    dropped: Dropped,
    clicks: Rc<Cell<usize>>,
    drag_distance: Setting<DragDistance>,
    fixed: usize,
    slider: Option<Entity<SliderState>>,
}

impl ListDelegate for Draggable {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        COUNT
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let row = ListItem::new(ix.row).drag_distance(self.drag_distance);
        let row = match &self.slider {
            Some(slider) if ix.row == 6 => row.child(Slider::new(slider)),
            _ => row.child(label(ix.row)),
        };
        Some(draggable(row, ix.row, &self.dropped))
    }

    fn confirm(&mut self, _: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.clicks.set(self.clicks.get() + 1);
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

impl TableDelegate for Draggable {
    fn columns_count(&self, _: &App) -> usize {
        COUNT
    }

    fn rows_count(&self, _: &App) -> usize {
        COUNT
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let column = Column::new(format!("column-{ix}"), label(ix)).width(px(60.));
        if ix < self.fixed {
            column.fixed_left()
        } else {
            column
        }
    }

    fn render_tr(
        &mut self,
        ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        draggable(div().id(("row", ix)), ix, &self.dropped)
    }

    fn render_td(
        &mut self,
        ix: usize,
        _: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        label(ix)
    }

    fn move_column(
        &mut self,
        from: usize,
        to: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        self.dropped.set(Some((from, to)));
    }
}

struct TestPanel(FocusHandle, usize);

impl sitka_gpui::component::dock::BasePanel for TestPanel {
    fn panel_name(&self) -> &'static str {
        "TestPanel"
    }
}

impl Panel for TestPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        label(self.1)
    }
}

impl EventEmitter<PanelEvent> for TestPanel {}

impl sitka_gpui::Focusable for TestPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.clone()
    }
}

impl Render for TestPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// What the components themselves say.
#[derive(Clone, Copy, Default)]
pub(super) struct OwnDrag {
    pub(super) edge_scroll: Setting<EdgeScroll>,
    pub(super) drag_distance: Setting<DragDistance>,
    /// How many columns of the table are fixed.
    pub(super) fixed: usize,
}

pub(super) struct Lists {
    place: Place,
    own: OwnDrag,
    takes_foreign: bool,
    dropped: Dropped,
    pub(super) clicks: Rc<Cell<usize>>,
    list: Entity<ListState<Draggable>>,
    tree: Entity<TreeState>,
    table: Entity<TableState<Draggable>>,
    tabs: ScrollHandle,
    dock: Entity<DockArea>,
}

impl Render for Lists {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (own, distance) = (self.own.edge_scroll, self.own.drag_distance);
        let (dropped, clicks) = (self.dropped.clone(), self.clicks.clone());
        let takes_foreign = self.takes_foreign;
        let content = match self.place {
            Place::List => List::new(&self.list)
                .edge_scroll(own)
                .when(takes_foreign, |list| list.edge_scroll_for::<Foreign>())
                .into_any_element(),
            Place::Tree => Tree::new(&self.tree, move |ix, entry, _, _, _| {
                let row = ListItem::new(ix).drag_distance(distance);
                draggable(row.child(entry.item().label.clone()), ix, &dropped)
            })
            .edge_scroll(own)
            .when(takes_foreign, |tree| tree.edge_scroll_for::<Foreign>())
            .into_any_element(),
            Place::TableRows | Place::TableColumns => DataTable::new(&self.table)
                .edge_scroll(own)
                .drag_distance(distance)
                .when(takes_foreign, |table| table.edge_scroll_for::<Foreign>())
                .into_any_element(),
            Place::Tabs => TabBar::new("tabs")
                .track_scroll(&self.tabs)
                .edge_scroll(own)
                .when(takes_foreign, |tabs| tabs.edge_scroll_for::<Foreign>())
                .children((0..COUNT).map(|ix| {
                    let tab = Tab::new().label(label(ix)).drag_distance(distance);
                    draggable(tab, ix, &dropped)
                }))
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                .into_any_element(),
            Place::Dock => self.dock.clone().into_any_element(),
        };
        let foreign = div()
            .id("foreign")
            .absolute()
            .top_0()
            .left_0()
            .size(px(40.))
            .on_drag(Foreign, |drag, _, _, cx| cx.new(|_| drag.clone()));
        div().size_full().p(px(100.)).child(foreign).child(
            div()
                .id("frame")
                .test_support()
                .w(px(300.))
                .h(px(300.))
                .child(content),
        )
    }
}

pub(super) struct Hand<'a> {
    pub(super) cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    pub(super) lists: Entity<Lists>,
    place: Place,
    pointer: Point<Pixels>,
}

impl<'a> Hand<'a> {
    pub(super) fn open(cx: &'a mut TestAppContext, place: Place, own: Setting<EdgeScroll>) -> Self {
        let own = OwnDrag {
            edge_scroll: own,
            ..Default::default()
        };
        Self::open_with(cx, place, own)
    }

    pub(super) fn open_with(cx: &'a mut TestAppContext, place: Place, own: OwnDrag) -> Self {
        cx.update(|cx| {
            if cx.try_global::<sitka_gpui::component::Theme>().is_none() {
                sitka_gpui::init(cx);
            }
        });
        let (window, lists) =
            common::open_window(cx, Some(size(px(600.), px(600.))), |window, cx| {
                let dropped = Dropped::default();
                let clicks: Rc<Cell<usize>> = Rc::default();
                let (dock, dock_skin) = DockSkin::dock_area("dock", None, window, cx);
                let panels = (0..COUNT).fold(DockLayout::tabs(), |tabs, ix| {
                    let panel = cx.new(|cx| TestPanel(cx.focus_handle(), ix));
                    tabs.panel_view(panel_handle(panel), cx)
                });
                dock.update(cx, |dock, cx| dock.set_center(panels, window, cx));
                dock_skin.set_edge_scroll(own.edge_scroll, cx);
                dock_skin.set_drag_distance(own.drag_distance, cx);
                let slider = cx.new(|_| SliderState::new());
                let rows = |slider| Draggable {
                    dropped: Rc::clone(&dropped),
                    clicks: Rc::clone(&clicks),
                    drag_distance: own.drag_distance,
                    fixed: own.fixed,
                    slider,
                };
                let entry = |ix| TreeItem::new(ix_id(ix), label(ix));
                let table = cx.new(|cx| TableState::new(rows(None), window, cx));
                let on_table = Rc::clone(&clicks);
                cx.subscribe(&table, move |_, event: &TableEvent, _| {
                    let is_click = matches!(
                        event,
                        TableEvent::SelectRow(_) | TableEvent::SelectColumn(_)
                    );
                    on_table.set(on_table.get() + usize::from(is_click));
                })
                .detach();
                cx.new(|cx| Lists {
                    place,
                    own,
                    takes_foreign: false,
                    clicks: Rc::clone(&clicks),
                    list: cx.new(|cx| ListState::new(rows(Some(slider)), window, cx)),
                    tree: cx.new(|cx| {
                        TreeState::new(cx).items((0..COUNT).map(entry).collect::<Vec<_>>())
                    }),
                    table,
                    tabs: ScrollHandle::new(),
                    dock,
                    dropped: Rc::clone(&dropped),
                })
            });
        let mut hand = Self {
            cx,
            window: window.into(),
            lists,
            place,
            pointer: Point::default(),
        };
        hand.settle();
        hand.settle();
        hand
    }

    pub(super) fn update<R>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap()
    }

    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    /// Lets the time pass, with a frame every 10 ms. Returns how many frames something asked for.
    pub(super) fn wait(&mut self, ms: u64) -> usize {
        let mut asked = 0;
        for _ in 0..ms / 10 {
            self.cx
                .background_executor
                .advance_clock(Duration::from_millis(10));
            self.cx.run_until_parked();
            asked += usize::from(self.update(|window, cx| window.simulate_next_frame(cx)) > 0);
            self.settle();
        }
        asked
    }

    fn send(&mut self, event: PlatformInput) {
        self.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
        self.settle();
    }

    fn move_to(&mut self, position: Point<Pixels>, pressed_button: Option<MouseButton>) {
        self.pointer = position;
        let moved = MouseMoveEvent {
            position,
            pressed_button,
            modifiers: Default::default(),
        };
        self.send(moved.to_platform_input());
    }

    pub(super) fn drag_to(&mut self, to: Point<Pixels>) {
        let from = self.pointer;
        for step in 1..=4 {
            let at = from + (to - from) * (step as f32 / 4.);
            self.move_to(at, Some(MouseButton::Left));
        }
    }

    pub(super) fn press(&mut self, position: Point<Pixels>) {
        self.move_to(position, None);
        let pressed = MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        };
        self.send(pressed.to_platform_input());
    }

    pub(super) fn release(&mut self) {
        let released = MouseUpEvent {
            button: MouseButton::Left,
            position: self.pointer,
            click_count: 1,
            ..Default::default()
        };
        self.send(released.to_platform_input());
    }

    /// A place in the list, `along` px after its start.
    pub(super) fn at(&mut self, along: f32) -> Point<Pixels> {
        let frame = self.update(|window, _| window.find("frame").bounds());
        let is_table = matches!(self.place, Place::TableRows);
        let across = if self.place.axis() == Axis::Vertical {
            30.
        } else {
            14.
        };
        // The table's rows are below its header.
        let along = if is_table { along.max(40.) } else { along };
        frame.origin
            + match self.place.axis() {
                Axis::Vertical => point(px(across), px(along)),
                Axis::Horizontal => point(px(along), px(across)),
            }
    }

    /// How far the list has scrolled.
    fn scrolled(&mut self) -> f32 {
        let place = self.place;
        if place == Place::Dock {
            let frame = self.update(|window, _| window.find("frame").bounds());
            let mut tabs = self.update(|window, _| snapshots(window));
            tabs.retain(|tab| tab.role() == Some(Role::Tab));
            let first = tabs.iter().map(|tab| tab.bounds().left()).min();
            return f32::from(frame.left() - first.expect("tabs"));
        }
        self.lists.read_with(self.cx, |lists, cx| {
            let offset = match place {
                Place::List => lists.list.read(cx).scroll_handle().offset().y,
                Place::Tree => {
                    let handle = lists.tree.read(cx).scroll_handle().0.borrow();
                    handle.base_handle.offset().y
                }
                Place::TableRows => {
                    let handle = lists.table.read(cx).vertical_scroll_handle.0.borrow();
                    handle.base_handle.offset().y
                }
                Place::TableColumns => lists.table.read(cx).horizontal_scroll_handle.offset().x,
                _ => lists.tabs.offset().x,
            };
            -f32::from(offset)
        })
    }

    pub(super) fn clicks(&mut self) -> usize {
        self.lists.read_with(self.cx, |lists, _| lists.clicks.get())
    }

    fn dropped(&mut self) -> Option<(usize, usize)> {
        self.lists
            .read_with(self.cx, |lists, _| lists.dropped.take())
    }
}

#[track_caller]
fn assert_near(got: f32, expected: f32, what: impl std::fmt::Debug) {
    assert!(
        (got - expected).abs() <= 12.,
        "{what:?}: {got} is not {expected}"
    );
}

#[sitka_gpui::test]
fn a_list_scrolls_while_something_is_dragged_near_its_edge(cx: &mut TestAppContext) {
    for place in PLACES {
        let mut hand = Hand::open(cx, place, Setting::Inherit);
        let start = hand.scrolled();
        let (middle, near_end, near_start) = (hand.at(150.), hand.at(299.), hand.at(1.));
        // Pressing near the edge does nothing, and neither does moving there.
        hand.move_to(near_end, None);
        hand.wait(400);
        hand.press(middle);
        hand.drag_to(near_end);
        hand.wait(190);
        assert_eq!(hand.scrolled(), start, "{place:?}, before 200 ms");
        hand.wait(500);
        let scrolled = hand.scrolled() - start;
        // About half a second at close to full speed.
        assert!((350. ..=430.).contains(&scrolled), "{place:?}: {scrolled}");

        hand.drag_to(middle);
        hand.wait(10);
        let stopped = hand.scrolled();
        let asked = hand.wait(500);
        assert_eq!(
            (hand.scrolled(), asked),
            (stopped, 0),
            "{place:?}, away from it"
        );

        hand.drag_to(near_start);
        hand.wait(1200);
        assert_eq!(hand.scrolled(), start, "{place:?}, back at the start");
        assert_eq!(hand.wait(200), 0, "{place:?}, at its end");
        hand.release();
    }
}

#[sitka_gpui::test]
fn a_list_keeps_still_with_the_setting_off(cx: &mut TestAppContext) {
    for place in PLACES {
        for is_own in [true, false] {
            let setting: Setting<EdgeScroll> = if is_own {
                false.into()
            } else {
                Setting::Inherit
            };
            cx.update(|cx| {
                Behavior::global_mut(cx).edge_scroll = if is_own {
                    Setting::Inherit
                } else {
                    false.into()
                };
            });
            let mut hand = Hand::open(cx, place, setting);
            let start = hand.scrolled();
            let (middle, near_end) = (hand.at(150.), hand.at(299.));
            hand.press(middle);
            hand.drag_to(near_end);
            let asked = hand.wait(1000);
            assert_eq!(hand.scrolled(), start, "{place:?}");
            // The dock moves its preview of the drop.
            assert!(asked == 0 || place == Place::Dock, "{place:?}");
            hand.release();
        }
    }
}

#[sitka_gpui::test]
fn the_component_changes_the_zone_and_the_speed(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let numbers = EdgeScroll::new().zone(px(10.)).speed(px(5000.));
        Behavior::global_mut(cx).edge_scroll = numbers.into();
    });
    for place in PLACES {
        let mut hand = Hand::open(cx, place, EdgeScroll::new().speed(px(100.)).into());
        let start = hand.scrolled();
        let (middle, near_end) = (hand.at(150.), hand.at(285.));
        hand.press(middle);
        // A dock has buttons beside its tabs, so this is past the end of those.
        if place != Place::Dock {
            hand.drag_to(near_end);
            hand.wait(1000);
            assert_eq!(hand.scrolled(), start, "{place:?}, outside the zone");
        }
        let past_the_end = hand.at(330.);
        hand.drag_to(past_the_end);
        hand.wait(1200);
        assert_near(hand.scrolled() - start, 100., place);
        hand.release();
    }
}

/// The row under a pointer that lies still is another one after the list scrolled, and it takes the drop.
#[sitka_gpui::test]
fn a_drop_goes_to_the_place_that_came_into_sight(cx: &mut TestAppContext) {
    for place in PLACES {
        let mut hand = Hand::open(cx, place, Setting::Inherit);
        // `crates/kit/tests/dock.rs` drops panels.
        if place == Place::Dock {
            continue;
        }
        // The table has a scrollbar below this.
        let (middle, near_end) = (hand.at(100.), hand.at(283.));
        hand.press(middle);
        hand.drag_to(near_end);
        hand.wait(1200);
        hand.release();
        hand.wait(10);
        let dropped = hand.dropped();
        let (from, to) = dropped.unwrap_or_else(|| panic!("{place:?} got no drop"));
        // Fewer than nine rows or tabs fit in the list.
        assert!(from < 5 && to >= 9, "{place:?}: {from} to {to}");
        let scrolled = hand.scrolled();
        assert_eq!(hand.wait(500), 0, "{place:?}, after the drop");
        assert_eq!(hand.scrolled(), scrolled, "{place:?}, after the drop");
    }
}

/// A list can't know whether it takes a drag that began elsewhere, so the application says so.
#[sitka_gpui::test]
fn a_drag_from_elsewhere_scrolls_only_a_list_that_takes_it(cx: &mut TestAppContext) {
    for place in LISTS {
        for takes_foreign in [false, true] {
            let mut hand = Hand::open(cx, place, Setting::Inherit);
            let lists = hand.lists.clone();
            hand.update(|_, cx| lists.update(cx, |lists, _| lists.takes_foreign = takes_foreign));
            let (middle, near_end) = (hand.at(150.), hand.at(299.));
            hand.press(point(px(10.), px(10.)));
            hand.drag_to(near_end + point(px(0.), px(200.)));
            hand.wait(400);
            assert_eq!(hand.scrolled(), 0., "{place:?}, before it's over the list");
            hand.drag_to(middle);
            hand.drag_to(near_end);
            hand.wait(500);
            assert_eq!(hand.scrolled() > 100., takes_foreign, "{place:?}");
            hand.release();
        }
    }
}

#[sitka_gpui::test]
fn files_from_another_application_scroll_a_list(cx: &mut TestAppContext) {
    for place in LISTS {
        let mut hand = Hand::open(cx, place, Setting::Inherit);
        let near_end = hand.at(283.);
        hand.send(PlatformInput::FileDrop(FileDropEvent::Entered {
            position: near_end,
            paths: ExternalPaths(Default::default()),
        }));
        hand.send(PlatformInput::FileDrop(FileDropEvent::Pending {
            position: near_end,
        }));
        hand.wait(700);
        assert!(hand.scrolled() > 100., "{place:?}");
        hand.send(PlatformInput::FileDrop(FileDropEvent::Exited));
        hand.wait(10);
        let scrolled = hand.scrolled();
        assert_eq!(hand.wait(300), 0, "{place:?}, after they left");
        assert_eq!(hand.scrolled(), scrolled, "{place:?}, after they left");
    }
}

/// A slider in a row is dragged to change its value, and the row has to stay under the pointer.
#[sitka_gpui::test]
fn a_slider_in_a_row_scrolls_nothing(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, Place::List, Setting::Inherit);
    let sliders = hand.update(|window, _| snapshots(window));
    let slider = sliders
        .iter()
        .find(|slider| slider.role() == Some(Role::Slider));
    let slider = slider.expect("a slider").bounds();
    hand.press(slider.center());
    let near_end = hand.at(299.);
    hand.drag_to(near_end);
    hand.wait(1000);
    assert_eq!(hand.scrolled(), 0.);
    hand.release();
}

/// Past the end of the list the drag still scrolls it, and beside the list it doesn't.
#[sitka_gpui::test]
fn a_drag_scrolls_past_the_end_but_not_beside_the_list(cx: &mut TestAppContext) {
    for place in PLACES {
        let mut hand = Hand::open(cx, place, Setting::Inherit);
        let start = hand.scrolled();
        let (middle, near_end) = (hand.at(150.), hand.at(299.));
        let beside = match place.axis() {
            Axis::Vertical => point(px(400.), px(0.)),
            Axis::Horizontal => point(px(0.), px(-60.)),
        };
        hand.press(middle);
        hand.drag_to(near_end + beside);
        hand.wait(500);
        assert_eq!(hand.scrolled(), start, "{place:?}, beside it");
        let past_the_end = hand.at(370.);
        hand.drag_to(past_the_end);
        hand.wait(500);
        assert!(hand.scrolled() > start + 100., "{place:?}, past its end");
        hand.release();
    }
}

/// A fixed column moves only among the fixed ones.
#[sitka_gpui::test]
fn a_fixed_column_scrolls_nothing(cx: &mut TestAppContext) {
    let own = OwnDrag {
        fixed: 2,
        ..Default::default()
    };
    let mut hand = Hand::open_with(cx, Place::TableColumns, own);
    let (fixed, near_end) = (hand.at(30.), hand.at(299.));
    hand.press(fixed);
    hand.drag_to(near_end);
    hand.wait(500);
    assert_eq!(hand.scrolled(), 0.);
    hand.release();
}
