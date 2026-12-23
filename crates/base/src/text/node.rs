use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, OnceLock, Weak},
};

use gpui::{
    AbsoluteLength, AnyElement, App, Axis, Corners, DefiniteLength, Div, ElementId, FontFeatures,
    FontStyle, FontWeight, HighlightStyle, Hsla, Image, ImageFormat, ImageSource,
    InteractiveElement as _, IntoElement, IsZero as _, Length, ObjectFit, Overflow, ParentElement,
    Pixels, Rems, Role, ScrollHandle, SharedString, SharedUri, StatefulInteractiveElement,
    StyleRefinement, Styled, StyledImage as _, WhiteSpace, Window, div, img,
    prelude::FluentBuilder as _, px, relative, rems,
};
use markdown::mdast;

use crate::{
    ScrollableMask, Scrollbar, StyledExt, concentric_radius, h_flex,
    scrollable_mask::horizontal_scroll_area,
    text::{
        CodeBlockActionsFn, CodeBlockHighlighterFn, LinkClickHandlerFn, MarkdownExtensions,
        MarkdownNode, TableActionsFn,
        announced::{Announced, LinkPlaces, Part, Parts},
        document::NodeRenderOptions,
        inline::{
            Inline, InlineHighlight, InlineState, InlineStyles, append_highlights, fade_highlights,
            text_runs, text_size_ranges,
        },
        inline_flow::{InlineFlow, InlineFlowItem, slice_ranges},
        link_hover::{LinkTargetFn, WholeLink},
        range_highlight::{HighlightPaint, RangeHighlightFrame, RevealAt, RevealRequest},
        stream_fade::{StreamFadeFrame, TextLeafKey},
        text_view::handle_link_click,
    },
    theme::ActiveTheme as _,
};

use super::{
    SelectionFormat, TextViewStyle,
    link_target::link_target,
    utils::{
        TWO_DIGIT_MARKERS, data_url_image, list_item_prefix, list_shows_numbers,
        ordered_list_ordinal,
    },
};

const CHECK_SVG_LIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none"><path d="m3.25 8.25 3 3 6.5-7" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const CHECK_SVG_DARK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none"><path d="m3.25 8.25 3 3 6.5-7" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
/// A task's checkbox, and the column it sits at the left of, which leaves a
/// gap before the task's text.
const CHECKBOX_SIZE: Rems = rems(0.875);
const CHECKBOX_COLUMN: Rems = rems(1.25);

/// The block-level nodes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BlockNode {
    /// Something like a Div container in HTML.
    Root {
        children: Vec<BlockNode>,
        span: Option<Span>,
    },
    Paragraph(Paragraph),
    Heading {
        level: u8,
        children: Paragraph,
        span: Option<Span>,
    },
    Blockquote {
        children: Vec<BlockNode>,
        span: Option<Span>,
    },
    List {
        /// Only contains ListItem, others will be ignored
        children: Vec<BlockNode>,
        ordered: bool,
        /// The first ordinal for an ordered list. HTML lists leave this unset.
        start: Option<u32>,
        span: Option<Span>,
    },
    ListItem {
        children: Vec<BlockNode>,
        spread: bool,
        /// Whether the list item is checked, if None, it's not a checkbox
        checked: Option<bool>,
        span: Option<Span>,
    },
    CodeBlock(CodeBlock),
    /// A custom Markdown node produced by [`MarkdownExtensions`].
    Custom(MarkdownNode),
    Table(Table),
    Break {
        html: bool,
        span: Option<Span>,
    },
    HorizontalRule {
        span: Option<Span>,
    },
    /// Use for to_markdown get raw definition
    Definition {
        identifier: SharedString,
        url: SharedString,
        title: Option<SharedString>,
        span: Option<Span>,
    },
    Unknown,
}

#[derive(Clone, Copy)]
enum BlockTextKind {
    All,
    Selected,
    /// Like `Selected`, but reconstructs Markdown source for the selection
    /// instead of the rendered plain text.
    SelectedSource,
}

impl BlockNode {
    pub(super) fn is_list_item(&self) -> bool {
        matches!(self, Self::ListItem { .. })
    }

    /// Combine all children, omitting the empt parent nodes.
    pub(super) fn compact(self) -> BlockNode {
        match self {
            Self::Root { mut children, .. } if children.len() == 1 => children.remove(0).compact(),
            _ => self,
        }
    }

    /// Get the span of the node.
    pub(crate) fn span(&self) -> Option<Span> {
        match self {
            BlockNode::Root { span, .. } => *span,
            BlockNode::Paragraph(paragraph) => paragraph.span,
            BlockNode::Heading { span, .. } => *span,
            BlockNode::Blockquote { span, .. } => *span,
            BlockNode::List { span, .. } => *span,
            BlockNode::ListItem { span, .. } => *span,
            BlockNode::CodeBlock(code_block) => code_block.span,
            BlockNode::Custom(el) => el.span,
            BlockNode::Table(table) => table.span,
            BlockNode::Break { span, .. } => *span,
            BlockNode::HorizontalRule { span, .. } => *span,
            BlockNode::Definition { span, .. } => *span,
            BlockNode::Unknown { .. } => None,
        }
    }

    pub(super) fn text(&self) -> String {
        self.text_by_kind(BlockTextKind::All)
    }

