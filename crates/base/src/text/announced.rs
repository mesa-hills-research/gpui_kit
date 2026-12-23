//! What a screen reader gets of a document. GPUI builds this tree only while a screen reader runs, so
//! nothing here is made without one.

use std::{
    cell::RefCell,
    ops::Range,
    rc::Rc,
    sync::{Arc, Mutex},
};

use gpui::{
    A11ySubtreeBuilder, AnyElement, App, Bounds, ClickEvent, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Role, SharedString, Window,
    accesskit::{Action, Node, NodeId, Rect, Toggled},
};

use super::{
    inline::InlineState,
    link_hover::{LinkTargetFn, untold_target},
    node::LinkMark,
    text_view::{LinkClickHandlerFn, handle_link_click},
};

/// A part of a paragraph.
pub(super) enum Part {
    Text(SharedString),
    /// A link, or a part of one that has an image in it.
    Link {
        text: SharedString,
        link: LinkMark,
        range: LinkRange,
    },
    Image {
        label: SharedString,
        link: Option<LinkMark>,
    },
    /// An inline object of a plugin with its name. It tells about itself.
    Object(SharedString),
}

/// Collects the parts of a paragraph.
#[derive(Default)]
pub(super) struct Parts {
    parts: Vec<Part>,
    /// The text or the link that's being read.
    text: String,
    link: Option<LinkMark>,
    /// Where that begins in the text of its `Inline`.
    start: usize,
    /// The first part of that `Inline`.
    first: usize,
}

impl Parts {
    pub(super) fn text(&mut self, text: &str) {
        if !text.is_empty() {
            self.push_text(None, text);
        }
    }

    pub(super) fn link(&mut self, link: LinkMark, text: &str) {
        self.push_text(Some(link), text);
    }

    fn push_text(&mut self, link: Option<LinkMark>, text: &str) {
        // A part of a link in bold is a range of its own.
        if self.link != link {
            self.end_part();
            self.link = link;
        }
        self.text.push_str(text);
    }

    fn end_part(&mut self) {
        let text = std::mem::take(&mut self.text);
        let start = self.start;
        self.start += text.len();
        let link = self.link.take();
        if text.is_empty() {
            return;
        }
        self.parts.push(match link {
            Some(link) => Part::Link {
                text: text.into(),
                link,
                range: (0, start..self.start),
            },
            None => Part::Text(text.into()),
        });
    }

    /// Ends the text that one `Inline` draws, whose state is `state`.
    pub(super) fn end_text(&mut self, state: &Arc<Mutex<InlineState>>) {
        self.end_part();
        for part in &mut self.parts[self.first..] {
            if let Part::Link { range, .. } = part {
                range.0 = Arc::as_ptr(state) as usize;
            }
        }
        self.start = 0;
        self.first = self.parts.len();
    }

    /// Adds something that isn't text, after [`Self::end_text`].
    pub(super) fn push(&mut self, part: Part) {
        self.parts.push(part);
        self.first = self.parts.len();
    }

    /// The parts, with the plain texts beside each other as one.
    pub(super) fn into_vec(self) -> Vec<Part> {
        let mut parts = Vec::with_capacity(self.parts.len());
        let mut texts = String::new();
        for part in self.parts {
            if let Part::Text(text) = part {
                texts.push_str(&text);
                continue;
            }
            if !texts.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut texts).into()));
            }
            parts.push(part);
        }
        if !texts.is_empty() {
            parts.push(Part::Text(texts.into()));
        }
        parts
    }
}

/// A range of the text of the `InlineState` at an address.
pub(super) type LinkRange = (usize, Range<usize>);

/// Where the texts of a paragraph drew their links in this frame.
#[derive(Clone, Default)]
pub(super) struct LinkPlaces(Rc<RefCell<Vec<(LinkRange, Bounds<Pixels>)>>>);

impl LinkPlaces {
    pub(super) fn push(&self, range: LinkRange, bounds: Bounds<Pixels>) {
        self.0.borrow_mut().push((range, bounds));
    }

    /// Puts them in the order that [`Self::bounds`] needs.
    fn sort(&self) {
        let order = |((state, range), _): &(LinkRange, _)| (*state, range.start, range.end);
        self.0.borrow_mut().sort_unstable_by_key(order);
    }

    /// The bounds of all lines of the link at `range`.
    fn bounds(&self, (state, range): &LinkRange) -> Option<Bounds<Pixels>> {
        let places = self.0.borrow();
        let first = places
            .partition_point(|((other, part), _)| (*other, part.end) <= (*state, range.start));
        places[first..]
            .iter()
            .take_while(|((other, part), _)| other == state && part.start < range.end)
            .map(|(_, bounds)| *bounds)
            .reduce(|all, bounds| all.union(&bounds))
    }
}

