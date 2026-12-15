use gpui::{
    App, IntoElement, ListState, ParentElement as _, Pixels, SharedString, Styled as _, Window, div,
};

use std::{
    ops::{Range, RangeInclusive},
    sync::Arc,
};

use crate::text::{
    SelectionFormat,
    node::{BlockNode, NodeContext, SourceRangeSelection},
};

/// The parsed document AST.
///
/// The background parser and the view each keep a copy. Cloning a document
/// copies pointers to shared blocks rather than the AST. Appending streamed
/// text replaces only the blocks the parser reparses.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ParsedDocument {
    pub(crate) source: SharedString,
    pub(crate) blocks: Arc<Vec<Arc<BlockNode>>>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct NodeRenderOptions {
    pub(crate) ix: usize,
    pub(crate) in_list: bool,
    pub(crate) ordered: bool,
    pub(crate) list_start: Option<u32>,
    /// The width of the list's marker column, where its items' text starts.
    pub(crate) marker_width: Pixels,
    pub(crate) depth: usize,
    pub(crate) is_last: bool,
}

impl NodeRenderOptions {
    pub(crate) fn is_last(mut self, is_last: bool) -> Self {
        self.is_last = is_last;
        self
    }
}

/// What goes between the plain text before a top-level block and the
/// block's own, so that blocks stay a blank line apart, as paragraphs do
/// where the text is pasted.
pub(super) fn block_separator(before: &str) -> &'static str {
    if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    }
}

/// Appends the plain text of a top-level block.
fn push_block_text(text: &mut String, block_text: &str) {
    if !block_text.is_empty() {
        text.push_str(block_separator(text));
        text.push_str(block_text);
    }
}

impl ParsedDocument {
    /// The plain text of the whole document, its top-level blocks a blank
    /// line apart.
    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for block in self.blocks.iter() {
            push_block_text(&mut text, &block.text());
        }
        text
    }

    /// Returns the selected text across all blocks in `format`.
    ///
    /// Both formats separate top-level blocks with blank lines. This keeps
    /// paragraphs apart when pasting [`SelectionFormat::Plain`] text and
    /// preserves the block structure when rendering [`SelectionFormat::Source`]
    /// as Markdown. Source mode also restores inline markup and prefixes for
    /// headings and lists.
    ///
    /// Blocks record the selection during paint. In a virtualized view, a block
    /// can scroll out of view before it paints. Even the block where a drag
    /// starts can miss the selection because the first press selects nothing.
    ///
    /// The selection endpoints retain their block indices off screen. `blocks`
    /// gives the range between them. Copy a whole block if it falls within this
    /// range but reports no selection. Without `blocks`, use the first and last
    /// blocks that report a selection. Source mode only runs in non-scrollable
    /// views, where every block paints and `blocks` is `None`.
    ///
    /// A standalone image has no selectable text. Like an inline image, it
    /// counts as selected if the selection extends to both sides of it. Select
    /// All copies the source verbatim, including any leading or trailing
    /// images.
    pub(super) fn selected_text(
        &self,
        format: SelectionFormat,
        blocks: Option<RangeInclusive<usize>>,
    ) -> String {
        let requested_blocks = blocks.clone();
        let painted = self
            .blocks
            .iter()
            .map(|block| block.has_selection())
            .collect::<Vec<_>>();
        let (Some(painted_first), Some(painted_last)) = (
            painted.iter().position(|painted| *painted),
            painted.iter().rposition(|painted| *painted),
        ) else {
            return String::new();
        };

        let last_ix = self.blocks.len().saturating_sub(1);
        let (first, last) = match blocks {
            Some(blocks) => (*blocks.start().min(&last_ix), *blocks.end().min(&last_ix)),
            None => (painted_first, painted_last),
        };

        if format == SelectionFormat::Plain {
            let mut text = String::new();
            for (ix, block) in self.blocks.iter().enumerate().take(last + 1).skip(first) {
                let selected = block.selected_text(format);
                let is_virtual_endpoint = requested_blocks
                    .as_ref()
                    .is_some_and(|blocks| ix == *blocks.start() || ix == *blocks.end());
                if requested_blocks.is_some() && !is_virtual_endpoint {
                    push_block_text(&mut text, &block.text());
                } else if !selected.is_empty() {
                    push_block_text(&mut text, &selected);
                } else if !painted[ix] {
                    // Never painted, so it cannot report a selection of its own
                    // even though the span covers it. A painted block that came
                    // up empty really has nothing selected, and stays empty.
                    push_block_text(&mut text, &block.text());
                }
            }
            return text;
        }

        let mut out: Vec<String> = Vec::new();
        for (ix, block) in self.blocks.iter().enumerate().take(last + 1).skip(first) {
            // Only the first and last blocks can be partially selected. Copy a
            // whole block if it hasn't painted or has no selectable text (a
            // rule, a break, a custom node, or a standalone image).
            let source = if (ix == first || ix == last) && painted[ix] {
                block.selected_text(format)
            } else {
                self.whole_source(block)
            };

            let trimmed = source.trim_end_matches('\n');
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        out.join("\n\n")
    }

    /// Returns the original source of a fully selected block.
    ///
    /// Copying the span from the Markdown parser preserves `_italic_`,
    /// reference links like `[ref]`, and table padding without special cases
    /// for each block type. Reconstruct the source if the parser couldn't
    /// locate the block.
    fn whole_source(&self, block: &BlockNode) -> String {
        if let Some(span) = block.span()
            && let Some(source) = self.source.get(span.start..span.end)
        {
            return source.to_string();
        }

        block.selected_text(SelectionFormat::Source)
    }

    pub(super) fn selected_source_range(&self) -> Option<Range<usize>> {
        let mut selected = SourceRangeSelection::Unselected;
        for block in self.blocks.iter() {
            selected.merge(block.selected_source_range());
        }
        selected.into_range()
    }

    /// Clears every inline selection without waiting for a repaint.
    ///
    /// Follows the same path as [`selected_text`](Self::selected_text).
    /// Offscreen views don't repaint and would otherwise keep stale
    /// `InlineState.selection` values.
    pub(super) fn clear_selection(&self) {
        for block in self.blocks.iter() {
            block.clear_selection();
        }
    }

    /// Converts the node to Markdown for tests.
    #[allow(dead_code)]
    pub(crate) fn to_markdown(&self) -> String {
        self.blocks
            .iter()
            .map(|child| child.to_markdown())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub(super) fn render_root(
        &self,
        list_state: Option<ListState>,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let Some(list_state) = list_state else {
            let blocks_len = self.blocks.len();
            return div().children(self.blocks.iter().enumerate().map(move |(ix, node)| {
                let is_last = ix + 1 == blocks_len;
                node.render_block(
                    NodeRenderOptions {
                        ix,
                        is_last,
                        ..Default::default()
                    },
                    node_cx,
                    window,
                    cx,
                )
            }));
        };

        let options = NodeRenderOptions {
            is_last: true,
            ..Default::default()
        };

        let blocks = &self.blocks;
        if list_state.item_count() != blocks.len() {
            list_state.reset(blocks.len());
        }

        div().size_full().child(
            gpui::list(list_state, {
                let node_cx = node_cx.clone();
                let blocks = blocks.clone();
                move |ix, window, cx| {
                    let is_last = ix + 1 == blocks.len();
                    blocks[ix]
                        .render_block(
                            NodeRenderOptions {
                                ix,
                                is_last,
                                ..options
                            },
                            &node_cx,
                            window,
                            cx,
                        )
                        .into_any_element()
                }
            })
            .size_full(),
        )
    }
}