    /// Marks the code blocks in this block complete, as the document was
    /// marked finished.
    pub(crate) fn mark_code_complete(&mut self) {
        match self {
            BlockNode::CodeBlock(code_block) => code_block.mark_complete(),
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children {
                    child.mark_code_complete();
                }
            }
            _ => {}
        }
    }

    /// The selected text within this block, in `format`.
    ///
    /// [`SelectionFormat::Source`] reconstructs the Markdown source of the
    /// selection instead of the rendered text.
    pub(super) fn selected_text(&self, format: SelectionFormat) -> String {
        self.text_by_kind(match format {
            SelectionFormat::Plain => BlockTextKind::Selected,
            SelectionFormat::Source => BlockTextKind::SelectedSource,
        })
    }

    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let mut selected = SourceRangeSelection::Unselected;
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children {
                    selected.merge(child.selected_source_range());
                }
            }
            BlockNode::Paragraph(paragraph) => selected = paragraph.selected_source_range(),
            BlockNode::Heading { children, .. } => selected = children.selected_source_range(),
            BlockNode::Table(table) => {
                for row in &table.children {
                    for cell in &row.children {
                        selected.merge(cell.children.selected_source_range());
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => selected = code_block.selected_source_range(),
            BlockNode::Custom(_)
            | BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown => {}
        }
        selected
    }

    fn text_by_kind(&self, kind: BlockTextKind) -> String {
        let mut text = String::new();
        match self {
            BlockNode::Root { children, .. } => {
                let block_text = Self::children_text(children, kind);
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Paragraph(paragraph) => {
                let block_text = match kind {
                    BlockTextKind::All => paragraph.text(),
                    BlockTextKind::Selected => paragraph.selected_text(),
                    BlockTextKind::SelectedSource => paragraph.selected_source(),
                };
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Heading {
                level, children, ..
            } => {
                let block_text = match kind {
                    BlockTextKind::All => children.text(),
                    BlockTextKind::Selected => children.selected_text(),
                    BlockTextKind::SelectedSource => children.selected_source(),
                };
                if !block_text.is_empty() {
                    // In source mode, prefix the heading marker so a selected
                    // heading round-trips as Markdown (e.g. `## Title`).
                    if matches!(kind, BlockTextKind::SelectedSource) {
                        text.push_str(&"#".repeat(*level as usize));
                        text.push(' ');
                    }
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => {
                if matches!(kind, BlockTextKind::SelectedSource) {
                    // Reconstruct the list source, indenting nested lists and
                    // restoring list markers and task-list checkboxes.
                    text.push_str(&list_selected_source(children, *ordered, *start, ""));
                } else {
                    text.push_str(&Self::children_text(children, kind));
                }
            }
            BlockNode::ListItem { children, .. } => {
                text.push_str(&Self::children_text(children, kind));
            }
            BlockNode::Blockquote { children, .. } => {
                let block_text = Self::children_text(children, kind);

                if !block_text.is_empty() {
                    if matches!(kind, BlockTextKind::SelectedSource) {
                        // Prefix every line with `> ` so a selected blockquote
                        // round-trips as Markdown.
                        let quoted = block_text
                            .trim_end_matches('\n')
                            .lines()
                            .map(|line| {
                                if line.is_empty() {
                                    ">".to_string()
                                } else {
                                    format!("> {}", line)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        text.push_str(&quoted);
                    } else {
                        text.push_str(&block_text);
                    }
                    text.push('\n');
                }
            }
            BlockNode::Table(table) => {
                if matches!(kind, BlockTextKind::SelectedSource) {
                    let block_text = table_selected_source(table);
                    if !block_text.is_empty() {
                        text.push_str(&block_text);
                        text.push('\n');
                    }
                } else {
                    let mut block_text = String::new();
                    for row in table.children.iter() {
                        let mut row_texts = vec![];
                        for cell in row.children.iter() {
                            row_texts.push(match kind {
                                BlockTextKind::All => cell.children.text(),
                                // The branch above handles Source. Only
                                // Selected reaches this point.
                                _ => cell.children.selected_text(),
                            });
                        }
                        if !row_texts.is_empty() {
                            block_text.push_str(&row_texts.join(" "));
                            block_text.push('\n');
                        }
                    }

                    if !block_text.is_empty() {
                        text.push_str(&block_text);
                        text.push('\n');
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => {
                let block_text = match kind {
                    BlockTextKind::All => code_block.text(),
                    BlockTextKind::Selected => code_block.selected_text(),
                    BlockTextKind::SelectedSource => code_block.selected_source(),
                };
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Custom(node) => {
                if let BlockTextKind::All = kind {
                    let content = node.as_text();
                    if !content.is_empty() {
                        text.push_str(content);
                        text.push('\n');
                    }
                }
            }
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => {}
        }

        text
    }

    fn children_text(children: &[BlockNode], kind: BlockTextKind) -> String {
        let mut text = String::new();
        for child in children.iter() {
            text.push_str(&child.text_by_kind(kind));
        }

        text
    }

    /// Synchronously clear the selection stored in every inline state.
    ///
    /// Mirrors the [`selected_text`](Self::selected_text) traversal so the
    /// selection can be cleared without relying on a repaint.
    /// Whether this block carries a selection, even an empty one.
    ///
    /// A block only learns its selection when it is painted, so this doubles as
    /// "this block was on screen while the selection was made". An empty
    /// selection is the caret left by the press that started the drag, which is
    /// why it counts (see [`ParsedDocument::selected_text`]).
    pub(super) fn has_selection(&self) -> bool {
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                children.iter().any(|child| child.has_selection())
            }
            BlockNode::Paragraph(paragraph) => paragraph.has_selection(),
            BlockNode::Heading { children, .. } => children.has_selection(),
            BlockNode::Table(table) => table.children.iter().any(|row| {
                row.children
                    .iter()
                    .any(|cell| cell.children.has_selection())
            }),
            BlockNode::CodeBlock(code_block) => code_block.has_selection(),
            BlockNode::Custom { .. }
            | BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => false,
        }
    }

    pub(super) fn clear_selection(&self) {
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children.iter() {
                    child.clear_selection();
                }
            }
            BlockNode::Paragraph(paragraph) => paragraph.clear_selection(),
            BlockNode::Heading { children, .. } => children.clear_selection(),
            BlockNode::Table(table) => {
                for row in table.children.iter() {
                    for cell in row.children.iter() {
                        cell.children.clear_selection();
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => code_block.clear_selection(),
            BlockNode::Custom { .. }
            | BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => {}
        }
    }
}

#[allow(unused)]
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LinkMark {
    pub url: SharedString,
    /// Optional identifier for footnotes.
    pub identifier: Option<SharedString>,
    pub title: Option<SharedString>,
    /// The link's whole text. One link can be several marked ranges. Empty for an image.
    pub(crate) text: SharedString,
}

/// A definition of a link, `[name]: https://example.com`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LinkDefinition {
    /// Where the definition starts in the document's source.
    pub(crate) start: usize,
    pub(crate) link: LinkMark,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct TextMark {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub underline: bool,
    pub code: bool,
    /// Highlight (`<mark>`) the text with this background color.
    ///
    /// `None` means the text is not highlighted.
    pub highlight: Option<Hsla>,
    pub link: Option<LinkMark>,
}

impl TextMark {
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub fn strikethrough(mut self) -> Self {
        self.strikethrough = true;
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    /// Mark the text as highlighted (`<mark>`) with the given background color.
    pub fn highlight(mut self, color: Hsla) -> Self {
        self.highlight = Some(color);
        self
    }

    pub fn link(mut self, link: impl Into<LinkMark>) -> Self {
        self.link = Some(link.into());
        self
    }

    pub fn merge(&mut self, other: TextMark) {
        self.bold |= other.bold;
        self.italic |= other.italic;
        self.strikethrough |= other.strikethrough;
        self.underline |= other.underline;
        self.code |= other.code;
        if other.highlight.is_some() {
            self.highlight = other.highlight;
        }
        if let Some(link) = other.link {
            self.link = Some(link);
        }
    }
}

/// The bytes
#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[allow(unused)]
#[derive(Default, Clone)]
pub struct ImageNode {
    pub url: SharedUri,
    pub link: Option<LinkMark>,
    pub title: Option<SharedString>,
    pub alt: Option<SharedString>,
    pub width: Option<DefiniteLength>,
    pub height: Option<DefiniteLength>,
    pub(crate) span: Option<Span>,
    /// The image a `data:` URL carries, decoded on first render and kept for
    /// the node's lifetime so it is not decoded again every frame.
    pub(super) embedded: OnceLock<Option<Arc<Image>>>,
    /// The state of the text that takes the place of an image that isn't loaded.
    pub(super) label_state: Arc<Mutex<InlineState>>,
}

impl ImageNode {
    /// Whether the document itself has the image.
    fn is_embedded(&self) -> bool {
        self.embedded
            .get_or_init(|| data_url_image(&self.url))
            .is_some()
    }

    /// What the document says about the image.
    fn description(&self) -> Option<&SharedString> {
        [&self.alt, &self.title]
            .into_iter()
            .flatten()
            .find(|text| !text.trim().is_empty())
    }

    /// The text for an image that isn't loaded: what the document says about it, or else its file's name.
    fn label(&self) -> SharedString {
        if let Some(text) = self.description() {
            return text.clone();
        }
        if self.url.starts_with("data:") {
            return SharedString::default();
        }
        let target = link_target(&self.url).unwrap_or_default();
        let path = target.split(['?', '#']).next().unwrap_or_default();
        match path.rsplit_once('/') {
            Some((_, name)) if !name.is_empty() => name.to_string().into(),
            _ => target,
        }
    }

    fn label_is_selected(&self) -> bool {
        self.label_state
            .lock()
            .is_ok_and(|state| state.selection.is_some())
    }

    /// The link of the text for an image that isn't loaded: the one around the image, or one to the image.
    fn label_link(&self, label: &SharedString, node_cx: &NodeContext) -> Option<LinkMark> {
        let link = match &self.link {
            Some(link) => node_cx.resolved(link),
            None if self.url.starts_with("http://") || self.url.starts_with("https://") => {
                LinkMark {
                    url: self.url.to_string().into(),
                    ..Default::default()
                }
            }
            None => return None,
        };
        Some(LinkMark {
            text: label.clone(),
            ..link
        })
    }

    pub fn title(&self) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| self.alt.clone().unwrap_or_default())
            .to_string()
    }

    /// The [`ImageSource`] to render, without granting implicit filesystem
    /// access.
    ///
    /// A `data:` URL carries its image inline, so it is decoded here rather
    /// than handed to GPUI's resource loader, which only fetches over HTTP.
    /// Every other document-provided value remains URI-backed, including
    /// `file://` and scheme-less strings.
    pub(super) fn source(&self) -> ImageSource {
        match self.embedded.get_or_init(|| data_url_image(&self.url)) {
            Some(image) => ImageSource::Image(image.clone()),
            None => self.url.clone().into(),
        }
    }
}

impl std::fmt::Debug for ImageNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageNode")
            .field("url", &self.url)
            .field("link", &self.link)
            .field("title", &self.title)
            .field("alt", &self.alt)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("span", &self.span)
            .finish()
    }
}

impl PartialEq for ImageNode {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
            && self.link == other.link
            && self.title == other.title
            && self.alt == other.alt
            && self.width == other.width
            && self.height == other.height
            && self.span == other.span
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SourceSegment {
    pub(crate) rendered: Range<usize>,
    pub(crate) source: Range<usize>,
    /// Whether each rendered character came from a source character of the
    /// same length, so that part of the segment maps to part of its source.
    /// A decoded entity or an escape maps only as a whole, even an entity
    /// whose characters take as many bytes as its source, like `&acE;`.
    pub(crate) linear: bool,
}

pub(crate) enum SourceRangeSelection {
    Unselected,
    Mapped(Range<usize>),
    Unmapped,
}

impl SourceRangeSelection {
    pub(crate) fn merge(&mut self, other: Self) {
        match (&mut *self, other) {
            (_, Self::Unselected) => {}
            (_, Self::Unmapped) => *self = Self::Unmapped,
            (Self::Unselected, mapped @ Self::Mapped(_)) => *self = mapped,
            (Self::Mapped(selected), Self::Mapped(range)) => {
                selected.start = selected.start.min(range.start);
                selected.end = selected.end.max(range.end);
            }
            (Self::Unmapped, Self::Mapped(_)) => {}
        }
    }

    pub(crate) fn into_range(self) -> Option<Range<usize>> {
        match self {
            Self::Mapped(range) => Some(range),
            Self::Unselected | Self::Unmapped => None,
        }
    }
}

fn source_range_for_segments(
    segments: &[SourceSegment],
    selection: Range<usize>,
) -> Option<Range<usize>> {
    fn mapped_source_start(segment: &SourceSegment, rendered_start: usize) -> usize {
        if segment.linear {
            segment.source.start + rendered_start.saturating_sub(segment.rendered.start)
        } else {
            segment.source.start
        }
    }

    fn mapped_source_end(segment: &SourceSegment, rendered_end: usize) -> usize {
        if segment.linear {
            segment.source.start
                + rendered_end
                    .min(segment.rendered.end)
                    .saturating_sub(segment.rendered.start)
        } else {
            segment.source.end
        }
    }

    if selection.start >= selection.end {
        return None;
    }

    let mut overlapping = segments.iter().filter(|segment| {
        segment.rendered.start < selection.end && segment.rendered.end > selection.start
    });
    let first = overlapping.next()?;
    if first.rendered.start > selection.start {
        return None;
    }
    let mut rendered_end = first.rendered.end;
    let source_start = mapped_source_start(first, selection.start);
    let mut source_end = mapped_source_end(first, selection.end);
    for segment in overlapping {
        if segment.rendered.start > rendered_end {
            return None;
        }
        rendered_end = rendered_end.max(segment.rendered.end);
        source_end = mapped_source_end(segment, selection.end);
    }
    (rendered_end >= selection.end).then_some(source_start..source_end)
}

#[derive(Default, Clone, Debug)]
pub(crate) struct InlineNode {
    /// The text content.
    pub(crate) text: SharedString,
    /// Images and custom objects are rare, and an `ImageNode` and a
    /// `MarkdownNode` together are twice the size of the rest of the node, so
    /// they are boxed.
    pub(crate) image: Option<Box<ImageNode>>,
    pub(crate) custom: Option<Box<MarkdownNode>>,
    /// Whether the custom object is selected, for a node that has one.
    custom_selection: Option<Arc<Mutex<bool>>>,
    /// The text styles, each tuple contains the range of the text and the style.
    pub(crate) marks: Vec<(Range<usize>, TextMark)>,
    /// Rendered UTF-8 byte spans paired with their exact Markdown source spans.
    pub(crate) source_segments: Vec<SourceSegment>,

    pub(super) state: Arc<Mutex<InlineState>>,
}

impl PartialEq for InlineNode {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.image == other.image
            && self.custom == other.custom
            && self.marks == other.marks
            && self.source_segments == other.source_segments
    }
}

/// Wrap `text` with the Markdown syntax implied by `mark`.
///
/// This mirrors the per-mark formatting in [`Paragraph::to_markdown`] but
/// operates on an already-sliced run, so it can reconstruct the Markdown
/// source for a *partial* text selection. Applied inside-out (innermost markup
/// first) so nested emphasis like `**_x_**` round-trips.
pub(crate) fn wrap_with_mark(text: &str, mark: &TextMark) -> String {
    if text.is_empty() {
        return String::new();
    }

    let mut out = text.to_string();
    if mark.code {
        out = format!("`{}`", out);
    }
    if mark.italic {
        out = format!("*{}*", out);
    }
    if mark.bold {
        out = format!("**{}**", out);
    }
    if mark.strikethrough {
        out = format!("~~{}~~", out);
    }
    if mark.underline {
        // Markdown has no underline syntax, and `__` reads as bold to most
        // parsers, so fall back to the inline HTML `<u>` parses from.
        out = format!("<u>{}</u>", out);
    }
    if mark.highlight.is_some() {
        out = format!("=={}==", out);
    }
    if let Some(link) = &mark.link {
        out = match &link.title {
            Some(title) => format!("[{}]({} \"{}\")", out, link.url, title),
            None => format!("[{}]({})", out, link.url),
        };
    }
    out
}

/// Keep syntax and marks separate until all selected runs and atomic objects
/// have been collected. Wrapping every run independently creates adjacent `*`
/// delimiters that can turn italic formulas into bold ones when pasted.
#[derive(Default)]
struct MarkdownSource {
    pieces: Vec<(String, Vec<TextMark>)>,
}

impl MarkdownSource {
    fn push_str(&mut self, source: &str) {
        self.push_marked(source, &TextMark::default());
    }

    fn push_marked(&mut self, source: &str, mark: &TextMark) {
        if source.is_empty() {
            return;
        }
        // Outer-to-inner order for equally extensive marks. When a mark spans
        // more neighboring pieces, serialize it outside the shorter marks.
        let mut layers = Vec::new();
        if let Some(link) = &mark.link {
            layers.push(TextMark {
                link: Some(link.clone()),
                ..Default::default()
            });
        }
        if let Some(highlight) = mark.highlight {
            layers.push(TextMark {
                highlight: Some(highlight),
                ..Default::default()
            });
        }
        if mark.underline {
            layers.push(TextMark::default().underline());
        }
        if mark.strikethrough {
            layers.push(TextMark::default().strikethrough());
        }
        if mark.bold {
            layers.push(TextMark::default().bold());
        }
        if mark.italic {
            layers.push(TextMark::default().italic());
        }
        if mark.code {
            layers.push(TextMark::default().code());
        }
        self.pieces.push((source.to_string(), layers));
    }

    fn push_text(
        &mut self,
        text: &str,
        marks: &[(Range<usize>, TextMark)],
        selection: Range<usize>,
    ) {
        let start = selection.start.min(text.len());
        let end = selection.end.min(text.len());
        if start >= end {
            return;
        }
        let mut cursor = start;
        for (range, mark) in marks {
            let lo = range.start.max(start);
            let hi = range.end.min(end);
            if lo >= hi {
                continue;
            }
            if cursor < lo {
                self.push_str(&text[cursor..lo]);
            }
            self.push_marked(&text[lo..hi], mark);
            cursor = hi;
        }
        if cursor < end {
            self.push_str(&text[cursor..end]);
        }
    }

    fn push_object(&mut self, node: &InlineNode) {
        let mut mark = TextMark::default();
        for (_, layer) in &node.marks {
            mark.merge(layer.clone());
        }
        self.push_marked(&node.custom.as_ref().unwrap().to_markdown(), &mark);
    }

    fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    fn finish(mut self) -> String {
        fn write(pieces: &mut [(String, Vec<TextMark>)]) -> String {
            let mut out = String::new();
            let mut offset = 0;
            while offset < pieces.len() {
                let Some((mark, count)) = pieces[offset]
                    .1
                    .iter()
                    .map(|mark| {
                        let count = pieces[offset..]
                            .iter()
                            .take_while(|(_, layers)| layers.contains(mark))
                            .count();
                        (mark.clone(), count)
                    })
                    .reduce(|best, candidate| {
                        if candidate.1 > best.1 {
                            candidate
                        } else {
                            best
                        }
                    })
                else {
                    out.push_str(&pieces[offset].0);
                    offset += 1;
                    continue;
                };
                let group = &mut pieces[offset..offset + count];
                for (_, layers) in group.iter_mut() {
                    layers.retain(|layer| layer != &mark);
                }
                let content = write(group);
                out.push_str(&wrap_with_mark(&content, &mark));
                offset += count;
            }
            out
        }
        write(&mut self.pieces)
    }
}

/// How a selection covers one rendered run, so the caller can tell whether it
/// continues into an adjacent inline image.
#[derive(Default)]
struct RunSelection {
    emitted: bool,
    at_start: bool,
    at_end: bool,
}

/// Emit the selected part of one rendered run, preceded by the images the
/// selection has run into. `run` holds the run's children with their offset
/// into the run's concatenated text.
fn emit_run(
    state: &Arc<Mutex<InlineState>>,
    run: &[(usize, &InlineNode)],
    pending_images: &mut Vec<String>,
    out: &mut MarkdownSource,
) -> RunSelection {
    let mut selected = RunSelection::default();
    let Ok(state) = state.lock() else {
        return selected;
    };
    let Some(selection) = &state.selection else {
        return selected;
    };
    if selection.start >= selection.end {
        return selected;
    }

    selected.at_start = selection.start == 0;
    selected.at_end = selection.end >= state.text.len();

    for (start, child) in run {
        let end = start + child.text.len();
        let lo = selection.start.max(*start);
        let hi = selection.end.min(end);
        if lo >= hi {
            continue;
        }

        if !selected.emitted {
            if selected.at_start {
                out.push_str(&pending_images.join(""));
            }
            pending_images.clear();
        }
        selected.emitted = true;

        out.push_text(&child.text, &child.marks, (lo - start)..(hi - start));
    }

    selected
}

/// The Markdown source for an inline image, e.g. `![alt](url "title")`.
fn image_markdown(image: &ImageNode) -> String {
    let alt = image.alt.clone().unwrap_or_default();
    let title = image
        .title
        .clone()
        .map_or(String::new(), |title| format!(" \"{}\"", title));
    format!("![{}]({}{})", alt, image.url, title)
}

/// Reconstructs Markdown for the selected byte range of `text`.
///
/// Wraps each marked part of the selection in the corresponding Markdown syntax
/// (see [`wrap_with_mark`]) and copies unmarked text verbatim. For example,
/// selecting the rendered word in `**bold**` yields `**bold**`.
#[cfg(test)]
pub(crate) fn reconstruct_markdown(
    text: &str,
    marks: &[(Range<usize>, TextMark)],
    selection: Range<usize>,
) -> String {
    let mut source = MarkdownSource::default();
    source.push_text(text, marks, selection);
    source.finish()
}

/// Reconstructs a Markdown table from the selected cells.
///
/// Each cell supplies its selected source. Join cells with pipes (`| a | b |`)
/// and insert a delimiter row with alignment markers after the first row.
/// Returns an empty string if the selection contains no cells.
fn table_selected_source(table: &Table) -> String {
    let cell_source = |cell: &TableCell| cell.children.selected_source().replace('\n', " ");

    let any_selected = table.children.iter().any(|row| {
        row.children
            .iter()
            .any(|cell| !cell_source(cell).trim().is_empty())
    });
    if !any_selected {
        return String::new();
    }

    let mut lines: Vec<String> = Vec::new();
    for (row_ix, row) in table.children.iter().enumerate() {
        let cells: Vec<String> = row
            .children
            .iter()
            .map(|cell| cell_source(cell).trim().to_string())
            .collect();
        lines.push(format!("| {} |", cells.join(" | ")));

        // The Markdown delimiter row carries the column alignments and must
        // follow the header row.
        if row_ix == 0 {
            let aligns: Vec<String> = (0..row.children.len())
                .map(|ix| {
                    match table.column_align(ix) {
                        ColumnumnAlign::Left => ":--",
                        ColumnumnAlign::Center => ":-:",
                        ColumnumnAlign::Right => "--:",
                    }
                    .to_string()
                })
                .collect();
            lines.push(format!("| {} |", aligns.join(" | ")));
        }
    }

    lines.join("\n")
}

/// Reconstructs Markdown for the selected list items. Restores each item's
/// marker (`- ` or `N. `) and any task checkbox (`[x] ` or `[ ] `). Skipped
/// items still count toward the numbering in an ordered list.
///
/// `indent` is the leading whitespace at this level. Add the parent marker's
/// width when recursing so continuations and nested lists line up with the item
/// text.
fn list_selected_source(
    children: &[BlockNode],
    ordered: bool,
    start: Option<u32>,
    indent: &str,
) -> String {
    let mut out = String::new();
    let mut item_ix = 0usize;

    for child in children {
        let BlockNode::ListItem {
            children: item_children,
            checked,
            ..
        } = child
        else {
            continue;
        };

        let marker = if ordered {
            format!("{}. ", ordered_list_ordinal(start, item_ix))
        } else {
            "- ".to_string()
        };
        let checkbox = match checked {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "",
        };
        let child_indent = format!("{}{}", indent, " ".repeat(marker.len()));

        // Split the item into its own content and any nested lists, so the
        // nested lists can be indented under the content.
        let mut content = String::new();
        let mut nested = String::new();
        for sub in item_children {
            if let BlockNode::List {
                children: sub_children,
                ordered: sub_ordered,
                start: sub_start,
                ..
            } = sub
            {
                nested.push_str(&list_selected_source(
                    sub_children,
                    *sub_ordered,
                    *sub_start,
                    &child_indent,
                ));
            } else {
                content.push_str(&sub.text_by_kind(BlockTextKind::SelectedSource));
            }
        }
        let content = content.trim_end_matches('\n');

        if content.is_empty() && nested.is_empty() {
            item_ix += 1;
            continue;
        }

        if content.is_empty() {
            // An item whose only selected content is a nested list.
            out.push_str(indent);
            out.push_str(&marker);
            out.push_str(checkbox.trim_end());
            out.push('\n');
        } else {
            // The first line carries the marker and checkbox; continuation
            // lines are indented to align under the item text.
            let mut lines = content.lines();
            if let Some(first) = lines.next() {
                out.push_str(indent);
                out.push_str(&marker);
                out.push_str(checkbox);
                out.push_str(first);
                out.push('\n');
            }
            for line in lines {
                out.push_str(&child_indent);
                out.push_str(line);
                out.push('\n');
            }
        }
        out.push_str(&nested);
        item_ix += 1;
    }

    out
}

impl InlineNode {
    pub(crate) fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            image: None,
            custom: None,
            custom_selection: None,
            marks: vec![],
            source_segments: vec![],
            state: Arc::new(Mutex::new(InlineState::default())),
        }
    }

    pub(crate) fn custom(node: MarkdownNode) -> Self {
        let mut this = Self::new(node.as_text().to_string());
        this.custom = Some(Box::new(node));
        this.custom_selection = Some(Arc::default());
        this
    }

    pub(crate) fn image(image: impl Into<Box<ImageNode>>) -> Self {
        let mut this = Self::new("");
        this.image = Some(image.into());
        this
    }

    /// Whether the custom object of the node is selected.
    fn custom_is_selected(&self) -> bool {
        self.custom_selection
            .as_ref()
            .is_some_and(|selected| selected.lock().is_ok_and(|selected| *selected))
    }

    pub(crate) fn marks(mut self, marks: Vec<(Range<usize>, TextMark)>) -> Self {
        self.marks = marks;
        self.marks.shrink_to_fit();
        self
    }

    pub(crate) fn source_segments(mut self, source_segments: Vec<SourceSegment>) -> Self {
        self.source_segments = source_segments;
        self.source_segments.shrink_to_fit();
        self
    }

    fn selected_source_range(&self, selection: Range<usize>) -> Option<Range<usize>> {
        source_range_for_segments(&self.source_segments, selection)
    }
}

/// The paragraph element, contains multiple text nodes.
///
/// Unlike other Element, this is cloneable, because it is used in the Node AST.
/// We are keep the selection state inside this AST Nodes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Paragraph {
    pub(super) span: Option<Span>,
    pub(super) children: Vec<InlineNode>,
    /// Link reference URLs by identifier.
    pub(super) link_refs: HashMap<SharedString, SharedString>,

    pub(crate) state: Arc<Mutex<InlineState>>,
    /// Cached [`ParagraphRender`] for text-only paragraphs.
    pub(super) render_cache: ParagraphRenderCache,
}

/// Render cache for one style. `Debug` and equality comparisons ignore it.
///
/// The view clones a shared block before changing it, for example when it
/// updates the last block of a finished document. The clone can reuse the cache
/// because it has the same children. Any change to the children calls
/// `invalidate_render_cache`.
///
/// Views that share a block but use different styles rebuild the cache on a
/// style change.
#[derive(Default)]
pub(super) struct ParagraphRenderCache(Mutex<Option<Arc<ParagraphRender>>>);

impl Clone for ParagraphRenderCache {
    fn clone(&self) -> Self {
        let cached = self.0.lock().ok().and_then(|cache| cache.clone());
        Self(Mutex::new(cached))
    }
}

impl std::fmt::Debug for ParagraphRenderCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ParagraphRenderCache")
    }
}

/// Text, highlights, and links for a text-only paragraph.
///
/// Only the children and style affect this data. Rebuilding it on every scroll
/// frame took about 8% of the frame time to concatenate the text into a new
/// `SharedString` and call `combine_highlights` once per child.
///
/// Apply streamed fades separately because they change every frame. Resolve
/// reference links separately too. Their definitions can arrive later in the
/// document.
struct ParagraphRender {
    style: Arc<TextViewStyle>,
    mono_font: SharedString,
    mono_features: FontFeatures,
    text: SharedString,
    highlights: Vec<(Range<usize>, InlineHighlight)>,
    /// Links as written, before reference resolution.
    links: Vec<(Range<usize>, LinkMark)>,
}

impl PartialEq for Paragraph {
    fn eq(&self, other: &Self) -> bool {
        self.span == other.span
            && self.children == other.children
            && self.link_refs == other.link_refs
    }
}

impl Paragraph {
    pub(crate) fn new(text: String) -> Self {
        Self {
            span: None,
            children: vec![InlineNode::new(&text)],
            link_refs: HashMap::new(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: ParagraphRenderCache::default(),
        }
    }

    /// The text, highlights, and (unresolved) links of a text-only paragraph,
    /// from the cache when the style has not changed since they were built.
    fn plain_render(
        &self,
        node_cx: &NodeContext,
        cx: &App,
    ) -> (
        SharedString,
        Vec<(Range<usize>, InlineHighlight)>,
        Vec<(Range<usize>, LinkMark)>,
    ) {
        let typography = &cx.theme().tokens.typography;
        let mono_font = typography.mono.clone();
        let mono_features = typography.mono_features.clone();
        if let Ok(cache) = self.render_cache.0.lock()
            && let Some(cached) = cache.as_ref()
            && (Arc::ptr_eq(&cached.style, &node_cx.style) || *cached.style == *node_cx.style)
            && cached.mono_font == mono_font
            && cached.mono_features == mono_features
        {
            return (
                cached.text.clone(),
                cached.highlights.clone(),
                cached.links.clone(),
            );
        }

        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut offset = 0;
        for inline_node in &self.children {
            let text_len = inline_node.text.len();
            text.push_str(&inline_node.text);
            let mut node_highlights = vec![];
            for (range, style) in &inline_node.marks {
                let inner_range = (offset + range.start)..(offset + range.end);
                let mut highlight = mark_highlight(style, node_cx, cx);
                if let Some(link_mark) = style.link.clone() {
                    highlight.style.color = Some(node_cx.style.link());
                    highlight.style.underline = Some(gpui::UnderlineStyle {
                        thickness: gpui::px(1.),
                        ..Default::default()
                    });
                    links.push((inner_range.clone(), link_mark));
                }
                node_highlights.push((inner_range, highlight));
            }
            append_highlights(&mut highlights, node_highlights);
            offset += text_len;
        }
        let text = SharedString::from(text);
        if let Ok(mut cache) = self.render_cache.0.lock() {
            *cache = Some(Arc::new(ParagraphRender {
                style: node_cx.style.clone(),
                mono_font,
                mono_features,
                text: text.clone(),
                highlights: highlights.clone(),
                links: links.clone(),
            }));
        }
        (text, highlights, links)
    }

    pub(super) fn selected_text(&self) -> String {
        let mut text = String::new();

        for c in self.children.iter() {
            let Ok(state) = c.state.lock() else {
                continue;
            };
            if let Some(selection) = &state.selection {
                text.push_str(&state.text[selection.start..selection.end]);
            }
            if let Some(custom) = &c.custom
                && c.custom_is_selected()
            {
                text.push_str(custom.as_text());
            }
            if let Some(image) = &c.image
                && let Ok(state) = image.label_state.lock()
                && let Some(selection) = &state.selection
            {
                text.push_str(&state.text[selection.start..selection.end]);
            }
        }

        if let Ok(state) = self.state.lock()
            && let Some(selection) = &state.selection
        {
            text.push_str(&state.text[selection.start..selection.end]);
        }

        text
    }

    /// Map the current rendered selection to its exact Markdown source range.
    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let mut selected = SourceRangeSelection::Unselected;
        let mut run: Vec<(usize, &InlineNode)> = Vec::new();
        let mut offset = 0;
        let mut pending_images: Vec<Option<Span>> = Vec::new();
        let mut enters_image = true;

        let include_run = |state: &Arc<Mutex<InlineState>>,
                           run: &[(usize, &InlineNode)]|
         -> (SourceRangeSelection, RunSelection) {
            let Ok(state) = state.lock() else {
                return (SourceRangeSelection::Unmapped, RunSelection::default());
            };
            let Some(selection) = state.selection else {
                return (SourceRangeSelection::Unselected, RunSelection::default());
            };
            if selection.start >= selection.end {
                return (SourceRangeSelection::Unselected, RunSelection::default());
            }

            let mut run_selection = RunSelection {
                at_start: selection.start == 0,
                at_end: selection.end >= state.text.len(),
                ..Default::default()
            };
            let mut mapped = SourceRangeSelection::Unselected;
            let mut rendered_end = selection.start;
            for (start, child) in run {
                let end = start + child.text.len();
                let lo = selection.start.max(*start);
                let hi = selection.end.min(end);
                if lo >= hi {
                    continue;
                }
                run_selection.emitted = true;
                if lo > rendered_end {
                    return (SourceRangeSelection::Unmapped, run_selection);
                }
                let Some(range) = child.selected_source_range((lo - start)..(hi - start)) else {
                    return (SourceRangeSelection::Unmapped, run_selection);
                };
                mapped.merge(SourceRangeSelection::Mapped(range));
                rendered_end = rendered_end.max(hi);
            }
            if rendered_end < selection.end {
                (SourceRangeSelection::Unmapped, run_selection)
            } else {
                (mapped, run_selection)
            }
        };

        let merge_images = |selected: &mut SourceRangeSelection, images: &mut Vec<Option<Span>>| {
            for span in images.drain(..) {
                selected.merge(
                    span.map(|span| SourceRangeSelection::Mapped(span.start..span.end))
                        .unwrap_or(SourceRangeSelection::Unmapped),
                );
            }
        };

        for child in &self.children {
            if child.custom.is_some() {
                let (run_range, run_selection) = include_run(&child.state, &run);
                if run_selection.emitted && run_selection.at_start {
                    merge_images(&mut selected, &mut pending_images);
                }
                selected.merge(run_range);

                match child.custom_selection.as_deref().map(Mutex::lock) {
                    Some(Ok(value)) if *value => {
                        if run.is_empty() || (run_selection.emitted && run_selection.at_end) {
                            merge_images(&mut selected, &mut pending_images);
                        }
                        selected.merge(
                            child
                                .custom
                                .as_ref()
                                .and_then(|custom| custom.source_range())
                                .map(SourceRangeSelection::Mapped)
                                .unwrap_or(SourceRangeSelection::Unmapped),
                        );
                        enters_image = true;
                    }
                    Some(Ok(_)) | None => enters_image = false,
                    Some(Err(_)) => {
                        selected.merge(SourceRangeSelection::Unmapped);
                        enters_image = false;
                    }
                }
                pending_images.clear();
                run.clear();
                offset = 0;
                continue;
            }
            if let Some(image) = &child.image {
                let run_before = !run.is_empty();
                let (run_range, run_selection) = include_run(&child.state, &run);
                if run_selection.emitted && run_selection.at_start {
                    merge_images(&mut selected, &mut pending_images);
                }
                selected.merge(run_range);
                if run_before {
                    enters_image = run_selection.emitted && run_selection.at_end;
                }
                if image.label_is_selected() {
                    pending_images.push(image.span);
                    merge_images(&mut selected, &mut pending_images);
                    enters_image = true;
                } else if enters_image {
                    pending_images.push(image.span);
                } else {
                    pending_images.clear();
                }
                run.clear();
                offset = 0;
                continue;
            }
            run.push((offset, child));
            offset += child.text.len();
        }

        let (trailing_range, trailing) = include_run(&self.state, &run);
        if trailing.emitted && trailing.at_start {
            merge_images(&mut selected, &mut pending_images);
        }
        selected.merge(trailing_range);
        if !trailing.emitted
            && enters_image
            && !matches!(selected, SourceRangeSelection::Unselected)
        {
            merge_images(&mut selected, &mut pending_images);
        }
        selected
    }

    /// Reconstructs Markdown for the current selection.
    ///
    /// Follows [`selected_text`](Self::selected_text) but uses each inline
    /// node's `marks` to restore the markup (see [`reconstruct_markdown`]).
    ///
    /// Selection offsets are relative to `InlineState.text`.
    /// [`Paragraph::render`] groups children into runs. It stores the run
    /// before each image in the image child's state and the final run in
    /// `self.state`. Walk the same runs here to map each selected byte back to
    /// the right child. Different runs can have identical offsets.
    ///
    /// An image has no selection of its own. Include it if the selection
    /// reaches both the end of the preceding run and the start of the following
    /// one. A missing run at either end of the paragraph counts as selected.
    pub(super) fn selected_source(&self) -> String {
        let mut source = MarkdownSource::default();
        let mut pending_images: Vec<String> = Vec::new();
        let mut run: Vec<(usize, &InlineNode)> = Vec::new();
        let mut offset = 0;
        let mut enters_image = true;

        for child in self.children.iter() {
            if child.custom.is_some() {
                let selected = emit_run(&child.state, &run, &mut pending_images, &mut source);
                let object_selected = child.custom_is_selected();
                if object_selected {
                    if run.is_empty() || (selected.emitted && selected.at_end) {
                        source.push_str(&pending_images.join(""));
                    }
                    source.push_object(child);
                }
                pending_images.clear();
                enters_image = object_selected;
                run.clear();
                offset = 0;
                continue;
            }
            let Some(image) = &child.image else {
                run.push((offset, child));
                offset += child.text.len();
                continue;
            };

            // The run before an image is stored in that image's own state.
            let run_before = !run.is_empty();
            let selected = emit_run(&child.state, &run, &mut pending_images, &mut source);
            if run_before {
                enters_image = selected.emitted && selected.at_end;
            }
            if image.label_is_selected() {
                source.push_str(&std::mem::take(&mut pending_images).join(""));
                source.push_str(&image_markdown(image));
                enters_image = true;
            } else if enters_image {
                pending_images.push(image_markdown(image));
            } else {
                pending_images.clear();
            }

            run.clear();
            offset = 0;
        }

        let trailing = emit_run(&self.state, &run, &mut pending_images, &mut source);
        // Trailing images have no run after them to flush them.
        if !trailing.emitted && enters_image && !source.is_empty() {
            source.push_str(&pending_images.join(""));
        }

        source.finish()
    }

    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for node in self.children.iter() {
            text.push_str(&node.text);
        }
        text
    }

    /// Synchronously clear the selection stored in every inline state.
    ///
    /// Mirrors the [`selected_text`](Self::selected_text) traversal.
    pub(super) fn has_selection(&self) -> bool {
        self.children.iter().any(|c| {
            c.state.lock().is_ok_and(|state| state.selection.is_some())
                || c.custom_is_selected()
                || c.image
                    .as_ref()
                    .is_some_and(|image| image.label_is_selected())
        }) || self
            .state
            .lock()
            .is_ok_and(|state| state.selection.is_some())
    }

    pub(super) fn clear_selection(&self) {
        for c in self.children.iter() {
            if let Some(Ok(mut selected)) = c.custom_selection.as_deref().map(Mutex::lock) {
                *selected = false;
            }
            if let Ok(mut state) = c.state.lock() {
                state.selection = None;
            }
            if let Some(image) = &c.image
                && let Ok(mut state) = image.label_state.lock()
            {
                state.selection = None;
            }
        }

        if let Ok(mut state) = self.state.lock() {
            state.selection = None;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Table {
    pub(crate) children: Vec<TableRow>,
    pub(crate) column_aligns: Vec<ColumnumnAlign>,
    pub(crate) span: Option<Span>,
    /// Cached [`TableData`] for `table_actions`. See
    /// [`Table::cached_table_data`].
    pub(crate) table_data_cache: TableDataCache,
    pub(crate) column_widths_cache: TableColumnWidthsCache,
    /// The text ends in a row that starts with a pipe but still lacks a cell or
    /// the closing pipe.
    pub(crate) last_row_open: bool,
}

/// Table cache. `Debug` and equality comparisons ignore it.
///
/// The view clones a shared block before changing it. The clone can reuse the
/// cache because only the selection can change after parsing and [`TableData`]
/// ignores it.
#[derive(Default)]
pub(crate) struct TableDataCache(Mutex<Option<Arc<TableData>>>);

impl Clone for TableDataCache {
    fn clone(&self) -> Self {
        let cached = self.0.lock().ok().and_then(|cache| cache.clone());
        Self(Mutex::new(cached))
    }
}

impl PartialEq for TableDataCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for TableDataCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TableDataCache")
    }
}

/// Like `TableDataCache`, derived widths survive clones of an unchanged
/// parsed table. A newly parsed table starts with an empty cache. A shared
/// table has one cache, keyed on the style, so views that draw it under
/// different styles rebuild it.
#[derive(Default)]
pub(crate) struct TableColumnWidthsCache(Mutex<Option<Arc<TableColumnWidths>>>);

impl Clone for TableColumnWidthsCache {
    fn clone(&self) -> Self {
        let cached = self.0.lock().ok().and_then(|cache| cache.clone());
        Self(Mutex::new(cached))
    }
}

impl PartialEq for TableColumnWidthsCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for TableColumnWidthsCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TableColumnWidthsCache")
    }
}