enum Content {
    /// A paragraph or, with a level, a heading.
    Paragraph {
        level: Option<usize>,
        parts: Vec<Part>,
        places: LinkPlaces,
        link_click_handler: Option<Arc<LinkClickHandlerFn>>,
        link_target: Option<Arc<LinkTargetFn>>,
    },
    /// A block with other blocks in it.
    Container(Role),
    /// An item of a list with its number, or with the state of its checkbox.
    ListItem {
        position: usize,
        count: usize,
        marker: Option<SharedString>,
        checked: Option<bool>,
    },
    Code(SharedString),
    /// Something that a plugin drew. It's `text` for a screen reader, unless it tells about itself.
    Custom(SharedString),
}

/// Tells a screen reader about the part of a document that `child` draws. It adds no layout node.
pub(super) struct Announced {
    id: ElementId,
    content: Content,
    child: AnyElement,
    /// The links that were announced, for their clicks.
    links: Vec<(NodeId, LinkMark)>,
}

impl Announced {
    fn new(id: impl Into<ElementId>, content: Content, child: AnyElement) -> AnyElement {
        Self {
            id: id.into(),
            content,
            child,
            links: Vec::new(),
        }
        .into_any_element()
    }

    pub(super) fn paragraph(
        id: impl Into<ElementId>,
        level: Option<usize>,
        parts: Vec<Part>,
        places: LinkPlaces,
        link_click_handler: Option<Arc<LinkClickHandlerFn>>,
        link_target: Option<Arc<LinkTargetFn>>,
        child: AnyElement,
    ) -> AnyElement {
        let content = Content::Paragraph {
            level,
            parts,
            places,
            link_click_handler,
            link_target,
        };
        Self::new(id, content, child)
    }

    pub(super) fn container(id: impl Into<ElementId>, role: Role, child: AnyElement) -> AnyElement {
        Self::new(id, Content::Container(role), child)
    }

    /// The item at `position` of a list with `count` of them. `marker` is its number.
    pub(super) fn list_item(
        id: impl Into<ElementId>,
        (position, count): (usize, usize),
        marker: Option<SharedString>,
        checked: Option<bool>,
        child: AnyElement,
    ) -> AnyElement {
        let content = Content::ListItem {
            position,
            count,
            marker,
            checked,
        };
        Self::new(id, content, child)
    }

    pub(super) fn code(
        id: impl Into<ElementId>,
        code: SharedString,
        child: AnyElement,
    ) -> AnyElement {
        Self::new(id, Content::Code(code), child)
    }

    pub(super) fn custom(
        id: impl Into<ElementId>,
        text: SharedString,
        child: AnyElement,
    ) -> AnyElement {
        Self::new(id, Content::Custom(text), child)
    }
}

/// The children of a node in the order they're read.
struct Children<'a, 'b> {
    /// The nodes of the elements inside, which come after the pushed ones.
    drawn: Vec<NodeId>,
    bounds: Option<Rect>,
    ids: Vec<NodeId>,
    builder: &'a mut A11ySubtreeBuilder<'b>,
}

impl Children<'_, '_> {
    fn push(&mut self, key: usize, mut node: Node) -> NodeId {
        if node.bounds().is_none()
            && let Some(bounds) = self.bounds
        {
            node.set_bounds(bounds);
        }
        let id = self.builder.synthetic_node_id(key);
        if self.builder.push_child(id, node) {
            self.ids.push(id);
        }
        id
    }

    fn finish(mut self) {
        self.ids.append(&mut self.drawn);
        self.builder.parent_node().set_children(self.ids);
    }
}

/// The text of `parts`, as a heading's name.
fn text_of(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => text.as_ref(),
            Part::Link { text, .. } => text.as_ref(),
            Part::Image { label, .. } => label.as_ref(),
            Part::Object(name) => name.as_ref(),
        })
        .collect()
}

pub(super) fn text_node(text: &SharedString) -> Node {
    let mut node = Node::new(Role::Label);
    node.set_value(text.to_string());
    node
}

/// A link named by `label`, or by where it leads if that's empty.
pub(super) fn describe_link(
    node: &mut Node,
    label: &str,
    link: &LinkMark,
    link_target: Option<&LinkTargetFn>,
) {
    node.set_url(link.url.to_string());
    node.add_action(Action::Click);
    let target = untold_target(link, link_target).map(String::from);
    if label.trim().is_empty() {
        node.set_label(target.unwrap_or_default());
        return;
    }
    node.set_label(label);
    if let Some(target) = target {
        node.set_description(target);
    }
}

fn link_node(label: &str, link: &LinkMark, link_target: Option<&LinkTargetFn>) -> Node {
    let mut node = Node::new(Role::Link);
    describe_link(&mut node, label, link, link_target);
    node
}

