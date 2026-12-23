use gpui::{Pixels, Point, px};

super::number! {
    /// How far the pointer has to move after a key before it takes the highlight back. The default is
    /// 4 px.
    ///
    /// A list that a key scrolls brings another row under a pointer that lies still, and a bump of the
    /// desk moves the pointer a little. Neither is meant for the row. When it's off, any move takes
    /// the highlight.
    pub struct PointerSlack(Pixels);
}

impl PointerSlack {
    /// In recordings of 14 people, 7% of the moves after a second's rest went no farther.
    const DEFAULT: Pixels = px(4.);

    #[doc(hidden)]
    pub fn distance(self) -> Pixels {
        super::at_least_zero(self.0.unwrap_or(Self::DEFAULT))
    }
}

/// Whether the pointer may take the highlight of a list. After a key, it has to move away from where
/// it lay.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerRest {
    last: Option<Point<Pixels>>,
    /// Where the pointer lay when the last key came, until it has moved away from there.
    rest: Option<Point<Pixels>>,
}

impl PointerRest {
    /// For a list that just came up while the pointer lies at `point`. The highlight goes to the
    /// pointer only when it moves, as after a key.
    pub fn at(point: Point<Pixels>) -> Self {
        Self {
            last: Some(point),
            rest: Some(point),
        }
    }

    pub fn key(&mut self) {
        self.rest = self.last;
    }

    /// A press counts at once.
    pub fn pressed(&mut self, point: Point<Pixels>) {
        self.last = Some(point);
        self.rest = None;
    }

    /// Returns whether the pointer takes the highlight. Tell it about moves outside the list too.
    pub fn moved(&mut self, to: Point<Pixels>, slack: PointerSlack) -> bool {
        // Some systems report a move when the content under the pointer moves.
        let is_still = self.last.replace(to) == Some(to);
        let is_near = |rest: Point<Pixels>| {
            let (x, y) = (f64::from(to.x - rest.x), f64::from(to.y - rest.y));
            let distance = f64::from(slack.distance());
            x * x + y * y <= distance * distance
        };
        if is_still || self.rest.is_some_and(is_near) {
            return false;
        }
        self.rest = None;
        true
    }

    /// Whether the pointer has yet to move away from where it lay.
    pub fn is_waiting(&self) -> bool {
        self.rest.is_some()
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
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct File {
        pointer_slack: Option<f64>,
        /// Where the pointer lay when the list came up.
        pointer: Option<Place>,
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

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Input {
        Move(Place),
        Press(Place),
        Key(String),
    }

    #[derive(Deserialize)]
    struct Step {
        #[serde(flatten)]
        input: Input,
    }

    #[test]
    fn paths() {
        paths::play(
            "pointer-slack",
            |file: File| {
                let slack = file.pointer_slack;
                let slack = PointerSlack(slack.map(|slack| px(slack as f32)));
                let rest = file.pointer.map(|place| PointerRest::at(place.into()));
                (slack, rest.unwrap_or_default())
            },
            |(slack, rest), step: Step| match step.input {
                Input::Move(place) => json!({ "takes": rest.moved(place.into(), *slack) }),
                Input::Press(place) => {
                    rest.pressed(place.into());
                    json!({ "takes": true })
                }
                Input::Key(key) => {
                    assert!(!key.is_empty());
                    rest.key();
                    json!({ "takes": false })
                }
            },
        );
    }

    #[test]
    fn an_unusual_distance_is_a_distance() {
        for (slack, takes) in [(f32::NAN, true), (-3., true), (f32::INFINITY, false)] {
            let mut rest = PointerRest::at(point(px(10.), px(10.)));
            let slack = PointerSlack(Some(px(slack)));
            assert!(!rest.moved(point(px(10.), px(10.)), slack));
            assert_eq!(rest.moved(point(px(10.), px(11.)), slack), takes);
        }
    }
}