struct TableColumnWidths {
    text_system: Weak<gpui::WindowTextSystem>,
    text_style: gpui::TextStyle,
    rem_size: Pixels,
    mono_family: SharedString,
    mono_features: FontFeatures,
    inline_code: HighlightStyle,
    /// The rows measured, all but an open last row while text streams in.
    rows: usize,
    /// Maxima from ordinary text only. Custom cells may shrink after an update.
    widths: Vec<f32>,
    custom_cells: Vec<(usize, usize)>,
}

/// Plain snapshot of a rendered Markdown table, passed to the
/// [`crate::text::TextView::table_actions`] hook.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableData {
    /// First table row (header cells) as plain text.
    pub headers: Vec<String>,
    /// Rows after the header as plain text cells. May be ragged while
    /// a table is still streaming in.
    pub rows: Vec<Vec<String>>,
    /// The table serialized back to GFM pipe-table Markdown, alignments kept.
    pub markdown: String,
    /// Byte range of the table in the Markdown source, for callers that need
    /// to map the table back to the document.
    ///
    /// You don't need the span to distinguish element ids. Each table wraps its
    /// actions row in an element with its own id, so plain ids like `"copy"`
    /// are already scoped to that table.
    pub span: Option<Range<usize>>,
}

impl Table {
    pub(crate) fn column_align(&self, index: usize) -> ColumnumnAlign {
        self.column_aligns.get(index).copied().unwrap_or_default()
    }

    /// Serialize the table back to GFM pipe-table Markdown (`| a | b |`),
    /// preserving column alignments. Cell newlines collapse to spaces and
    /// `|` is escaped so rows stay intact.
    ///
    /// Mirrors [`table_selected_source`], which does the same for the selected
    /// cells only.
    pub(crate) fn to_markdown(&self) -> String {
        let mut lines: Vec<String> = Vec::with_capacity(self.children.len() + 1);

        for (row_ix, row) in self.children.iter().enumerate() {
            let cells: Vec<String> = row
                .children
                .iter()
                .map(|cell| {
                    cell.children
                        .to_markdown()
                        .trim()
                        .replace('\n', " ")
                        .replace('|', "\\|")
                })
                .collect();
            lines.push(format!("| {} |", cells.join(" | ")));

            // The Markdown delimiter row carries the column alignments and must
            // follow the header row.
            if row_ix == 0 {
                let aligns: Vec<String> = (0..row.children.len())
                    .map(|ix| {
                        match self.column_align(ix) {
                            ColumnumnAlign::Left => ":--",
                            ColumnumnAlign::Center => ":-:",
                            ColumnumnAlign::Right => "--:",
                        }
                        .to_string()
                    })
                    .collect();
                lines.push(format!("| {} |", aligns.join(" | ")));
            }
        }

        lines.join("\n")
    }

    /// Returns the rows to display. While streaming, wait for the last row to
    /// finish. Otherwise each word could widen a column and force every row to
    /// wrap again.
    fn shown_rows(&self, streaming: bool) -> &[TableRow] {
        match self.children.split_last() {
            Some((_, rows)) if streaming && self.last_row_open => rows,
            _ => &self.children,
        }
    }

    /// Snapshot of this table for the [`crate::text::TextView::table_actions`]
    /// hook.
    pub(crate) fn table_data(&self) -> TableData {
        let row_text = |row: &TableRow| {
            row.children
                .iter()
                .map(|cell| cell.children.text().trim().to_string())
                .collect::<Vec<_>>()
        };

        TableData {
            headers: self.children.first().map(row_text).unwrap_or_default(),
            rows: self.children.iter().skip(1).map(row_text).collect(),
            markdown: self.to_markdown(),
            span: self.span.map(|span| span.start..span.end),
        }
    }

    /// Caches [`Self::table_data`] on first render to avoid serializing each
    /// cell and the whole table to Markdown on every frame during scrolling or
    /// streaming. Reparsing creates a new table.
    fn cached_table_data(&self) -> Arc<TableData> {
        if let Ok(cache) = self.table_data_cache.0.lock()
            && let Some(cached) = cache.as_ref()
        {
            return cached.clone();
        }

        let data = Arc::new(self.table_data());
        if let Ok(mut cache) = self.table_data_cache.0.lock() {
            *cache = Some(data.clone());
        }
        data
    }
}

#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub(crate) enum ColumnumnAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl From<mdast::AlignKind> for ColumnumnAlign {
    fn from(value: mdast::AlignKind) -> Self {
        match value {
            mdast::AlignKind::None => ColumnumnAlign::Left,
            mdast::AlignKind::Left => ColumnumnAlign::Left,
            mdast::AlignKind::Center => ColumnumnAlign::Center,
            mdast::AlignKind::Right => ColumnumnAlign::Right,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TableRow {
    pub children: Vec<TableCell>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TableCell {
    pub children: Paragraph,
    pub width: Option<DefiniteLength>,
}

impl Paragraph {
    pub(crate) fn take(&mut self) -> Paragraph {
        std::mem::replace(
            self,
            Paragraph {
                span: None,
                children: vec![],
                link_refs: Default::default(),
                state: Arc::new(Mutex::new(InlineState::default())),
                render_cache: ParagraphRenderCache::default(),
            },
        )
    }

    pub(crate) fn is_image(&self) -> bool {
        false
    }

    pub(crate) fn set_span(&mut self, span: Span) {
        self.span = Some(span);
    }

    pub(crate) fn push_str(&mut self, text: &str) {
        self.children.push(
            InlineNode::new(text.to_string()).marks(vec![(0..text.len(), TextMark::default())]),
        );
        self.invalidate_render_cache();
    }

    pub(crate) fn push(&mut self, text: InlineNode) {
        self.children.push(text);
        self.invalidate_render_cache();
    }

    /// Gives each link in the children from `first` on its whole text.
    pub(crate) fn set_link_text(&mut self, first: usize) {
        let children = self.children.get_mut(first..).unwrap_or_default();
        let text = children
            .iter()
            .map(|child| child.text.as_ref())
            .collect::<String>();
        let text = SharedString::from(text);
        for (_, mark) in children.iter_mut().flat_map(|child| &mut child.marks) {
            if let Some(link) = &mut mark.link
                && link.text.is_empty()
            {
                link.text = text.clone();
            }
        }
    }

    pub(crate) fn push_image(&mut self, image: ImageNode) {
        self.children.push(InlineNode::image(image));
        self.invalidate_render_cache();
    }

    /// The children changed, so what was derived from them is stale.
    fn invalidate_render_cache(&mut self) {
        self.render_cache = ParagraphRenderCache::default();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.children.is_empty()
            || self
                .children
                .iter()
                .all(|node| node.text.is_empty() && node.image.is_none())
    }

    /// Return length of children text.
    pub(crate) fn text_len(&self) -> usize {
        self.children
            .iter()
            .map(|node| node.text.len())
            .sum::<usize>()
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.children.extend(other.children);
        self.invalidate_render_cache();
    }
}

#[derive(Debug, Clone)]
pub struct CodeBlock {
    lang: Option<SharedString>,
    state: Arc<Mutex<InlineState>>,
    /// Whether text appended to the document can no longer change the code.
    complete: bool,
    highlight_cache: Arc<Mutex<Option<CachedCodeBlockHighlights>>>,
    /// The first lines of the code, when a view shows only those.
    capped: Arc<Mutex<Option<CappedCode>>>,
    /// Rendered UTF-8 byte spans of the code paired with their exact Markdown
    /// source spans.
    pub(crate) source_segments: Vec<SourceSegment>,
    pub span: Option<Span>,
}

/// Number of extra lines to highlight below the visible part of a code block.
/// The highlighter may need the end of a string or comment to color the visible
/// lines correctly.
const CAPPED_HIGHLIGHT_MARGIN_LINES: usize = 20;

/// The visible prefix of a code block.
struct CappedCode {
    lines: usize,
    /// The code the lines were taken from.
    code: SharedString,
    /// The length of the lines.
    len: usize,
    state: Arc<Mutex<InlineState>>,
    /// The [`CodeBlockHighlights::id`] for the full block and the highlights
    /// for just the visible lines.
    highlights: Option<(u64, CodeBlockHighlights)>,
    /// The visible lines and the extra lines used for highlighting.
    highlighted: CodeBlock,
}

impl std::fmt::Debug for CappedCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CappedCode")
            .field("lines", &self.lines)
            .finish_non_exhaustive()
    }
}

struct CachedCodeBlockHighlights {
    highlighter: Arc<CodeBlockHighlighterFn>,
    /// The [`HIGHLIGHTS_GENERATION`] the highlights were asked for at.
    generation: u64,
    styles: CodeBlockHighlights,
}

/// Moves when [`refresh_code_block_highlights`] has every code block ask its
/// highlighter again.
static HIGHLIGHTS_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Has every code block ask its highlighter again, and repaints the windows.
/// Call it when a highlighter's highlights changed although it's the same
/// highlighter, such as one that can now highlight a language it couldn't.
pub fn refresh_code_block_highlights(cx: &mut App) {
    HIGHLIGHTS_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    cx.refresh_windows();
}

/// The syntax highlights of a [`CodeBlock`], byte ranges of
/// [`CodeBlock::code`] in order with their styles.
///
/// Clones share the ranges. A highlighter can retain the ranges and extend them
/// as the block streams in. The block can render them every frame without
/// copying them.
///
/// Each call to [`Self::new`] or [`Self::shared`] creates a distinct value even
/// when the ranges are shared. Return a new value after changing ranges in
/// place.
#[derive(Clone)]
pub struct CodeBlockHighlights {
    id: u64,
    ranges: Arc<Vec<(Range<usize>, HighlightStyle)>>,
    /// Completes when newer highlights can be had, for highlights a
    /// highlighter is still working on. Taken by the first block that shows
    /// them.
    ready: Option<Arc<Mutex<Option<HighlightsReady>>>>,
}

type HighlightsReady = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

impl std::fmt::Debug for CodeBlockHighlights {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeBlockHighlights")
            .field("id", &self.id)
            .field("ranges", &self.ranges)
            .field("pending", &self.is_pending())
            .finish()
    }
}

impl CodeBlockHighlights {
    /// Highlights made of `ranges`.
    pub fn new(ranges: Vec<(Range<usize>, HighlightStyle)>) -> Self {
        Self::shared(Arc::new(ranges))
    }

    /// Highlights that share `ranges` with the highlighter that made them.
    ///
    /// The highlighter can change them later through [`Arc::make_mut`]. The
    /// highlights of a code block are dropped with the block, so the ranges
    /// are usually its alone again by the time the block has grown.
    pub fn shared(ranges: Arc<Vec<(Range<usize>, HighlightStyle)>>) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            ranges,
            ready: None,
        }
    }

    /// Marks these highlights as what a highlighter has while it works on
    /// newer ones in the background, and `ready` completes when they can be
    /// had. A code block shows these meanwhile, then asks its highlighter
    /// again and repaints. A highlighter that hands these out must not
    /// block, and should cover the part of the code it has highlighted.
    pub fn pending_until(
        mut self,
        ready: impl std::future::Future<Output = ()> + Send + 'static,
    ) -> Self {
        self.ready = Some(Arc::new(Mutex::new(Some(Box::pin(ready)))));
        self
    }

    /// Whether a highlighter is still working on newer highlights. See
    /// [`Self::pending_until`].
    pub fn is_pending(&self) -> bool {
        self.ready.is_some()
    }

    /// The future that completes when newer highlights can be had, unless
    /// another block took it.
    fn take_ready(&self) -> Option<HighlightsReady> {
        self.ready.as_ref()?.lock().ok()?.take()
    }

    /// Identifies these highlights among all others, for as long as the
    /// process runs.
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// The highlights without the ranges that do not fit `len` bytes of code.
    fn within(self, len: usize) -> Self {
        let fits = |(range, _): &&(Range<usize>, HighlightStyle)| {
            range.start <= range.end && range.end <= len
        };
        if self.ranges.iter().all(|range| fits(&range)) {
            return self;
        }
        Self {
            ready: self.ready.clone(),
            ..Self::new(self.ranges.iter().filter(fits).cloned().collect())
        }
    }
}

impl Default for CodeBlockHighlights {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl std::ops::Deref for CodeBlockHighlights {
    type Target = [(Range<usize>, HighlightStyle)];

    fn deref(&self) -> &Self::Target {
        &self.ranges
    }
}

impl From<Vec<(Range<usize>, HighlightStyle)>> for CodeBlockHighlights {
    fn from(ranges: Vec<(Range<usize>, HighlightStyle)>) -> Self {
        Self::new(ranges)
    }
}

impl std::fmt::Debug for CachedCodeBlockHighlights {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedCodeBlockHighlights")
            .field("styles", &self.styles)
            .finish_non_exhaustive()
    }
}

impl PartialEq for CodeBlock {
    fn eq(&self, other: &Self) -> bool {
        self.lang == other.lang
            && self.code() == other.code()
            && self.span == other.span
            && self.complete == other.complete
    }
}

impl CodeBlock {
    /// Get the language of the code block.
    pub fn lang(&self) -> Option<SharedString> {
        self.lang.clone()
    }

    /// Get the code content of the code block.
    pub fn code(&self) -> SharedString {
        self.state
            .lock()
            .map(|state| state.text.clone())
            .unwrap_or_default()
    }

    /// Whether text appended to the document can no longer change the code,
    /// because its fence closed, something follows it, or the document was
    /// marked finished. A highlighter can highlight a complete block once
    /// more, from scratch, where it highlighted it bit by bit as it streamed
    /// in.
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// Builds a complete code block that is not tied to a parsed document.
    ///
    /// [`crate::TextView::code_block_highlighter`] hands a `&CodeBlock` to the
    /// highlighter it is given, so anyone writing one needs a way to build a
    /// block to exercise it against.
    pub fn from_code(code: impl Into<SharedString>, lang: Option<impl Into<SharedString>>) -> Self {
        Self::new(code.into(), lang.map(Into::into), None::<Span>).complete(true)
    }

    /// Sets whether the code is complete. See [`Self::is_complete`].
    pub(crate) fn complete(mut self, complete: bool) -> Self {
        self.complete = complete;
        self
    }

    /// Marks the code complete, as the document was marked finished.
    pub(crate) fn mark_complete(&mut self) {
        if self.complete {
            return;
        }
        self.complete = true;
        // Shared with the clones of this block, which aren't complete.
        self.highlight_cache = Arc::new(Mutex::new(None));
        self.capped = Arc::new(Mutex::new(None));
    }

    pub(crate) fn new(
        code: SharedString,
        lang: Option<SharedString>,
        span: Option<impl Into<Span>>,
    ) -> Self {
        let state = Arc::new(Mutex::new(InlineState::default()));
        if let Ok(mut state) = state.lock() {
            state.set_text(code);
        }

        Self {
            lang,
            state,
            complete: false,
            highlight_cache: Arc::new(Mutex::new(None)),
            capped: Arc::new(Mutex::new(None)),
            source_segments: vec![],
            span: span.map(|s| s.into()),
        }
    }

    pub(crate) fn source_segments(mut self, source_segments: Vec<SourceSegment>) -> Self {
        self.source_segments = source_segments;
        self
    }

    #[cfg(test)]
    pub(crate) fn set_selection(&self, selection: Range<usize>) {
        if let Ok(mut state) = self.state.lock() {
            state.selection = Some(selection.into());
        }
    }

    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let Ok(state) = self.state.lock() else {
            return SourceRangeSelection::Unmapped;
        };
        let Some(selection) = state.selection else {
            return SourceRangeSelection::Unselected;
        };
        if selection.start >= selection.end {
            return SourceRangeSelection::Unselected;
        }
        let end = self.copied_end(&state.text, selection.end);
        source_range_for_segments(&self.source_segments, selection.start..end)
            .map(SourceRangeSelection::Mapped)
            .unwrap_or(SourceRangeSelection::Unmapped)
    }

    /// The highlights `highlighter` gives the code, kept for the next frame.
    fn highlighted_styles(&self, highlighter: &Arc<CodeBlockHighlighterFn>) -> CodeBlockHighlights {
        let generation = HIGHLIGHTS_GENERATION.load(std::sync::atomic::Ordering::Acquire);
        if let Ok(cache) = self.highlight_cache.lock()
            && let Some(cache) = cache.as_ref()
            && Arc::ptr_eq(&cache.highlighter, highlighter)
            && cache.generation == generation
        {
            return cache.styles.clone();
        }

        let styles = highlighter(self).within(self.code().len());
        if let Ok(mut cache) = self.highlight_cache.lock() {
            *cache = Some(CachedCodeBlockHighlights {
                highlighter: highlighter.clone(),
                generation,
                styles: styles.clone(),
            });
        }
        styles
    }

    /// For `styles` the highlighter is still working on, kept until it says
    /// newer ones can be had, drops them then and has the view of `window`
    /// that showed them repaint and ask again.
    fn ask_again_when_ready(&self, styles: &CodeBlockHighlights, window: &Window, cx: &mut App) {
        if let Some(ready) = styles.take_ready() {
            let cache = Arc::downgrade(&self.highlight_cache);
            let id = styles.id();
            let view = window.current_view();
            window
                .spawn(cx, async move |cx| {
                    ready.await;
                    let Some(cache) = cache.upgrade() else {
                        return;
                    };
                    if let Ok(mut cache) = cache.lock()
                        && cache.as_ref().is_some_and(|cache| cache.styles.id() == id)
                    {
                        *cache = None;
                    }
                    _ = cx.update(|_, cx| cx.notify(view));
                })
                .detach();
        }
    }

    /// The state and length of the first `lines` lines of the code, when the
    /// code is longer, kept for the next frame.
    fn capped_state(&self, lines: usize) -> Option<(Arc<Mutex<InlineState>>, usize)> {
        let code = self.code();
        let mut capped = self.capped.lock().ok()?;
        let Some(end) = code
            .match_indices('\n')
            .nth(lines.saturating_sub(1))
            .map(|(ix, _)| ix)
            .filter(|ix| ix + 1 < code.len())
        else {
            // Shown whole: a selection copies what it covers.
            *capped = None;
            return None;
        };
        if let Some(capped) = capped.as_ref()
            && capped.lines == lines
            && capped.code == code
        {
            return Some((capped.state.clone(), end));
        }
        let state = Arc::new(Mutex::new(InlineState::default()));
        if let Ok(mut state) = state.lock() {
            state.set_text(code[..end].to_string().into());
        }
        let highlighted_end = code
            .match_indices('\n')
            .nth(lines + CAPPED_HIGHLIGHT_MARGIN_LINES - 1)
            .map_or(code.len(), |(ix, _)| ix + 1);
        let highlighted = Self::new(
            code[..highlighted_end].to_string().into(),
            self.lang.clone(),
            None::<Span>,
        )
        .complete(self.complete || highlighted_end < code.len());
        *capped = Some(CappedCode {
            lines,
            code,
            len: end,
            state: state.clone(),
            highlights: None,
            highlighted,
        });
        Some((state, end))
    }

    /// The code highlighted for the first lines a view shows. See
    /// [`CappedCode::highlighted`].
    fn capped_highlighted(&self) -> Option<CodeBlock> {
        let capped = self.capped.lock().ok()?;
        capped.as_ref().map(|capped| capped.highlighted.clone())
    }

    /// `highlights` of the whole code cut to its first `len` bytes, kept
    /// for the next frame.
    fn capped_highlights(
        &self,
        highlights: CodeBlockHighlights,
        len: usize,
    ) -> CodeBlockHighlights {
        let Ok(mut capped) = self.capped.lock() else {
            return highlights;
        };
        let Some(capped) = capped.as_mut() else {
            return highlights;
        };
        if let Some((id, cut)) = &capped.highlights
            && *id == highlights.id()
        {
            return cut.clone();
        }
        let cut = CodeBlockHighlights::new(
            highlights
                .iter()
                .filter(|(range, _)| range.start < len)
                .map(|(range, style)| (range.start..range.end.min(len), *style))
                .collect(),
        );
        capped.highlights = Some((highlights.id(), cut.clone()));
        cut
    }

    /// The styles the code renders with this frame, which are the highlights
    /// as they are kept unless streamed text is fading in.
    fn inline_styles(
        &self,
        node_cx: &NodeContext,
        leaf_key: Option<TextLeafKey>,
        capped_len: Option<usize>,
        window: &Window,
        cx: &mut App,
    ) -> InlineStyles {
        // Code past the lines shown, and the few after them, is not
        // highlighted.
        let highlighted = capped_len.and_then(|_| self.capped_highlighted());
        let mut highlights = node_cx
            .code_block_highlighter
            .as_ref()
            .map(|highlighter| {
                let block = highlighted.as_ref().unwrap_or(self);
                let styles = block.highlighted_styles(highlighter);
                block.ask_again_when_ready(&styles, window, cx);
                styles
            })
            .unwrap_or_default();
        let mut fades = node_cx.stream_fades(leaf_key);
        let cut_fades;
        if let Some(len) = capped_len {
            highlights = self.capped_highlights(highlights, len);
            cut_fades = slice_fades(fades, 0, len);
            fades = &cut_fades;
        }
        if fades.is_empty() {
            return InlineStyles::Code(highlights);
        }
        InlineStyles::from(fade_highlights(
            highlights
                .iter()
                .map(|(range, style)| (range.clone(), InlineHighlight::from(*style)))
                .collect(),
            fades,
        ))
    }

    pub(super) fn selected_text(&self) -> String {
        let mut text = String::new();
        if let Ok(state) = self.state.lock()
            && let Some(selection) = &state.selection
        {
            let end = self.copied_end(&state.text, selection.end);
            text.push_str(&state.text[selection.start..end]);
        }
        text
    }

    /// Where a selection of `code` that ends at `end` is copied to. That's
    /// the end of the code when only its first lines are shown and the
    /// selection reaches past the last of them, as the reader can't select
    /// the rest.
    fn copied_end(&self, code: &SharedString, end: usize) -> usize {
        let capped_len = self.capped.lock().ok().and_then(|capped| {
            capped
                .as_ref()
                .filter(|capped| capped.code == *code)
                .map(|capped| capped.len)
        });
        match capped_len {
            Some(len) if end >= len => code.len(),
            _ => end,
        }
    }

    /// Markdown source for the current selection.
    ///
    /// The selected code is wrapped in a fenced code block carrying the block's
    /// language, so a selected code block round-trips as Markdown (e.g.
    /// ```` ```rust\n…\n``` ````) instead of pasting as bare, unfenced text.
    /// A partial selection is still emitted as a valid fenced block.
    pub(super) fn selected_source(&self) -> String {
        let code = self.selected_text();
        if code.is_empty() {
            return String::new();
        }
        let lang = self.lang.clone().unwrap_or_default();
        // Trim trailing newlines so the closing fence sits on its own line
        // directly after the last code line (no blank line before it).
        let code = code.trim_end_matches('\n');
        format!("```{}\n{}\n```", lang, code)
    }

    pub(super) fn text(&self) -> String {
        self.state
            .lock()
            .map(|state| state.text.to_string())
            .unwrap_or_default()
    }

    /// Synchronously clear the selection stored in the inline state.
    ///
    /// Mirrors the [`selected_text`](Self::selected_text) traversal.
    pub(super) fn has_selection(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.selection.is_some())
    }

    pub(super) fn clear_selection(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.selection = None;
        }
    }

    fn render(
        &self,
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let style = &node_cx.style;
        let leaf_key = self.span.map(|span| TextLeafKey::block(span.start));

        let block = div()
            .w_full()
            .min_w_0()
            .p_3()
            .bg(style.code_background())
            .when_some(style.code_border(), |this, color| {
                this.border_1().border_color(color)
            })
            .font_family(cx.theme().tokens.typography.mono.clone())
            .font_features(cx.theme().tokens.typography.mono_features.clone())
            .text_size(cx.theme().tokens.typography.mono_md.size)
            .relative()
            .refine_style(&style.code_block())
            .child({
                // A view may show only the first lines of the code: those lay
                // out from their own state, whose selection is the code's.
                let capped = node_cx
                    .code_block_max_lines
                    .and_then(|lines| self.capped_state(lines));
                let (state, len) = match &capped {
                    Some((state, len)) => (state.clone(), *len),
                    None => (self.state.clone(), self.code().len()),
                };
                let inline = Inline::new(
                    state,
                    vec![],
                    self.inline_styles(
                        node_cx,
                        leaf_key,
                        capped.as_ref().map(|(_, len)| *len),
                        window,
                        cx,
                    ),
                    node_cx.link_click_handler.clone(),
                )
                .range_highlights(slice_range_highlights(
                    node_cx.leaf_range_highlights(leaf_key),
                    0,
                    len,
                ))
                .reveal(node_cx.reveal_at(leaf_key, 0, len));
                match capped {
                    Some(_) => inline.selection_source(self.state.clone(), 0..len),
                    None => inline,
                }
            });
        let actions = node_cx.code_block_actions.clone().map(|actions| {
            div()
                .id("actions")
                .absolute()
                .top_2()
                .right_2()
                .bg(style.code_background())
                .rounded(cx.theme().tokens.radius.md)
                .child(actions(&self, window, cx))
        });
        // The id scopes the caller's action ids per code block, so plain ids
        // like `"copy"` don't collide across blocks.
        let id = block_element_id("codeblock", self.span, options.ix);
        let block = if matches!(style.code_block().overflow.y, Some(Overflow::Scroll)) {
            let scroll_handle = window
                .use_keyed_state(
                    block_element_id("codeblock-scroll", self.span, options.ix),
                    cx,
                    |_, _| ScrollHandle::default(),
                )
                .read(cx)
                .clone();
            // Scroll mode is opted in by setting `style.code_block`'s
            // `overflow.y` to `Overflow::Scroll`.
            // The mask consumes the wheel in the capture phase, so an ancestor
            // `gpui::list` doesn't scroll on the same event. Mask, scrollbar
            // and actions are siblings of the scrolled block, so they stay
            // pinned to the viewport instead of moving with the code.
            div()
                .id(id.clone())
                .w_full()
                .min_w_0()
                .relative()
                .child(block.id("scroll").track_scroll(&scroll_handle))
                .child(ScrollableMask::new(Axis::Vertical, &scroll_handle).id(id))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(Scrollbar::vertical(&scroll_handle)),
                )
                .children(actions)
                .into_any_element()
        } else {
            // Without actions nothing under the block needs element state.
            match actions {
                Some(actions) => block.id(id).child(actions).into_any_element(),
                None => block.into_any_element(),
            }
        };

        gapped(
            block,
            if options.is_last {
                rems(0.)
            } else {
                style.paragraph_gap()
            },
        )
    }
}

