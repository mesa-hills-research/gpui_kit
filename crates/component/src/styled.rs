pub use crate::component_traits::{Collapsible, Disableable, Selectable};
pub use crate::sizing::{Sizable, Size, StyleSized};
use gpui::{
    App, BoxShadow, Corners, Edges, FocusHandle, Hsla, InteractiveElement as _, ParentElement,
    Pixels, StyleRefinement, Styled, Window, div, hsla, prelude::FluentBuilder as _, px,
};
pub use gpui_base::{
    FocusableExt, RoleOverride, StyledExt, box_shadow, concentric_radius, enclosing_radius, h_flex,
    last_press_was_key, nested_radius, v_flex,
};

use crate::ActiveTheme as _;

const FOCUS_RING_WIDTH: Pixels = px(3.);
const FOCUS_RING_OPACITY: f32 = 0.5;
/// Gap between a borderless element's edge and a focus line drawn off it, in rem.
const FOCUS_LINE_GAP: f32 = 0.125;

/// Alpha for each shadow layer. shadcn/ui uses `rgb(0 0 0 / 0.1)` at every
/// elevation.
const SURFACE_SHADOW_INK: f32 = 0.1;

/// Ink of the hairline ring standing in for a popover's border.
///
/// Instead of a border, shadcn/ui draws a 1px `rgb(0 0 0 / 0.1)` ring as a
/// shadow layer. The shadow shows through the ring so the two blend together.
/// An opaque border can't reproduce this effect because it composites over the
/// element's background rather than the shadow.
const POPOVER_RING_INK: f32 = 0.1;

/// The colour of a popup surface's hairline ring in this theme.
///
/// shadcn uses black in light mode and white in dark mode
/// (`oklch(1 0 0 / 10%)`). Use the foreground rather than the border token so
/// the ring stays visible on dark surfaces.
///
pub(crate) fn popover_ring(cx: &App) -> Hsla {
    cx.theme().foreground.alpha(POPOVER_RING_INK)
}

/// Draw a shadcn/ui popup shadow with a hairline `ring` and `shadow-md` at a
/// fraction of full opacity.
///
/// Increase `strength` during the opening animation and use `1.0` at rest.
///
/// Halve Tailwind's blur radii for both layers. CSS defines the blur radius as
/// twice the Gaussian standard deviation. GPUI's shader expects the standard
/// deviation itself (`gaussian(y, sigma)`). Using Tailwind's `6px` and `4px`
/// directly spreads the shadow twice as far. That's why [`Styled::shadow_md`]
/// looks more diffuse than the same shadow in a browser.
///
/// Measured against shadcn's own render, this lands within a luminance step of
/// it the whole way down the falloff.
///
/// Pass the ring color explicitly so animations can reuse it across frames
/// without an `App`.
pub(crate) fn popover_shadow(ring: Hsla, strength: f32) -> Vec<BoxShadow> {
    let strength = strength.clamp(0., 1.);
    let ink = hsla(0., 0., 0., SURFACE_SHADOW_INK * strength);
    vec![
        // The ring, sitting in the 1px band outside the surface. No blur, so it
        // takes the shader's crisp path rather than the gaussian one.
        BoxShadow::new(px(0.), px(0.), ring.alpha(ring.a * strength))
            .blur_radius(px(0.))
            .spread_radius(px(1.)),
        BoxShadow::new(px(0.), px(4.), ink)
            .blur_radius(px(3.))
            .spread_radius(px(-1.)),
        BoxShadow::new(px(0.), px(2.), ink)
            .blur_radius(px(2.))
            .spread_radius(px(-2.)),
    ]
}

/// shadcn/ui's `shadow-lg`, the elevation it lifts a toast to, at `strength` of
/// its full ink.
///
/// A toast sits above a popover. shadcn gives it a solid 1px border instead of
/// the translucent ring on a popup, so omit the ring layer. The caller sets the
/// corner radius.
///
/// The radii are Tailwind's halved, for the reason [`popover_shadow`] explains.
pub(crate) fn toast_shadow(strength: f32) -> Vec<BoxShadow> {
    let ink = hsla(0., 0., 0., SURFACE_SHADOW_INK * strength.clamp(0., 1.));
    vec![
        BoxShadow::new(px(0.), px(10.), ink)
            .blur_radius(px(7.5))
            .spread_radius(px(-3.)),
        BoxShadow::new(px(0.), px(4.), ink)
            .blur_radius(px(3.))
            .spread_radius(px(-4.)),
    ]
}

