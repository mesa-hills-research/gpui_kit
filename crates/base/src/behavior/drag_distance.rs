use gpui::{App, InteractiveElement, Pixels, px};

use super::{Behavior, Setting};

super::number! {
    /// How far the pointer has to move before a press becomes a drag. The default is 4 px, and letting go
    /// before that is a click.
    ///
    /// A hand moves the mouse a little during a click, and a drag takes the click away. When it's off, a
    /// drag begins after 2 px.
    pub struct DragDistance(Pixels);
}

impl DragDistance {
    /// Windows and Chromium's pages have the same. In recordings of 14 people, 1.0% of quick clicks moved
    /// farther, and 2.1% moved more than 2 px.
    const DEFAULT: Pixels = px(4.);

    /// The distance that GPUI has for something without a click to lose, such as a slider.
    const OFF: Pixels = px(2.);
}

impl Setting<DragDistance> {
    /// Gives the distance to `element`, unless it has one of its own.
    #[doc(hidden)]
    pub fn give_to(self, element: &mut impl InteractiveElement, cx: &App) {
        let own = &mut element.interactivity().drag_distance;
        if own.is_none() {
            let numbers = self.resolve(Behavior::global(cx).drag_distance);
            *own = Some(numbers.map_or(DragDistance::OFF, |numbers| {
                super::at_least_zero(numbers.0.unwrap_or(DragDistance::DEFAULT))
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::behavior::paths;
    use gpui::{
        AppContext as _, Context, IntoElement, Modifiers, MouseButton, Point, Render,
        StatefulInteractiveElement as _, Styled as _, TestAppContext, VisualTestContext, Window,
        div, point,
    };
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct File {
        drag_distance: Option<f32>,
        /// GPUI starts no drag by a finger.
        #[serde(default)]
        touch: bool,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Step {
        #[serde(rename = "at")]
        _at: f64,
        #[serde(rename = "move")]
        to: Place,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Place {
        x: f32,
        y: f32,
    }

    struct Row(Setting<DragDistance>);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut row = div()
                .id("row")
                .size_full()
                .on_click(|_, _, _| {})
                .on_drag((), |_, _, _, cx| cx.new(|_| gpui::Empty));
            self.0.give_to(&mut row, cx);
            row
        }
    }

    /// GPUI has the rule, so this plays the files through a window.
    #[gpui::test]
    fn paths(cx: &mut TestAppContext) {
        let cx = RefCell::new(cx);
        paths::play(
            "drag-distance",
            |file: File| {
                assert!(!file.touch);
                let own = file.drag_distance.map(|distance| px(distance).into());
                let mut cx = cx.borrow_mut();
                let window = cx.add_window(|_, _| Row(own.unwrap_or_default()));
                let mut window = VisualTestContext::from_window(window.into(), &cx);
                window.run_until_parked();
                // The drag of the last file.
                window.update(|window, cx| cx.stop_active_drag(window));
                (window, None)
            },
            |(window, pressed): &mut (VisualTestContext, Option<Point<Pixels>>), step: Step| {
                let to = point(px(step.to.x), px(step.to.y));
                if pressed.is_none() {
                    window.simulate_mouse_move(to, None, Modifiers::default());
                    window.simulate_mouse_down(to, MouseButton::Left, Modifiers::default());
                    *pressed = Some(to);
                } else {
                    window.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
                }
                let is_drag = window.update(|_, cx| cx.has_active_drag());
                json!({ "kind": if is_drag { "drag" } else { "press" } })
            },
        );
    }
}
