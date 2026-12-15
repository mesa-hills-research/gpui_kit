//! `Accordion` groups items. Each item connects a heading to a region. The
//! heading contains a button that asks the script to toggle the item's `open`
//! state. Base supplies the accessibility roles, heading level, expanded
//! state, and relationship between the button and region. The script provides
//! the layout, styling, chevron, and animation.
//!
//! `AccordionItem::header` needs an `AccordionHeader` built from an
//! `AccordionTrigger`. `AccordionItem::panel` needs an `AccordionPanel`. We
//! build all three from the description because an `AnyElement` would lose the
//! concrete type at each level.
//!
//! Set `open` on the item alone. `AccordionItem::render` passes it to the
//! header and panel so the trigger announces the same state the panel uses.

use std::rc::Rc;

use gpui::{
    AnyElement, App, IntoElement as _, ParentElement as _, Refineable as _, SharedString,
    StyleRefinement, Styled as _, Window, div, prelude::FluentBuilder as _,
};
use gpui_base::{Accordion, AccordionHeader, AccordionItem, AccordionPanel, AccordionTrigger};

use crate::ShellRuntime;
use crate::materialize::{
    Behavior, Children, SlotSpecs, StateStyles, materialize_children, resolve_slot, take_slot_spec,
    warn_unhonoured_a11y,
};
use crate::snapshot::RenderSnapshot;
use crate::spec::{Component, SpecArena, SpecId};

/// Builds the group that holds the items.
pub(in crate::materialize) fn accordion(
    id: &str,
    refinement: StyleRefinement,
    behavior: Behavior,
    children: Children,
) -> AnyElement {
    warn_unhonoured_a11y(&behavior, "Accordion", &[]);
    let mut element = Accordion::new(SharedString::from(id.to_owned()));
    element.style().refine(&refinement);
    element.extend(children);
    element.into_any_element()
}

/// One item, with its header and panel rebuilt from their descriptions.
#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn accordion_item(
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
    warn_unhonoured_a11y(&behavior, "AccordionItem", &[]);
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on an AccordionItem are ignored; put them on the trigger, which is \
             the interactive part"
        );
    }

    // The script controls which items are open. An omitted `open` means closed.
    let open = behavior.open.unwrap_or(false);
    let header = take_slot_spec(&mut slot_specs, "header");
    let panel = take_slot_spec(&mut slot_specs, "panel");
    for (name, _) in slot_specs.iter() {
        tracing::warn!(
            "AccordionItem has no `{name}` slot, so the element given to it is not rendered \
             at all: a slot element is not drawn as an ordinary child"
        );
    }
    if header.is_none() {
        tracing::warn!(
            "an AccordionItem with no `header` slot has nothing to open it: the trigger lives \
             in the header, and base draws none of its own"
        );
    }

    let mut element = AccordionItem::new()
        .open(open)
        .disabled(behavior.disabled)
        .when_some(
            header.map(|slot| {
                accordion_header(runtime, snapshot, arena, slot, inherited, window, cx)
            }),
            AccordionItem::header,
        )
        .when_some(
            panel
                .map(|slot| accordion_panel(runtime, snapshot, arena, slot, inherited, window, cx)),
            AccordionItem::panel,
        );
    element.style().refine(&refinement);
    element.extend(children);
    element.into_any_element()
}

