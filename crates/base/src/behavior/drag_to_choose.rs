use gpui::{Pixels, Point, px};

super::switch! {
    /// Whether a press can open a menu, move to a row, and choose it by letting go.
    ///
    /// The press that opens the menu has to move more than 12 px, or it was a click and the menu stays
    /// open. When it's off, a menu needs a click for every step.
    pub struct DragToChoose;
}

/// How far the press that opened a list has to go before letting go chooses something. A context menu
/// opens with its first row beside the pointer, and a click that slips must not run it. In recordings of
/// 14 people, 1.0% of the quick clicks moved more than 4 px and 0.4% more than 10.
const DISTANCE: Pixels = px(12.);

/// A press that a list has to do with.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListPress {
    pub at: Point<Pixels>,
    /// Whether it opened the list. Otherwise it began in the list.
    pub opened: bool,
}

/// What the pointer is over.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Over {
    /// The highlighted row, if it can be chosen.
    Row,
    /// Anything else in the list, such as a label, a disabled row, or one that opens a submenu. On the
    /// way to a submenu, the pointer crosses rows that aren't highlighted.
    List,
    /// What opened the list.
    Trigger,
    Outside,
}

/// What letting go does.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Release {
    /// The list stays open.
    Stay,
    /// The row under the pointer is chosen.
    Choose,
    /// The list closes, and nothing is chosen.
    Close,
}

impl ListPress {
    pub fn release(self, to: Point<Pixels>, over: Over) -> Release {
        let (x, y) = (f64::from(to.x - self.at.x), f64::from(to.y - self.at.y));
        let distance = f64::from(DISTANCE);
        if self.opened && x * x + y * y <= distance * distance {
            return Release::Stay;
        }
        match over {
            Over::Row => Release::Choose,
            Over::Outside if self.opened => Release::Close,
            Over::List | Over::Trigger | Over::Outside => Release::Stay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::paths;
    use gpui::point;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {}

    #[derive(Deserialize)]
    struct Step {
        press: Option<Place>,
        /// `list` for a press that began in the list.
        r#in: Option<String>,
        release: Option<Place>,
        over: Option<String>,
    }

    #[derive(Clone, Copy, Deserialize)]
    struct Place {
        x: f64,
        y: f64,
    }

    impl From<Place> for Point<Pixels> {
        fn from(place: Place) -> Self {
            point(px(place.x as f32), px(place.y as f32))
        }
    }

    #[test]
    fn paths() {
        paths::play(
            "drag-to-choose",
            |File {}| None,
            |press, step: Step| {
                if let Some(at) = step.press {
                    let opened = match step.r#in.as_deref() {
                        None => true,
                        Some("list") => false,
                        Some(place) => panic!("a press in {place:?}"),
                    };
                    let at = at.into();
                    *press = Some(ListPress { at, opened });
                    return json!({});
                }
                let over = match step.over.as_deref() {
                    Some("row") => Over::Row,
                    Some("menu") => Over::List,
                    Some("trigger") => Over::Trigger,
                    Some("outside") => Over::Outside,
                    over => panic!("over {over:?}"),
                };
                let to = step.release.unwrap().into();
                let release = press.take().unwrap().release(to, over);
                json!({ "answer": match release {
                    Release::Stay => "stay",
                    Release::Choose => "choose",
                    Release::Close => "close",
                }})
            },
        );
    }
}
