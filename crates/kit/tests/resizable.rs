//! The handles between resizable panels, by mouse, by key, and for screen readers.
mod common;

use sitka_gpui::component::resizable::{
    ResizablePanelEvent, ResizableState, h_resizable, resizable_panel, v_resizable,
};
use sitka_gpui::test::TestWindowExt as _;
use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, Axis, Bounds, Context, Entity, InputEvent, KeyDownEvent,
    KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, Role, TestAppContext, Window,
    base::test_support::{ElementSnapshot, snapshots},
    div, point,
    prelude::*,
    px, size,
};
use std::{cell::Cell, rc::Rc};

/// Three panels in 600 px. The first is called "Files" and has 120 px at first, the second 280, and the last
/// one what's left.
struct Panels {
    axis: Axis,
    state: Entity<ResizableState>,
    is_middle_shown: bool,
    /// How many panels come after these.
    more: usize,
    /// How often `on_resize` was called.
    resized: Rc<Cell<usize>>,
}

impl Render for Panels {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let resized = self.resized.clone();
        let group = match self.axis {
            Axis::Horizontal => h_resizable("panels"),
            Axis::Vertical => v_resizable("panels"),
        };
        div().size(px(600.)).child(
            group
                .with_state(&self.state)
                .on_resize(move |_, _, _| resized.set(resized.get() + 1))
                .child(
                    resizable_panel()
                        .accessibility_label("Files")
                        .size(px(120.))
                        .size_range(px(100.)..px(300.))
                        .child(div().size_full()),
                )
                .child(
                    resizable_panel()
                        .size(px(280.))
                        .visible(self.is_middle_shown)
                        .child(div().size_full()),
                )
                .child(resizable_panel().size(px(200.)).child(div().size_full()))
                .children((0..self.more).map(|_| resizable_panel().child(div().size_full()))),
        )
    }
}

struct Hand<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    view: Entity<Panels>,
    /// How often the state said that a resize is over.
    ended: Rc<Cell<usize>>,
}

impl<'a> Hand<'a> {
    fn open(cx: &'a mut TestAppContext, axis: Axis) -> Self {
        cx.update(sitka_gpui::init);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, view) = common::open_window(cx, Some(size(px(600.), px(600.))), |_, cx| {
            let state = cx.new(|_| ResizableState::default());
            cx.new(|_| Panels {
                axis,
                state,
                is_middle_shown: true,
                more: 0,
                resized: Rc::default(),
            })
        });
        let ended: Rc<Cell<usize>> = Rc::default();
        cx.update(|cx| {
            let (state, ended) = (view.read(cx).state.clone(), ended.clone());
            cx.subscribe(&state, move |_, _: &ResizablePanelEvent, _| {
                ended.set(ended.get() + 1)
            })
            .detach()
        });
        let mut hand = Self {
            cx,
            window: window.into(),
            view,
            ended,
        };
        for _ in 0..3 {
            hand.update(|_, _| {});
        }
        hand
    }

    fn update<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| {
                let result = act(window, cx);
                window.render_frame(cx);
                result
            })
            .unwrap();
        self.cx.run_until_parked();
        result
    }

    fn send(&mut self, event: impl InputEvent) {
        let event = event.to_platform_input();
        self.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
    }

    fn handles(&mut self) -> Vec<ElementSnapshot> {
        let mut handles = self.update(|window, _| snapshots(window));
        handles.retain(|one| one.role() == Some(Role::Splitter));
        handles.sort_by_key(|one| (one.bounds().top(), one.bounds().left()));
        handles
    }

    fn sizes(&mut self) -> Vec<f32> {
        self.view.read_with(self.cx, |view, cx| {
            let sizes = view.state.read(cx).sizes();
            sizes.iter().map(|size| size.as_f32().round()).collect()
        })
    }

    /// Counts the resizes that ended since the last call, as both the group and its state tell them.
    fn ended(&mut self) -> usize {
        let resized = self.view.read_with(self.cx, |view, _| view.resized.take());
        assert_eq!(resized, self.ended.take());
        resized
    }

    fn move_to(&mut self, position: Point<Pixels>, pressed_button: Option<MouseButton>) {
        self.send(MouseMoveEvent {
            position,
            pressed_button,
            modifiers: Default::default(),
        });
    }

    fn press(&mut self, position: Point<Pixels>) {
        self.move_to(position, None);
        self.send(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
    }

    fn release(&mut self, position: Point<Pixels>) {
        self.send(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
        });
    }

    fn key_down(&mut self, key: &str) {
        self.send(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        });
    }

    fn key(&mut self, key: &str) {
        self.key_down(key);
        self.send(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
    }
}

/// The middle of the line that a handle draws.
fn line(handle: &ElementSnapshot) -> Point<Pixels> {
    let bounds: Bounds<Pixels> = handle.bounds();
    bounds.center()
}

const HELD: Option<MouseButton> = Some(MouseButton::Left);