/// A context for rendering nodes, contains link references.
#[derive(Clone)]
pub(crate) struct NodeContext {
    /// The byte offset of the node in the original markdown text.
    /// Used for incremental updates.
    pub(crate) offset: usize,
    /// What the links that name a definition refer to.
    pub(crate) link_refs: Arc<HashMap<SharedString, LinkDefinition>>,
    pub(crate) style: Arc<TextViewStyle>,
    pub(crate) code_block_actions: Option<Arc<CodeBlockActionsFn>>,
    pub(crate) code_block_highlighter: Option<Arc<CodeBlockHighlighterFn>>,
    /// See [`crate::text::TextView::code_block_max_lines`].
    pub(crate) code_block_max_lines: Option<usize>,
    pub(crate) table_actions: Option<Arc<TableActionsFn>>,
    pub(crate) image_source: Option<Arc<super::text_view::ImageSourceFn>>,
    /// See [`crate::text::TextView::remote_images`].
    pub(crate) remote_images: bool,
    pub(crate) link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    pub(crate) link_target: Option<Arc<LinkTargetFn>>,
    pub(crate) markdown_extensions: Arc<MarkdownExtensions>,
    /// This frame's streamed fade-in, when any text is still fading.
    pub(crate) stream_fade: Option<Arc<StreamFadeFrame>>,
    /// The application's range highlights, when there are any.
    pub(crate) range_highlights: Option<Arc<RangeHighlightFrame>>,
    /// The line being scrolled into view, when there is one.
    pub(crate) reveal: Option<RevealRequest>,
    /// Text is still being appended to the end of the document.
    pub(crate) streaming: bool,
}

impl Default for NodeContext {
    fn default() -> Self {
        Self {
            offset: 0,
            link_refs: Arc::default(),
            style: TextViewStyle::shared_default(),
            code_block_actions: None,
            code_block_highlighter: None,
            code_block_max_lines: None,
            table_actions: None,
            image_source: None,
            remote_images: false,
            link_click_handler: None,
            link_target: None,
            markdown_extensions: Arc::default(),
            stream_fade: None,
            range_highlights: None,
            reveal: None,
            streaming: false,
        }
    }
}

impl NodeContext {
    /// Whether `image` is drawn. The others are text.
    fn shows(&self, image: &ImageNode) -> bool {
        self.remote_images || self.image_source.is_some() || image.is_embedded()
    }

    fn image_source(&self, image: &ImageNode) -> ImageSource {
        match &self.image_source {
            Some(resolve) => resolve(&image.url),
            None => image.source(),
        }
    }

    /// `link` with the URL of the definition that it refers to, if it refers to one.
    fn resolved(&self, link: &LinkMark) -> LinkMark {
        let definition = link
            .identifier
            .as_ref()
            .and_then(|identifier| self.link_refs.get(identifier));
        match definition {
            Some(definition) => LinkMark {
                text: link.text.clone(),
                ..definition.link.clone()
            },
            None => link.clone(),
        }
    }

    /// Adds a definition. The first one of a name counts.
    pub(super) fn add_ref(&mut self, identifier: SharedString, definition: LinkDefinition) {
        Arc::make_mut(&mut self.link_refs)
            .entry(identifier)
            .or_insert(definition);
    }

    /// Takes the definitions of `parsed`, the text from `parsed.offset` on, in place of the ones there.
    pub(super) fn replace_refs(&mut self, parsed: Self) {
        if parsed.offset == 0 || self.link_refs.is_empty() {
            self.link_refs = parsed.link_refs;
            return;
        }
        let refs = Arc::make_mut(&mut self.link_refs);
        refs.retain(|_, definition| definition.start < parsed.offset);
        for (identifier, definition) in Arc::unwrap_or_clone(parsed.link_refs) {
            refs.entry(identifier).or_insert(definition);
        }
    }

    /// The fade ranges of the text leaf `key`, in its rendered byte space.
    fn stream_fades(&self, key: Option<TextLeafKey>) -> &[(Range<usize>, f32)] {
        match (&self.stream_fade, key) {
            (Some(frame), Some(key)) => frame.fades(key).unwrap_or_default(),
            _ => &[],
        }
    }

    /// The range highlights of the text leaf `key`, in its rendered byte
    /// space.
    fn leaf_range_highlights(&self, key: Option<TextLeafKey>) -> &[(Range<usize>, HighlightPaint)] {
        match (&self.range_highlights, key) {
            (Some(frame), Some(key)) => frame.highlights(key),
            _ => &[],
        }
    }

    /// The pending reveal, when it starts in the text leaf `key` between
    /// `start` and `end`, rebased to `start`.
    fn reveal_at(&self, key: Option<TextLeafKey>, start: usize, end: usize) -> Option<RevealAt> {
        self.reveal.as_ref()?.at(key, start, end)
    }
}

impl PartialEq for NodeContext {
    fn eq(&self, other: &Self) -> bool {
        self.link_refs == other.link_refs && self.style == other.style
        // Note: code_block_actions, table_actions and markdown_extensions are
        // intentionally not compared (closures can't be compared)
    }
}

/// The highlight a text mark renders with. The link decoration is applied by
/// the caller, which also has to record the link range.
fn mark_highlight(mark: &TextMark, node_cx: &NodeContext, cx: &App) -> InlineHighlight {
    let mut highlight = HighlightStyle::default();
    if mark.bold {
        highlight.font_weight = Some(FontWeight::BOLD);
    }
    if mark.italic {
        highlight.font_style = Some(FontStyle::Italic);
    }
    if mark.strikethrough {
        highlight.strikethrough = Some(gpui::StrikethroughStyle {
            thickness: gpui::px(1.),
            ..Default::default()
        });
    }
    if mark.underline {
        highlight.underline = Some(gpui::UnderlineStyle {
            thickness: gpui::px(1.),
            ..Default::default()
        });
    }
    let mut font_family = None;
    let mut font_features = None;
    if mark.code {
        let typography = &cx.theme().tokens.typography;
        highlight = highlight.highlight(node_cx.style.inline_code_highlight());
        font_family = Some(typography.mono.clone());
        font_features = Some(typography.mono_features.clone());
    }
    if let Some(color) = mark.highlight {
        highlight.background_color = Some(color);
    }
    InlineHighlight {
        style: highlight,
        font_family,
        font_features,
        font_size_scale: mark.code.then_some(0.875),
    }
}

impl Paragraph {
    /// The highlights over [`Self::text`], for measuring the paragraph with
    /// the runs it renders with. Link colors are left out: they do not move
    /// glyphs.
    fn inline_highlights(
        &self,
        node_cx: &NodeContext,
        cx: &App,
    ) -> Vec<(Range<usize>, InlineHighlight)> {
        let mut highlights = vec![];
        let mut offset = 0;
        for inline_node in &self.children {
            let node_highlights = inline_node
                .marks
                .iter()
                .map(|(range, mark)| {
                    (
                        (offset + range.start)..(offset + range.end),
                        mark_highlight(mark, node_cx, cx),
                    )
                })
                .collect::<Vec<_>>();
            append_highlights(&mut highlights, node_highlights);
            offset += inline_node.text.len();
        }
        highlights
    }

    /// What a screen reader gets of the paragraph, in the order it's read.
    fn announced_parts(&self, node_cx: &NodeContext) -> Vec<Part> {
        let mut parts = Parts::default();
        for child in &self.children {
            if let Some(custom) = &child.custom {
                parts.end_text(&child.state);
                parts.push(Part::Object(custom.shared_accessibility_name()));
                continue;
            }
            let mut end = 0;
            let links = child
                .marks
                .iter()
                .filter_map(|(range, mark)| Some((range, mark.link.as_ref()?)));
            for (range, link) in links {
                if range.start < end {
                    continue;
                }
                parts.text(&child.text[end..range.start]);
                parts.link(node_cx.resolved(link), &child.text[range.clone()]);
                end = range.end;
            }
            parts.text(&child.text[end..]);

            let Some(image) = &child.image else {
                continue;
            };
            parts.end_text(&child.state);
            let link = image.link.as_ref().map(|link| node_cx.resolved(link));
            if node_cx.shows(image) {
                let label = image.description().cloned().unwrap_or_default();
                if !label.is_empty() || link.is_some() {
                    parts.push(Part::Image { label, link });
                }
                continue;
            }
            // The text in its place is an `Inline` of its own.
            let label = image.label();
            match image.label_link(&label, node_cx) {
                Some(link) => parts.link(link, &label),
                None => parts.text(&label),
            }
            parts.end_text(&image.label_state);
        }
        parts.end_text(&self.state);
        parts.into_vec()
    }

    /// Draws the paragraph and tells a screen reader about it. `id` tells it from its siblings, and `level`
    /// is that of a heading.
    fn render(
        &self,
        id: impl Into<ElementId>,
        level: Option<usize>,
        fade_key: Option<TextLeafKey>,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if !window.is_a11y_active() {
            return self.render_text(fade_key, None, node_cx, cx);
        }
        let places = LinkPlaces::default();
        let text = self.render_text(fade_key, Some(places.clone()), node_cx, cx);
        Announced::paragraph(
            id,
            level,
            self.announced_parts(node_cx),
            places,
            node_cx.link_click_handler.clone(),
            node_cx.link_target.clone(),
            text,
        )
    }

    /// `fade_key` names this paragraph's text for the streamed fade-in and
    /// for range highlights; the owning block supplies it because a heading
    /// or table cell paragraph carries no span of its own.
    fn render_text(
        &self,
        fade_key: Option<TextLeafKey>,
        link_places: Option<LinkPlaces>,
        node_cx: &NodeContext,
        cx: &mut App,
    ) -> AnyElement {
        let children = &self.children;
        let fades = node_cx.stream_fades(fade_key);
        let range_highlights = node_cx.leaf_range_highlights(fade_key);

        if self.should_render_inline_flow(node_cx) {
            return InlineFlow::new(
                leaf_element_id(fade_key),
                self.inline_flow_items(fade_key, fades, range_highlights, node_cx, cx),
                node_cx.link_click_handler.clone(),
            )
            .link_target(node_cx.link_target.clone())
            .link_places(link_places)
            .into_any_element();
        }

        let has_image = children.iter().any(|child| child.image.is_some());
        // Text alone is one `Inline`, which needs no box of its own, and its
        // text, highlights and links are cached across frames.
        if !has_image {
            let (text, highlights, mut links) = self.plain_render(node_cx, cx);
            if text.is_empty() {
                return div().into_any_element();
            }
            for (_, link_mark) in &mut links {
                if link_mark.identifier.is_some() {
                    *link_mark = node_cx.resolved(link_mark);
                }
            }
            let highlights = fade_highlights(highlights, &slice_fades(fades, 0, text.len()));
            let range_highlights = slice_range_highlights(range_highlights, 0, text.len());
            let reveal = node_cx.reveal_at(fade_key, 0, text.len());
            if let Ok(mut state) = self.state.lock() {
                state.set_text(text);
            }
            return Inline::new(
                self.state.clone(),
                links,
                highlights,
                node_cx.link_click_handler.clone(),
            )
            .link_target(node_cx.link_target.clone())
            .link_places(link_places)
            .when_some(fade_key, |this, key| {
                this.link_hover_id(ElementId::from(key))
            })
            .range_highlights(range_highlights)
            .reveal(reveal)
            .into_any_element();
        }

        let mut child_nodes: Vec<AnyElement> = vec![];

        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut offset = 0;
        // Where `text` starts in the paragraph's whole rendered text, which
        // is the byte space the fade ranges use.
        let mut consumed = 0;

        for (ix, inline_node) in children.iter().enumerate() {
            let text_len = inline_node.text.len();
            text.push_str(&inline_node.text);

            if let Some(image) = &inline_node.image {
                if text.len() > 0 {
                    if let Ok(mut state) = inline_node.state.lock() {
                        state.set_text(text.clone().into());
                    }
                    child_nodes.push(
                        Inline::new(
                            inline_node.state.clone(),
                            links.clone(),
                            fade_highlights(
                                highlights.clone(),
                                &slice_fades(fades, consumed, consumed + text.len()),
                            ),
                            node_cx.link_click_handler.clone(),
                        )
                        .range_highlights(slice_range_highlights(
                            range_highlights,
                            consumed,
                            consumed + text.len(),
                        ))
                        .reveal(node_cx.reveal_at(fade_key, consumed, consumed + text.len()))
                        .into_any_element(),
                    );
                }
                let link_click_handler = node_cx.link_click_handler.clone();
                let link = image.link.as_ref().map(|link| node_cx.resolved(link));
                let element = img(node_cx.image_source(image))
                    .id(ix)
                    .object_fit(ObjectFit::Contain)
                    .max_w(relative(1.))
                    .when_some(image.width, |this, width| this.w(width))
                    .when_some(link.clone(), |this, link| {
                        let link_click_handler = link_click_handler.clone();
                        let aux_link = link.clone();
                        let aux_link_click_handler = link_click_handler.clone();
                        this.cursor_pointer()
                            .on_click(move |event, window, cx| {
                                crate::TextSelection::end(window, cx);
                                cx.stop_propagation();
                                handle_link_click(
                                    &link_click_handler,
                                    link.url.clone(),
                                    event.clone(),
                                    window,
                                    cx,
                                );
                            })
                            .on_aux_click(move |event, window, cx| {
                                crate::TextSelection::end(window, cx);
                                cx.stop_propagation();
                                handle_link_click(
                                    &aux_link_click_handler,
                                    aux_link.url.clone(),
                                    event.clone(),
                                    window,
                                    cx,
                                );
                            })
                    })
                    .into_any_element();
                child_nodes.push(WholeLink::wrap(
                    element,
                    ix,
                    link,
                    node_cx.link_target.clone(),
                ));

                consumed += text.len();
                text.clear();
                links.clear();
                highlights.clear();
                offset = 0;
            } else {
                let mut node_highlights = vec![];
                for (range, style) in &inline_node.marks {
                    let inner_range = (offset + range.start)..(offset + range.end);
                    let mut highlight = mark_highlight(style, node_cx, cx);

                    if let Some(link_mark) = &style.link {
                        highlight.style.color = Some(node_cx.style.link());
                        highlight.style.underline = Some(gpui::UnderlineStyle {
                            thickness: gpui::px(1.),
                            ..Default::default()
                        });

                        links.push((inner_range.clone(), node_cx.resolved(link_mark)));
                    }

                    node_highlights.push((inner_range, highlight));
                }

                append_highlights(&mut highlights, node_highlights);
                offset += text_len;
            }
        }

        // Add the last text node
        if text.len() > 0 {
            let text_end = consumed + text.len();
            let highlights = fade_highlights(highlights, &slice_fades(fades, consumed, text_end));
            if let Ok(mut state) = self.state.lock() {
                state.set_text(text.into());
            }
            child_nodes.push(
                Inline::new(
                    self.state.clone(),
                    links,
                    highlights,
                    node_cx.link_click_handler.clone(),
                )
                .range_highlights(slice_range_highlights(range_highlights, consumed, text_end))
                .reveal(node_cx.reveal_at(fade_key, consumed, text_end))
                .into_any_element(),
            );
        }

        // Text alone is one `Inline`, which needs no box of its own. Images
        // keep an identified box: an image's element state is its animation,
        // and the box scopes that state per paragraph.
        if !has_image {
            return child_nodes
                .pop()
                .unwrap_or_else(|| div().into_any_element());
        }

        div()
            .id(leaf_element_id(fade_key))
            .children(child_nodes)
            .into_any_element()
    }

    fn should_render_inline_flow(&self, node_cx: &NodeContext) -> bool {
        let has_image = self.children.iter().any(|child| child.image.is_some());
        let has_text = self.children.iter().any(|child| !child.text.is_empty());
        self.children.iter().any(|child| child.custom.is_some())
            || (has_image && has_text)
            || self
                .children
                .iter()
                .filter_map(|child| child.image.as_ref())
                .any(|image| !node_cx.shows(image))
            || self
                .children
                .iter()
                .any(|child| child.marks.iter().any(|(_, mark)| mark.code))
    }

