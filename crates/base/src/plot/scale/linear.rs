// @reference: https://d3js.org/d3-scale/linear

use itertools::Itertools;

use super::{PlotValue, Scale};

#[derive(Clone)]
pub struct ScaleLinear<T> {
    domain_start: T,
    domain_diff: T,
    range_start: f32,
    range_diff: f32,
}

impl<T: PlotValue> ScaleLinear<T> {
    /// Map the smallest `domain` value to `range[0]` and the largest to
    /// `range[1]`. Reverse the range (for example, `[height, 0.]`) to place
    /// larger values higher. Values that aren't finite numbers don't count.
    pub fn new(domain: impl IntoIterator<Item = T>, range: [f32; 2]) -> Self {
        let (domain_start, domain_end) = domain
            .into_iter()
            .filter(|value| value.to_f64().is_some_and(f64::is_finite))
            .minmax_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .into_option()
            .unwrap_or((T::zero(), T::zero()));

        Self {
            domain_start,
            domain_diff: domain_end - domain_start,
            range_start: range[0],
            range_diff: range[1] - range[0],
        }
    }
}

impl<T: PlotValue> Scale<T> for ScaleLinear<T> {
    fn tick(&self, value: &T) -> Option<f32> {
        if self.domain_diff.is_zero() {
            return None;
        }

        let ratio = ((*value - self.domain_start) / self.domain_diff).to_f32()?;

        Some(ratio * self.range_diff + self.range_start).filter(|tick| tick.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scale_linear() {
        let scale = ScaleLinear::new(vec![1., 2., 3.], [0., 100.]);
        assert_eq!(scale.tick(&1.), Some(0.));
        assert_eq!(scale.tick(&2.), Some(50.));
        assert_eq!(scale.tick(&3.), Some(100.));

        let scale = ScaleLinear::new(vec![1., 2., 3.], [100., 0.]);
        assert_eq!(scale.tick(&1.), Some(100.));
        assert_eq!(scale.tick(&2.), Some(50.));
        assert_eq!(scale.tick(&3.), Some(0.));
    }

    #[test]
    fn test_scale_linear_unordered_domain() {
        let scale = ScaleLinear::new([3., 1., 2.], [0., 100.]);
        assert_eq!(scale.tick(&1.), Some(0.));
        assert_eq!(scale.tick(&3.), Some(100.));
    }

    #[test]
    fn test_scale_linear_f32() {
        let scale = ScaleLinear::new([0f32, 4.], [0., 100.]);
        assert_eq!(scale.tick(&1f32), Some(25.));
        assert_eq!(scale.tick(&4f32), Some(100.));
    }

    #[test]
    fn values_that_are_not_numbers_have_no_place() {
        for domain in [[f64::NAN, 1., 3.], [1., f64::NAN, 3.], [3., 1., f64::NAN]] {
            let scale = ScaleLinear::new(domain, [0., 100.]);
            assert_eq!(scale.tick(&2.), Some(50.));
            assert_eq!(scale.tick(&f64::NAN), None);
        }
        let scale = ScaleLinear::new([1., f64::INFINITY, 3.], [0., 100.]);
        assert_eq!(scale.tick(&2.), Some(50.));
        assert_eq!(scale.tick(&f64::INFINITY), None);
        assert_eq!(ScaleLinear::new([f64::NAN], [0., 100.]).tick(&1.), None);
    }

    #[test]
    fn test_scale_linear_empty() {
        let scale = ScaleLinear::<f64>::new(vec![], [0., 100.]);
        assert_eq!(scale.tick(&1.), None);
        assert_eq!(scale.tick(&2.), None);
        assert_eq!(scale.tick(&3.), None);

        let scale = ScaleLinear::new(vec![1., 2., 3.], [0., 0.]);
        assert_eq!(scale.tick(&1.), Some(0.));
        assert_eq!(scale.tick(&2.), Some(0.));
        assert_eq!(scale.tick(&3.), Some(0.));
    }
}
