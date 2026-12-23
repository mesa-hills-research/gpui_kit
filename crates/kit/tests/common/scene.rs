//! A window with a few elements, for tests that need no view of their own.
use sitka_gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Render, TestAppContext, Window,
    div, prelude::*, px, size, test::TestWindowExt as _,
};

type Content = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

struct Scene(Content);

impl Render for Scene {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child((self.0)(window, cx))
    }
}

/// Opens a window with what `build` returns in it, in an active window without motion.
pub fn open<F: Fn(&mut Window, &mut App) -> AnyElement + 'static>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> F,
) -> AnyWindowHandle {
    cx.update(sitka_gpui::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (handle, _) = super::open_window(cx, Some(size(px(600.), px(1000.))), |window, cx| {
        window.activate_window();
        let content = Box::new(build(window, cx));
        cx.new(|_| Scene(content))
    });
    draw(cx, handle.into());
    handle.into()
}

pub fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
}

pub fn act<R>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    act: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    let result = cx
        .update_window(window, |_, window, cx| act(window, cx))
        .unwrap();
    draw(cx, window);
    result
}
