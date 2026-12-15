//! Shared component descriptors keep error messages and method documentation
//! consistent across families.

// An integration test includes just one family with `#[path]`. Helpers for
// other families can appear unused in that build.
#![allow(dead_code)]

use std::any::Any;

use gpui_shell::{
    ArgumentDescriptor, ArgumentSchema, ComponentArgument, ComponentPayload, MethodDescriptor,
    anyhow, gpui,
};

/// Payload for a constructor that takes no arguments.
#[derive(Clone, Copy)]
pub(super) struct Empty;

/// Defines `name(value: boolean)` and records `make(value)`. Errors include
/// both the component and method names.
pub(super) fn bool_method<T: Any + Send + Sync>(
    component: &'static str,
    name: &'static str,
    documentation: &'static str,
    make: fn(bool) -> T,
) -> MethodDescriptor {
    MethodDescriptor::new(
        name,
        vec![ArgumentDescriptor::new(name, ArgumentSchema::Boolean)],
        move |arguments| match arguments {
            [ComponentArgument::Boolean(value)] => Ok(ComponentPayload::new(make(*value))),
            _ => Err(format!("{component}.{name} expects one boolean")),
        },
    )
    .with_documentation(documentation)
}

/// Defines `name(value: string)` and records `make(value)`.
pub(super) fn string_method<T: Any + Send + Sync>(
    component: &'static str,
    name: &'static str,
    documentation: &'static str,
    make: fn(String) -> T,
) -> MethodDescriptor {
    MethodDescriptor::new(
        name,
        vec![ArgumentDescriptor::new(name, ArgumentSchema::String)],
        move |arguments| match arguments {
            [ComponentArgument::String(value)] => Ok(ComponentPayload::new(make(value.clone()))),
            _ => Err(format!("{component}.{name} expects one string")),
        },
    )
    .with_documentation(documentation)
}

/// Marker for a method the shell handles on behalf of the adapter.
///
/// The shell rejects undeclared methods. For example, a component must declare
/// `on_click` before the shell can pass a callback to the materializer through
/// `MaterializeRequest`.
#[derive(Clone, Copy)]
pub(super) struct CommonBehavior;

/// Declares `on_click(callback)` for components that use `MaterializeRequest::on_click`.
pub(super) fn on_click_method(component: &'static str) -> MethodDescriptor {
    MethodDescriptor::new(
        "on_click",
        vec![ArgumentDescriptor::new(
            "callback",
            ArgumentSchema::Callback("(event: ClickEvent, cx: Context) => void"),
        )],
        move |arguments| match arguments {
            [ComponentArgument::Callback(_)] => Ok(ComponentPayload::new(CommonBehavior)),
            _ => Err(format!(
                "{component}.on_click(callback) expects one callback"
            )),
        },
    )
    .with_documentation("Invokes the callback when this component is activated.")
}

/// Declares `disabled(value)` for components that use `MaterializeRequest::disabled`.
pub(super) fn disabled_method(component: &'static str) -> MethodDescriptor {
    MethodDescriptor::new(
        "disabled",
        vec![ArgumentDescriptor::new("disabled", ArgumentSchema::Boolean)],
        move |arguments| match arguments {
            [ComponentArgument::Boolean(_)] => Ok(ComponentPayload::new(CommonBehavior)),
            _ => Err(format!("{component}.disabled(value) expects one boolean")),
        },
    )
    .with_documentation("Controls whether this component accepts interaction.")
}

/// Declares `selected(value)` for components that use `MaterializeRequest::selected`.
pub(super) fn selected_method(component: &'static str) -> MethodDescriptor {
    MethodDescriptor::new(
        "selected",
        vec![ArgumentDescriptor::new("selected", ArgumentSchema::Boolean)],
        move |arguments| match arguments {
            [ComponentArgument::Boolean(_)] => Ok(ComponentPayload::new(CommonBehavior)),
            _ => Err(format!("{component}.selected(value) expects one boolean")),
        },
    )
    .with_documentation("Marks this component as the selected one among its siblings.")
}

/// Rejects styles on components that carry data but draw no box of their own.
/// Name the component in the error so the script author knows why a call like
/// `.bg(…)` has no effect on a `MenuItem` or `TableCell`.
pub(super) fn reject_style(style: gpui::StyleRefinement, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        style == gpui::StyleRefinement::default(),
        "{name} carries data rather than a box, so it does not implement Styled"
    );
    Ok(())
}

/// Checks whether `parent` accepts the typed child. If `actual` is `None`, the
/// child is an ordinary element, not a missing child. Say so in the error.
pub(super) fn require_child(
    parent: &str,
    actual: Option<&'static str>,
    allowed: &[&str],
) -> anyhow::Result<()> {
    anyhow::ensure!(
        actual.is_some_and(|name| allowed.contains(&name)),
        "{parent} accepts only registered {} children; received {}",
        allowed.join(" or "),
        actual.unwrap_or("an ordinary element")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_parent_names_what_it_accepts_and_what_it_received() {
        assert!(require_child("Form", Some("Field"), &["Field"]).is_ok());
        assert!(
            require_child("TableRow", Some("TableCell"), &["TableHead", "TableCell"]).is_ok(),
            "a parent may accept more than one child component"
        );

        let ordinary = require_child("Form", None, &["Field"]).unwrap_err();
        assert_eq!(
            ordinary.to_string(),
            "Form accepts only registered Field children; received an ordinary element"
        );

        let wrong = require_child("Table", Some("TableCell"), &["TableBody"]).unwrap_err();
        assert_eq!(
            wrong.to_string(),
            "Table accepts only registered TableBody children; received TableCell"
        );
    }
}
