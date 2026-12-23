use crate::{
    ActiveTheme, LOADING_ANIMATION_MAX_FPS, RoleOverride, Sizable, Size, StyledExt, h_flex,
};
use gpui::{
    Animation, AnimationExt as _, App, Background, ElementId, Hsla, IntoElement, IsZero as _,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement,
    Styled, Window, div, ease_in_out, prelude::FluentBuilder, px, relative,
};
use gpui_base::{
    Progress as BaseProgress, ProgressIndicator, ProgressTrack, Transition,
    behavior::{LoadingDelay, Setting},
    transition,
};
use instant::Duration;

use super::loading::{LoadingLook, STILL_START, loading_look};
use super::segment::{ProgressSegment, clamp_percent, describe_segments, segment_ends};

/// A linear horizontal progress bar element.
///
/// Fills with one value, or with several [`ProgressSegment`]s side by side,
/// and can mark a fixed value with a tick.
#[derive(IntoElement)]
pub struct Progress {
    id: ElementId,
    style: StyleRefinement,
    color: Option<Hsla>,
    track_color: Option<Hsla>,
    value: f32,
    segments: Vec<ProgressSegment>,
    tick: Option<f32>,
    tick_color: Option<Hsla>,
    accessibility_label: Option<SharedString>,
    accessibility_value: Option<SharedString>,
    role: RoleOverride,
    size: Size,
    loading: bool,
    loading_delay: Setting<LoadingDelay>,
}

impl Progress {
    /// Create a new Progress bar.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            value: Default::default(),
            color: None,
            track_color: None,
            segments: Vec::new(),
            tick: None,
            tick_color: None,
            accessibility_label: None,
            accessibility_value: None,
            role: RoleOverride::Implicit,
            style: StyleRefinement::default(),
            size: Size::default(),
            loading: false,
            loading_delay: Setting::Inherit,
        }
    }

    /// Enable indeterminate loading animation.
    ///
    /// When `loading` is `true`, the `value` is ignored and an infinite
    /// sliding animation is shown instead.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Sets when the loading animation shows. By default that's after 200 ms, and then it stays for at
    /// least 300 ms. Until then the indicator keeps its last value, or stays out of sight if it had
    /// none. [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn loading_delay(mut self, loading_delay: impl Into<Setting<LoadingDelay>>) -> Self {
        self.loading_delay = loading_delay.into();
        self
    }

    /// Set the color of the progress bar.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Set the color of the track behind the bar.
    ///
    /// Defaults to the bar's color at 20 % opacity.
    pub fn track_color(mut self, color: impl Into<Hsla>) -> Self {
        self.track_color = Some(color.into());
        self
    }

    /// Set the percentage value of the progress bar.
    ///
    /// The value should be between 0.0 and 100.0.
    pub fn value(mut self, value: f32) -> Self {
        self.value = clamp_percent(value);
        self
    }

    /// Fill the bar with these segments, side by side, instead of one value.
    ///
    /// Segments replace [`Progress::value`] and [`Progress::color`]. Each value
    /// is a percentage of the bar. Segments run from left to right in the order
    /// given, with a hairline between them.
    ///
    /// Display each segment's label beside the bar so readers can identify it
    /// without relying on color. [`UsageBar`](super::UsageBar) does this for
    /// you.
    pub fn segments(mut self, segments: impl IntoIterator<Item = ProgressSegment>) -> Self {
        self.segments = segments.into_iter().collect();
        self
    }

    /// Mark `value` percent of the bar with a tick, e.g. a limit the value is
    /// heading for.
    pub fn tick(mut self, value: f32) -> Self {
        self.tick = Some(clamp_percent(value));
        self
    }

    /// Set the color of the tick mark. Defaults to the theme's foreground.
    pub fn tick_color(mut self, color: impl Into<Hsla>) -> Self {
        self.tick_color = Some(color.into());
        self
    }

    /// Sets what assistive technology takes it for. It's the progress of a task by default. Use
    /// [`Role::Meter`](gpui::Role::Meter) for an amount, such as how full a disk is.
    pub fn role(mut self, role: impl Into<RoleOverride>) -> Self {
        self.role = role.into();
        self
    }

    /// Set the accessible name exposed by the progress indicator.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Set the value assistive technology reads out, e.g. "142k of 950k
    /// tokens", in place of a bare percentage.
    ///
    /// With segments and no value text, each labelled segment and its amount
    /// is read out.
    pub fn accessibility_value(mut self, value: impl Into<SharedString>) -> Self {
        self.accessibility_value = Some(value.into());
        self
    }

    /// Return the bar's own value for a plain bar. For a segmented bar, return
    /// the sum of its segments capped at 100%.
    fn total_value(&self) -> f32 {
        if self.segments.is_empty() {
            self.value
        } else {
            segment_ends(&self.segments).last().copied().unwrap_or(0.)
        }
    }

    /// Return the explicit accessibility text or a description of the segments.
    /// Without either, return `None` so the reader announces the numeric
    /// percentage.
    fn spoken_value(&self) -> Option<SharedString> {
        self.accessibility_value
            .clone()
            .or_else(|| (!self.segments.is_empty()).then(|| describe_segments(&self.segments)))
    }
}

