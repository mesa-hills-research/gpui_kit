use super::*;

struct FieldButtons {
    amount: Entity<InputState>,
    loading: Entity<InputState>,
    password: Entity<InputState>,
    disabled: Entity<InputState>,
}

impl FieldButtons {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut state =
            |value: &'static str| cx.new(|cx| InputState::new(window, cx).default_value(value));
        let (amount, loading) = (state("72"), state("72"));
        let (password, disabled) = (state("secret"), state("secret"));
        loading.update(cx, |state, cx| state.set_loading(true, window, cx));
        for state in [&password, &disabled] {
            state.update(cx, |state, cx| state.set_masked(true, window, cx));
        }
        Self {
            amount,
            loading,
            password,
            disabled,
        }
    }
}

impl Render for FieldButtons {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let amount = |state, id: &'static str| {
            Input::new(state)
                .id(id)
                .cleanable(true)
                .loading_delay(false)
                .mask_toggle()
                .suffix("kg")
        };
        page(cx)
            .child(amount(&self.amount, "amount"))
            .child(amount(&self.loading, "loading"))
            .child(Input::new(&self.password).id("password").mask_toggle())
            .child(
                Input::new(&self.disabled)
                    .id("disabled")
                    .mask_toggle()
                    .disabled(true),
            )
    }
}

fn window() -> (ScreenshotApp, AnyWindowHandle) {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (240., 200.), SCALE, FieldButtons::new);
    (app, window)
}

/// The pixels of a field, `[left, top, right, bottom]` in device pixels.
fn place(app: &mut ScreenshotApp, window: AnyWindowHandle, id: &'static str) -> [u32; 4] {
    let bounds = app
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).bounds()
        })
        .unwrap();
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
        .map(|edge| (f32::from(edge) * SCALE) as u32)
}

/// A field that can be cleared, one that loads, a password, and one that's disabled. The keyboard has the
/// focus on the button that shows the password.
#[test]
fn buttons_in_fields() {
    let (mut app, window) = window();
    act(&mut app, window, |window, cx| {
        window.click("password", cx);
        window.press("tab", cx);
    });
    goldens().assert("field-buttons", &app.capture(window).unwrap());
}

#[test]
fn a_spinner_takes_the_place_of_the_clear_button() {
    let (mut app, window) = window();
    let [left, top, right, bottom] = place(&mut app, window, "amount");
    let below = place(&mut app, window, "loading")[1] - top;
    let screenshot = app.capture(window).unwrap();
    // The unit is last, 16 px wide, and the clear button is before it.
    let at = right - (10 + 16 + 6 + 12) * SCALE as u32;
    for y in top..bottom {
        for x in (left..at - 6).chain(right - 28 * SCALE as u32..right) {
            assert_eq!(
                screenshot.image.get_pixel(x, y),
                screenshot.image.get_pixel(x, y + below),
                "({x}, {y})"
            );
        }
    }
}

#[test]
fn the_button_of_a_disabled_password_doesnt_light_up() {
    let (mut app, window) = window();
    let before = app.capture(window).unwrap();
    act(&mut app, window, |window, cx| {
        window.within("disabled").hover("toggle-mask", cx)
    });
    assert_same_outside(&before, &app.capture(window).unwrap(), None);
}

struct Find(Entity<EditorState>);

impl Render for Find {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(Editor::new(&self.0).h(px(136.)))
    }
}

/// The panel follows the corners of the frame it's in, and its line goes from edge to edge.
#[test]
fn find_panel() {
    for (mode, name) in [
        (ThemeMode::Light, "find-panel"),
        (ThemeMode::Dark, "find-panel-dark"),
    ] {
        let mut app = app(mode);
        app.update(|cx| {
            cx.set_reduce_motion(true);
            Theme::global_mut(cx).radius = px(10.);
        });
        let window = open(&mut app, (420., 168.), SCALE, |window, cx| {
            let value = "let total = 1;\nlet left = total;";
            let state = cx.new(|cx| {
                let state = EditorState::new(window, cx).default_value(value);
                state.searchable(true)
            });
            state.update(cx, |state, cx| {
                state.open_search(true, cx);
                state.set_search_query("total", true, cx);
            });
            Find(state)
        });
        goldens().assert(name, &app.capture(window).unwrap());
    }
}
