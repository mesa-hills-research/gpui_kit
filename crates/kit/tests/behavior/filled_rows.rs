//! The space beside segments and the controls of a toolbar.

use super::*;

use sitka_gpui::component::{
    IconName,
    tab::{Tab, TabBar},
    toolbar::{Toolbar, ToolbarGroup},
};

struct Bars {
    fill_gaps: Setting<FillGaps>,
    pressed: Rc<Cell<Option<&'static str>>>,
}

impl Bars {
    fn button(&self, id: &'static str) -> Button {
        let pressed = self.pressed.clone();
        Button::new(id)
            .icon(IconName::Check)
            .on_click(move |_, _, _| pressed.set(Some(id)))
    }
}

const SEGMENTS: [&str; 3] = ["Day", "Week", "Month"];

impl Render for Bars {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let pressed = self.pressed.clone();
        div()
            .size_full()
            .child(
                div().id("track").test_support().w(px(400.)).child(
                    TabBar::new("tabs")
                        .segmented()
                        .fill_gaps(self.fill_gaps)
                        .selected_index(0)
                        .on_click(move |ix, _, _| pressed.set(Some(SEGMENTS[*ix])))
                        .children([
                            Tab::new().label("Day"),
                            Tab::new().label("Week"),
                            Tab::new().label("Month").disabled(true),
                        ]),
                ),
            )
            .child(
                div()
                    .id("bar")
                    .test_support()
                    .w(px(400.))
                    .mt(px(50.))
                    .child(
                        Toolbar::new("toolbar")
                            .fill_gaps(self.fill_gaps)
                            .child(self.button("undo"))
                            .child(self.button("redo"))
                            .content(
                                ToolbarGroup::new("group")
                                    .gap_1()
                                    .fill_gaps(self.fill_gaps)
                                    .child(self.button("bold"))
                                    .child(self.button("italic")),
                            )
                            .content(div().w(px(60.)))
                            .child(self.button("share")),
                    ),
            )
    }
}

struct Pointer<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    pressed: Rc<Cell<Option<&'static str>>>,
}

impl<'a> Pointer<'a> {
    fn open(cx: &'a mut TestAppContext, fill_gaps: Setting<FillGaps>) -> Self {
        cx.update(|cx| {
            if cx.try_global::<sitka_gpui::component::Theme>().is_none() {
                sitka_gpui::init(cx);
            }
        });
        let pressed: Rc<Cell<Option<&'static str>>> = Rc::default();
        let (window, _) = common::open_window(cx, Some(size(px(600.), px(300.))), |_, cx| {
            let pressed = pressed.clone();
            cx.new(|_| Bars { fill_gaps, pressed })
        });
        let mut pointer = Self {
            cx,
            window: window.into(),
            pressed,
        };
        pointer.settle();
        pointer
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
    }

    fn send(&mut self, event: impl InputEvent) {
        let event = event.to_platform_input();
        self.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
        self.settle();
    }

    /// Clicks at `position` and returns what that pressed.
    fn click(&mut self, position: Point<Pixels>) -> Option<&'static str> {
        self.send(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        });
        self.send(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        self.send(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
        });
        self.pressed.take()
    }

    fn bounds(&mut self, id: &'static str) -> Bounds<Pixels> {
        self.update(|window, _| window.find(id).bounds())
    }

    fn segments(&mut self) -> Vec<Bounds<Pixels>> {
        let mut tabs = self.update(|window, _| snapshots(window));
        tabs.retain(|tab| tab.role() == Some(Role::Tab));
        tabs.sort_by_key(|tab| tab.bounds().left());
        tabs.iter().map(ElementSnapshot::bounds).collect()
    }
}

/// Places beside the segments, and the segment each belongs to.
fn beside_segments(pointer: &mut Pointer) -> Vec<(Point<Pixels>, Option<&'static str>)> {
    let [day, week, month] = pointer.segments()[..] else {
        panic!("three segments");
    };
    let track = pointer.bounds("track");
    assert_eq!(week.left() - day.right(), px(2.));
    let y = day.center().y;
    vec![
        (point(track.left() + px(1.), y), Some("Day")),
        (point(day.right() + px(0.5), y), Some("Day")),
        (point(week.left() - px(0.5), y), Some("Week")),
        (point(week.right() + px(0.5), y), Some("Week")),
        // The last segment is disabled, and the bar is wider than its tabs.
        (point(month.left() - px(0.5), y), None),
        (point(month.right() + px(2.), y), None),
        (point(month.right() + px(20.), y), None),
    ]
}

/// Places beside the controls of the toolbar, and the control each belongs to.
fn beside_controls(pointer: &mut Pointer) -> Vec<(Point<Pixels>, Option<&'static str>)> {
    let [undo, redo, bold, italic, share] =
        ["undo", "redo", "bold", "italic", "share"].map(|id| pointer.bounds(id));
    assert_eq!(redo.left() - undo.right(), px(4.));
    let y = undo.center().y;
    vec![
        (point(undo.left() - px(2.), y), Some("undo")),
        (point(undo.center().x, undo.top() - px(2.)), Some("undo")),
        (point(undo.right() + px(1.), y), Some("undo")),
        (point(redo.left() - px(1.), y), Some("redo")),
        // Around a group and in it.
        (point(redo.right() + px(1.), y), Some("redo")),
        (point(bold.left() - px(1.), y), Some("bold")),
        (point(bold.right() + px(1.), y), Some("bold")),
        (point(italic.left() - px(1.), y), Some("italic")),
        // A wide space belongs to no control, beyond the edges of the ones beside it.
        (point(share.left() - px(20.), y), None),
        (point(share.left() - px(1.), y), Some("share")),
    ]
}

#[sitka_gpui::test]
fn the_space_beside_a_control_presses_it(cx: &mut TestAppContext) {
    let mut pointer = Pointer::open(cx, Setting::Inherit);
    for (place, pressed) in beside_segments(&mut pointer) {
        assert_eq!(pointer.click(place), pressed, "{place:?}");
    }
    for (place, pressed) in beside_controls(&mut pointer) {
        assert_eq!(pointer.click(place), pressed, "{place:?}");
    }
    let week = pointer.segments()[1].center();
    assert_eq!(pointer.click(week), Some("Week"));
}

/// Raised segments take the room for their shadows out of the same space.
#[sitka_gpui::test]
fn the_space_beside_a_raised_segment_presses_it(cx: &mut TestAppContext) {
    cx.update(|cx| {
        sitka_gpui::init(cx);
        let config = serde_json::json!({"colors": {"control.style": "relief"}});
        let config = serde_json::from_value(config).unwrap();
        sitka_gpui::component::Theme::global_mut(cx).apply_config(&Rc::new(config));
    });
    let mut pointer = Pointer::open(cx, Setting::Inherit);
    for (place, pressed) in beside_segments(&mut pointer) {
        assert_eq!(pointer.click(place), pressed, "{place:?}");
    }
}

/// With the setting off, the space belongs to no control.
#[sitka_gpui::test]
fn the_space_beside_a_control_can_belong_to_none(cx: &mut TestAppContext) {
    let mut pointer = Pointer::open(cx, false.into());
    let places = beside_segments(&mut pointer);
    for (place, _) in places.into_iter().chain(beside_controls(&mut pointer)) {
        assert_eq!(pointer.click(place), None, "{place:?}");
    }
    let undo = pointer.bounds("undo").center();
    assert_eq!(pointer.click(undo), Some("undo"));
}