impl Styled for Progress {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Progress {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let bg = self
            .color
            .map(Background::from)
            .unwrap_or(cx.theme().tokens.progress_bar.into());
        let track = self
            .track_color
            .map(Background::from)
            .unwrap_or(bg.opacity(0.2));
        let look = loading_look(
            self.id.clone(),
            self.loading,
            self.total_value(),
            self.loading_delay,
            window,
            cx,
        );
        let value = match look {
            LoadingLook::Value(value) => value,
            _ => self.total_value(),
        };
        let spoken_value = self.spoken_value();
        let is_busy = self.loading;
        let loading = look == LoadingLook::Loading;
        let accessibility_label = self.accessibility_label.clone();
        let reduce_motion = cx.reduce_motion();
        let tick = self
            .tick
            .map(|tick| (tick, self.tick_color.unwrap_or(cx.theme().foreground)));
        let tick_edge = cx.theme().background;

        let radius = self.style.corner_radii.clone();
        let mut inner_style = StyleRefinement::default();
        inner_style.corner_radii = radius;

        let (height, pill_radius) = match self.size {
            Size::XSmall => (px(4.), px(2.)),
            Size::Small => (px(6.), px(3.)),
            Size::Medium => (px(8.), px(4.)),
            Size::Large => (px(10.), px(5.)),
            Size::Size(s) => (s, s / 2.),
        };
        // Use half the bar height for a pill shape unless the theme has square
        // corners.
        let radius = if cx.theme().radius.is_zero() {
            px(0.)
        } else {
            pill_radius
        };

        let motion = cx.theme().motion_tokens();
        let policy = Transition::new(motion.duration_normal).easing(motion.easing_move.clone());
        let animated_value = transition(
            (self.id.clone(), "indicator"),
            value,
            policy.clone(),
            window,
            cx,
        );
        // Each segment's end moves on its own transition, so a segment that
        // grows pushes its successors along instead of jumping.
        let segment_widths = {
            let mut start = 0.;
            segment_ends(&self.segments)
                .into_iter()
                .zip(&self.segments)
                .enumerate()
                .map(|(ix, (end, segment))| {
                    let channel = SharedString::from(format!("segment-{ix}"));
                    let end =
                        transition((self.id.clone(), channel), end, policy.clone(), window, cx);
                    let width = (end - start).max(0.);
                    start = end;
                    (width, segment.color())
                })
                .collect::<Vec<_>>()
        };