/// The heading, rebuilt around the trigger in its own slot.
fn accordion_header(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    slot: SpecId,
    inherited: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> AccordionHeader {
    let Some(node) = arena.node(slot) else {
        return AccordionHeader::new(placeholder_trigger(slot));
    };
    if !matches!(node.component(), Some(Component::AccordionHeader)) {
        tracing::warn!(
            "an AccordionItem's `header` slot must be an AccordionHeader.new(trigger); a {} \
             there loses whatever it draws itself",
            node.component().map(Component::name).unwrap_or("(nothing)")
        );
    }

    let (refinement, behavior, mut slots) =
        resolve_slot(arena, slot, "AccordionHeader", window, cx);
    let trigger = take_slot_spec(&mut slots, "trigger")
        .map(|slot| accordion_trigger(runtime, snapshot, arena, slot, inherited, window, cx))
        // `AccordionHeader::new` requires a trigger. Use an empty button if
        // the script omitted it so the rest of the item still renders.
        .unwrap_or_else(|| placeholder_trigger(slot));

    let mut header = AccordionHeader::new(trigger);
    // The heading level is announced, not drawn, and base defaults it to 3.
    if let Some(level) = behavior.aria_level {
        header = header.level(level);
    }
    if let Some(key) = behavior.key.clone() {
        header = header.id(key);
    }
    header.style().refine(&refinement);
    header.extend(materialize_children(
        runtime, snapshot, arena, slot, inherited, window, cx,
    ));
    header
}

/// The button, rebuilt with the handler that asks for the other state.
fn accordion_trigger(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    slot: SpecId,
    inherited: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> AccordionTrigger {
    let Some(node) = arena.node(slot) else {
        return placeholder_trigger(slot);
    };
    let id = match node.component() {
        Some(Component::AccordionTrigger(id)) => SharedString::from(id.clone()),
        other => {
            tracing::warn!(
                "an AccordionHeader's `trigger` must be an AccordionTrigger.new(id); a {} there \
                 is not rendered at all",
                other.map(Component::name).unwrap_or("(nothing)")
            );
            placeholder_trigger_id(slot)
        }
    };

    let (refinement, behavior, _) = resolve_slot(arena, slot, "AccordionTrigger", window, cx);
    let mut trigger = AccordionTrigger::new(id);
    // The item supplies `open` and `disabled` even if the trigger sets its own
    // values.
    if let Some(callback) = behavior.on_change {
        let runtime = Rc::downgrade(runtime);
        trigger = trigger.on_change(move |open, _, window, cx| {
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_change(callback, open, window, cx);
            }
        });
    } else {
        tracing::warn!(
            "an AccordionTrigger with no `on_change` cannot open anything: the item's `open` \
             is the script's, and this is what asks it to flip"
        );
    }
    trigger.style().refine(&refinement);
    trigger.extend(materialize_children(
        runtime, snapshot, arena, slot, inherited, window, cx,
    ));
    trigger
}

/// The region, rebuilt from its description.
fn accordion_panel(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    slot: SpecId,
    inherited: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> AccordionPanel {
    let mut panel = AccordionPanel::new();
    let Some(node) = arena.node(slot) else {
        return panel;
    };
    if !matches!(node.component(), Some(Component::AccordionPanel)) {
        tracing::warn!(
            "an AccordionItem's `panel` slot must be an AccordionPanel.new(); a {} there loses \
             whatever it draws itself",
            node.component().map(Component::name).unwrap_or("(nothing)")
        );
    }

    let (refinement, behavior, _) = resolve_slot(arena, slot, "AccordionPanel", window, cx);
    // The item supplies `open`. Keeping a closed panel mounted preserves its
    // scroll position and focus across a close and reopen.
    if behavior.keep_mounted {
        panel = panel.keep_mounted(true);
    }
    if let Some(key) = behavior.key.clone() {
        panel = panel.id(key);
    }
    panel.style().refine(&refinement);
    panel.extend(materialize_children(
        runtime, snapshot, arena, slot, inherited, window, cx,
    ));
    panel
}

/// Builds an empty button for a malformed header. Use the slot address as the
/// id so two malformed headers cannot share GPUI element state.
fn placeholder_trigger(slot: SpecId) -> AccordionTrigger {
    AccordionTrigger::new(placeholder_trigger_id(slot))
}

fn placeholder_trigger_id(slot: SpecId) -> SharedString {
    SharedString::from(format!("accordion-trigger-{slot}"))
}

/// A part reached outside the arrangement it belongs to.
pub(in crate::materialize) fn orphan(component: &str, expected: &str) -> AnyElement {
    tracing::warn!("{component} belongs in {expected}. Used as an ordinary child it draws nothing");
    div().into_any_element()
}
