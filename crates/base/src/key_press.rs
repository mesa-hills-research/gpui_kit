//! Which key is being handled, whether it repeats, and whether Enter and Space are still down.
//!
//! One press of Enter or Space does one thing. If the key is still down when the thing it did moves
//! the focus, its repeats would go on to answer a dialog, run an item of a menu, or press the button
//! that has the focus next. X11 sends a repeat as it sends a press, so this goes by the release, and by
//! what the event says where a release can go missing.

use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::{App, KeyUpEvent, Keystroke, Window};

use crate::GlobalState;

/// A release can go to another application's window. Repeats start sooner than this on every system,
/// so after it the key counts as pressed anew.
const LONGEST_REPEAT_DELAY: Duration = Duration::from_secs(2);

/// How soon after a command a dialog can appear and still be what the key asked for. An application may
/// have to ask a server first.
const LATE_DIALOG: Duration = Duration::from_secs(1);

/// The event being handled now.
#[derive(Clone, Copy, Default, PartialEq)]
enum Handling {
    #[default]
    Nothing,
    KeyDown,
    KeyUp,
}

#[derive(Clone, Copy, Default)]
enum Key {
    #[default]
    Up,
    /// Down, and last seen then.
    Down(Instant),
    /// Down with its work done. It counts for nothing until it's released.
    Spent(Instant),
}

pub(crate) struct KeyPresses {
    is_followed: Cell<bool>,
    /// Whether the release of a key can go missing because of Cmd. Where it can, an event says whether it's a
    /// repeat.
    loses_releases: Cell<bool>,
    /// Whether that may have happened to the key that went down last.
    is_release_lost: Cell<bool>,
    handling: Cell<Handling>,
    /// When a key that gives a command last went down.
    last_command: Cell<Option<Instant>>,
    /// The key that went down last and when, until it's released.
    held: RefCell<Option<(String, Instant)>>,
    /// Whether the last key-down event was a repeat of a key that was down already.
    is_repeat: Cell<bool>,
    /// Whether the last press was one of a key and not of a mouse button.
    last_press_was_key: Cell<bool>,
    /// Whether the last key that went down is one that moves the focus.
    last_moves_focus: Cell<bool>,
    enter: Cell<Key>,
    space: Cell<Key>,
}

impl Default for KeyPresses {
    fn default() -> Self {
        Self {
            is_followed: Cell::default(),
            // A browser may run on a Mac.
            loses_releases: Cell::new(cfg!(any(target_os = "macos", target_family = "wasm"))),
            is_release_lost: Cell::default(),
            handling: Cell::default(),
            last_command: Cell::default(),
            held: RefCell::default(),
            is_repeat: Cell::default(),
            last_press_was_key: Cell::default(),
            last_moves_focus: Cell::default(),
            enter: Cell::default(),
            space: Cell::default(),
        }
    }
}

impl KeyPresses {
    fn release(&self, name: &str) {
        if let Some(key) = self.key(name) {
            key.set(Key::Up);
        }
    }

    fn key(&self, name: &str) -> Option<&Cell<Key>> {
        match name {
            "enter" => Some(&self.enter),
            "space" => Some(&self.space),
            _ => None,
        }
    }
}

/// Follows the keys. A window's [`Root`](crate::Root) reports the releases.
pub(crate) fn init(cx: &mut App) {
    if GlobalState::global(cx).keys.is_followed.replace(true) {
        return;
    }
    cx.intercept_keystrokes(|event, window, cx| {
        handle(Handling::KeyDown, cx);
        let now = cx.background_executor().now();
        let keys = &GlobalState::global(cx).keys;
        if !keys.last_press_was_key.replace(true) {
            window.refresh();
        }
        keys.last_moves_focus.set(moves_focus(&event.keystroke));
        if gives_command(&event.keystroke) {
            keys.last_command.set(Some(now));
        } else {
            keys.last_command.set(None);
        }
        let has_root = |context: &gpui::KeyContext| context.contains(crate::root::CONTEXT);
        let hears_releases = event.context_stack.iter().any(has_root);
        let name = &event.keystroke.key;
        let held = keys
            .held
            .replace(hears_releases.then(|| (name.clone(), now)));
        let is_still_down = held.is_some_and(|(held, seen)| {
            held == *name && now.duration_since(seen) < LONGEST_REPEAT_DELAY
        });
        // The release of a key isn't reported while Cmd is held. Once Cmd is up, the key repeats as if
        // without it.
        let was_lost = keys.is_release_lost.get();
        let is_lost = keys.loses_releases.get() && event.keystroke.modifiers.platform;
        keys.is_release_lost
            .set(is_lost || was_lost && event.is_held);
        if was_lost && !event.is_held {
            keys.is_repeat.set(false);
            keys.release(name);
        } else {
            keys.is_repeat.set(event.is_held || is_still_down);
        }
        // Only the last key that went down repeats, so these can't be repeating any more.
        for other in ["enter", "space"] {
            if other != name {
                keys.release(other);
            }
        }
        let Some(key) = keys.key(name).filter(|_| hears_releases) else {
            return;
        };
        match key.get() {
            Key::Spent(seen) if now.duration_since(seen) < LONGEST_REPEAT_DELAY => {
                key.set(Key::Spent(now));
                cx.stop_propagation();
            }
            _ => key.set(Key::Down(now)),
        }
    })
    .detach();
    // An application's own binding for Tab comes first.
    cx.observe_keystrokes(|event, window, cx| {
        if event.action.is_none() && event.context_stack.is_empty() {
            crate::root::focus_first(&event.keystroke, window, cx);
        }
    })
    .detach();
    // What the key did may have closed the window, and then its release goes nowhere.
    cx.on_window_closed(|cx, _| release_keys(cx)).detach();
}

