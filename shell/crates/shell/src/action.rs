//! GPUI dispatches every script action through [`ShellAction`].
//!
//! A GPUI action is a Rust type. For example, `actions!(editor, [Save])`
//! generates a `Save` struct. GPUI uses that type for key bindings, dispatch,
//! and listeners like `on_action::<Save>`. A script cannot define a Rust type,
//! so all script actions use one type and carry a script-defined ID.
//!
//! GPUI matches listeners by `TypeId` and passes them the action instance. One
//! registration receives all script actions because they share a `TypeId`.
//! Instead of relying on the dispatch table to distinguish them, the listener
//! compares the ID to decide which handler to run. GPUI still handles the
//! keymap, context predicates, and bubbling up the focus path.
//!
//! # Why this is not just `on_key_down`
//!
//! A key handler receives a chord at the current focus. An action lets a
//! script define Save once and leave the choice of chord to the keymap for
//! each context and platform. Menus and buttons can dispatch the same action
//! without simulating keystrokes. With key handlers alone, scripts would have
//! to implement this dispatch logic themselves.

use std::any::Any;

use gpui::{Action, SharedString};

/// A script action identified by a string.
///
/// Two actions are equal if their IDs match. A listener runs only for the ID
/// it registered, for example `"save"` or `"workspace::toggle-left"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellAction {
    id: SharedString,
}

impl ShellAction {
    /// Names one script action.
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self { id: id.into() }
    }

    /// Returns the ID assigned by the script.
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl Action for ShellAction {
    fn boxed_clone(&self) -> Box<dyn Action> {
        Box::new(self.clone())
    }

    /// GPUI uses equality to look up the keystroke for an action. Compare IDs
    /// so each script action gets its own binding instead of the first binding
    /// for `ShellAction`.
    fn partial_eq(&self, action: &dyn Action) -> bool {
        action
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|other| other.id == self.id)
    }

    fn name(&self) -> &'static str {
        Self::name_for_type()
    }

    /// Keymap JSON and displays use a single static name because the script
    /// supplies IDs at run time. GPUI dispatches by `TypeId`, and the listener
    /// checks the ID.
    fn name_for_type() -> &'static str {
        "gpui_shell::ShellAction"
    }

    fn build(value: serde_json::Value) -> anyhow::Result<Box<dyn Action>> {
        let id = value
            .get("id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "a `gpui_shell::ShellAction` needs the script's own name for it: \
                     `{{ \"id\": \"save\" }}`"
                )
            })?;
        Ok(Box::new(Self::new(id.to_owned())))
    }
}

/// Returns the script ID of an action delivered to a listener.
///
/// GPUI's typed builder passes a `&ShellAction` directly. Use this function
/// for boxed actions, where the listener receives a `&dyn Action` that might
/// be a host action instead.
pub fn script_id(action: &dyn Any) -> Option<&str> {
    action.downcast_ref::<ShellAction>().map(ShellAction::id)
}
