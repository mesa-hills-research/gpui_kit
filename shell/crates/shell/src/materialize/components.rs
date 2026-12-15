//! Builders for `gpui-base` components. Each module handles the builder calls,
//! callbacks, and unsupported states for a component or a family of
//! components. For example, `tabs.rs` builds both `Tabs` and `Tab`.
//!
//! [`materialize_node`](super::materialize_node) resolves the description
//! before dispatch. The builders use the parts they need, including the id,
//! refinement, behavior, state styles, and children. As submodules they can
//! share [`Behavior`](super::Behavior), [`finish`](super::finish), and other
//! helpers without exposing them outside `materialize`.

pub(super) mod accordion;
pub(super) mod avatar;
pub(super) mod collapsible;
pub(super) mod dock;
pub(super) mod fps;
pub(super) mod group;
pub(super) mod list;
pub(super) mod number_input;
pub(super) mod otp_input;
pub(super) mod pagination;
pub(super) mod popover;
pub(super) mod progress;
pub(super) mod radio;
pub(super) mod resizable;
pub(super) mod scrollbar;
pub(super) mod select;
pub(super) mod slider;
pub(super) mod table;
pub(super) mod tabs;
pub(super) mod textarea;
pub(super) mod toggle;
pub(super) mod tooltip;
pub(super) mod virtual_list;