/// Finished styles that read the theme.
///
/// [`StyledExt`] provides neutral helpers. These methods use the theme to give
/// elements a specific appearance, so they belong above the base layer.
pub trait ThemeStyled: Styled + Sized {
    /// Applies the same focus style as the framework's controls. It tints the
    /// border with the focus colour and draws a ring outside it.
    ///
    /// Turn off [`crate::Theme::focus_ring`] if the layout clips the ring and
    /// you cannot leave room for it in each container. The border stays tinted.
    /// Borderless elements show a 1 px line on the edge instead.
    ///
    /// Calling this method requests a ring. Use `when` to check whether to show
    /// one based on focus, [`FocusableExt::focus_ring`], appearance, or other
    /// conditions.
    ///
    /// An ancestor that clips its content can cut off the ring outside the
    /// border. Leave a few pixels of room or disable clipping.
    fn focus_ring_style(self, window: &Window, cx: &App) -> Self
    where
        Self: ParentElement;

    /// Give this element the surface, edge, shadow, and radius of a popover.
    ///
    /// Popover, PopupMenu, Select, Combobox, DatePicker, and the editor's hover
    /// popovers share this surface to keep their appearance consistent. See
    /// [`popover_shadow`] for the basis of the shadow.
    fn popover_style(self, cx: &App) -> Self;

    /// Rounds a square element into a circle and a rectangular one into a pill
    /// unless the theme specifies square corners.
    ///
    /// Use this instead of [`gpui::Styled::rounded_full`] for themed elements.
    /// A hardcoded `rounded_full` leaves avatars, badge dots, and slider thumbs
    /// round even when [`crate::Theme::radius`] is zero and everything else is
    /// square. See [`crate::Theme::radius_full`].
    fn rounded_full_style(self, cx: &App) -> Self {
        self.rounded(cx.theme().radius_full())
    }

    /// Round this row or tile to follow a parent of radius `outer` when its
    /// edge is `inset` away from the parent's edge, and never less than the
    /// minimum a nested shape gets. See [`nested_radius`].
    ///
    /// For an exact fit against the parent (for example, a segmented tab), use
    /// [`concentric_radius`] with `rounded`.
    fn rounded_inside(self, outer: Pixels, inset: Pixels) -> Self {
        self.rounded(nested_radius(outer, inset))
    }
}

impl<T: Styled + Sized> ThemeStyled for T {
    /// Draw the focus ring the framework's own controls use.
    ///
    /// Calling this method requests a ring. Use `when` to check whether to show
    /// one based on focus, [`crate::FocusableExt::focus_ring`], appearance, or
    /// other conditions.
    ///
    /// An ancestor that clips its content can cut off the ring outside the
    /// border. Leave a few pixels of room or disable clipping.
    fn focus_ring_style(self, window: &Window, cx: &App) -> Self
    where
        Self: ParentElement,
    {
        focus_style(self, FocusLine::Edge, window, cx)
    }

    fn popover_style(self, cx: &App) -> Self {
        let theme = cx.theme();
        // Use the ring in `popover_shadow` instead of a border. This lets the
        // shadow show through the ring as in shadcn.
        self.bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow(popover_shadow(popover_ring(cx), 1.))
            .rounded(theme.radius)
    }
}

/// Whether a control that has the focus shows it. It does once the user presses a key. A click says
/// by itself which control it's on, and so does closing a dialog with the mouse.
pub(crate) fn is_focus_visible(focus_handle: &FocusHandle, window: &Window, cx: &App) -> bool {
    last_press_was_key(window, cx) && focus_handle.is_focused(window)
}

fn border_widths(style: &StyleRefinement, rem_size: Pixels) -> Edges<Pixels> {
    let width = |value: Option<gpui::AbsoluteLength>| {
        value.map(|v| v.to_pixels(rem_size)).unwrap_or_default()
    };
    let widths = &style.border_widths;
    Edges {
        top: width(widths.top),
        bottom: width(widths.bottom),
        left: width(widths.left),
        right: width(widths.right),
    }
}

fn corner_radii(style: &StyleRefinement, rem_size: Pixels) -> Corners<Pixels> {
    let radius = |value: Option<gpui::AbsoluteLength>| {
        value.map(|v| v.to_pixels(rem_size)).unwrap_or_default()
    };
    let radii = &style.corner_radii;
    Corners {
        top_left: radius(radii.top_left),
        top_right: radius(radii.top_right),
        bottom_left: radius(radii.bottom_left),
        bottom_right: radius(radii.bottom_right),
    }
}

fn corner_radii_refinement(radius: Corners<Pixels>) -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style.corner_radii.top_left = Some(radius.top_left.into());
    style.corner_radii.top_right = Some(radius.top_right.into());
    style.corner_radii.bottom_left = Some(radius.bottom_left.into());
    style.corner_radii.bottom_right = Some(radius.bottom_right.into());
    style
}

