//! Text that a screen reader says by itself, wherever the person is.

use std::hash::Hash;

use gpui::{
    A11ySubtreeBuilder, Role, SharedString, StatefulInteractiveElement,
    accesskit::{Live, Node},
};

/// Adds a text to the accessibility tree that a screen reader says when it comes, and again when it changes.
/// `key` tells it from the other nodes that the same element adds.
///
/// [`Live::Polite`] waits until the reader has finished what it's saying. [`Live::Assertive`] interrupts it.
///
/// A role alone, such as [`Role::Alert`], [`Role::Status`], or [`Role::Log`], says nothing by itself. AccessKit
/// takes it from `Live`.
pub fn push_announcement(builder: &mut A11ySubtreeBuilder, key: impl Hash, text: &str, live: Live) {
    let mut node = Node::new(Role::Label);
    node.set_value(text);
    node.set_live(live);
    let id = builder.synthetic_node_id(key);
    builder.push_child(id, node);
}

/// Elements that tell a screen reader what's new.
pub trait Announce: StatefulInteractiveElement {
    /// Lets a screen reader say `text` when the element comes, and again when the text changes. The element
    /// needs an ID and a role. It replaces its `a11y_synthetic_children`.
    fn announce(self, text: impl Into<SharedString>, live: Live) -> Self
    where
        Self: Sized,
    {
        let text = text.into();
        self.a11y_synthetic_children(move |builder| {
            if !text.trim().is_empty() {
                push_announcement(builder, "announcement", &text, live);
            }
        })
    }
}

impl<E: StatefulInteractiveElement> Announce for E {}
