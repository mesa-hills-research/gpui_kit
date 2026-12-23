use crate::{ActiveTheme, LOADING_ANIMATION_MAX_FPS, StyledExt, loading::shows_loading};
use gpui::{
    Animation, AnimationExt, InteractiveElement as _, IntoElement, RenderOnce, StyleRefinement,
    Styled, bounce, div, ease_in_out,
};
use gpui_base::behavior::{LoadingDelay, Setting};
use instant::Duration;

/// A skeleton loading placeholder element.
#[derive(IntoElement)]
pub struct Skeleton {
    style: StyleRefinement,
    secondary: bool,
    loading_delay: Setting<LoadingDelay>,
}

impl Skeleton {
    /// Create a new Skeleton element.
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            secondary: false,
            loading_delay: Setting::Inherit,
        }
    }

    /// Sets how long the skeleton waits before it shows. It takes its space at once. The default is 200 ms.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    ///
    /// The time runs from when it's first drawn. It's gone as soon as it isn't drawn any more, so
    /// `stay_for` does nothing here.
    pub fn loading_delay(mut self, loading_delay: impl Into<Setting<LoadingDelay>>) -> Self {
        self.loading_delay = loading_delay.into();
        self
    }

    /// Set use secondary color.
    pub fn secondary(mut self) -> Self {
        self.secondary = true;
        self
    }
}

impl Styled for Skeleton {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Skeleton {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let skeleton = div()
            .w_full()
            .h_4()
            .bg(if self.secondary {
                cx.theme().skeleton.opacity(0.5).into()
            } else {
                cx.theme().skeleton
            })
            .refine_style(&self.style);
        if !shows_loading("loading-delay", true, self.loading_delay, window, cx) {
            return skeleton.invisible().into_any_element();
        }
        skeleton
            .debug_selector(|| "skeleton".into())
            .with_animation(
                "skeleton",
                Animation::new(Duration::from_secs(2))
                    .repeat()
                    .with_easing(bounce(ease_in_out))
                    .with_max_fps(LOADING_ANIMATION_MAX_FPS),
                move |this, delta| {
                    let v = 1.0 - delta * 0.5;
                    this.opacity(v)
                },
            )
            .into_any_element()
    }
}
