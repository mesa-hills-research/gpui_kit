use gpui::{App, ElementId, Window};
use gpui_base::behavior::{LoadingDelay, LoadingState, Setting};

use crate::loading::resolve_loading_delay;

/// Where the part of an indicator starts that stands still while it loads, if motion is reduced. It ends
/// as far from the other end.
pub(super) const STILL_START: f32 = 0.325;

/// How an indicator with `loading` looks now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum LoadingLook {
    /// It shows its value. That's the last one it had while it waits to show that it's loading.
    Value(f32),
    /// It came up loading and doesn't show yet.
    Hidden,
    Loading,
}

/// What an indicator keeps between frames.
#[derive(Default)]
struct ProgressState {
    loading: LoadingState,
    /// The value it last showed. `None` until it has shown one.
    value: Option<f32>,
}

pub(super) fn loading_look(
    id: ElementId,
    is_loading: bool,
    value: f32,
    loading_delay: Setting<LoadingDelay>,
    window: &mut Window,
    cx: &mut App,
) -> LoadingLook {
    let state = window.use_keyed_state((id, "loading"), cx, |_, _| ProgressState::default());
    let delay = resolve_loading_delay(loading_delay, cx);
    state.update(cx, |state, cx| {
        if !is_loading {
            state.value = Some(value);
        }
        let is_active = is_loading || state.loading.is_active();
        if is_active && state.loading.shows(is_loading, delay, cx) {
            return LoadingLook::Loading;
        }
        state.value.map_or(LoadingLook::Hidden, LoadingLook::Value)
    })
}