    /// The text in the place of an image that isn't loaded.
    fn image_label_item(image: &ImageNode, node_cx: &NodeContext) -> Option<InlineFlowItem> {
        let text = image.label();
        if text.is_empty() {
            return None;
        }
        if let Ok(mut state) = image.label_state.lock() {
            state.set_text(text.clone());
        }
        let link = image.label_link(&text, node_cx);
        let highlights = link.iter().map(|_| {
            let style = HighlightStyle {
                color: Some(node_cx.style.link()),
                underline: Some(gpui::UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            };
            (0..text.len(), style.into())
        });
        Some(InlineFlowItem::Text {
            state: image.label_state.clone(),
            highlights: highlights.collect(),
            links: link.into_iter().map(|link| (0..text.len(), link)).collect(),
            range_highlights: Vec::new(),
            reveal: None,
            text,
        })
    }

    fn inline_flow_items(
        &self,
        leaf_key: Option<TextLeafKey>,
        fades: &[(Range<usize>, f32)],
        range_highlights: &[(Range<usize>, HighlightPaint)],
        node_cx: &NodeContext,
        cx: &mut App,
    ) -> Vec<InlineFlowItem> {
        let mut items = Vec::new();
        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut offset = 0;
        // Where `text` starts in the paragraph's whole rendered text, which
        // is the byte space the fade and range highlight ranges use.
        let mut consumed = 0;

        for inline_node in &self.children {
            if let Some(node) = &inline_node.custom {
                if let Ok(mut state) = inline_node.state.lock() {
                    state.set_text(text.clone().into());
                }
                if !text.is_empty() {
                    let item_fades = slice_fades(fades, consumed, consumed + text.len());
                    let item_range_highlights =
                        slice_range_highlights(range_highlights, consumed, consumed + text.len());
                    let item_reveal = node_cx.reveal_at(leaf_key, consumed, consumed + text.len());
                    consumed += text.len();
                    items.push(InlineFlowItem::Text {
                        state: inline_node.state.clone(),
                        text: std::mem::take(&mut text).into(),
                        links: std::mem::take(&mut links),
                        highlights: fade_highlights(std::mem::take(&mut highlights), &item_fades),
                        range_highlights: item_range_highlights,
                        reveal: item_reveal,
                    });
                }
                let mut object_style = HighlightStyle::default();
                let mut object_link = None;
                for (_, mark) in &inline_node.marks {
                    object_style = object_style.highlight(mark_highlight(mark, node_cx, cx).style);
                    if let Some(link) = &mark.link {
                        object_link = Some(node_cx.resolved(link));
                        object_style.color = Some(node_cx.style.link());
                        object_style.underline = Some(gpui::UnderlineStyle {
                            thickness: px(1.),
                            ..Default::default()
                        });
                    }
                }
                let rendered_node = node.clone();
                let extensions = node_cx.markdown_extensions.clone();
                items.push(InlineFlowItem::Object {
                    text: node.shared_text(),
                    accessibility_label: node.shared_accessibility_name(),
                    id: node.source_range().map_or(items.len(), |range| range.start),
                    renderer: Arc::new(move |context, window, cx| {
                        extensions.render_inline(&rendered_node, context, window, cx)
                    }),
                    selected: inline_node.custom_selection.clone().unwrap_or_default(),
                    style: object_style,
                    link: object_link,
                });
                consumed += inline_node.text.len();
                offset = 0;
                continue;
            }
            let text_len = inline_node.text.len();
            text.push_str(&inline_node.text);

            if let Some(image) = &inline_node.image {
                if !text.is_empty() {
                    if let Ok(mut state) = inline_node.state.lock() {
                        state.set_text(text.clone().into());
                    }
                    items.push(InlineFlowItem::Text {
                        state: inline_node.state.clone(),
                        text: text.clone().into(),
                        links: links.clone(),
                        highlights: fade_highlights(
                            highlights.clone(),
                            &slice_fades(fades, consumed, consumed + text.len()),
                        ),
                        range_highlights: slice_range_highlights(
                            range_highlights,
                            consumed,
                            consumed + text.len(),
                        ),
                        reveal: node_cx.reveal_at(leaf_key, consumed, consumed + text.len()),
                    });
                }

                if !node_cx.shows(image) {
                    items.extend(Self::image_label_item(image, node_cx));
                } else {
                    items.push(InlineFlowItem::Image {
                        source: node_cx.image_source(image),
                        link: image.link.as_ref().map(|link| node_cx.resolved(link)),
                        title: image.title(),
                        width: image.width,
                        height: image.height,
                    });
                }

                consumed += text.len();
                text.clear();
                links.clear();
                highlights.clear();
                offset = 0;
            } else {
                let mut node_highlights = vec![];
                for (range, style) in &inline_node.marks {
                    let inner_range = (offset + range.start)..(offset + range.end);
                    let mut highlight = mark_highlight(style, node_cx, cx);

                    if let Some(link_mark) = &style.link {
                        highlight.style.color = Some(node_cx.style.link());
                        highlight.style.underline = Some(gpui::UnderlineStyle {
                            thickness: gpui::px(1.),
                            ..Default::default()
                        });

                        links.push((inner_range.clone(), node_cx.resolved(link_mark)));
                    }

                    node_highlights.push((inner_range, highlight));
                }

                append_highlights(&mut highlights, node_highlights);
                offset += text_len;
            }
        }

        if !text.is_empty() {
            if let Ok(mut state) = self.state.lock() {
                state.set_text(text.clone().into());
            }
            let highlights = fade_highlights(
                highlights,
                &slice_fades(fades, consumed, consumed + text.len()),
            );
            let range_highlights =
                slice_range_highlights(range_highlights, consumed, consumed + text.len());
            let reveal = node_cx.reveal_at(leaf_key, consumed, consumed + text.len());
            items.push(InlineFlowItem::Text {
                state: self.state.clone(),
                text: text.into(),
                links,
                highlights,
                range_highlights,
                reveal,
            });
        }

        items
    }
}

/// `element`, with `role` for a screen reader. `id` tells it from its siblings.
fn announced(
    element: impl IntoElement,
    id: impl Into<ElementId>,
    role: Role,
    window: &Window,
) -> AnyElement {
    let element = element.into_any_element();
    if !window.is_a11y_active() {
        return element;
    }
    Announced::container(id, role, element)
}

/// The first row of a table is its header.
fn table_cell_role(row_ix: usize) -> Role {
    match row_ix {
        0 => Role::ColumnHeader,
        _ => Role::Cell,
    }
}

/// The element id of a block that needs one, from `kind` and the block's
/// source start, which is unique across a parsed Markdown document. The HTML
/// parser records no spans, so its blocks fall back to their index among
/// their siblings: unique among them, though not across nesting levels.
fn block_element_id(kind: &'static str, span: Option<Span>, ix: usize) -> ElementId {
    (kind, span.map_or(ix, |span| span.start)).into()
}

/// The element id of a paragraph that needs one: an inline flow, whose
/// objects are accessibility nodes, or an image, whose element state is its
/// animation. The leaf key is unique per paragraph in a parsed Markdown
/// document; the HTML parser records no spans, so its paragraphs share one.
fn leaf_element_id(fade_key: Option<TextLeafKey>) -> ElementId {
    fade_key.map_or_else(|| ElementId::from("p"), ElementId::from)
}

/// `block` with `gap` below it. The box only exists to hold the padding,
/// so a block with no gap below it is returned as is.
fn gapped(block: AnyElement, gap: Rems) -> AnyElement {
    if gap.is_zero() {
        block
    } else {
        div().pb(gap).child(block).into_any_element()
    }
}

/// The fade ranges overlapping `start..end`, rebased to start at `start`.
fn slice_fades(
    fades: &[(Range<usize>, f32)],
    start: usize,
    end: usize,
) -> Vec<(Range<usize>, f32)> {
    slice_ranges(fades, start, end, |range, fade_out| (range, *fade_out))
}

/// The range highlights overlapping `start..end`, rebased to start at
/// `start`.
fn slice_range_highlights(
    range_highlights: &[(Range<usize>, HighlightPaint)],
    start: usize,
    end: usize,
) -> Vec<(Range<usize>, HighlightPaint)> {
    slice_ranges(range_highlights, start, end, |range, paint| (range, *paint))
}

const CELL_PAD_PX: f32 = 16.0; // px_2 horizontal padding
const CELL_MIN_PX: f32 = 48.0;
const CELL_BORDER_PX: f32 = 1.0; // border_r_1 drawn by every column but the last
/// The width of a table frame's border, which `border_1` draws inside the frame.
const TABLE_FRAME_BORDER: Pixels = px(1.);

/// The corners of a table row whose fill touches the frame's rounded corners.
///
/// GPUI clips to the frame's rectangle, so a square fill would show outside the
/// arc. The rows start one border width inside the frame, so the first row
/// takes the frame's top radii and the last row its bottom radii, each reduced
/// by that width.
fn table_row_corners(
    frame: &StyleRefinement,
    row_ix: usize,
    row_count: usize,
    rem_size: Pixels,
) -> Corners<Pixels> {
    let (top, bottom) = (row_ix == 0, row_ix + 1 == row_count);
    let corner = |radius: Option<AbsoluteLength>, touches_frame: bool| match radius {
        Some(radius) if touches_frame => {
            concentric_radius(radius.to_pixels(rem_size), TABLE_FRAME_BORDER)
        }
        _ => Pixels::ZERO,
    };
    let radii = &frame.corner_radii;
    Corners {
        top_left: corner(radii.top_left, top),
        top_right: corner(radii.top_right, top),
        bottom_left: corner(radii.bottom_left, bottom),
        bottom_right: corner(radii.bottom_right, bottom),
    }
}

/// The max-content width of every table column: the widest cell line,
/// shaped with the runs the cell renders with, plus the cell's padding and
/// border. Never capped: a cap would clip overflowing text *and* leave it
/// outside the scrollable width, making it unreachable.
fn measure_table_columns(
    table: &Table,
    col_count: usize,
    node_cx: &NodeContext,
    window: &mut Window,
    cx: &mut App,
) -> Vec<f32> {
    let text_style = window.text_style();
    let rem_size = window.rem_size();
    let mono_family = cx.theme().tokens.typography.mono.clone();
    let mono_features = cx.theme().tokens.typography.mono_features.clone();
    let inline_code = node_cx.style.inline_code_highlight();
    let rows = table.shown_rows(node_cx.streaming).len();
    let cached = table.column_widths_cache.0.lock().ok().and_then(|cache| {
        cache
            .as_ref()
            .filter(|cached| {
                cached.widths.len() == col_count
                    && cached.rows == rows
                    && cached.text_style == text_style
                    && cached.rem_size == rem_size
                    && cached.mono_family == mono_family
                    && cached.mono_features == mono_features
                    && cached.inline_code == inline_code
                    && cached
                        .text_system
                        .upgrade()
                        .is_some_and(|system| Arc::ptr_eq(&system, window.text_system()))
            })
            .cloned()
    });
    let measured = cached.unwrap_or_else(|| {
        let (widths, custom_cells) =
            measure_table_text_columns(table, col_count, node_cx, window, cx);
        let measured = Arc::new(TableColumnWidths {
            rows,
            text_system: Arc::downgrade(window.text_system()),
            text_style,
            rem_size,
            mono_family,
            mono_features,
            inline_code,
            widths,
            custom_cells,
        });
        if let Ok(mut cache) = table.column_widths_cache.0.lock() {
            *cache = Some(measured.clone());
        }
        measured
    });

    // Resource-backed cells must be measured again, even when their text is
    // unchanged. Keep callbacks outside the cache lock and do not retain their
    // widths: a loaded image or a plugin can get narrower as well as wider.
    let mut col_w = measured.widths.clone();
    for &(row_ix, ix) in &measured.custom_cells {
        let cell = &table.children[row_ix].children[ix];
        let items = cell.children.inline_flow_items(None, &[], &[], node_cx, cx);
        let width = super::inline_flow::intrinsic_width(&items, window, cx);
        let border = if ix + 1 < col_count {
            CELL_BORDER_PX
        } else {
            0.
        };
        col_w[ix] = col_w[ix].max(f32::from(width) + CELL_PAD_PX + border);
    }
    col_w
}

// The first measurement still visits all ordinary cells. This cache avoids
// repeating that work; it is not a budget for the initial table layout.
fn measure_table_text_columns(
    table: &Table,
    col_count: usize,
    node_cx: &NodeContext,
    window: &mut Window,
    cx: &mut App,
) -> (Vec<f32>, Vec<(usize, usize)>) {
    let text_style = window.text_style();
    let font_size = text_style.font_size.to_pixels(window.rem_size());
    let mut col_w = vec![CELL_MIN_PX; col_count];
    let mut custom_cells = Vec::new();
    for (row_ix, row) in table.shown_rows(node_cx.streaming).iter().enumerate() {
        for (ix, cell) in row.children.iter().enumerate() {
            let Some(slot) = col_w.get_mut(ix) else {
                continue;
            };
            if cell
                .children
                .children
                .iter()
                .any(|node| node.custom.is_some())
            {
                custom_cells.push((row_ix, ix));
                continue;
            }
            let text = cell.children.text();
            let highlights = cell.children.inline_highlights(node_cx, cx);
            let mut w = 0.0_f32;
            let mut line_start = 0;
            for line in text.split('\n') {
                let start = line_start + (line.len() - line.trim_start().len());
                let line_end = line_start + line.len();
                line_start = line_end + 1;
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let end = start + line.len();
                let line_highlights = highlights
                    .iter()
                    .filter_map(|(range, highlight)| {
                        let clipped = range.start.max(start)..range.end.min(end);
                        (clipped.start < clipped.end).then(|| {
                            (
                                clipped.start - start..clipped.end - start,
                                highlight.clone(),
                            )
                        })
                    })
                    .collect::<Vec<_>>();
                let mut line_w = gpui::Pixels::ZERO;
                for (range, scale) in text_size_ranges(line.len(), &line_highlights) {
                    let highlights = slice_ranges(
                        &line_highlights,
                        range.start,
                        range.end,
                        |range, highlight| (range, highlight.clone()),
                    );
                    if highlights.iter().any(|(_, h)| h.font_size_scale.is_some()) {
                        line_w += px(crate::text::inline_flow::INLINE_CODE_PADDING * 2.);
                    }
                    let runs = text_runs(range.len(), &text_style, &highlights);
                    line_w += window
                        .text_system()
                        .layout_line(&line[range], font_size * scale, &runs, None)
                        .width;
                }
                w = w.max(f32::from(line_w));
            }
            // Border-box widths, so the padding and border the cell draws
            // must leave the measured text its full width.
            let border = if ix + 1 < col_count {
                CELL_BORDER_PX
            } else {
                0.
            };
            *slot = slot.max(w + CELL_PAD_PX + border);
        }
    }
    (col_w, custom_cells)
}

impl Paragraph {
    fn to_markdown(&self) -> String {
        if self.children.iter().any(|node| node.custom.is_some()) {
            let mut source = MarkdownSource::default();
            for node in &self.children {
                if node.custom.is_some() {
                    source.push_object(node);
                } else {
                    source.push_text(&node.text, &node.marks, 0..node.text.len());
                    if let Some(image) = &node.image {
                        source.push_str(&image_markdown(image));
                    }
                }
            }
            let mut text = source.finish();
            text.push_str("\n\n");
            return text;
        }
        let mut text = self
            .children
            .iter()
            .map(|text_node| {
                let mut text = text_node.text.to_string();
                for (range, style) in &text_node.marks {
                    if style.bold {
                        text = format!("**{}**", &text_node.text[range.clone()]);
                    }
                    if style.italic {
                        text = format!("*{}*", &text_node.text[range.clone()]);
                    }
                    if style.strikethrough {
                        text = format!("~~{}~~", &text_node.text[range.clone()]);
                    }
                    if style.code {
                        text = format!("`{}`", &text_node.text[range.clone()]);
                    }
                    if style.highlight.is_some() {
                        text = format!("=={}==", &text_node.text[range.clone()]);
                    }
                    if let Some(link) = &style.link {
                        text = format!("[{}]({})", &text_node.text[range.clone()], link.url);
                    }
                }

                if let Some(image) = &text_node.image {
                    let alt = image.alt.clone().unwrap_or_default();
                    let title = image
                        .title
                        .clone()
                        .map_or(String::new(), |t| format!(" \"{}\"", t));
                    text.push_str(&format!("![{}]({}{})", alt, image.url, title))
                }

                text
            })
            .collect::<Vec<_>>()
            .join("");

        text.push_str("\n\n");
        text
    }
}

impl BlockNode {
    /// Converts the node to markdown format.
    ///
    /// This is used to generate markdown for test.
    #[allow(dead_code)]
    pub(crate) fn to_markdown(&self) -> String {
        match self {
            BlockNode::Root { children, .. } => children
                .iter()
                .map(|child| child.to_markdown())
                .collect::<Vec<_>>()
                .join("\n\n"),
            BlockNode::Paragraph(paragraph) => paragraph.to_markdown(),
            BlockNode::Heading {
                level, children, ..
            } => {
                let hashes = "#".repeat(*level as usize);
                format!("{} {}", hashes, children.to_markdown())
            }
            BlockNode::Blockquote { children, .. } => {
                let content = children
                    .iter()
                    .map(|child| child.to_markdown())
                    .collect::<Vec<_>>()
                    .join("\n\n");

                content
                    .lines()
                    .map(|line| format!("> {}", line))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => children
                .iter()
                .enumerate()
                .map(|(i, child)| {
                    let prefix = if *ordered {
                        format!("{}. ", ordered_list_ordinal(*start, i))
                    } else {
                        "- ".to_string()
                    };
                    format!("{}{}", prefix, child.to_markdown())
                })
                .collect::<Vec<_>>()
                .join("\n"),
            BlockNode::ListItem {
                children, checked, ..
            } => {
                let checkbox = if let Some(checked) = checked {
                    if *checked { "[x] " } else { "[ ] " }
                } else {
                    ""
                };
                format!(
                    "{}{}",
                    checkbox,
                    children
                        .iter()
                        .map(|child| child.to_markdown())
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            }
            BlockNode::CodeBlock(code_block) => {
                format!(
                    "```{}\n{}\n```",
                    code_block.lang.clone().unwrap_or_default(),
                    code_block.code()
                )
            }
            BlockNode::Table(table) => table.to_markdown(),
            BlockNode::Break { html, .. } => {
                if *html {
                    "<br>".to_string()
                } else {
                    "\n".to_string()
                }
            }
            BlockNode::HorizontalRule { .. } => "---".to_string(),
            BlockNode::Custom(node) => node.to_markdown(),
            BlockNode::Definition {
                identifier,
                url,
                title,
                ..
            } => {
                if let Some(title) = title {
                    format!("[{}]: {} \"{}\"", identifier, url, title)
                } else {
                    format!("[{}]: {}", identifier, url)
                }
            }
            BlockNode::Unknown { .. } => "".to_string(),
        }
        .trim()
        .to_string()
    }
}

impl BlockNode {
    /// The width of a list's marker column, that of its widest marker, so
    /// that every item's text starts at the same x. A task's marker is its
    /// checkbox. Numbers leave room for two digits, so a list that streams
    /// in doesn't move when its tenth item comes.
    ///
    /// A marker's text lays itself out rounded up to a whole pixel and then
    /// to a whole device pixel, so its width here is rounded the same way. A
    /// column any narrower would push its widest marker past the list's left
    /// edge.
    fn list_marker_width(
        children: &[BlockNode],
        options: NodeRenderOptions,
        window: &mut Window,
    ) -> Pixels {
        let text_style = window.text_style();
        let rem_size = window.rem_size();
        let scale = window.scale_factor();
        let font_size = text_style.font_size.to_pixels(rem_size);
        let text_width = |marker: &str| {
            let runs = [text_style.to_run(marker.len())];
            let width = window
                .text_system()
                .layout_line(marker, font_size, &runs, None)
                .width;
            px((f32::from(width.ceil()) * scale).ceil() / scale)
        };
        // The checkbox's own column is this length too, so the two round alike.
        let checkbox = CHECKBOX_COLUMN.to_pixels(rem_size);
        let numbers = list_shows_numbers(options.ordered, options.list_start, options.depth);
        let mut shows_a_number = false;
        let mut width = Pixels::ZERO;
        for (ix, item) in children
            .iter()
            .filter(|item| item.is_list_item())
            .enumerate()
        {
            let marker = match item {
                BlockNode::ListItem {
                    checked: Some(_), ..
                } => checkbox,
                _ => {
                    shows_a_number |= numbers;
                    text_width(&list_item_prefix(
                        ix,
                        options.list_start,
                        options.ordered,
                        options.depth,
                    ))
                }
            };
            width = width.max(marker);
        }
        if shows_a_number {
            width = TWO_DIGIT_MARKERS
                .iter()
                .map(|marker| text_width(marker))
                .fold(width, Pixels::max);
        }
        width
    }

    fn render_list_item_row(
        content: Vec<AnyElement>,
        ix: usize,
        options: NodeRenderOptions,
        checked: Option<bool>,
        style: &TextViewStyle,
        line_height: Pixels,
    ) -> Div {
        h_flex()
            .w_full()
            .min_w_0()
            .relative()
            .items_start()
            .content_start()
            .child(
                // The list's marker column. Each marker ends at its right
                // edge, so "9." ends where "10." does.
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .w(options.marker_width)
                    .whitespace_nowrap()
                    .when(checked.is_none(), |this| {
                        this.child(list_item_prefix(
                            ix,
                            options.list_start,
                            options.ordered,
                            options.depth,
                        ))
                    })
                    .when_some(checked, |this, checked| {
                        // Todo list checkbox
                        let check_svg = if style.is_dark() {
                            CHECK_SVG_DARK
                        } else {
                            CHECK_SVG_LIGHT
                        };
                        this.child(
                            div()
                                .flex()
                                .w(CHECKBOX_COLUMN)
                                .h(line_height)
                                .flex_none()
                                .items_center()
                                .child(
                                    div()
                                        .flex()
                                        .size(CHECKBOX_SIZE)
                                        .items_center()
                                        .justify_center()
                                        .border_1()
                                        .border_color(style.foreground())
                                        .when(checked, |this| {
                                            this.bg(style.foreground()).child(
                                                img(Arc::new(Image::from_bytes(
                                                    ImageFormat::Svg,
                                                    check_svg.to_vec(),
                                                )))
                                                .size(rems(0.625)),
                                            )
                                        }),
                                ),
                        )
                    }),
            )
            .child(div().flex_1().min_w_0().overflow_hidden().children(content))
    }

    /// An item is one row, its marker and then all of its blocks stacked
    /// where its text starts, its later paragraphs and nested lists too.
    fn render_list_item(
        item: &BlockNode,
        (ix, count): (usize, usize),
        options: NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let BlockNode::ListItem {
            children,
            spread,
            checked,
            ..
        } = item
        else {
            return div().into_any_element();
        };
        let line_height = window.line_height();
        let child_options = NodeRenderOptions {
            depth: options.depth + 1,
            is_last: true,
            ..options
        };
        let content = children
            .iter()
            .filter(|child| match child {
                BlockNode::Root { .. }
                | BlockNode::Paragraph(_)
                | BlockNode::Heading { .. }
                | BlockNode::Blockquote { .. }
                | BlockNode::List { .. }
                | BlockNode::CodeBlock(_)
                | BlockNode::Custom(_)
                | BlockNode::Table(_)
                | BlockNode::HorizontalRule { .. } => true,
                BlockNode::ListItem { .. }
                | BlockNode::Break { .. }
                | BlockNode::Definition { .. }
                | BlockNode::Unknown => false,
            })
            .enumerate()
            .map(|(ix, child)| {
                let options = NodeRenderOptions {
                    ix,
                    ..child_options
                };
                child.render_block(options, node_cx, window, cx)
            })
            .collect();

        let row = div()
            .w_full()
            .min_w_0()
            .when(*spread, |this| this.child(div()))
            .child(Self::render_list_item_row(
                content,
                ix,
                options,
                *checked,
                &node_cx.style,
                line_height,
            ))
            .into_any_element();
        if !window.is_a11y_active() {
            return row;
        }
        let marker = options.ordered.then(|| {
            let prefix = list_item_prefix(ix, options.list_start, true, options.depth);
            SharedString::from(prefix.trim_end().to_string())
        });
        Announced::list_item(("item", options.ix), (ix + 1, count), marker, *checked, row)
    }

    /// Render a Markdown table. Dispatches to a horizontally scrollable layout
    /// when `style.table` opts in with overflow-x: scroll, otherwise to the
    /// default layout that fits the container width and wraps cell content.
    fn render_table(
        item: &BlockNode,
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        const DEFAULT_LENGTH: usize = 5;

        let table = match item {
            BlockNode::Table(table) => table,
            _ => return div().into_any_element(),
        };

        // Scroll mode is opted in via `style.table` overflow-x: scroll.
        if matches!(node_cx.style.table().overflow.x, Some(Overflow::Scroll)) {
            let col_count = table
                .children
                .iter()
                .map(|row| row.children.len())
                .max()
                .unwrap_or(0);
            return Self::render_scroll_table(table, col_count, options, node_cx, window, cx);
        }

        // Per-column max text length (in chars), used to proportion the columns
        // in the default (wrap) layout.
        let mut col_lens: Vec<usize> = vec![];
        for row in table.shown_rows(node_cx.streaming) {
            for (ix, cell) in row.children.iter().enumerate() {
                if col_lens.len() <= ix {
                    col_lens.push(DEFAULT_LENGTH);
                }
                col_lens[ix] = col_lens[ix].max(cell.children.text_len());
            }
        }

        Self::render_wrap_table(table, &col_lens, options, node_cx, window, cx)
    }

    /// Horizontally scrollable table layout (opt-in via `style.table`
    /// overflow-x: scroll).
    ///
    /// Column widths come from the **measured** shaped text of each cell (the
    /// widest per column across all rows), so columns line up and fit their
    /// content exactly — char-count heuristics are inaccurate on proportional
    /// fonts. The layout adapts to the frame like CSS auto table layout:
    ///
    /// - Wider than the content: cells `flex_grow` proportionally to fill.
    /// - Narrower: columns shrink and their text wraps, but not below a
    ///   per-column floor.
    /// - Narrower than the floors: the table keeps the floor widths and
    ///   scrolls horizontally, so no content ever becomes unreachable.
    ///
    /// `white_space: nowrap` on `style.table_cell` composes like in CSS: the
    /// refinement keeps cell text on a single line, and the floors are raised
    /// to the full content widths so the single-line columns never shrink —
    /// the table scrolls as soon as the content is wider than the frame.
    fn render_scroll_table(
        table: &Table,
        col_count: usize,
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // Shrinking columns stop (and the table starts to scroll) at a floor
        // scaled to their content: roughly the width at which the text wraps
        // to `CELL_WRAP_MAX_LINES` lines, clamped between the two bounds so
        // moderate columns can still wrap meaningfully while one huge column
        // cannot push the scroll threshold arbitrarily high.
        const CELL_WRAP_MAX_LINES: f32 = 2.0;
        const CELL_WRAP_MIN_PX: f32 = 160.0;
        const CELL_WRAP_MAX_PX: f32 = 480.0;
        const TABLE_BORDER_PX: f32 = 2.0; // the track's border_1, left + right

        let col_w = measure_table_columns(table, col_count, node_cx, window, cx);
        let style = &node_cx.style;
        // Nowrap cells (via the `table_cell` refinement, which cascades to
        // the cell text) must never shrink below their single-line content,
        // so their floor is the content width itself.
        let nowrap = style.table_cell().text.white_space == Some(WhiteSpace::Nowrap);
        let col_min_w: Vec<f32> = if nowrap {
            col_w.clone()
        } else {
            col_w
                .iter()
                .map(|w| {
                    (w / CELL_WRAP_MAX_LINES)
                        .clamp(CELL_WRAP_MIN_PX, CELL_WRAP_MAX_PX)
                        .min(*w)
                })
                .collect()
        };
        let min_total_w: f32 = col_min_w.iter().sum::<f32>() + TABLE_BORDER_PX;

        let scroll_handle = window
            .use_keyed_state(
                block_element_id("table-scroll", table.span, options.ix),
                cx,
                |_, _| ScrollHandle::default(),
            )
            .read(cx)
            .clone();
        let shown = table.shown_rows(node_cx.streaming);
        let row_count = shown.len();
        let mut rows = Vec::with_capacity(row_count);
        let mut cell_ordinal = 0;
        for (row_ix, row) in shown.iter().enumerate() {
            let mut cells = Vec::with_capacity(row.children.len());
            for (ix, cell) in row.children.iter().enumerate() {
                let fade_key = table
                    .span
                    .map(|span| TextLeafKey::table_cell(span.start, cell_ordinal));
                cell_ordinal += 1;
                let align = table.column_align(ix);
                let is_last_col = ix == row.children.len() - 1;
                let width = col_w.get(ix).copied().unwrap_or(CELL_MIN_PX);
                let min_width = col_min_w.get(ix).copied().unwrap_or(CELL_MIN_PX);
                cells.push(announced(
                    div()
                        // Measured max-content width is the flex-basis;
                        // `flex_grow` (proportional to it) distributes extra
                        // space so a narrow table still fills the frame, while
                        // shrinking is clamped at `min_w` — the flex engine
                        // squeezes columns (their text wraps) down to the
                        // floors before the track starts to scroll.
                        .flex_basis(px(width))
                        .flex_grow(width)
                        .flex_shrink(1.)
                        .min_w(px(min_width))
                        .overflow_hidden()
                        .when(align == ColumnumnAlign::Center, |this| this.text_center())
                        .when(align == ColumnumnAlign::Right, |this| this.text_right())
                        .px_2()
                        .py_1()
                        .when(!is_last_col, |this| {
                            this.border_r_1().border_color(style.border())
                        })
                        .refine_style(&style.table_cell())
                        .child(
                            cell.children
                                .render("text", None, fade_key, node_cx, window, cx),
                        ),
                    ("cell", ix),
                    table_cell_role(row_ix),
                    window,
                ));
            }
            rows.push(announced(
                div()
                    .w_full()
                    .when(row_ix < row_count - 1, |this| this.border_b_1())
                    .border_color(style.border())
                    .flex()
                    .flex_row()
                    .corner_radii(table_row_corners(
                        style.table(),
                        row_ix,
                        row_count,
                        window.rem_size(),
                    ))
                    // The first row is the header, as everywhere else that
                    // reads a table (`table_data`, `to_markdown`). The
                    // refinement comes last so it can override the defaults.
                    .when(row_ix == 0, |this| {
                        this.bg(style.code_background())
                            .text_color(style.foreground())
                            .refine_style(&style.table_head())
                    })
                    .children(cells),
                ("row", row_ix),
                Role::Row,
                window,
            ));
        }

        div()
            .when(!options.is_last, |this| this.pb(style.paragraph_gap()))
            .w_full()
            .child(
                // Scroll viewport owns the visible frame, including any
                // caller-provided radius. Keeping the border here makes the
                // rounded frame stable while the wider row track moves below it.
                //
                // `horizontal_scroll_area` clips with `overflow_hidden` and
                // delegates the wheel to a sibling `ScrollableMask`, so the
                // gesture is locked to its starting axis and a horizontal swipe
                // is consumed before an ancestor scroller (`gpui::list` under
                // `TextView::scrollable`) can take its vertical component.
                horizontal_scroll_area(
                    block_element_id("table", table.span, options.ix),
                    &scroll_handle,
                    &StyleRefinement::default()
                        .bg(style
                            .table_background()
                            .unwrap_or(cx.theme().tokens.colors.surface))
                        .border_1()
                        .border_color(style.border())
                        .refine_style(style.table()),
                    // Row track sized to `max(viewport, column floors)`:
                    // `min_w_full` fills the frame while the columns can still
                    // shrink-to-fit (their text wrapping), the definite
                    // `w(min_total_w)` keeps the floors once they are reached,
                    // letting the track exceed the viewport and scroll.
                    announced(
                        div().min_w_full().w(px(min_total_w)).children(rows),
                        ("table-rows", options.ix),
                        Role::Table,
                        window,
                    ),
                ),
            )
            // Custom actions row (e.g. copy / download) rendered below the
            // table. The hook's element spans full width; alignment is up to
            // the caller (e.g. `h_flex().justify_end()`). The gap keeps hover
            // backgrounds of the action buttons off the table border, and the
            // id scopes the caller's element ids per table, so plain ids like
            // `"copy"` don't collide across tables (same as code blocks).
            .children(node_cx.table_actions.clone().map(|f| {
                div()
                    .id(block_element_id("table-actions", table.span, options.ix))
                    .mt_1()
                    .child(f(&table.cached_table_data(), window, cx))
            }))
            .into_any_element()
    }

    /// Default table layout: a flex grid whose columns are proportioned by
    /// content length and shrink to fit the container width (cell text wraps).
    fn render_wrap_table(
        table: &Table,
        col_lens: &[usize],
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        const MAX_LENGTH: usize = 150;

        let style = &node_cx.style;
        let shown = table.shown_rows(node_cx.streaming);
        let row_count = shown.len();
        let mut rows = Vec::with_capacity(row_count);
        let mut cell_ordinal = 0;
        for (row_ix, row) in shown.iter().enumerate() {
            let mut cells = Vec::with_capacity(row.children.len());
            for (ix, cell) in row.children.iter().enumerate() {
                let fade_key = table
                    .span
                    .map(|span| TextLeafKey::table_cell(span.start, cell_ordinal));
                cell_ordinal += 1;
                let align = table.column_align(ix);
                let is_last_col = ix == row.children.len() - 1;
                let len = col_lens
                    .get(ix)
                    .copied()
                    .unwrap_or(MAX_LENGTH)
                    .min(MAX_LENGTH);

                cells.push(announced(
                    div()
                        .overflow_hidden()
                        .when(align == ColumnumnAlign::Center, |this| this.text_center())
                        .when(align == ColumnumnAlign::Right, |this| this.text_right())
                        .min_w_16()
                        .w(Length::Definite(relative(len as f32)))
                        .px_2()
                        .py_1()
                        .when(!is_last_col, |this| {
                            this.border_r_1().border_color(style.border())
                        })
                        .refine_style(&style.table_cell())
                        .child(
                            cell.children
                                .render("text", None, fade_key, node_cx, window, cx),
                        ),
                    ("cell", ix),
                    table_cell_role(row_ix),
                    window,
                ));
            }

            rows.push(announced(
                div()
                    .w_full()
                    .when(row_ix < row_count - 1, |this| this.border_b_1())
                    .border_color(style.border())
                    .flex()
                    .flex_row()
                    .corner_radii(table_row_corners(
                        style.table(),
                        row_ix,
                        row_count,
                        window.rem_size(),
                    ))
                    // The first row is the header, as everywhere else that
                    // reads a table (`table_data`, `to_markdown`). The
                    // refinement comes last so it can override the defaults.
                    .when(row_ix == 0, |this| {
                        this.bg(style.code_background())
                            .text_color(style.foreground())
                            .refine_style(&style.table_head())
                    })
                    .children(cells),
                ("row", row_ix),
                Role::Row,
                window,
            ));
        }

        div()
            .when(!options.is_last, |this| this.pb(style.paragraph_gap()))
            .w_full()
            .child(announced(
                div()
                    .w_full()
                    .bg(style
                        .table_background()
                        .unwrap_or(cx.theme().tokens.colors.surface))
                    .border_1()
                    .border_color(style.border())
                    .overflow_hidden()
                    .children(rows)
                    .refine_style(&style.table()),
                ("table-rows", options.ix),
                Role::Table,
                window,
            ))
            // Custom actions row (e.g. copy / download) rendered below the
            // table. The hook's element spans full width; alignment is up to
            // the caller (e.g. `h_flex().justify_end()`). The gap keeps hover
            // backgrounds of the action buttons off the table border, and the
            // id scopes the caller's element ids per table, so plain ids like
            // `"copy"` don't collide across tables (same as code blocks).
            .children(node_cx.table_actions.clone().map(|f| {
                div()
                    .id(block_element_id("table-actions", table.span, options.ix))
                    .mt_1()
                    .child(f(&table.cached_table_data(), window, cx))
            }))
            .into_any_element()
    }

    pub(crate) fn render_block(
        &self,
        options: NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mb = if options.in_list || options.is_last {
            rems(0.)
        } else {
            node_cx.style.paragraph_gap()
        };

        match self {
            BlockNode::Root { children, .. } => {
                let children = children
                    .iter()
                    .enumerate()
                    .map(|(ix, node)| {
                        node.render_block(NodeRenderOptions { ix, ..options }, node_cx, window, cx)
                    })
                    .collect::<Vec<_>>();
                announced(
                    div().children(children),
                    ("root", options.ix),
                    Role::GenericContainer,
                    window,
                )
            }
            BlockNode::Paragraph(paragraph) => gapped(
                paragraph.render(
                    ("paragraph", options.ix),
                    None,
                    paragraph.span.map(|span| TextLeafKey::block(span.start)),
                    node_cx,
                    window,
                    cx,
                ),
                mb,
            ),
            BlockNode::Heading {
                level,
                children,
                span,
            } => {
                let (text_size, font_weight) = match level {
                    1 => (rems(2.), FontWeight::BOLD),
                    2 => (rems(1.5), FontWeight::SEMIBOLD),
                    3 => (rems(1.25), FontWeight::SEMIBOLD),
                    4 => (rems(1.125), FontWeight::SEMIBOLD),
                    5 => (rems(1.), FontWeight::SEMIBOLD),
                    6 => (rems(1.), FontWeight::MEDIUM),
                    _ => (rems(1.), FontWeight::NORMAL),
                };

                let text_size = text_size.to_pixels(px(14.));

                div()
                    .pb(rems(0.3))
                    .whitespace_normal()
                    .text_size(text_size)
                    .font_weight(font_weight)
                    .refine_style(&node_cx.style.heading(*level))
                    .child(children.render(
                        ("heading", options.ix),
                        Some(usize::from(*level)),
                        span.map(|span| TextLeafKey::block(span.start)),
                        node_cx,
                        window,
                        cx,
                    ))
                    .into_any_element()
            }
            BlockNode::Blockquote { children, .. } => {
                let children_len = children.len();
                let children = children
                    .iter()
                    .enumerate()
                    .map(|(ix, child)| {
                        let is_last = ix == children_len - 1;
                        let options = NodeRenderOptions { ix, ..options }.is_last(is_last);
                        child.render_block(options, node_cx, window, cx)
                    })
                    .collect::<Vec<_>>();
                let quote = div()
                    .w_full()
                    .text_color(node_cx.style.muted_foreground())
                    .border_l_3()
                    .border_color(node_cx.style.border())
                    .px_4()
                    .children(children);
                let quote = announced(quote, ("quote", options.ix), Role::Blockquote, window);
                gapped(quote, mb)
            }
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => {
                let options = NodeRenderOptions {
                    ordered: *ordered,
                    list_start: *start,
                    ..options
                };
                let marker_width = Self::list_marker_width(children, options, window);
                let count = children.iter().filter(|item| item.is_list_item()).count();
                let list = div().w_full().min_w_0().pb(mb).children({
                    let mut items = Vec::with_capacity(children.len());
                    let mut item_index = 0;
                    for (ix, item) in children.into_iter().enumerate() {
                        let is_item = item.is_list_item();

                        items.push(Self::render_list_item(
                            item,
                            (item_index, count),
                            NodeRenderOptions {
                                ix,
                                marker_width,
                                ..options
                            },
                            node_cx,
                            window,
                            cx,
                        ));

                        if is_item {
                            item_index += 1;
                        }
                    }
                    items
                });
                announced(list, ("list", options.ix), Role::List, window)
            }
            BlockNode::CodeBlock(code_block) => {
                let block = code_block.render(&options, node_cx, window, cx);
                match window.is_a11y_active() {
                    true => Announced::code(("code", options.ix), code_block.code(), block),
                    false => block,
                }
            }
            BlockNode::Custom(node) => {
                let inner = match node_cx.markdown_extensions.render_block(node, window, cx) {
                    Some(rendered) => rendered,
                    None => div().child(node.as_text().to_string()).into_any_element(),
                };
                let inner = match window.is_a11y_active() {
                    true => {
                        let name = node.shared_accessibility_name();
                        Announced::custom(("custom", options.ix), name, inner)
                    }
                    false => inner,
                };

                div().pb(mb).child(inner).into_any_element()
            }
            BlockNode::Table { .. } => {
                Self::render_table(self, &options, node_cx, window, cx).into_any_element()
            }
            BlockNode::HorizontalRule { .. } => gapped(
                div()
                    .bg(node_cx.style.border())
                    .h(px(2.))
                    .into_any_element(),
                mb,
            ),
            BlockNode::Break { .. } => div().into_any_element(),
            BlockNode::Unknown { .. } | BlockNode::Definition { .. } => div().into_any_element(),
            _ => {
                if cfg!(debug_assertions) {
                    tracing::warn!("unknown implementation: {:?}", self);
                }

                div().into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document holds one of these for each run of text, so ten of them to a
    /// paragraph make its size the node's size. It was 424 bytes with the
    /// image and the custom object inline.
    #[test]
    fn an_inline_node_stays_small() {
        let size = std::mem::size_of::<InlineNode>();
        assert!(size <= 128, "an inline node is {size} bytes");
    }

    #[test]
    fn selected_inline_objects_coalesce_surrounding_emphasis() {
        for (object_mark, expected) in [
            (TextMark::default().italic(), "*fore $x$ aft*"),
            (TextMark::default().italic().bold(), "*fore **$x$** aft*"),
        ] {
            let italic = TextMark::default().italic();
            let before = InlineNode::new("before ").marks(vec![(0..7, italic.clone())]);
            let formula =
                InlineNode::custom(MarkdownNode::new("math", ()).text("x").markdown("$x$"))
                    .marks(vec![(0..1, object_mark)]);
            let after = InlineNode::new(" after").marks(vec![(0..6, italic)]);
            {
                let mut state = formula.state.lock().unwrap();
                state.text = "before ".into();
                state.selection = Some((2..7).into());
            }
            *formula.custom_selection.as_ref().unwrap().lock().unwrap() = true;
            let paragraph = Paragraph {
                children: vec![before, formula, after],
                ..Default::default()
            };
            {
                let mut state = paragraph.state.lock().unwrap();
                state.text = " after".into();
                state.selection = Some((0..4).into());
            }
            assert_eq!(paragraph.selected_source(), expected);
        }
    }

    #[test]
    fn consecutive_inline_objects_copy_atomically_without_neighboring_text() {
        let first =
            InlineNode::custom(MarkdownNode::new("math", ()).text("甲²").markdown("$甲^2$"));
        let second = InlineNode::custom(MarkdownNode::new("math", ()).text("b").markdown("$b$"));
        *first.custom_selection.as_ref().unwrap().lock().unwrap() = true;
        *second.custom_selection.as_ref().unwrap().lock().unwrap() = true;
        let paragraph = Paragraph {
            children: vec![first, second],
            ..Default::default()
        };
        assert_eq!(paragraph.selected_text(), "甲²b");
        assert_eq!(paragraph.selected_source(), "$甲^2$$b$");
        assert!(paragraph.has_selection());
        paragraph.clear_selection();
        assert_eq!(paragraph.selected_text(), "");
        assert_eq!(paragraph.selected_source(), "");
        assert!(!paragraph.has_selection());
    }

    #[test]
    fn selected_inline_object_interleaves_runs_and_preserves_enclosing_mark() {
        let before = InlineNode::new("中文 ");
        let formula =
            InlineNode::custom(MarkdownNode::new("math", ()).text("x²").markdown("$x^2$"))
                .marks(vec![(0..3, TextMark::default().bold())]);
        let after = InlineNode::new(" English");
        {
            let mut preceding = formula.state.lock().unwrap();
            preceding.text = "中文 ".into();
            preceding.selection = Some((3..7).into());
        }
        *formula.custom_selection.as_ref().unwrap().lock().unwrap() = true;
        let paragraph = Paragraph {
            children: vec![before, formula, after],
            ..Default::default()
        };
        {
            let mut trailing = paragraph.state.lock().unwrap();
            trailing.text = " English".into();
            trailing.selection = Some((0..4).into());
        }
        assert_eq!(paragraph.selected_text(), "文 x² Eng");
        assert_eq!(paragraph.selected_source(), "文 **$x^2$** Eng");
    }

    #[test]
    fn custom_inline_inherits_marks_and_resolves_link_references() {
        use gpui::{Empty, TestApp};
        let mut app = TestApp::new();
        let mut window = app.open_window(|_, _| Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let mut node_cx = NodeContext::default();
            let mut mark = TextMark::default().bold();
            mark.italic = true;
            mark.strikethrough = true;
            mark.link = Some(LinkMark {
                identifier: Some("ref".into()),
                ..Default::default()
            });
            node_cx.add_ref(
                "ref".into(),
                LinkDefinition {
                    start: 0,
                    link: LinkMark {
                        url: "https://example.com".into(),
                        ..Default::default()
                    },
                },
            );
            let paragraph = Paragraph {
                children: vec![
                    InlineNode::custom(MarkdownNode::new("test", ()).text("x"))
                        .marks(vec![(0..1, mark)]),
                ],
                ..Default::default()
            };
            let items = paragraph.inline_flow_items(None, &[], &[], &node_cx, cx);
            let InlineFlowItem::Object { style, link, .. } = &items[0] else {
                panic!()
            };
            assert_eq!(style.font_weight, Some(FontWeight::BOLD));
            assert_eq!(style.font_style, Some(FontStyle::Italic));
            assert!(style.strikethrough.is_some());
            assert_eq!(link.as_ref().unwrap().url.as_ref(), "https://example.com");
        });
    }

    #[test]
    fn table_column_uses_prepared_inline_metrics_after_resource_update() {
        use crate::text::InlineElement;
        use crate::text::inline::test_draw::in_prepaint;
        use gpui::{Image, ImageFormat, TestApp};
        let mut app = TestApp::new();
        let width = Arc::new(std::sync::atomic::AtomicUsize::new(400));
        let render_width = width.clone();
        let mut node_cx = NodeContext::default();
        node_cx.markdown_extensions = Arc::new(MarkdownExtensions::default().plugin(
            crate::text::markdown_ext::TestInlinePlugin::new("test").render_with(
                move |_, _, _, _| {
                    Some(
                        InlineElement::new(
                            gpui::img(Arc::new(Image::from_bytes(
                                ImageFormat::Svg,
                                b"<svg/>".to_vec(),
                            )))
                            .w(px(
                                render_width.load(std::sync::atomic::Ordering::Relaxed) as f32
                            ))
                            .h(px(20.)),
                        )
                        .with_baseline(px(15.)),
                    )
                },
            ),
        ));
        let table = table_of(
            vec![
                vec![plain_cell("ordinary text")],
                vec![TableCell {
                    children: Paragraph {
                        children: vec![InlineNode::custom(MarkdownNode::new("test", ()).text("x"))],
                        ..Default::default()
                    },
                    width: None,
                }],
            ],
            vec![],
        );
        in_prepaint(&mut app, move |window, cx| {
            let mut cached = None;
            for expected in [400, 600, 10, 400] {
                width.store(expected, std::sync::atomic::Ordering::Relaxed);
                let measured = measure_table_columns(&table, 1, &node_cx, window, cx)[0];
                let current = cached_column_widths(&table);
                assert_eq!(
                    measured,
                    current.widths[0].max(expected as f32 + CELL_PAD_PX)
                );
                assert_eq!(current.custom_cells, vec![(1, 0)]);
                if let Some(cached) = cached.replace(current.clone()) {
                    assert!(Arc::ptr_eq(&cached, &current));
                }
            }
        });
    }

    fn cached_column_widths(table: &Table) -> Arc<TableColumnWidths> {
        table.column_widths_cache.0.lock().unwrap().clone().unwrap()
    }

    #[test]
    fn table_columns_cache_preserves_plain_widths_and_clones() {
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem, record_shaped_lines};
        use gpui::{Refineable as _, TestApp, TextStyle};

        let long = "é界".repeat(2048);
        let table = table_of(
            vec![
                vec![plain_cell(&format!(" \t{long} \nshort\n ")), plain_cell("")],
                vec![plain_cell("short")],
                vec![],
                vec![plain_cell(""), plain_cell("a\nabcdefghijklmnop")],
            ],
            vec![],
        );
        let uncached = table.clone();
        let node_cx = NodeContext::default();
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        let (table, node_cx, cached) = in_prepaint(&mut app, move |window, cx| {
            window.set_rem_size(px(20.));
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: rems(1.).into(),
                ..Default::default()
            };
            let cached =
                window.with_text_style(Some(style.subtract(&Default::default())), |window| {
                    let (widths, shaped) = record_shaped_lines(|| {
                        measure_table_columns(&table, 2, &node_cx, window, cx)
                    });
                    assert_eq!(widths, vec![40960. + CELL_PAD_PX + CELL_BORDER_PX, 176.]);
                    assert!(shaped.iter().any(|line| line == &long));
                    assert_eq!(
                        table, uncached,
                        "derived widths do not change table equality"
                    );
                    assert!(uncached.column_widths_cache.0.lock().unwrap().is_none());

                    let cached = cached_column_widths(&table);
                    let cloned = table.clone();
                    for same in [&table, &cloned] {
                        let (again, shaped) = record_shaped_lines(|| {
                            measure_table_columns(same, 2, &node_cx, window, cx)
                        });
                        assert_eq!(again, widths);
                        assert!(shaped.is_empty());
                        assert!(Arc::ptr_eq(&cached, &cached_column_widths(same)));
                    }

                    // A different column count changes which cells draw borders.
                    assert_eq!(
                        measure_table_columns(&cloned, 3, &node_cx, window, cx),
                        vec![widths[0], widths[1] + CELL_BORDER_PX, CELL_MIN_PX]
                    );
                    assert!(!Arc::ptr_eq(&cached, &cached_column_widths(&cloned)));
                    assert!(Arc::ptr_eq(&cached, &cached_column_widths(&table)));
                    assert!(
                        measure_table_columns(&Table::default(), 0, &node_cx, window, cx)
                            .is_empty()
                    );
                    cached
                });
            (table, node_cx, cached)
        });
        // A parsed table can be rendered in another window. Do not reuse a
        // pixel-width cache from a different window's text system.
        in_prepaint(&mut app, move |window, cx| {
            window.set_rem_size(cached.rem_size);
            window.with_text_style(
                Some(cached.text_style.subtract(&Default::default())),
                |window| {
                    measure_table_columns(&table, 2, &node_cx, window, cx);
                    assert!(!Arc::ptr_eq(&cached, &cached_column_widths(&table)));
                },
            );
        });
    }

    #[test]
    fn table_columns_cache_tracks_typography() {
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, MONO, WideMonoTextSystem};
        use gpui::{Refineable as _, TestApp, TextStyle};

        let code = "0123456789";
        let mut paragraph = Paragraph::default();
        paragraph
            .push(InlineNode::new(code).marks(vec![(0..code.len(), TextMark::default().code())]));
        let table = table_of(
            vec![vec![
                plain_cell(code),
                TableCell {
                    children: paragraph,
                    width: None,
                },
            ]],
            vec![],
        );
        let base = TextStyle {
            font_family: BODY.into(),
            font_size: rems(1.).into(),
            ..Default::default()
        };
        let mut larger = base.clone();
        larger.font_size = rems(2.).into();
        let mut bold = base.clone();
        bold.font_weight = FontWeight::BOLD;
        let mut mono = base.clone();
        mono.font_family = MONO.into();
        let normal_code = HighlightStyle::default();
        let bold_code = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, move |window, cx| {
            let mut previous = None;
            for (style, rem_size, family, inline_code, expected) in [
                (base.clone(), 20., MONO, normal_code, [117., 195.]),
                (base.clone(), 30., MONO, normal_code, [167., 282.5]),
                (larger, 20., MONO, normal_code, [217., 370.]),
                (bold, 20., MONO, normal_code, [167., 238.75]),
                (mono, 20., MONO, normal_code, [217., 195.]),
                (base.clone(), 20., MONO, normal_code, [117., 195.]),
                (base.clone(), 20., BODY, normal_code, [117., 107.5]),
                (base.clone(), 20., MONO, normal_code, [117., 195.]),
                (base, 20., MONO, bold_code, [117., 238.75]),
            ] {
                let mut theme = crate::Theme::default();
                theme.tokens.typography.mono = family.into();
                cx.set_global(theme);
                window.set_rem_size(px(rem_size));
                let node_cx = NodeContext {
                    style: Arc::new(TextViewStyle::default().with_inline_code(inline_code)),
                    ..Default::default()
                };
                window.with_text_style(Some(style.subtract(&Default::default())), |window| {
                    let widths = measure_table_columns(&table, 2, &node_cx, window, cx);
                    for (width, expected) in widths.iter().zip(expected) {
                        assert!((width - expected).abs() < 0.01, "{width} != {expected}");
                    }
                    let cached = cached_column_widths(&table);
                    if let Some(previous) = previous.replace(cached.clone()) {
                        assert!(!Arc::ptr_eq(&previous, &cached));
                    }
                    assert_eq!(
                        measure_table_columns(&table, 2, &node_cx, window, cx),
                        widths
                    );
                    assert!(Arc::ptr_eq(&cached, &cached_column_widths(&table)));
                });
            }
        });
    }