/// Notes the event until what it leads to has run, the callbacks it defers included.
fn handle(handling: Handling, cx: &mut App) {
    GlobalState::global(cx).keys.handling.set(handling);
    cx.defer(|cx| {
        cx.defer(|cx| GlobalState::global(cx).keys.handling.set(Handling::Nothing));
    });
}

pub(crate) fn on_key_up(event: &KeyUpEvent, cx: &mut App) {
    handle(Handling::KeyUp, cx);
    let keys = &GlobalState::global(cx).keys;
    keys.release(&event.keystroke.key);
    keys.held
        .borrow_mut()
        .take_if(|(held, _)| *held == event.keystroke.key);
}

/// The keys were released, or their release goes somewhere else.
pub(crate) fn release_keys(cx: &App) {
    let keys = &GlobalState::global(cx).keys;
    keys.release("enter");
    keys.release("space");
    keys.held.take();
}

/// If Enter or Space is down, it does nothing more until it's released. Call this when a control has
/// used the key and the focus goes somewhere else, or a repeat would act on what has it next.
#[doc(hidden)]
pub fn spend_key(cx: &App) {
    let Some(state) = cx.try_global::<GlobalState>() else {
        return;
    };
    let now = cx.background_executor().now();
    for key in [&state.keys.enter, &state.keys.space] {
        if let Key::Down(seen) = key.get()
            && now.duration_since(seen) < LONGEST_REPEAT_DELAY
        {
            key.set(Key::Spent(now));
        }
    }
}

/// Whether what runs now comes from a repeat of a key that's held down. A highlight that goes around
/// from the last row to the first stops at the end then.
#[doc(hidden)]
pub fn is_key_repeat(cx: &App) -> bool {
    is_handling_key_down(cx)
        && cx
            .try_global::<GlobalState>()
            .is_some_and(|state| state.keys.is_repeat.get())
}

/// Whether the key called `name` is down with its work done. An interceptor has to ask, because it
/// hears of such a key too.
#[doc(hidden)]
pub fn is_key_spent(name: &str, cx: &App) -> bool {
    cx.try_global::<GlobalState>()
        .and_then(|state| state.keys.key(name))
        .is_some_and(|key| matches!(key.get(), Key::Spent(_)))
}

/// Whether a dialog that opens now was asked for with a key. Ask before the focus moves to it.
///
/// It was if the key is being handled now. If nothing is, it was if the last thing the user pressed,
/// a moment ago, was a key that gives a command. Someone who types, or moves through a list, asks for
/// no dialog.
#[doc(hidden)]
pub fn is_opened_by_key(window: &Window, cx: &App) -> bool {
    let Some(state) = cx.try_global::<GlobalState>() else {
        return false;
    };
    let now = cx.background_executor().now();
    let is_recent = |last: Instant| now.duration_since(last) < LATE_DIALOG;
    state.keys.handling.get() != Handling::Nothing
        || last_press_was_key(window, cx) && state.keys.last_command.get().is_some_and(is_recent)
}

/// Returns whether the user last pressed a key, and not a mouse button or a touch screen. Draw a focus
/// ring only then.
///
/// GPUI's [`Window::last_input_was_keyboard`] also turns false when the mouse moves, and a nudge of
/// the desk would hide where the focus is. In a window without a [`Root`](crate::Root), and on iOS and
/// Android, this follows that one.
pub fn last_press_was_key(window: &Window, cx: &App) -> bool {
    match cx.try_global::<GlobalState>() {
        Some(state) if !crate::is_mobile() && window.root::<crate::Root>().flatten().is_some() => {
            state.keys.last_press_was_key.get()
        }
        _ => window.last_input_was_keyboard(),
    }
}

