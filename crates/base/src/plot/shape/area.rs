// @reference: https://d3js.org/d3-shape/area

use gpui::{Background, Bounds, Path, PathBuilder, Pixels, Point, Window, px};

use crate::plot::{Curve, PathCache, ShapeKey, origin_point};

use super::runs;

#[allow(clippy::type_complexity)]
pub struct Area<T> {
    data: Vec<T>,
    x: Box<dyn Fn(&T) -> Option<f32>>,
    y0: Option<f32>,
    y1: Box<dyn Fn(&T) -> Option<f32>>,
    fill: Background,
    stroke: Background,
    curve: Curve,
}

impl<T> Default for Area<T> {
    fn default() -> Self {
        Self {
            data: Vec::new(),
            x: Box::new(|_| None),
            y0: None,
            y1: Box::new(|_| None),
            fill: Default::default(),
            stroke: Default::default(),
            curve: Curve::default(),
        }
    }
}

impl<T> Area<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the data of the Area.
    pub fn data<I>(mut self, data: I) -> Self
    where
        I: IntoIterator<Item = T>,
    {
        self.data = data.into_iter().collect();
        self
    }

    /// Set the x of the Area. The area leaves a datum out when `x` or `y1` returns `None`, and has a gap there
    /// when one of them isn't a finite number.
    pub fn x<F>(mut self, x: F) -> Self
    where
        F: Fn(&T) -> Option<f32> + 'static,
    {
        self.x = Box::new(x);
        self
    }

    /// Set the y0 of the Area.
    pub fn y0(mut self, y0: f32) -> Self {
        self.y0 = Some(y0);
        self
    }

    /// Set the y1 of the Area.
    pub fn y1<F>(mut self, y1: F) -> Self
    where
        F: Fn(&T) -> Option<f32> + 'static,
    {
        self.y1 = Box::new(y1);
        self
    }

    /// Set the fill color of the Area.
    pub fn fill(mut self, fill: impl Into<Background>) -> Self {
        self.fill = fill.into();
        self
    }

    /// Set the stroke color of the Area.
    pub fn stroke(mut self, stroke: impl Into<Background>) -> Self {
        self.stroke = stroke.into();
        self
    }

    /// Set how the Area's top line connects its points. Defaults to
    /// [`Curve::Natural`].
    pub fn curve(mut self, curve: Curve) -> Self {
        self.curve = curve;
        self
    }

    fn path(&self, bounds: &Bounds<Pixels>) -> (Option<Path<Pixels>>, Option<Path<Pixels>>) {
        let origin = bounds.origin;
        let mut area_builder = PathBuilder::fill();
        let mut line_builder = PathBuilder::stroke(px(1.));

        let points: Vec<_> = (self.data.iter())
            .filter_map(|v| Some(((self.x)(v)?, (self.y1)(v)?)))
            .map(|(x, y)| {
                let is_number = x.is_finite() && y.is_finite();
                is_number.then(|| origin_point(px(x), px(y), origin))
            })
            .collect();

        let mut is_empty = true;
        for points in runs(&points) {
            is_empty = false;
            self.trace(&points, origin, &mut area_builder, &mut line_builder);
        }
        if is_empty {
            return (None, None);
        }
        (area_builder.build().ok(), line_builder.build().ok())
    }

    /// The space below points without a gap, and the line through them.
    fn trace(
        &self,
        points: &[Point<Pixels>],
        origin: Point<Pixels>,
        area_builder: &mut PathBuilder,
        line_builder: &mut PathBuilder,
    ) {
        if points.len() == 1 {
            area_builder.move_to(points[0]);
            return line_builder.move_to(points[0]);
        }

        match self.curve {
            Curve::Natural => {
                area_builder.move_to(points[0]);
                line_builder.move_to(points[0]);
                let n = points.len();
                for i in 0..n - 1 {
                    let p0 = if i == 0 { points[0] } else { points[i - 1] };
                    let p1 = points[i];
                    let p2 = points[i + 1];
                    let p3 = if i + 2 < n {
                        points[i + 2]
                    } else {
                        points[n - 1]
                    };

                    // Catmull-Rom to Bezier
                    let c1 = Point::new(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
                    let c2 = Point::new(p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0);

                    area_builder.cubic_bezier_to(p2, c1, c2);
                    line_builder.cubic_bezier_to(p2, c1, c2);
                }
            }
            Curve::Linear => {
                area_builder.move_to(points[0]);
                line_builder.move_to(points[0]);
                for p in &points[1..] {
                    area_builder.line_to(*p);
                    line_builder.line_to(*p);
                }
            }
            Curve::StepAfter => {
                area_builder.move_to(points[0]);
                line_builder.move_to(points[0]);
                for (i, p) in points.windows(2).enumerate() {
                    area_builder.line_to(Point::new(p[1].x, p[0].y));
                    line_builder.line_to(Point::new(p[1].x, p[0].y));
                    // Don't draw the vertical line for the last point
                    if i < points.len() - 2 {
                        area_builder.line_to(p[1]);
                        line_builder.line_to(p[1]);
                    }
                }
            }
        }

        // Close path
        if let ([first, .., last], Some(y0)) = (points, self.y0) {
            area_builder.line_to(Point::new(last.x, origin.y + px(y0)));
            area_builder.line_to(Point::new(first.x, origin.y + px(y0)));
            area_builder.close();
        }
    }

    /// Paint the area. The `fill` and `line` caches hold the tessellated fill
    /// and stroke for reuse until the projected points, baseline, or curve style
    /// changes. See [`Line::paint_cached`](super::Line::paint_cached).
    pub fn paint_cached(
        &self,
        bounds: &Bounds<Pixels>,
        fill: &mut PathCache,
        line: &mut PathCache,
        window: &mut Window,
    ) {
        let mut key = ShapeKey::new((self.curve, self.y0.map(f32::to_bits)));
        for v in self.data.iter() {
            if let (Some(x), Some(y)) = ((self.x)(v), (self.y1)(v)) {
                key.f32(x).f32(y);
            }
        }
        let key = key.finish();
        let local = Bounds::new(Point::default(), bounds.size);
        // A cache miss builds both paths. Save the stroke for the second cache
        // rather than building it again.
        let mut stroke_path = None;
        let fill_path = fill.get(key, bounds.origin, || {
            let (area, stroke) = self.path(&local);
            stroke_path = Some(stroke);
            area
        });
        let line_path = line.get(key, bounds.origin, || {
            stroke_path.take().unwrap_or_else(|| self.path(&local).1)
        });
        if let Some(area) = fill_path {
            window.paint_path(area, self.fill);
        }
        if let Some(line) = line_path {
            window.paint_path(line, self.stroke);
        }
    }

    /// Paint the Area.
    pub fn paint(&self, bounds: &Bounds<Pixels>, window: &mut Window) {
        let (area, line) = self.path(bounds);

        if let Some(area) = area {
            window.paint_path(area, self.fill);
        }
        if let Some(line) = line {
            window.paint_path(line, self.stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gpui::{point, size};

    #[test]
    fn an_area_has_a_gap_where_a_value_is_not_a_number() {
        for curve in [Curve::Natural, Curve::Linear, Curve::StepAfter] {
            let area = |values: &[f32]| {
                let bounds = Bounds::new(point(px(5.), px(5.)), size(px(100.), px(100.)));
                let area = Area::new()
                    .data(values.iter().copied().enumerate())
                    .x(|(ix, _)| Some(*ix as f32 * 10.))
                    .y0(50.)
                    .y1(|(_, value)| Some(*value))
                    .curve(curve);
                let (area, line) = area.path(&bounds);
                (area.map(|path| path.bounds), line.is_some())
            };
            let places = |left: f32, right: f32| {
                Bounds::from_corners(point(px(left), px(6.)), point(px(right), px(55.)))
            };
            // The area begins and ends at the points beside the gaps.
            let values = [f32::NAN, 1., 2., f32::INFINITY];
            assert_eq!(area(&values), (Some(places(15., 25.)), true), "{curve:?}");
            let values = [1., 1., f32::NAN, 1., 1.];
            assert_eq!(area(&values), (Some(places(5., 45.)), true), "{curve:?}");
            assert_eq!(area(&[f32::NAN; 3]), (None, false));
        }
    }
}