        BaseProgress::new(self.id)
            .role(self.role)
            .value(value)
            .indeterminate(is_busy)
            .when(look == LoadingLook::Hidden, |this| this.invisible())
            .when_some(accessibility_label, |this, label| {
                this.accessibility_label(label)
            })
            .when_some(spoken_value.filter(|_| !is_busy), |this, value| {
                this.aria_value(value)
            })
            .w_full()
            .relative()
            .h(height)
            .rounded(radius)
            .refine_style(&self.style)
            .child(
                ProgressTrack::new()
                    .absolute()
                    .size_full()
                    .bg(track)
                    .rounded(radius)
                    .refine_style(&inner_style),
            )
            .map(|this| {
                if !segment_widths.is_empty() && !loading {
                    // Segments sit in one row that's clipped to the bar's round
                    // ends.
                    this.child(
                        h_flex()
                            .absolute()
                            .size_full()
                            .gap_px()
                            .overflow_hidden()
                            .clip_rounded()
                            .rounded(radius)
                            .refine_style(&inner_style)
                            .children(segment_widths.into_iter().map(|(width, color)| {
                                ProgressIndicator::new()
                                    .h_full()
                                    .w(relative(width / 100.))
                                    .bg(color)
                                    .when(width <= 0., |this| this.hidden())
                                    .into_any_element()
                            })),
                    )
                } else {
                    this.child(
                        ProgressIndicator::new()
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .bg(bg)
                            .rounded(radius)
                            .refine_style(&inner_style)
                            .map(|this| {
                                if loading && !reduce_motion {
                                    this.with_animation(
                                        "progress-loading",
                                        Animation::new(Duration::from_secs(1))
                                            .repeat()
                                            .with_max_fps(LOADING_ANIMATION_MAX_FPS),
                                        move |this, delta| {
                                            let start = relative(ease_in_out(
                                                ((delta - 0.5) / 0.5).clamp(0., 1.),
                                            ));
                                            let end = relative(ease_in_out(1.0 - delta));
                                            this.when(delta > 0.5, |this| this.left(start))
                                                .right(end)
                                        },
                                    )
                                    .into_any_element()
                                } else if loading {
                                    this.left(relative(STILL_START))
                                        .right(relative(STILL_START))
                                        .into_any_element()
                                } else {
                                    this.w(relative((animated_value / 100.).clamp(0., 1.)))
                                        .into_any_element()
                                }
                            }),
                    )
                }
            })
            .when_some(tick.filter(|_| !loading), |this, (tick, color)| {
                // A zero-width anchor centers the mark at the value. Edge the
                // tick color with one pixel of background on each side. Either
                // the core or its edges will contrast with both fill and track
                // in every theme.
                this.child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .h_full()
                        .w_0()
                        .left(relative(tick / 100.))
                        .justify_center()
                        .child(
                            div()
                                .flex_shrink_0()
                                .h_full()
                                .w_1()
                                .border_x_1()
                                .border_color(tick_edge)
                                .bg(color),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::hsla;

    #[test]
    fn test_progress_builder() {
        let red = hsla(0., 1., 0.5, 1.);
        let blue = hsla(0.6, 1., 0.5, 1.);
        let bar = Progress::new("context")
            .value(-20.)
            .color(red)
            .track_color(blue)
            .tick(95.)
            .tick_color(blue)
            .accessibility_label("Context")
            .accessibility_value("142k of 950k tokens")
            .loading(false)
            .large();
        assert_eq!(bar.value, 0.);
        assert_eq!(bar.color, Some(red));
        assert_eq!(bar.track_color, Some(blue));
        assert_eq!(bar.tick, Some(95.));
        assert_eq!(bar.tick_color, Some(blue));
        assert_eq!(bar.size, Size::Large);
        assert_eq!(bar.accessibility_label.as_deref(), Some("Context"));
        assert_eq!(bar.spoken_value().as_deref(), Some("142k of 950k tokens"));
        assert_eq!(Progress::new("plain").value(40.).spoken_value(), None);
    }

    /// Tests tick visibility before and after the fill passes the limit in
    /// every variant of every bundled theme. Against both the fill and the
    /// track, either the foreground core or the background edges must reach 3:1
    /// contrast.
    #[test]
    fn the_tick_stands_out_on_fill_and_track_in_every_bundled_theme() {
        use crate::{Theme, ThemeSet, theme::contrast_ratio};
        use std::rc::Rc;

        fn over(color: Hsla, alpha: f32, background: Hsla) -> Hsla {
            let (top, bottom) = (color.to_rgb(), background.to_rgb());
            gpui::Rgba {
                r: top.r * alpha + bottom.r * (1. - alpha),
                g: top.g * alpha + bottom.g * (1. - alpha),
                b: top.b * alpha + bottom.b * (1. - alpha),
                a: 1.,
            }
            .into()
        }

        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../themes");
        let mut variants = 0;
        let mut failures = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let set: ThemeSet =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            for config in set.themes {
                let name = config.name.clone();
                let mut theme = Theme::default();
                theme.apply_config(&Rc::new(config));
                let (background, foreground) = (theme.background, theme.foreground);
                let fill = over(theme.progress_bar, theme.progress_bar.a, background);
                let track = over(fill, 0.2, background);
                for (region, color) in [("fill", fill), ("track", track)] {
                    let best =
                        contrast_ratio(foreground, color).max(contrast_ratio(background, color));
                    if best < 3. {
                        failures.push(format!("{name}: {region} {best:.2}"));
                    }
                }
                variants += 1;
            }
        }
        assert!(variants >= 71, "{variants} variants read");
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn segments_set_the_value_and_describe_themselves() {
        let color = hsla(0., 0., 0.5, 1.);
        let bar = Progress::new("split").value(90.).segments([
            ProgressSegment::new(10., color).with_label("System"),
            ProgressSegment::new(25., color)
                .with_label("Conversation")
                .with_value_text("about 25k"),
        ]);
        assert_eq!(bar.total_value(), 35.);
        assert_eq!(
            bar.spoken_value().as_deref(),
            Some("System 10%, Conversation about 25k")
        );
    }
}
