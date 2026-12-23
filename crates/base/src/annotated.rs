use gpui::{
    A11ySubtreeBuilder, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Role, StatefulInteractiveElement, Window, accesskit,
};

/// Tells assistive technology something about an element that GPUI has no property for. It adds no
/// layout node.
#[doc(hidden)]
pub struct Annotated<E> {
    element: E,
    annotate: Box<dyn Fn(&mut accesskit::Node)>,
}

impl<E: Element> Annotated<E> {
    /// `annotate` gets the element's node with everything GPUI knows.
    pub fn new(element: E, annotate: impl Fn(&mut accesskit::Node) + 'static) -> Self {
        Self {
            element,
            annotate: Box::new(annotate),
        }
    }
}

/// Tells assistive technology whether an element is busy.
#[doc(hidden)]
pub fn busy<E: Element>(element: E, is_busy: bool) -> Annotated<E> {
    Annotated::new(element, move |node| {
        if is_busy {
            node.set_busy();
        }
    })
}

/// Tells assistive technology whether a control has to have a value.
#[doc(hidden)]
pub fn require<E: StatefulInteractiveElement>(control: E, is_required: bool) -> E {
    if !is_required {
        return control;
    }
    control.a11y_synthetic_children(|builder| builder.parent_node().set_required())
}

impl<E: Element> IntoElement for Annotated<E> {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl<E: Element> Element for Annotated<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.element.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.element.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.element.write_a11y_info(node);
        (self.annotate)(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.element.a11y_synthetic_children(prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.element.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.element
            .prepaint(id, inspector_id, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element
            .paint(id, inspector_id, bounds, layout, prepaint, window, cx);
    }
}
