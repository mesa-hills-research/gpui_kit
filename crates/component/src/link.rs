use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, Half as _, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, prelude::FluentBuilder as _, px,
};
use gpui_base::{Link as BaseLink, open_link};

use crate::{
    ActiveTheme as _, StyledExt,
    element_ext::plain_text,
    styled::{FocusLine, focus_style, is_focus_visible},
};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A Link element like a `<a>` tag in HTML.
///
/// Tab reaches it, and Enter opens it.
#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    style: StyleRefinement,
    href: Option<SharedString>,
    disabled: bool,
    on_click: Option<ClickHandler>,
    accessibility_label: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl Link {
    /// Create a new Link element.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            href: None,
            on_click: None,
            disabled: false,
            accessibility_label: None,
            children: Vec::new(),
        }
    }

    /// Set the href of the link.
    ///
    /// The link opens an `http`, `https`, or `mailto` address in the system's browser or mail application.
    /// Handle any other address in [`Self::on_click`].
    pub fn href(mut self, href: impl Into<SharedString>) -> Self {
        self.href = Some(href.into());
        self
    }

    /// Set the click handler of the link. It's called after the link has opened its `href`, if that opens by
    /// itself.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Set the disabled state, default false. A disabled link looks muted and can't be clicked or focused.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the name a screen reader announces. The link's text is the default. Name a link yourself if its
    /// children are elements.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Styled for Link {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Link {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for Link {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let disabled = self.disabled;
        let color = cx.theme().link;
        let focus_handle = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let is_focused = !disabled && is_focus_visible(&focus_handle, window, cx);
        let name = self.accessibility_label.or_else(|| {
            let texts: Option<Vec<_>> = self.children.iter_mut().map(plain_text).collect();
            texts
                .map(|texts| texts.concat().into())
                .filter(|text: &SharedString| !text.is_empty())
        });

        BaseLink::new(self.id)
            .track_focus(&focus_handle)
            .disabled(disabled)
            .when_some(name, |this, name| this.accessibility_label(name))
            .when_some(self.href, |this, href| this.href(href))
            .open_with(|url, _, _, cx| {
                open_link(url, cx);
            })
            .when_some(self.on_click, |this, on_click| {
                this.on_activate(move |event, window, cx| on_click(event, window, cx))
            })
            .rounded(cx.theme().radius.half().min(px(4.)))
            .map(|this| {
                if disabled {
                    return this
                        .text_color(cx.theme().muted_foreground.opacity(0.5))
                        .cursor_default();
                }
                this.text_color(color)
                    .text_decoration_1()
                    .text_decoration_color(color.opacity(0.5))
                    .hover(|this| {
                        this.text_color(color.opacity(0.8))
                            .text_decoration_1()
                            .text_decoration_color(color)
                    })
                    .active(|this| {
                        this.text_color(color.opacity(0.6))
                            .text_decoration_1()
                            .text_decoration_color(color)
                    })
                    .cursor_pointer()
            })
            .refine_style(&self.style)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .children(self.children)
            .when(is_focused, |this| {
                focus_style(this.relative(), FocusLine::Outside, window, cx)
            })
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{
        Context, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, Render, TestAppContext,
        VisualTestContext, div, point, px,
    };

    use super::*;

    struct LinkHarness {
        href: &'static str,
        disabled: bool,
        clicks: Rc<Cell<usize>>,
    }

    impl Render for LinkHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.clicks.clone();
            Link::new("link")
                .href(self.href)
                .disabled(self.disabled)
                .size(px(100.))
                .child(
                    div()
                        .debug_selector(|| "link-child".into())
                        .child("Visible link"),
                )
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
        }
    }

    fn harness<'a>(
        cx: &'a mut TestAppContext,
        href: &'static str,
        disabled: bool,
    ) -> (&'a mut VisualTestContext, Rc<Cell<usize>>) {
        cx.update(crate::init);
        let clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let clicks = clicks.clone();
            move |_, _| LinkHarness {
                href,
                disabled,
                clicks,
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (cx, clicks)
    }

    #[gpui::test]
    fn the_children_take_part_in_layout(cx: &mut TestAppContext) {
        let (cx, _) = harness(cx, "https://example.com", false);
        let bounds = cx.debug_bounds("link-child").expect("a child");
        assert!(bounds.size.width > px(0.));
        assert!(bounds.size.height > px(0.));
    }

    #[gpui::test]
    fn a_click_opens_the_address_and_calls_the_handler(cx: &mut TestAppContext) {
        let (cx, clicks) = harness(cx, "https://example.com", false);
        cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());

        assert_eq!(cx.opened_url().as_deref(), Some("https://example.com"));
        assert_eq!(clicks.get(), 1);
    }

    #[gpui::test]
    fn another_kind_of_address_is_for_the_handler(cx: &mut TestAppContext) {
        let (cx, clicks) = harness(cx, "file:///tmp/notes.txt", false);
        cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());

        assert_eq!(cx.opened_url(), None);
        assert_eq!(clicks.get(), 1);
    }

    #[gpui::test]
    fn a_disabled_link_does_nothing(cx: &mut TestAppContext) {
        let (cx, clicks) = harness(cx, "https://example.com", true);
        cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());
        cx.update(|window, cx| window.focus_next(cx));

        assert!(cx.update(|window, cx| window.focused(cx).is_none()));
        assert_eq!(cx.opened_url(), None);
        assert_eq!(clicks.get(), 0);
    }

    #[gpui::test]
    fn the_keyboard_opens_a_link(cx: &mut TestAppContext) {
        let (cx, clicks) = harness(cx, "https://example.com", false);
        cx.update(|window, cx| {
            window.focus_next(cx);
            window.draw(cx).clear(cx);
        });
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });

        assert_eq!(cx.opened_url().as_deref(), Some("https://example.com"));
        assert_eq!(clicks.get(), 1);
    }
}
