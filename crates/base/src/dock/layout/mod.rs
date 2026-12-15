mod builder;
mod edit;
mod node;
mod normalize;
mod tree;

pub use builder::DockLayout;
pub use edit::{EditResult, InsertTarget};

// `dock_area` reads `NodeKind` to resolve slot sizes before saving. Keeping it
// private to the crate forces outside callers to build nodes through `PaneTree`
// so normalization always runs.
pub(crate) use node::NodeKind;
pub use node::{NodeId, PaneNode, PaneRef, PanelId};
pub use tree::{PaneTree, RootKind};
