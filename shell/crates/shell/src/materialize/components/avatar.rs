//! `Avatar` displays its `image` slot or, if there is no image, its `fallback`
//! slot. The script sets the shape, size, and background.
//!
//! `Avatar::image` needs an `AvatarImage` rather than an `AnyElement`. We
//! build it from the path and styles in the slot description. `AvatarFallback`
//! can hold arbitrary children, but we resolve it the same way to keep the two
//! builders consistent.

use std::rc::Rc;

use gpui::{
    AnyElement, App, IntoElement as _, ParentElement as _, Refineable as _, StyleRefinement,
    Styled as _, Window, div, prelude::FluentBuilder as _,
};
use gpui_base::{Avatar, AvatarFallback, AvatarImage};

use crate::ShellRuntime;
use crate::materialize::{
    Behavior, Children, SlotSpecs, StateStyles, resolve_slot, take_slot_spec, warn_unhonoured_a11y,
};
use crate::snapshot::RenderSnapshot;
use crate::spec::{Component, SpecArena, SpecId};

/// The avatar root.
#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn avatar(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    inherited: gpui::Hsla,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    mut slot_specs: SlotSpecs,
    children: Children,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    warn_unhonoured_a11y(&behavior, "Avatar", &["accessibility_label"]);

    // `Avatar` is `Styled` and `InteractiveElement` but not stateful, so a
    // hover or active style has no element state to key off. Said rather than
    // dropped, as everywhere else.
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!("state styles on an Avatar are ignored; put them on the element around it");
    }

    let image = take_slot_spec(&mut slot_specs, "image");
    let fallback = take_slot_spec(&mut slot_specs, "fallback");
    for (name, _) in slot_specs.iter() {
        tracing::warn!(
            "Avatar has no `{name}` slot, so the element given to it is not rendered at all: \
             a slot element is not drawn as an ordinary child"
        );
    }
    if image.is_none() && fallback.is_none() {
        tracing::warn!(
            "an Avatar with neither an `image` nor a `fallback` slot draws nothing: base \
             renders one or the other and has no picture of its own"
        );
    }

    let mut element = Avatar::new()
        .when_some(
            image.and_then(|slot| avatar_image(arena, slot, window, cx)),
            Avatar::image,
        )
        .when_some(
            fallback
                .map(|slot| avatar_fallback(runtime, snapshot, arena, slot, inherited, window, cx)),
            Avatar::fallback,
        );
    element.style().refine(&refinement);
    // Place badges and other children beside the selected slot.
    let mut element = element.into_any_element();
    if !children.is_empty() {
        let mut wrapper = div();
        wrapper.extend(std::iter::once(element));
        wrapper.extend(children);
        element = wrapper.into_any_element();
    }
    element
}

/// Builds the `AvatarImage` required by `Avatar::image`. Warn and drop the
/// slot if it contains anything other than `AvatarImage.new(path)`. A slot is
/// detached from the tree and cannot appear as an ordinary child.
fn avatar_image(
    arena: &SpecArena,
    slot: SpecId,
    window: &mut Window,
    cx: &mut App,
) -> Option<AvatarImage> {
    let node = arena.node(slot)?;
    let Some(Component::AvatarImage(path)) = node.component() else {
        tracing::warn!(
            "an Avatar's `image` slot must be an AvatarImage.new(path); a {} there is not \
             rendered at all",
            node.component().map(Component::name).unwrap_or("(nothing)")
        );
        return None;
    };
    let (refinement, _, _) = resolve_slot(arena, slot, "AvatarImage", window, cx);
    let mut image = AvatarImage::new(gpui::SharedString::from(path.clone()));
    image.style().refine(&refinement);
    Some(image)
}

/// The fallback slot, rebuilt as the concrete type `Avatar::fallback` takes.
fn avatar_fallback(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    slot: SpecId,
    inherited: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> AvatarFallback {
    let mut fallback = AvatarFallback::new();
    let Some(node) = arena.node(slot) else {
        return fallback;
    };
    if !matches!(node.component(), Some(Component::AvatarFallback)) {
        tracing::warn!(
            "an Avatar's `fallback` slot must be an AvatarFallback.new(); a {} there loses \
             whatever it draws itself",
            node.component().map(Component::name).unwrap_or("(nothing)")
        );
    }
    let (refinement, _, _) = resolve_slot(arena, slot, "AvatarFallback", window, cx);
    fallback.style().refine(&refinement);
    fallback.extend(crate::materialize::materialize_children(
        runtime, snapshot, arena, slot, inherited, window, cx,
    ));
    fallback
}

/// Warns when a script uses `AvatarImage` or `AvatarFallback` as an ordinary
/// child. Only an `Avatar` can render these slots.
pub(in crate::materialize) fn orphan(component: &str) -> AnyElement {
    tracing::warn!(
        "{component} belongs in an Avatar's slot: `Avatar.new().image(...)` or \
         `.fallback(...)`. Used as an ordinary child it draws nothing"
    );
    div().into_any_element()
}
