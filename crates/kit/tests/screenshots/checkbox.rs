use super::*;
use sitka_gpui::component::{Size, checkbox::Checkbox};

struct Marks;

impl Render for Marks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sizes = [Size::XSmall, Size::Small, Size::Medium, Size::Large];
        page(cx).children(sizes.map(|size| {
            let checkbox = |id: &'static str| Checkbox::new(id).with_size(size);
            div()
                .id(size.as_str().to_string())
                .flex()
                .gap_3()
                .child(checkbox("off"))
                .child(checkbox("on").checked(true))
                .child(checkbox("mixed").indeterminate(true))
                .child(
                    checkbox("mixed-disabled")
                        .indeterminate(true)
                        .disabled(true),
                )
                .child(checkbox("label").indeterminate(true).label("All"))
        }))
    }
}

/// Each row is a size. It shows a checkbox that's unchecked, one that's checked, and three that are
/// mixed. The second of those is disabled, and the third has a label.
#[test]
fn checkbox_marks() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (190., 140.), SCALE, |_, _| Marks);
    goldens().assert("checkbox-marks", &app.capture(window).unwrap());
}
