use gpui::{Pixels, px};

use super::at_least_zero;

super::numbers! {
    /// How a list scrolls while something is dragged near its edges.
    ///
    /// Without it, a drag can't reach a place that's out of sight. The list scrolls once the drag has
    /// been near an edge for 200 ms, and faster the closer it is.
    pub struct EdgeScroll {
        /// How close to an edge the drag has to be. The default is 32 px, and it's never more than a
        /// quarter of the list.
        zone: Pixels,
        /// How far the list scrolls in a second when the drag is at the edge or past it. The default
        /// is 840 px.
        speed: Pixels,
    }
}

impl EdgeScroll {
    /// GTK has 30 px, VS Code 35, and Chromium 20.
    const ZONE: Pixels = px(32.);

    /// VS Code's 14 px a frame, at 60 frames a second.
    const SPEED: Pixels = px(840.);
}

/// How long the drag has to be near an edge, in ms. One that only passes through it doesn't scroll the
/// list. Chromium waits as long.
const WAIT: f64 = 200.;

/// The most that a list scrolls in a second. It keeps an endless speed from becoming NaN.
const TOP_SPEED: f64 = 1e6;

/// Decides how fast a list scrolls during a drag. Times are in milliseconds from any fixed start.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct EdgePull {
    /// The edge that the drag is near, -1 for the start of the list and 1 for its end, and since when.
    near: Option<(f64, f64)>,
}

impl EdgePull {
    /// The drag is at `at`, on the axis that the list scrolls along. Returns the speed in pixels a
    /// second, below zero toward the start of the list.
    pub fn drag(
        &mut self,
        at: f64,
        (start, length): (f64, f64),
        numbers: EdgeScroll,
        time: f64,
    ) -> f64 {
        let number = |own: Option<Pixels>, kit| f64::from(at_least_zero(own.unwrap_or(kit)));
        let zone = number(numbers.zone, EdgeScroll::ZONE).min(length / 4.);
        let speed = number(numbers.speed, EdgeScroll::SPEED).min(TOP_SPEED);
        let (before, after) = (start + zone - at, at - (start + length - zone));
        let side = match () {
            _ if zone <= 0. => None,
            _ if before > 0. => Some(-1.),
            _ if after > 0. => Some(1.),
            _ => None,
        };
        let Some(side) = side else {
            self.near = None;
            return 0.;
        };
        let since = match self.near {
            Some((near, since)) if near == side => since,
            _ => time,
        };
        self.near = Some((side, since));
        if time < since + WAIT {
            return 0.;
        }
        side * speed * (before.max(after) / zone).min(1.)
    }

    /// When the list starts to scroll if the drag stays near the edge.
    pub fn starts_at(&self) -> Option<f64> {
        self.near.map(|(_, since)| since + WAIT)
    }

    /// The drag ended, or it's no longer the list's.
    pub fn leave(&mut self) {
        self.near = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::paths;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct File {
        #[serde(default)]
        edge_scroll: Numbers,
        list: List,
    }

    #[derive(Default, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Numbers {
        zone: Option<f32>,
        speed: Option<f32>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct List {
        y: f64,
        height: f64,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Step {
        at: f64,
        drag: f64,
    }

    #[test]
    fn paths() {
        paths::play(
            "edge-scroll",
            |file: File| {
                let numbers = EdgeScroll {
                    zone: file.edge_scroll.zone.map(px),
                    speed: file.edge_scroll.speed.map(px),
                };
                (EdgePull::default(), numbers, file.list)
            },
            |(pull, numbers, list), step: Step| {
                let list = (list.y, list.height);
                json!({ "speed": pull.drag(step.drag, list, *numbers, step.at) })
            },
        );
    }

    #[test]
    fn odd_numbers_scroll_at_a_finite_speed() {
        let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5., 0., 1e-40];
        for (zone, speed) in odd.iter().flat_map(|zone| odd.map(|speed| (*zone, speed))) {
            let numbers = EdgeScroll::new().zone(px(zone)).speed(px(speed));
            for length in [0., 1e-300, 320.] {
                let mut pull = EdgePull::default();
                for (step, at) in [-1e300, 0., 1., length / 2., length, 1e300]
                    .into_iter()
                    .enumerate()
                {
                    pull.drag(at, (0., length), numbers, step as f64 * 1000.);
                    let speed = pull.drag(at, (0., length), numbers, step as f64 * 1000. + 500.);
                    assert!(speed.abs() <= TOP_SPEED, "{zone}, {speed}, {length}, {at}");
                }
            }
        }
    }
}