    #[test]
    fn table_columns_cache_is_rebuilt_for_reparsed_tables() {
        use crate::text::format::markdown;
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem};
        use gpui::{Refineable as _, TestApp, TextStyle};

        let mut node_cx = NodeContext::default();
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, move |window, cx| {
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: px(20.).into(),
                ..Default::default()
            };
            window.with_text_style(Some(style.subtract(&Default::default())), |window| {
                let mut previous = None;
                for (text, expected) in [("longer cell", 126.), ("x", CELL_MIN_PX)] {
                    let source = format!("| h |\n| - |\n| {text} |\n");
                    let document = markdown::parse(&source, &mut node_cx).unwrap();
                    let BlockNode::Table(table) = &*document.blocks[0] else {
                        panic!("expected a parsed table");
                    };
                    assert!(table.column_widths_cache.0.lock().unwrap().is_none());
                    assert_eq!(
                        measure_table_columns(table, 1, &node_cx, window, cx),
                        vec![expected]
                    );
                    let cached = cached_column_widths(table);
                    if let Some(previous) = previous.replace(cached.clone()) {
                        assert!(!Arc::ptr_eq(&previous, &cached));
                    }
                    assert_eq!(document.source.as_ref(), source);
                }
            });
        });
    }

    /// Table columns are sized from shaped text, so a column of inline code
    /// has to be measured in the code family. Measured in the body font, the
    /// wide-mono test font makes `col_w` come out at half the rendered width.
    #[test]
    fn table_column_of_inline_code_cells_fits_the_mono_width() {
        use crate::text::inline::test_fonts::{MONO, WideMonoTextSystem};
        use gpui::{Empty, TestApp};

        let code = "method_name()";
        let mut paragraph = Paragraph::default();
        paragraph
            .push(InlineNode::new(code).marks(vec![(0..code.len(), TextMark::default().code())]));
        let table = Table {
            children: vec![TableRow {
                children: vec![TableCell {
                    children: paragraph,
                    width: None,
                }],
            }],
            column_aligns: vec![],
            span: None,
            table_data_cache: TableDataCache::default(),
            column_widths_cache: TableColumnWidthsCache::default(),
            last_row_open: false,
        };
        let node_cx = NodeContext::default();

        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        let mut window = app.open_window(|_, _| Empty);
        let (col_w, font_size) = window.update(|_, window, cx| {
            let mut theme = crate::Theme::default();
            theme.tokens.typography.mono = MONO.into();
            cx.set_global(theme);
            let font_size = window.text_style().font_size.to_pixels(window.rem_size());
            (
                measure_table_columns(&table, 1, &node_cx, window, cx),
                font_size,
            )
        });

        let mono_w = f32::from(WideMonoTextSystem::width_of(code, MONO, font_size * 0.875));
        assert!(
            (col_w[0]
                - (mono_w + CELL_PAD_PX + crate::text::inline_flow::INLINE_CODE_PADDING * 2.))
                .abs()
                < 0.01,
            "col_w {} must fit the mono width {} plus padding {}",
            col_w[0],
            mono_w,
            CELL_PAD_PX
        );
    }

    /// Held by the tests that count how often a code block asks its
    /// highlighter, and by the one that has every code block of the process
    /// ask again, which would count an ask more in the others.
    static HIGHLIGHT_REFRESH: Mutex<()> = Mutex::new(());

    fn hold_highlight_refresh() -> std::sync::MutexGuard<'static, ()> {
        HIGHLIGHT_REFRESH
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn code_block_highlights_are_cached_by_highlighter_identity() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let _refresh = hold_highlight_refresh();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_highlighter = calls.clone();
        let highlighter: Arc<CodeBlockHighlighterFn> = Arc::new(move |_| {
            calls_for_highlighter.fetch_add(1, Ordering::Relaxed);
            CodeBlockHighlights::default()
        });
        let block = CodeBlock::new("fn main() {}".into(), Some("rust".into()), None::<Span>);

        block.highlighted_styles(&highlighter);
        block.highlighted_styles(&highlighter);
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        let replacement: Arc<CodeBlockHighlighterFn> = Arc::new(|_| CodeBlockHighlights::default());
        block.highlighted_styles(&replacement);
        assert!(Arc::ptr_eq(
            &block
                .highlight_cache
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .highlighter,
            &replacement
        ));
    }

    #[test]
    fn a_new_highlighter_replaces_styles_instead_of_reusing_the_cache() {
        // Swapping the highlighter is how a theme change reaches a code block:
        // the parsed document is untouched, so the styles must come from the
        // new highlighter rather than from the styles cached for the old one.
        let light: Arc<CodeBlockHighlighterFn> = Arc::new(|_| {
            CodeBlockHighlights::new(vec![(
                0..2,
                HighlightStyle {
                    color: Some(gpui::rgb(0x0000ff).into()),
                    ..Default::default()
                },
            )])
        });
        let dark: Arc<CodeBlockHighlighterFn> = Arc::new(|_| {
            CodeBlockHighlights::new(vec![(
                0..2,
                HighlightStyle {
                    color: Some(gpui::rgb(0xffff00).into()),
                    ..Default::default()
                },
            )])
        });
        let block = CodeBlock::from_code("42", Some("json"));

        let light_styles = block.highlighted_styles(&light);
        let dark_styles = block.highlighted_styles(&dark);

        assert_eq!(light_styles[0].1.color, Some(gpui::rgb(0x0000ff).into()));
        assert_eq!(dark_styles[0].1.color, Some(gpui::rgb(0xffff00).into()));
        assert_eq!(block.code(), "42", "the document must survive the swap");
    }

    #[gpui::test]
    fn refreshed_highlights_are_asked_for_again(cx: &mut gpui::TestAppContext) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let _refresh = hold_highlight_refresh();
        let calls = Arc::new(AtomicUsize::new(0));
        let highlighter: Arc<CodeBlockHighlighterFn> = Arc::new({
            let calls = calls.clone();
            move |_| {
                calls.fetch_add(1, Ordering::Relaxed);
                CodeBlockHighlights::default()
            }
        });
        let block = CodeBlock::from_code("42", Some("json"));
        block.highlighted_styles(&highlighter);
        block.highlighted_styles(&highlighter);
        assert_eq!(calls.load(Ordering::Relaxed), 1, "kept for the next frame");

        cx.update(refresh_code_block_highlights);
        block.highlighted_styles(&highlighter);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    /// A highlighter that works in the background hands out what it has,
    /// and the view repaints and asks again when it has more.
    #[gpui::test]
    fn pending_highlights_are_asked_for_again_when_newer_ones_are_ready(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{AppContext as _, Context, IntoElement, Render};
        use std::sync::atomic::{AtomicUsize, Ordering};

        use crate::text::{TextView, TextViewState};

        struct Shown(gpui::Entity<TextViewState>, Arc<CodeBlockHighlighterFn>);

        impl Render for Shown {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                TextView::new(&self.0).shared_code_block_highlighter(self.1.clone())
            }
        }

        let _refresh = hold_highlight_refresh();
        cx.update(crate::init);
        let (ready, ready_rx) = crate::async_util::unbounded::<()>();
        let ready_rx = Arc::new(Mutex::new(Some(ready_rx)));
        let calls = Arc::new(AtomicUsize::new(0));
        let highlighter: Arc<CodeBlockHighlighterFn> = Arc::new({
            let calls = calls.clone();
            move |_| {
                let style = HighlightStyle {
                    color: Some(gpui::rgb(0x0000ff).into()),
                    ..Default::default()
                };
                let styles = CodeBlockHighlights::new(vec![(0..2, style)]);
                calls.fetch_add(1, Ordering::Relaxed);
                match ready_rx.lock().unwrap().take() {
                    Some(ready_rx) => styles.pending_until(async move {
                        _ = ready_rx.recv().await;
                    }),
                    None => styles,
                }
            }
        });
        let state = cx.new(|cx| TextViewState::markdown("```json\n42\n```\n", cx));
        let (_, cx) = cx.add_window_view(|_, _| Shown(state, highlighter));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(calls.load(Ordering::Relaxed), 1, "pending until told");

        ready.try_send(()).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(calls.load(Ordering::Relaxed), 2, "asked again once ready");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(calls.load(Ordering::Relaxed), 2, "kept once not pending");
    }

    /// The lines past the cap are not highlighted, apart from a margin.
    #[test]
    fn a_capped_code_block_highlights_the_lines_it_shows() {
        let code = (0..200)
            .map(|ix| format!("line {ix}\n"))
            .collect::<String>();
        let block = CodeBlock::new(code.clone().into(), Some("rust".into()), None::<Span>);
        let (_, len) = block.capped_state(5).unwrap();
        let highlighted = block.capped_highlighted().unwrap();
        let shown = highlighted.code();
        assert!(shown.len() > len && shown.len() < code.len());
        assert_eq!(shown.lines().count(), 5 + CAPPED_HIGHLIGHT_MARGIN_LINES);
        assert!(code.starts_with(shown.as_ref()));
        assert!(highlighted.is_complete(), "the lines no longer change");
        assert!(!block.is_complete());

        // A block whose lines fit in the cap and the margin is the whole code.
        let short = (0..10).map(|ix| format!("line {ix}\n")).collect::<String>();
        let block = CodeBlock::new(short.clone().into(), None, None::<Span>);
        block.capped_state(5).unwrap();
        let highlighted = block.capped_highlighted().unwrap();
        assert_eq!(highlighted.code().as_ref(), short);
        assert!(!highlighted.is_complete());
    }

    /// A long block's highlighting costs what its shown lines cost, because
    /// a view that caps it asks its highlighter for the first lines and the
    /// margin.
    #[gpui::test]
    fn a_capped_code_block_asks_for_the_highlights_of_its_first_lines(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{AppContext as _, Context, IntoElement, Render};

        use crate::text::{TextView, TextViewState};

        struct Shown(gpui::Entity<TextViewState>, Arc<CodeBlockHighlighterFn>);

        impl Render for Shown {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                TextView::new(&self.0)
                    .code_block_max_lines(3)
                    .shared_code_block_highlighter(self.1.clone())
            }
        }

        cx.update(crate::init);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let highlighter: Arc<CodeBlockHighlighterFn> = Arc::new({
            let asked = asked.clone();
            move |block| {
                asked.lock().unwrap().push(block.code().len());
                CodeBlockHighlights::default()
            }
        });
        let line = |ix: usize| format!("let line_{ix} = {ix};\n");
        let code = (0..200).map(line).collect::<String>();
        let markdown = format!("```rust\n{code}```\n");
        let state = cx.new(|cx| TextViewState::markdown(&markdown, cx));
        let (_, cx) = cx.add_window_view(|_, _| Shown(state, highlighter));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let highlighted = (0..3 + CAPPED_HIGHLIGHT_MARGIN_LINES)
            .map(line)
            .collect::<String>()
            .len();
        let asked = asked.lock().unwrap();
        assert!(!asked.is_empty());
        assert!(asked.iter().all(|len| *len == highlighted), "{asked:?}");
    }

    #[test]
    fn a_code_block_is_cut_to_its_first_lines() {
        let block = CodeBlock::from_code("one\ntwo\nthree\nfour\n", None::<SharedString>);
        let (state, len) = block.capped_state(2).expect("longer than two lines");
        assert_eq!(len, 7);
        assert_eq!(state.lock().unwrap().text.as_ref(), "one\ntwo");
        let (again, _) = block.capped_state(2).unwrap();
        assert!(Arc::ptr_eq(&state, &again), "kept for the next frame");

        let style = HighlightStyle::default();
        let highlights =
            CodeBlockHighlights::new(vec![(0..3, style), (4..9, style), (10..15, style)]);
        let cut = block.capped_highlights(highlights.clone(), 7);
        assert_eq!(
            cut.iter()
                .map(|(range, _)| range.clone())
                .collect::<Vec<_>>(),
            [0..3, 4..7]
        );
        assert_eq!(block.capped_highlights(highlights, 7).id(), cut.id());

        assert!(block.capped_state(4).is_none(), "four lines show whole");
        assert!(block.capped_state(10).is_none());
    }

    /// The reader can't select the lines past the cap, so a selection that
    /// runs past the lines shown means the whole block.
    #[test]
    fn a_selection_past_the_shown_lines_copies_the_whole_code() {
        let code = "fn main() {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n}\n";
        let block =
            CodeBlock::new(code.into(), Some("rust".into()), None::<Span>).source_segments(vec![
                SourceSegment {
                    rendered: 0..code.len(),
                    source: 8..8 + code.len(),
                    linear: true,
                },
            ]);
        let (_, len) = block.capped_state(3).unwrap();
        assert_eq!(&code[..len], "fn main() {\n    let a = 1;\n    let b = 2;");

        block.set_selection(0..len);
        assert_eq!(block.selected_text(), code);
        assert_eq!(
            block.selected_source(),
            format!("```rust\n{}\n```", code.trim_end())
        );
        assert!(matches!(
            block.selected_source_range(),
            SourceRangeSelection::Mapped(range) if range == (8..8 + code.len())
        ));

        // One that ends within the shown lines copies to where it ends.
        block.set_selection(12..len - 1);
        assert_eq!(block.selected_text(), &code[12..len - 1]);

        // Shown whole, a selection copies what it covers.
        assert!(block.capped_state(10).is_none());
        block.set_selection(0..len);
        assert_eq!(block.selected_text(), &code[..len]);
    }

    #[test]
    fn highlights_that_fit_the_code_are_kept_as_they_are() {
        let fitting = CodeBlockHighlights::new(vec![(0..2, HighlightStyle::default())]);
        let id = fitting.id();
        assert_eq!(
            fitting.within(2).id(),
            id,
            "nothing to drop, nothing copied"
        );

        let overlong = CodeBlockHighlights::new(vec![
            (0..2, HighlightStyle::default()),
            (1..9, HighlightStyle::default()),
        ]);
        let kept = overlong.within(4);
        assert_eq!(
            kept.iter()
                .map(|(range, _)| range.clone())
                .collect::<Vec<_>>(),
            [0..2]
        );
        assert_ne!(kept.id(), id);
    }

    #[test]
    fn reconstruct_markdown_wraps_marked_runs() {
        // "bold" fully covered by a bold mark.
        let marks = vec![(0..4, TextMark::default().bold())];
        assert_eq!(reconstruct_markdown("bold", &marks, 0..4), "**bold**");
        // Partial selection inside the bold run still wraps the slice.
        assert_eq!(reconstruct_markdown("bold", &marks, 1..3), "**ol**");
    }

    #[test]
    fn reconstruct_markdown_emits_unmarked_text_verbatim() {
        // "a b c": plain, code, plain across three runs concatenated.
        let text = "a b c";
        let marks = vec![(2..3, TextMark::default().code())];
        assert_eq!(reconstruct_markdown(text, &marks, 0..5), "a `b` c");
        // Selecting only the plain tail.
        assert_eq!(reconstruct_markdown(text, &marks, 3..5), " c");
    }

    #[test]
    fn reconstruct_markdown_handles_code_italic_strike_link() {
        assert_eq!(
            reconstruct_markdown("x", &[(0..1, TextMark::default().code())], 0..1),
            "`x`"
        );
        assert_eq!(
            reconstruct_markdown("x", &[(0..1, TextMark::default().italic())], 0..1),
            "*x*"
        );
        assert_eq!(
            reconstruct_markdown("x", &[(0..1, TextMark::default().strikethrough())], 0..1),
            "~~x~~"
        );
        let link = TextMark::default().link(LinkMark {
            url: "https://example.com".into(),
            ..Default::default()
        });
        assert_eq!(
            reconstruct_markdown("x", &[(0..1, link)], 0..1),
            "[x](https://example.com)"
        );
    }

    #[test]
    fn reconstruct_markdown_nested_bold_italic() {
        // A single run marked both bold and italic (as produced by `**_x_**`).
        let mark = TextMark::default().bold().italic();
        // Inner (italic) is applied first, then bold: `***x***`.
        assert_eq!(reconstruct_markdown("x", &[(0..1, mark)], 0..1), "***x***");
    }

    /// Build a paragraph whose combined `state.text` is the concatenation of
    /// its children (mirroring `Paragraph::render`), then set the paragraph
    /// selection so `selected_source` can be exercised without a real paint.
    fn paragraph_with_children(children: Vec<InlineNode>) -> Paragraph {
        let combined: String = children.iter().map(|c| c.text.to_string()).collect();
        let paragraph = Paragraph {
            span: None,
            children,
            link_refs: HashMap::new(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: ParagraphRenderCache::default(),
        };
        if let Ok(mut state) = paragraph.state.lock() {
            state.set_text(combined.into());
        }
        paragraph
    }

    fn set_paragraph_selection(paragraph: &Paragraph, range: Range<usize>) {
        if let Ok(mut state) = paragraph.state.lock() {
            state.selection = Some(range.into());
        }
    }

    #[test]
    fn paragraph_selected_source_maps_partial_selection_across_runs() {
        // "This has **bold** text." rendered as ["This has ", "bold", " text."].
        let children = vec![
            InlineNode::new("This has ").marks(vec![(0..9, TextMark::default())]),
            InlineNode::new("bold").marks(vec![(0..4, TextMark::default().bold())]),
            InlineNode::new(" text.").marks(vec![(0..6, TextMark::default())]),
        ];
        let paragraph = paragraph_with_children(children);

        // Select the whole paragraph: "This has bold text." -> source with **.
        set_paragraph_selection(&paragraph, 0..(9 + 4 + 6));
        assert_eq!(paragraph.selected_source(), "This has **bold** text.");

        // Select only across the boundary "has **bold** te".
        // Rendered offsets: "has " starts at 5, "bold" at 9..13, " te" 13..16.
        set_paragraph_selection(&paragraph, 5..16);
        assert_eq!(paragraph.selected_source(), "has **bold** te");

        // Select entirely inside the bold run -> still wrapped.
        set_paragraph_selection(&paragraph, 10..12);
        assert_eq!(paragraph.selected_source(), "**ol**");
    }

    #[test]
    fn paragraph_selected_source_matches_text_when_no_marks() {
        let children =
            vec![InlineNode::new("plain words").marks(vec![(0..11, TextMark::default())])];
        let paragraph = paragraph_with_children(children);
        set_paragraph_selection(&paragraph, 0..11);
        assert_eq!(paragraph.selected_source(), "plain words");
        assert_eq!(paragraph.selected_text(), "plain words");
    }

    fn selected_paragraph(text: &str) -> Paragraph {
        let len = text.len();
        let paragraph = paragraph_with_children(vec![
            InlineNode::new(text).marks(vec![(0..len, TextMark::default())]),
        ]);
        set_paragraph_selection(&paragraph, 0..len);
        paragraph
    }

    #[test]
    fn heading_selected_source_prefixes_hashes() {
        let heading = BlockNode::Heading {
            level: 2,
            children: selected_paragraph("Title"),
            span: None,
        };
        assert_eq!(heading.selected_text(SelectionFormat::Source), "## Title\n");
        // Rendered text keeps no marker.
        assert_eq!(heading.selected_text(SelectionFormat::Plain), "Title\n");
    }

    #[test]
    fn unordered_list_selected_source_prefixes_dash() {
        let list = BlockNode::List {
            ordered: false,
            start: None,
            span: None,
            children: vec![
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("one"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("two"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
            ],
        };
        assert_eq!(
            list.selected_text(SelectionFormat::Source),
            "- one\n- two\n"
        );
    }

    #[test]
    fn ordered_list_selected_source_preserves_start() {
        let list = BlockNode::List {
            ordered: true,
            start: Some(3),
            span: None,
            children: vec![
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("three"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("four"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
            ],
        };
        assert_eq!(list.to_markdown(), "3. three\n4. four");
        assert_eq!(
            list.selected_text(SelectionFormat::Source),
            "3. three\n4. four\n"
        );
    }

    #[test]
    fn ordered_list_selected_source_preserves_nested_starts_and_continuations() {
        let nested = BlockNode::List {
            ordered: true,
            start: Some(4),
            span: None,
            children: vec![
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("nested"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("again"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
            ],
        };
        let nested_list = BlockNode::List {
            ordered: true,
            start: Some(3),
            span: None,
            children: vec![
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("three")), nested],
                    spread: false,
                    checked: None,
                    span: None,
                },
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("four"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
            ],
        };
        assert_eq!(
            nested_list.selected_text(SelectionFormat::Source),
            "3. three\n   4. nested\n   5. again\n4. four\n"
        );

        let loose_list = BlockNode::List {
            ordered: true,
            start: Some(3),
            span: None,
            children: vec![
                BlockNode::ListItem {
                    children: vec![
                        BlockNode::Paragraph(selected_paragraph("loose")),
                        BlockNode::Paragraph(selected_paragraph("continuation")),
                    ],
                    spread: true,
                    checked: None,
                    span: None,
                },
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("four"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
            ],
        };
        assert_eq!(
            loose_list.selected_text(SelectionFormat::Source),
            "3. loose\n   continuation\n4. four\n"
        );
    }

    #[test]
    fn nested_list_selected_source_indents_sublists() {
        // - one
        //   - nested
        // - two
        let nested = BlockNode::List {
            ordered: false,
            start: None,
            span: None,
            children: vec![BlockNode::ListItem {
                children: vec![BlockNode::Paragraph(selected_paragraph("nested"))],
                spread: false,
                checked: None,
                span: None,
            }],
        };
        let list = BlockNode::List {
            ordered: false,
            start: None,
            span: None,
            children: vec![
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("one")), nested],
                    spread: false,
                    checked: None,
                    span: None,
                },
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("two"))],
                    spread: false,
                    checked: None,
                    span: None,
                },
            ],
        };
        assert_eq!(
            list.selected_text(SelectionFormat::Source),
            "- one\n  - nested\n- two\n"
        );
    }

    #[test]
    fn task_list_selected_source_restores_checkboxes() {
        let list = BlockNode::List {
            ordered: false,
            start: None,
            span: None,
            children: vec![
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("done"))],
                    spread: false,
                    checked: Some(true),
                    span: None,
                },
                BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(selected_paragraph("todo"))],
                    spread: false,
                    checked: Some(false),
                    span: None,
                },
            ],
        };
        assert_eq!(
            list.selected_text(SelectionFormat::Source),
            "- [x] done\n- [ ] todo\n"
        );
    }

    #[test]
    fn blockquote_selected_source_prefixes_gt() {
        let quote = BlockNode::Blockquote {
            span: None,
            children: vec![BlockNode::Paragraph(selected_paragraph("quoted text"))],
        };
        assert_eq!(
            quote.selected_text(SelectionFormat::Source),
            "> quoted text\n"
        );
    }

    #[test]
    fn table_selected_source_pipes_cells_with_alignment_row() {
        let cell = |text: &str| TableCell {
            children: selected_paragraph(text),
            width: None,
        };
        let table = Table {
            children: vec![
                TableRow {
                    children: vec![cell("Name"), cell("Age")],
                },
                TableRow {
                    children: vec![cell("Alice"), cell("30")],
                },
            ],
            column_aligns: vec![ColumnumnAlign::Left, ColumnumnAlign::Right],
            span: None,
            table_data_cache: TableDataCache::default(),
            column_widths_cache: TableColumnWidthsCache::default(),
            last_row_open: false,
        };
        let block = BlockNode::Table(table);
        assert_eq!(
            block.selected_text(SelectionFormat::Source),
            "| Name | Age |\n| :-- | --: |\n| Alice | 30 |\n"
        );
    }

    /// A cell holding plain text, as `Table::to_markdown` and
    /// `Table::table_data` see it (neither needs a selection).
    fn plain_cell(text: &str) -> TableCell {
        TableCell {
            children: Paragraph::new(text.to_string()),
            width: None,
        }
    }

    fn table_of(rows: Vec<Vec<TableCell>>, column_aligns: Vec<ColumnumnAlign>) -> Table {
        Table {
            children: rows
                .into_iter()
                .map(|children| TableRow { children })
                .collect(),
            column_aligns,
            span: None,
            table_data_cache: TableDataCache::default(),
            column_widths_cache: TableColumnWidthsCache::default(),
            last_row_open: false,
        }
    }

    #[test]
    fn table_to_markdown_pipes_cells_with_alignment_row() {
        let table = table_of(
            vec![
                vec![plain_cell("Name"), plain_cell("Age"), plain_cell("Score")],
                vec![plain_cell("Alice"), plain_cell("30"), plain_cell("9.5")],
            ],
            vec![
                ColumnumnAlign::Left,
                ColumnumnAlign::Center,
                ColumnumnAlign::Right,
            ],
        );

        assert_eq!(
            table.to_markdown(),
            "| Name | Age | Score |\n| :-- | :-: | --: |\n| Alice | 30 | 9.5 |"
        );
        // The block arm delegates to it.
        assert_eq!(
            BlockNode::Table(table.clone()).to_markdown(),
            table.to_markdown()
        );
    }

    #[test]
    fn table_to_markdown_keeps_outer_pipes_for_a_single_column() {
        let table = table_of(
            vec![vec![plain_cell("Symbol")], vec![plain_cell("TSLA.US")]],
            vec![ColumnumnAlign::Left],
        );

        assert_eq!(table.to_markdown(), "| Symbol |\n| :-- |\n| TSLA.US |");
    }

    #[test]
    fn table_to_markdown_escapes_pipes_and_keeps_inline_marks() {
        let bold = TableCell {
            children: paragraph_with_children(vec![
                InlineNode::new("bold").marks(vec![(0..4, TextMark::default().bold())]),
            ]),
            width: None,
        };
        let table = table_of(
            vec![
                vec![plain_cell("a | b"), plain_cell("plain")],
                vec![plain_cell("c"), bold],
            ],
            vec![ColumnumnAlign::Left, ColumnumnAlign::Left],
        );

        assert_eq!(
            table.to_markdown(),
            "| a \\| b | plain |\n| :-- | :-- |\n| c | **bold** |"
        );
    }

    #[test]
    fn table_data_snapshots_plain_cells_and_markdown() {
        let mut table = table_of(
            vec![
                vec![plain_cell("  Name  "), plain_cell("Age")],
                vec![plain_cell("Alice"), plain_cell("30")],
            ],
            vec![ColumnumnAlign::Left, ColumnumnAlign::Right],
        );
        table.span = Some(Span { start: 4, end: 42 });

        let data = table.table_data();
        assert_eq!(data.headers, vec!["Name", "Age"]);
        assert_eq!(data.rows, vec![vec!["Alice", "30"]]);
        assert_eq!(data.markdown, table.to_markdown());
        assert_eq!(data.span, Some(4..42));
    }

    #[test]
    fn cloned_table_keeps_cached_table_data() {
        // A block cloned to be changed must reuse the cached snapshot instead
        // of rebuilding it.
        let table = table_of(
            vec![vec![plain_cell("Name")], vec![plain_cell("Alice")]],
            vec![ColumnumnAlign::Left],
        );
        let data = table.cached_table_data();

        let cloned = table.clone();
        assert!(Arc::ptr_eq(&data, &cloned.cached_table_data()));
    }

    #[test]
    fn table_data_handles_tables_without_rows() {
        // Header only: still a valid table, with no data rows.
        let header_only = table_of(
            vec![vec![plain_cell("Name"), plain_cell("Age")]],
            vec![ColumnumnAlign::Left, ColumnumnAlign::Left],
        );
        let data = header_only.table_data();
        assert_eq!(data.headers, vec!["Name", "Age"]);
        assert!(data.rows.is_empty());
        assert_eq!(data.markdown, "| Name | Age |\n| :-- | :-- |");

        // No rows at all (a table still streaming in): an empty snapshot.
        assert_eq!(Table::default().table_data(), TableData::default());
    }

    #[test]
    fn test_image_node_source() {
        use gpui::{ImageFormat, ImageSource, Resource};

        fn image_node(url: &str) -> ImageNode {
            ImageNode {
                url: url.into(),
                ..Default::default()
            }
        }

        // Document-provided values stay URI-backed, including `file://` and
        // scheme-less strings, so the document never gets implicit
        // filesystem access through `Resource::Embedded`.
        fn assert_uri(url: &str) {
            match image_node(url).source() {
                ImageSource::Resource(Resource::Uri(uri)) => assert_eq!(uri.as_ref(), url),
                _ => panic!("expected Uri for {url:?}"),
            }
        }
        assert_uri("https://example.com/logo.png");
        assert_uri("http://example.com/logo.png");
        assert_uri("assets/readme-header-light.svg");
        assert_uri("./images/a.png");
        assert_uri("../images/a.png");
        assert_uri("/absolute/path/logo.svg");
        assert_uri("file:///absolute/path/logo.svg");
        assert_uri(r"C:\images\logo.png");
        assert_uri("docs/a:b.png");
        assert_uri("data:text/plain;base64,aGVsbG8=");

        // A `data:` image is decoded once and the same decoded image is
        // handed to every render.
        let node = image_node("data:image/png;base64,iVBORw0KGgo=");
        let ImageSource::Image(first) = node.source() else {
            panic!("expected an embedded image");
        };
        assert_eq!(first.format(), ImageFormat::Png);
        assert_eq!(first.bytes(), b"\x89PNG\r\n\x1a\n");
        let ImageSource::Image(second) = node.source() else {
            panic!("expected an embedded image");
        };
        assert!(Arc::ptr_eq(&first, &second));
    }

    fn image_paragraph(alt: &str, url: &str) -> Paragraph {
        let image = ImageNode {
            url: url.into(),
            alt: Some(alt.into()),
            ..Default::default()
        };
        Paragraph {
            span: None,
            children: vec![InlineNode::image(image)],
            link_refs: HashMap::new(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: ParagraphRenderCache::default(),
        }
    }

    /// Every mark round-trips, including the two Markdown has no plain syntax
    /// for.
    #[test]
    fn marks_round_trip_through_reconstruction() {
        let wrap = |mark: TextMark| reconstruct_markdown("x", &[(0..1, mark)], 0..1);

        assert_eq!(wrap(TextMark::default().bold()), "**x**");
        assert_eq!(wrap(TextMark::default().italic()), "*x*");
        assert_eq!(wrap(TextMark::default().code()), "`x`");
        assert_eq!(wrap(TextMark::default().strikethrough()), "~~x~~");
        assert_eq!(
            wrap(TextMark::default().highlight(gpui::rgb(0xfef08a).into())),
            "==x=="
        );
        // No Markdown syntax for underline, so it keeps the tag it came from.
        assert_eq!(wrap(TextMark::default().underline()), "<u>x</u>");

        // A link keeps its title, which Markdown carries after the URL.
        assert_eq!(
            wrap(TextMark::default().link(LinkMark {
                url: "https://example.com".into(),
                title: Some("Tip".into()),
                ..Default::default()
            })),
            "[x](https://example.com \"Tip\")"
        );
    }

    /// A block the selection covers whole comes straight from the source, so it
    /// keeps what the author wrote instead of a normalized reconstruction.
    #[test]
    fn document_selected_source_slices_covered_blocks_from_the_source() {
        use crate::text::document::ParsedDocument;

        // `_italic_`, the `3.` start and the column padding all survive only
        // because the block is copied, not rebuilt.
        let source = "start\n\n3. _one_\n4. two\n\n---\n\nend";
        let list = "3. _one_\n4. two";
        let list_start = source.find(list).unwrap();
        let rule_start = source.find("---").unwrap();

        let document = ParsedDocument {
            source: source.into(),
            blocks: vec![
                BlockNode::Paragraph(selected_paragraph("start")),
                BlockNode::List {
                    ordered: true,
                    start: Some(3),
                    children: vec![],
                    span: Some(Span {
                        start: list_start,
                        end: list_start + list.len(),
                    }),
                },
                BlockNode::HorizontalRule {
                    span: Some(Span {
                        start: rule_start,
                        end: rule_start + 3,
                    }),
                },
                BlockNode::Paragraph(selected_paragraph("end")),
            ]
            .into_iter()
            .map(Arc::new)
            .collect::<Vec<_>>()
            .into(),
        };

        assert_eq!(
            document.selected_text(SelectionFormat::Source, None),
            "start\n\n3. _one_\n4. two\n\n---\n\nend"
        );
    }

    #[test]
    fn document_selected_source_includes_enclosed_image() {
        use crate::text::document::ParsedDocument;

        // A standalone image between two selected paragraphs is covered by the
        // selection, so it is copied whole even though it holds no selection of
        // its own — straight out of the source the parser located it in.
        let source = "before\n\n![alt](https://example.com/i.png)\n\nafter";
        let image_markdown = "![alt](https://example.com/i.png)";
        let start = source.find(image_markdown).unwrap();
        let mut image = image_paragraph("alt", "https://example.com/i.png");
        image.span = Some(Span {
            start,
            end: start + image_markdown.len(),
        });

        let document = ParsedDocument {
            source: source.into(),
            blocks: vec![
                BlockNode::Paragraph(selected_paragraph("before")),
                BlockNode::Paragraph(image),
                BlockNode::Paragraph(selected_paragraph("after")),
            ]
            .into_iter()
            .map(Arc::new)
            .collect::<Vec<_>>()
            .into(),
        };
        assert_eq!(
            document.selected_text(SelectionFormat::Source, None),
            "before\n\n![alt](https://example.com/i.png)\n\nafter"
        );
    }

    #[test]
    fn document_selected_source_drops_unenclosed_image() {
        use crate::text::document::ParsedDocument;

        // An image after the only selected block, with nothing selected after
        // it, is not enclosed and is dropped.
        let document = ParsedDocument {
            source: String::new().into(),
            blocks: vec![
                BlockNode::Paragraph(selected_paragraph("before")),
                BlockNode::Paragraph(image_paragraph("alt", "u")),
            ]
            .into_iter()
            .map(Arc::new)
            .collect::<Vec<_>>()
            .into(),
        };
        assert_eq!(
            document.selected_text(SelectionFormat::Source, None),
            "before"
        );
    }

    fn selected_code_block(code: &str, lang: Option<&str>) -> BlockNode {
        let block = CodeBlock::new(
            code.to_string().into(),
            lang.map(|l| l.to_string().into()),
            None::<Span>,
        );
        if let Ok(mut state) = block.state.lock() {
            let len = state.text.len();
            state.selection = Some((0..len).into());
        }
        BlockNode::CodeBlock(block)
    }

    #[test]
    fn code_block_selected_source_wraps_in_fence_with_lang() {
        let block = selected_code_block("let x = 1;\n", Some("rust"));
        let code = block.selected_text(SelectionFormat::Plain);
        let code_trimmed = code.trim_end_matches('\n');
        // The source wraps the (trailing-newline-trimmed) selected code in a
        // fenced block carrying the language; the block arm adds one trailing
        // newline.
        assert_eq!(
            block.selected_text(SelectionFormat::Source),
            format!("```rust\n{}\n```\n", code_trimmed)
        );
        assert!(
            block
                .selected_text(SelectionFormat::Source)
                .starts_with("```rust\n")
        );
        assert!(
            block
                .selected_text(SelectionFormat::Source)
                .trim_end()
                .ends_with("\n```")
        );
    }

    #[test]
    fn code_block_selected_source_without_lang() {
        let block = selected_code_block("plain\n", None);
        let code_trimmed = block.selected_text(SelectionFormat::Plain);
        let code_trimmed = code_trimmed.trim_end_matches('\n');
        assert_eq!(
            block.selected_text(SelectionFormat::Source),
            format!("```\n{}\n```\n", code_trimmed)
        );
    }

    #[test]
    fn document_selected_source_joins_blocks_with_blank_line() {
        use crate::text::document::ParsedDocument;

        // A heading, a paragraph, and a two-item ordered list, each fully
        // selected. Top-level blocks must be separated by a blank line so the
        // copied Markdown re-renders with the same structure.
        let document = ParsedDocument {
            source: String::new().into(),
            blocks: vec![
                BlockNode::Heading {
                    level: 1,
                    children: selected_paragraph("Title"),
                    span: None,
                },
                BlockNode::Paragraph(selected_paragraph("A paragraph.")),
                selected_code_block("let x = 1;\n", Some("rust")),
                BlockNode::List {
                    ordered: true,
                    start: Some(1),
                    span: None,
                    children: vec![
                        BlockNode::ListItem {
                            children: vec![BlockNode::Paragraph(selected_paragraph("one"))],
                            spread: false,
                            checked: None,
                            span: None,
                        },
                        BlockNode::ListItem {
                            children: vec![BlockNode::Paragraph(selected_paragraph("two"))],
                            spread: false,
                            checked: None,
                            span: None,
                        },
                    ],
                },
            ]
            .into_iter()
            .map(Arc::new)
            .collect::<Vec<_>>()
            .into(),
        };

        assert_eq!(
            document.selected_text(SelectionFormat::Source, None),
            "# Title\n\nA paragraph.\n\n```rust\nlet x = 1;\n```\n\n1. one\n2. two"
        );
    }

    #[test]
    fn table_rows_at_the_frames_corners_take_its_radius_less_the_border() {
        let mut frame = StyleRefinement::default();
        frame.corner_radii.top_left = Some(px(6.).into());
        frame.corner_radii.top_right = Some(px(6.).into());
        frame.corner_radii.bottom_left = Some(px(6.).into());
        frame.corner_radii.bottom_right = Some(rems(0.5).into());
        let corners = |row, count| table_row_corners(&frame, row, count, px(16.));
        let top = Corners {
            top_left: px(5.),
            top_right: px(5.),
            bottom_left: px(0.),
            bottom_right: px(0.),
        };
        let bottom = Corners {
            top_left: px(0.),
            top_right: px(0.),
            bottom_left: px(5.),
            bottom_right: px(7.),
        };

        assert_eq!(corners(0, 3), top);
        assert_eq!(corners(1, 3), Corners::all(px(0.)));
        assert_eq!(corners(2, 3), bottom);
        // A table with only its header row touches all four corners.
        assert_eq!(
            corners(0, 1),
            Corners {
                top_left: px(5.),
                top_right: px(5.),
                bottom_left: px(5.),
                bottom_right: px(7.),
            }
        );
        // A frame without a radius keeps square rows.
        assert_eq!(
            table_row_corners(&StyleRefinement::default(), 0, 1, px(16.)),
            Corners::all(px(0.))
        );
    }

    #[test]
    fn code_block_equality_includes_code_content() {
        let first = CodeBlock::new("let value = 1;".into(), Some("rust".into()), None::<Span>);
        let second = CodeBlock::new("let value = 2;".into(), Some("rust".into()), None::<Span>);

        assert_ne!(first, second);
    }
}
