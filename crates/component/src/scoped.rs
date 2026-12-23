use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};

/// Lays `element` out inside `scope`, which has to call the function it gets. Components render while
/// they're laid out, so what `scope` sets for that time reaches every component in `element`. It adds
/// no layout node.
pub(crate) fn scoped(
    element: impl IntoElement,
    scope: impl Fn(&mut dyn FnMut()) + 'static,
) -> impl IntoElement {
    Scoped {
        element: element.into_any_element(),
        scope: Box::new(scope),
    }
}

struct Scoped {
    element: AnyElement,
    scope: Box<dyn Fn(&mut dyn FnMut())>,
}

impl IntoElement for Scoped {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Scoped {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut layout_id = None;
        (self.scope)(&mut || layout_id = Some(self.element.request_layout(window, cx)));
        (layout_id.expect("the scope lays the element out"), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // A virtual list renders its rows here.
        (self.scope)(&mut || {
            self.element.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(window, cx);
    }
}
