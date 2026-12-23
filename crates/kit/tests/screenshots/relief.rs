use super::*;
use sitka_gpui::TestSupportExt as _;
use sitka_gpui::component::{
    input::NumberInput,
    tab::{Tab, TabBar},
};

/// Controls with raised parts in a frame, in a theme that raises them.
struct Raised {
    copies: Entity<InputState>,
}

impl Render for Raised {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = |id: &'static str, selected| {
            TabBar::new(id)
                .segmented()
                .selected_index(selected)
                .child(Tab::new().label("Day"))
                .child(Tab::new().label("Day"))
        };
        page(cx)
            .child(
                div()
                    .id("copies")
                    .test_support()
                    .flex()
                    .w(px(160.))
                    .child(NumberInput::new(&self.copies)),
            )
            .child(tabs("first", 0))
            // As wide as its tabs.
            .child(div().flex().child(tabs("last", 1)))
    }
}

fn raised(mode: ThemeMode) -> (ScreenshotApp, AnyWindowHandle) {
    let mut app = app(mode);
    app.update(|cx| {
        cx.set_reduce_motion(true);
        let mode = if mode.is_dark() { "dark" } else { "light" };
        let config = serde_json::json!({"mode": mode, "colors": {"control.style": "relief"}});
        Theme::global_mut(cx).apply_config(&Rc::new(serde_json::from_value(config).unwrap()));
    });
    let window = open(&mut app, (200., 156.), SCALE, |window, cx| Raised {
        copies: cx.new(|cx| InputState::new(window, cx).default_value("12")),
    });
    (app, window)
}

/// The device pixels of an element, `[left, top, right, bottom]`.
fn place(app: &mut ScreenshotApp, window: AnyWindowHandle, id: &'static str) -> [u32; 4] {
    app.capture(window).unwrap();
    let bounds = app
        .update_window(window, |_, window, _| window.find(id).bounds())
        .unwrap();
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
        .map(|edge| (f32::from(edge) * SCALE).round() as u32)
}

#[test]
fn raised_parts_in_a_frame() {
    for (mode, name) in [
        (ThemeMode::Light, "relief"),
        (ThemeMode::Dark, "relief-dark"),
    ] {
        let (mut app, window) = raised(mode);
        goldens().assert(name, &app.capture(window).unwrap());
    }
}

#[test]
fn the_step_buttons_shadows_stay_in_the_frame() {
    let (mut app, window) = raised(ThemeMode::Light);
    let [left, _, right, bottom] = place(&mut app, window, "copies");
    let image = app.capture(window).unwrap().image;
    let page = *image.get_pixel(2, 2);
    for y in bottom..bottom + 6 {
        for x in left - 6..right + 6 {
            assert_eq!(*image.get_pixel(x, y), page, "({x}, {y})");
        }
    }
}

/// The shadow is as dark at a segment's left as at its right, also where the track ends.
#[test]
fn a_raised_segment_has_its_shadow_at_both_sides() {
    let (mut app, window) = raised(ThemeMode::Light);
    let image = app.capture(window).unwrap().image;
    for (bar, ix) in [("first", 0usize), ("last", 1)] {
        let segment = app
            .update_window(window, |_, window, _| window.within(bar).find(ix).bounds())
            .unwrap();
        let [left, right] =
            [segment.left(), segment.right()].map(|x| (f32::from(x) * SCALE) as u32);
        let middle = (f32::from(segment.center().y) * SCALE) as u32;
        let gray = |x: u32| image.get_pixel(x, middle).0[0];
        let (before, after) = (gray(left - 1), gray(right));
        assert!(before.abs_diff(after) <= 2, "{bar}: {before} and {after}");
        assert!(gray(left - 4) > before + 4, "{bar}: {before} on the track");
    }
}