/// A mouse button went down.
pub(crate) fn on_mouse_down(window: &mut Window, cx: &App) {
    let keys = &GlobalState::global(cx).keys;
    if keys.last_press_was_key.replace(false) {
        window.refresh();
    }
}

/// Whether the user is moving the focus with Tab or an arrow key. A dialog or a menu that closes
/// moves it too, and nobody asked for that control then.
pub(crate) fn is_moving_focus(window: &Window, cx: &App) -> bool {
    last_press_was_key(window, cx) && GlobalState::global(cx).keys.last_moves_focus.get()
}

fn moves_focus(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    !(modifiers.control || modifiers.alt || modifiers.platform)
        && matches!(
            keystroke.key.as_str(),
            "tab" | "up" | "down" | "left" | "right" | "home" | "end"
        )
}

fn gives_command(keystroke: &Keystroke) -> bool {
    let modifiers = &keystroke.modifiers;
    let is_function_key = keystroke
        .key
        .strip_prefix('f')
        .is_some_and(|number| number.parse::<u8>().is_ok());
    modifiers.control
        || modifiers.platform
        || modifiers.alt
        || is_function_key
        || matches!(keystroke.key.as_str(), "delete" | "backspace")
}

/// Whether a key going down started what runs now, as a key binding does.
pub(crate) fn is_handling_key_down(cx: &App) -> bool {
    cx.try_global::<GlobalState>()
        .is_some_and(|state| state.keys.handling.get() == Handling::KeyDown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Root;
    use gpui::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding,
        ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, actions, div,
    };
    use std::{cell::RefCell, rc::Rc};

    actions!(key_press_tests, [Send]);

    /// For each message, whether a dialog that opened then would take Enter at once.
    type Sent = Rc<RefCell<Vec<bool>>>;

    /// Sends a message by Enter or Cmd-Enter, once for each press.
    struct Composer {
        focus: FocusHandle,
        sent: Sent,
    }

    impl Render for Composer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let sent = self.sent.clone();
            div().size_full().child(
                div()
                    .key_context("Composer")
                    .track_focus(&self.focus)
                    .on_action(move |_: &Send, window, cx| {
                        sent.borrow_mut().push(is_opened_by_key(window, cx));
                        spend_key(cx);
                    }),
            )
        }
    }

    fn composer(cx: &mut TestAppContext, loses_releases: bool) -> (&mut VisualTestContext, Sent) {
        cx.update(|cx| {
            crate::init(cx);
            cx.bind_keys(
                ["enter", "cmd-enter", "space"]
                    .map(|key| KeyBinding::new(key, Send, Some("Composer"))),
            );
            GlobalState::global(cx)
                .keys
                .loses_releases
                .set(loses_releases);
        });
        let sent = Sent::default();
        let (_, cx) = cx.add_window_view({
            let sent = sent.clone();
            move |window, cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                Root::new(cx.new(|_| Composer { focus, sent }), window, cx)
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (cx, sent)
    }

    fn key_down(cx: &mut VisualTestContext, key: &str) {
        send_key(cx, key, false);
    }

    fn send_key(cx: &mut VisualTestContext, key: &str, is_held: bool) {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held,
            prefer_character_input: false,
        });
    }

    /// macOS doesn't report the release of Enter while Cmd is held, but it says what's a repeat.
    #[gpui::test]
    fn a_press_after_cmd_enter_counts_without_a_release(cx: &mut TestAppContext) {
        let (cx, sent) = composer(cx, true);
        key_down(cx, "cmd-enter");
        assert_eq!(*sent.borrow(), [true]);
        // Cmd comes up first, and Enter goes on without it.
        for key in ["cmd-enter", "enter", "enter"] {
            send_key(cx, key, true);
            assert_eq!(*sent.borrow(), [true], "a held Enter does one thing");
        }
        key_down(cx, "enter");
        assert_eq!(*sent.borrow(), [true, true]);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        });
        // Twice in a row with Cmd.
        key_down(cx, "cmd-enter");
        key_down(cx, "cmd-enter");
        assert_eq!(sent.borrow().len(), 4);
    }

    #[gpui::test]
    fn the_release_ends_a_press(cx: &mut TestAppContext) {
        let (cx, sent) = composer(cx, false);
        for key in ["cmd-enter", "enter"] {
            key_down(cx, key);
            assert_eq!(*sent.borrow(), [true]);
        }
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        });
        key_down(cx, "enter");
        assert_eq!(*sent.borrow(), [true, true]);
    }
}
