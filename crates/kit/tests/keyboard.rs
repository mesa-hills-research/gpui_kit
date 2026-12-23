//! Which control a key reaches when a dialog or a popup is open.

#[path = "keyboard/combobox.rs"]
mod combobox;
mod common;
#[path = "keyboard/dialog.rs"]
mod dialog;
#[path = "keyboard/focus.rs"]
mod focus;
#[path = "keyboard/list.rs"]
mod list;
#[path = "keyboard/menu.rs"]
mod menu;
#[path = "keyboard/popover.rs"]
mod popover;
#[path = "keyboard/select.rs"]
mod select;

use std::{cell::RefCell, rc::Rc, time::Duration};

use sitka_gpui::test::TestWindowExt as _;
use sitka_gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, FocusHandle, KeyDownEvent,
    KeyUpEvent, Keystroke, PlatformInput, Render, TestAppContext, Window, div, prelude::*, px,
    size,
};

/// What the controls of a test reported, in order.
type Log = Rc<RefCell<Vec<&'static str>>>;

fn say(log: &Log, what: &'static str) {
    log.borrow_mut().push(what);
}

struct Scene {
    /// Has the focus at first, as something in an application does.
    focus: FocusHandle,
    content: Box<dyn Fn(&mut Window, &mut App) -> AnyElement>,
}

impl Render for Scene {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .child((self.content)(window, cx))
    }
}

/// Opens a window that draws `scene`.
fn open<E: IntoElement>(
    cx: &mut TestAppContext,
    scene: impl Fn(&mut Window, &mut App) -> E + 'static,
) -> AnyWindowHandle {
    open_with(cx, |_, _| scene)
}

/// Opens a window that draws the scene `build` makes in it.
fn open_with<E: IntoElement, F: Fn(&mut Window, &mut App) -> E + 'static>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> F,
) -> AnyWindowHandle {
    cx.update(sitka_gpui::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (handle, _) = common::open_window(cx, Some(size(px(600.), px(500.))), |window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let scene = build(window, cx);
        cx.new(|_| Scene {
            focus,
            content: Box::new(move |window, cx| scene(window, cx).into_any_element()),
        })
    });
    let handle = handle.into();
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
}

/// Presses each key in turn, and lets what it started finish.
fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &[&str]) {
    for key in keys {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .unwrap();
        settle(cx, window);
    }
}

/// Draws what changed, and lets enough time pass for a new dialog to take a click.
fn settle(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

/// Holds a key down until it has repeated a few times, and lets go. A window system may send the
/// repeats as new presses.
fn hold(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    let keystroke = Keystroke::parse(key).unwrap();
    let mut send = |event: PlatformInput| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.executor().advance_clock(Duration::from_millis(300));
    };
    for _ in 0..4 {
        send(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }));
    }
    send(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
}