/// Opens `link` when a screen reader clicks the node.
pub(super) fn click_link_on_action(
    id: NodeId,
    link: LinkMark,
    handler: Option<Arc<LinkClickHandlerFn>>,
    window: &mut Window,
) {
    window.on_a11y_action(id, Action::Click, move |_, window, cx| {
        let click = ClickEvent::Keyboard(Default::default());
        handle_link_click(&handler, link.url.clone(), click, window, cx);
    });
}

fn rect(bounds: Bounds<Pixels>, scale: f32) -> Rect {
    let bounds = bounds.scale(scale);
    Rect {
        x0: bounds.left().0.into(),
        y0: bounds.top().0.into(),
        x1: bounds.right().0.into(),
        y1: bounds.bottom().0.into(),
    }
}

impl IntoElement for Announced {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Announced {
    type RequestLayoutState = ();
    /// The window's scale factor.
    type PrepaintState = f32;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(match &self.content {
            Content::Paragraph { level: Some(_), .. } => Role::Heading,
            Content::Paragraph { parts, .. } => match parts.as_slice() {
                [] => return None,
                [Part::Text(_)] => Role::Label,
                _ => Role::Paragraph,
            },
            Content::Container(role) => *role,
            Content::ListItem { .. } => Role::ListItem,
            Content::Code(_) => Role::Code,
            Content::Custom(_) => Role::GenericContainer,
        })
    }

    fn write_a11y_info(&self, node: &mut Node) {
        match &self.content {
            Content::Paragraph {
                level: Some(level),
                parts,
                ..
            } => {
                node.set_level(*level);
                node.set_label(text_of(parts));
            }
            Content::Paragraph { parts, .. } => {
                if let [Part::Text(text)] = parts.as_slice() {
                    node.set_value(text.to_string());
                }
            }
            Content::ListItem {
                position, count, ..
            } => {
                node.set_position_in_set(*position);
                node.set_size_of_set(*count);
            }
            Content::Container(_) | Content::Code(_) | Content::Custom(_) => {}
        }
    }

    fn a11y_synthetic_children(&mut self, scale: &mut f32, builder: &mut A11ySubtreeBuilder) {
        self.links.clear();
        let mut children = Children {
            drawn: builder.parent_node().children().to_vec(),
            bounds: builder.parent_node().bounds(),
            ids: Vec::new(),
            builder,
        };
        match &self.content {
            Content::Paragraph {
                level,
                parts,
                places,
                link_target,
                ..
            } => {
                places.sort();
                let is_text = matches!(parts.as_slice(), [Part::Text(_)]);
                let mut objects = std::mem::take(&mut children.drawn).into_iter();
                for (key, part) in parts.iter().enumerate() {
                    let link_target = link_target.as_deref();
                    match part {
                        // The heading's name has it, and so has the value of a paragraph that's only text.
                        Part::Text(_) if level.is_some() || is_text => {}
                        Part::Text(text) => {
                            children.push(key, text_node(text));
                        }
                        Part::Link { text, link, range } => {
                            let mut node = link_node(text, link, link_target);
                            if let Some(bounds) = places.bounds(range) {
                                node.set_bounds(rect(bounds, *scale));
                            }
                            let id = children.push(key, node);
                            self.links.push((id, link.clone()));
                        }
                        Part::Image { label, link } => {
                            let node = match link {
                                Some(link) => link_node(label, link, link_target),
                                None => {
                                    let mut node = Node::new(Role::Image);
                                    node.set_label(label.to_string());
                                    node
                                }
                            };
                            let id = children.push(key, node);
                            if let Some(link) = link {
                                self.links.push((id, link.clone()));
                            }
                        }
                        Part::Object(_) => children.ids.extend(objects.next()),
                    }
                }
                children.ids.extend(objects);
            }
            Content::Container(_) => return,
            Content::ListItem {
                marker, checked, ..
            } => {
                if let Some(checked) = checked {
                    let mut node = Node::new(Role::CheckBox);
                    node.set_toggled(Toggled::from(*checked));
                    // Its name is the text of the item.
                    node.set_labelled_by(
                        children
                            .drawn
                            .first()
                            .copied()
                            .into_iter()
                            .collect::<Vec<_>>(),
                    );
                    node.set_read_only();
                    children.push(0, node);
                } else if let Some(marker) = marker {
                    children.push(0, text_node(marker));
                }
            }
            Content::Code(code) => {
                children.push(0, text_node(code));
            }
            Content::Custom(text) => {
                if children.drawn.is_empty() && !text.is_empty() {
                    children.push(0, text_node(text));
                }
            }
        }
        children.finish();
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> f32 {
        self.child.prepaint(window, cx);
        window.scale_factor()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        let Content::Paragraph {
            link_click_handler, ..
        } = &self.content
        else {
            return;
        };
        for (id, link) in self.links.drain(..) {
            click_link_on_action(id, link, link_click_handler.clone(), window);
        }
    }
}
