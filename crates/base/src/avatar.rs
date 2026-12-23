use gpui::{
    AnyElement, App, AvailableSpace, Div, ImageSource, ImageStyle, InteractiveElement,
    Interactivity, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, StyledImage, Window, div, img,
    prelude::FluentBuilder as _, px,
};
use smallvec::SmallVec;

use crate::{StyledExt as _, TestSupportExt as _};

/// An unstyled avatar root that renders its image slot or fallback slot.
///
/// With both, the fallback shows until the image has loaded, and stays if it can't be loaded.
#[derive(IntoElement)]
pub struct Avatar {
    base: Div,
    style: StyleRefinement,
    image: Option<AvatarImage>,
    fallback: Option<AvatarFallback>,
    accessibility_label: Option<SharedString>,
}

impl Avatar {
    pub fn new() -> Self {
        Self {
            base: div(),
            style: StyleRefinement::default(),
            image: None,
            fallback: None,
            accessibility_label: None,
        }
    }

    pub fn image(mut self, image: AvatarImage) -> Self {
        self.image = Some(image);
        self
    }

    pub fn fallback(mut self, fallback: AvatarFallback) -> Self {
        self.fallback = Some(fallback);
        self
    }

    /// Set the name that assistive technology reads. It takes effect only on an avatar with an ID.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Default for Avatar {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for Avatar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for Avatar {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl RenderOnce for Avatar {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_fallback = self.fallback.is_some();
        let content = self
            .image
            .filter(|image| !has_fallback || image.is_loaded(window, cx))
            .map(IntoElement::into_any_element)
            .or_else(|| self.fallback.map(IntoElement::into_any_element));
        let id = self.base.interactivity().element_id.clone();
        let avatar = self.base.children(content).refine_style(&self.style);
        match id {
            Some(id) => avatar
                .id(id)
                .test_support()
                .when_some(self.accessibility_label, |this, label| {
                    this.role(Role::Image).aria_label(label)
                })
                .into_any_element(),
            None => avatar.into_any_element(),
        }
    }
}

/// An unstyled avatar image slot.
#[derive(IntoElement)]
pub struct AvatarImage {
    source: ImageSource,
    image: gpui::Img,
    style: StyleRefinement,
}

impl AvatarImage {
    pub fn new(source: impl Into<ImageSource>) -> Self {
        let source = source.into();
        Self {
            image: img(source.clone()),
            source,
            style: StyleRefinement::default(),
        }
    }

    /// Returns whether the image can be drawn. If it hasn't loaded yet, this starts loading it, and
    /// the current view is drawn again once it has.
    pub fn is_loaded(&self, window: &mut Window, cx: &mut App) -> bool {
        // GPUI doesn't tell, but an image that isn't given a size has none until it has loaded.
        let size = img(self.source.clone()).into_any_element().layout_as_root(
            AvailableSpace::min_size(),
            window,
            cx,
        );
        size.width > px(0.) && size.height > px(0.)
    }
}

impl StyledImage for AvatarImage {
    fn image_style(&mut self) -> &mut ImageStyle {
        self.image.image_style()
    }
}

impl Styled for AvatarImage {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for AvatarImage {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.image.interactivity()
    }
}

impl RenderOnce for AvatarImage {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.image.refine_style(&self.style)
    }
}

/// An unstyled avatar fallback slot for initials or an application-owned icon.
#[derive(IntoElement)]
pub struct AvatarFallback {
    base: Div,
    style: StyleRefinement,
    children: SmallVec<[AnyElement; 1]>,
}

impl AvatarFallback {
    pub fn new() -> Self {
        Self {
            base: div(),
            style: StyleRefinement::default(),
            children: SmallVec::new(),
        }
    }
}

impl Default for AvatarFallback {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for AvatarFallback {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for AvatarFallback {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for AvatarFallback {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.base.children(self.children).refine_style(&self.style)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    use super::*;
    use gpui::{
        Context, Entity, ImageCacheError, Render, RenderImage, TestAppContext, VisualTestContext,
    };
    use image::{Frame, RgbaImage};

    type Loaded = Option<Result<Arc<RenderImage>, ImageCacheError>>;

    struct Harness {
        source: Option<ImageSource>,
        fallback: bool,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let source = self.source.clone();
            Avatar::new()
                .when_some(source, |this, source| {
                    this.image(
                        AvatarImage::new(source)
                            .debug_selector(|| "avatar-image".into())
                            .size(px(20.)),
                    )
                })
                .when(self.fallback, |this| {
                    this.fallback(
                        AvatarFallback::new().child(
                            div()
                                .debug_selector(|| "avatar-fallback".into())
                                .size(px(20.)),
                        ),
                    )
                })
        }
    }

    fn picture() -> Arc<RenderImage> {
        let frame = Frame::new(RgbaImage::new(4, 2));
        Arc::new(RenderImage::new(smallvec::smallvec![frame]))
    }

    fn open(
        source: Option<ImageSource>,
        fallback: bool,
        cx: &mut TestAppContext,
    ) -> (Entity<Harness>, &mut VisualTestContext) {
        cx.add_window_view(|_, _| Harness { source, fallback })
    }

    /// Whether the image and the fallback are drawn.
    fn drawn(view: &Entity<Harness>, cx: &mut VisualTestContext) -> (bool, bool) {
        view.update(cx, |_, cx| cx.notify());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (
            cx.debug_bounds("avatar-image").is_some(),
            cx.debug_bounds("avatar-fallback").is_some(),
        )
    }

    #[gpui::test]
    fn image_slot_takes_precedence_over_fallback(cx: &mut TestAppContext) {
        let (view, cx) = open(Some(picture().into()), true, cx);
        assert_eq!(drawn(&view, cx), (true, false));
    }

    #[gpui::test]
    fn fallback_renders_without_an_image(cx: &mut TestAppContext) {
        let (view, cx) = open(None, true, cx);
        assert_eq!(drawn(&view, cx), (false, true));
    }

    #[gpui::test]
    fn fallback_renders_until_the_image_has_loaded(cx: &mut TestAppContext) {
        let loaded: Rc<RefCell<Loaded>> = Rc::default();
        let source = ImageSource::Custom(Arc::new({
            let loaded = loaded.clone();
            move |_, _| loaded.borrow().clone()
        }));
        let (view, cx) = open(Some(source), true, cx);
        assert_eq!(drawn(&view, cx), (false, true));

        *loaded.borrow_mut() = Some(Err(ImageCacheError::Asset("missing".into())));
        assert_eq!(drawn(&view, cx), (false, true));

        *loaded.borrow_mut() = Some(Ok(picture()));
        assert_eq!(drawn(&view, cx), (true, false));
    }

    #[gpui::test]
    fn fallback_renders_when_the_image_is_missing(cx: &mut TestAppContext) {
        let (view, cx) = open(Some("missing.png".into()), true, cx);
        assert_eq!(drawn(&view, cx), (false, true));
        cx.run_until_parked();
        assert_eq!(drawn(&view, cx), (false, true));
    }

    #[gpui::test]
    fn image_keeps_its_place_without_a_fallback(cx: &mut TestAppContext) {
        let (view, cx) = open(Some("missing.png".into()), false, cx);
        assert_eq!(drawn(&view, cx), (true, false));
    }
}