#[sitka_gpui::test]
fn a_drag_that_comes_back_leaves_the_panels_as_they_were(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, Axis::Horizontal);
    assert_eq!(hand.sizes(), [120., 280., 200.]);
    // 3 px beside the line, which keeps its distance.
    let from = line(&hand.handles()[0]) + point(px(3.), px(0.));
    hand.press(from);
    hand.move_to(from + point(px(5.), px(0.)), HELD);
    assert_eq!(hand.sizes(), [125., 275., 200.]);
    // Past the most that the first panel can have.
    hand.move_to(from + point(px(400.), px(0.)), HELD);
    assert_eq!(hand.sizes(), [300., 100., 200.]);
    hand.move_to(from + point(px(10.), px(0.)), HELD);
    assert_eq!(hand.sizes(), [130., 270., 200.]);
    hand.release(from + point(px(10.), px(0.)));
    assert_eq!(hand.ended(), 1);

    // The second handle pushes the first panel, too, and it gets its size back.
    let from = line(&hand.handles()[1]);
    hand.press(from);
    hand.move_to(from - point(px(190.), px(0.)), HELD);
    assert_eq!(hand.sizes(), [110., 100., 390.]);
    hand.move_to(from, HELD);
    assert_eq!(hand.sizes(), [130., 270., 200.]);
    hand.release(from);
    assert_eq!(hand.ended(), 1);
}

#[sitka_gpui::test]
fn escape_puts_a_handle_back(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, Axis::Horizontal);
    let from = line(&hand.handles()[1]);
    hand.press(from);
    hand.move_to(from - point(px(250.), px(0.)), HELD);
    assert_eq!(hand.sizes(), [100., 100., 400.]);
    hand.key("escape");
    assert_eq!(hand.sizes(), [120., 280., 200.]);
    // The mouse is still down, and nothing follows it any more.
    hand.move_to(from - point(px(100.), px(0.)), HELD);
    hand.release(from - point(px(100.), px(0.)));
    assert_eq!(hand.sizes(), [120., 280., 200.]);
    assert_eq!(hand.ended(), 0);

    // The release went to another window.
    hand.press(from);
    hand.move_to(from + point(px(20.), px(0.)), HELD);
    hand.move_to(from + point(px(60.), px(0.)), None);
    assert_eq!(hand.sizes(), [120., 300., 180.]);
    assert_eq!(hand.ended(), 1);
}

/// A panel can come or go by itself while a handle is dragged. The handle then stays where it is.
#[sitka_gpui::test]
fn a_drag_ends_when_other_panels_show(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, Axis::Horizontal);
    let view = hand.view.clone();
    let show = |hand: &mut Hand, is_middle_shown: bool, more: usize| {
        for _ in 0..2 {
            hand.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.is_middle_shown = is_middle_shown;
                    view.more = more;
                    cx.notify();
                })
            });
        }
    };
    for (is_middle_shown, more) in [(true, 1), (true, 0), (false, 0), (true, 0)] {
        let from = line(&hand.handles()[0]);
        hand.press(from);
        hand.move_to(from + point(px(20.), px(0.)), HELD);
        show(&mut hand, is_middle_shown, more);
        let sizes = hand.sizes();
        hand.move_to(from + point(px(60.), px(0.)), HELD);
        hand.key("escape");
        assert_eq!(hand.sizes(), sizes);
        hand.release(from + point(px(60.), px(0.)));
        assert_eq!(hand.sizes(), sizes);
        assert_eq!(hand.ended(), 1);
    }
}

#[sitka_gpui::test]
fn the_keys_move_a_handle(cx: &mut TestAppContext) {
    for (axis, back, on) in [
        (Axis::Horizontal, "left", "right"),
        (Axis::Vertical, "up", "down"),
    ] {
        let mut hand = Hand::open(cx, axis);
        hand.key("tab");
        assert_eq!(hand.handles()[0].focused(), Some(true));
        hand.key(on);
        assert_eq!(hand.sizes(), [130., 270., 200.]);
        assert_eq!(hand.ended(), 1);
        // A held key moves on, and the end is told once.
        for _ in 0..3 {
            hand.key_down(back);
        }
        assert_eq!(hand.ended(), 0);
        hand.key(back);
        assert_eq!(hand.sizes(), [100., 300., 200.]);
        assert_eq!(hand.ended(), 1);
        // It's at the end of its way.
        hand.key(back);
        assert_eq!(hand.ended(), 0);
        hand.key("end");
        assert_eq!(hand.sizes(), [300., 100., 200.]);
        hand.key("home");
        assert_eq!(hand.sizes(), [100., 300., 200.]);
        assert_eq!(hand.ended(), 2);

        hand.key("tab");
        assert_eq!(hand.handles()[1].focused(), Some(true));
        hand.key("end");
        assert_eq!(hand.sizes(), [100., 400., 100.]);
        // The keys of the other axis, and those with Ctrl or Shift, are the application's.
        for key in ["pageup", "secondary-left", "shift-right"] {
            hand.key(key);
            assert_eq!(hand.sizes(), [100., 400., 100.], "{key}");
        }
    }
}

#[sitka_gpui::test]
fn a_handle_says_where_it_is(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, Axis::Horizontal);
    let names = |hand: &mut Hand| {
        let handles = hand.handles();
        let names = handles.iter().map(|one| one.label().unwrap().to_owned());
        names.collect::<Vec<_>>()
    };
    assert_eq!(names(&mut hand), ["Files", "Resize"]);

    // A panel that's hidden has no handle, and the ones beside it share theirs.
    let view = hand.view.clone();
    hand.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.is_middle_shown = false;
            cx.notify();
        })
    });
    hand.update(|_, _| {});
    assert_eq!(names(&mut hand), ["Files"]);
    hand.key("tab");
    let before = line(&hand.handles()[0]).x;
    hand.key("left");
    let after = line(&hand.handles()[0]).x;
    assert!(after < before, "{before:?} to {after:?}");
}