/// Where a borderless element draws its 1px focus line when
/// [`crate::Theme::focus_ring`] is off.
#[derive(Clone, Copy)]
pub(crate) enum FocusLine {
    /// On the element's edge, in the `ring` colour. For elements whose
    /// content sits clear of the edge and that have no fill of their own.
    Edge,
    /// A line inset from the edge in the specified colour. If the `ring` colour
    /// is close to the fill, choose a contrasting colour like the element's
    /// foreground.
    Inside(Hsla),
    /// A line just outside the edge in the `ring` colour. Use it when a line on
    /// the edge would touch the text of an element without padding.
    Outside,
}

/// Style a focused element as [`ThemeStyled::focus_ring_style`] does, with
/// `line` choosing where a borderless element draws its focus line.
pub(crate) fn focus_style<T: Styled + ParentElement>(
    mut element: T,
    line: FocusLine,
    window: &Window,
    cx: &App,
) -> T {
    let theme = cx.theme();
    if theme.focus_ring {
        if theme.control_depth().is_some() {
            let gap = window.rem_size() * FOCUS_LINE_GAP;
            return focus_ring(element, window, theme.ring, px(1.), gap);
        }
        return focus_ring(
            element.border_color(theme.ring),
            window,
            theme.ring.alpha(FOCUS_RING_OPACITY),
            FOCUS_RING_WIDTH,
            Pixels::ZERO,
        );
    }

    // A clipping ancestor cuts off the ring outside the border. Applications
    // that clip heavily can disable it in the theme and keep the tinted border
    // without adding space.
    let rem_size = window.rem_size();
    if border_widths(element.style(), rem_size).any(|width| *width > Pixels::ZERO) {
        return element.border_color(theme.ring);
    }

    let gap = rem_size * FOCUS_LINE_GAP;
    let (color, inset) = match line {
        FocusLine::Edge => (theme.ring, Pixels::ZERO),
        FocusLine::Inside(color) => (color, gap),
        FocusLine::Outside => (theme.ring, -gap),
    };
    // Shrinking or growing the box by `inset` keeps the line concentric with
    // the element's own corners.
    let radius =
        corner_radii(element.style(), rem_size).map(|value| concentric_radius(*value, inset));
    element.child(
        div()
            .when(cfg!(test), |this| {
                this.debug_selector(|| "focus-ring".into())
            })
            .flex_none()
            .absolute()
            .top(inset)
            .left(inset)
            .right(inset)
            .bottom(inset)
            .border_1()
            .border_color(color)
            .refine_style(&corner_radii_refinement(radius)),
    )
}

/// Draws the focus ring along the inside of the element's edge, for one that fills its place up to what's
/// around it.
pub(crate) fn focus_ring_inside<T: Styled + ParentElement>(
    mut element: T,
    window: &Window,
    cx: &App,
) -> T {
    let theme = cx.theme();
    let (color, width) = match theme.focus_ring && theme.control_depth().is_none() {
        true => (theme.ring.alpha(FOCUS_RING_OPACITY), FOCUS_RING_WIDTH),
        false => (theme.ring, px(1.)),
    };
    let radius = corner_radii(element.style(), window.rem_size());
    element.child(
        div()
            .absolute()
            .inset_0()
            .border(width)
            .border_color(color)
            .refine_style(&corner_radii_refinement(radius)),
    )
}

/// Paint only the outside band, preserving translucent control backgrounds.
fn focus_ring<T: Styled + ParentElement>(
    mut element: T,
    window: &Window,
    color: Hsla,
    width: Pixels,
    gap: Pixels,
) -> T {
    let inset = width + gap;
    let rem_size = window.rem_size();
    let border_widths = border_widths(element.style(), rem_size);
    let radius = corner_radii(element.style(), rem_size).map(|value| *value + inset);
    let ring_style = corner_radii_refinement(radius);

    element.child(
        div()
            .when(cfg!(test), |this| {
                this.debug_selector(|| "focus-ring".into())
            })
            .flex_none()
            .absolute()
            .top(-(inset + border_widths.top))
            .left(-(inset + border_widths.left))
            .right(-(inset + border_widths.right))
            .bottom(-(inset + border_widths.bottom))
            .border(width)
            .border_color(color)
            .refine_style(&ring_style),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_inside_rounds_to_the_nested_radius() {
        let radius = |outer, inset| {
            let mut element = div().rounded_inside(px(outer), px(inset));
            element.style().corner_radii.top_left
        };

        assert_eq!(radius(8., 4.), Some(px(4.).into()));
        assert_eq!(radius(8., 5.), Some(px(3.).into()));
        assert_eq!(radius(6., 4.), Some(px(3.).into()));
        assert_eq!(radius(6., 9.), Some(px(3.).into()));
        assert_eq!(radius(0., 4.), Some(px(0.).into()));
    }
}
