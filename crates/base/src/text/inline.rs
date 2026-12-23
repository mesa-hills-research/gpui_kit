use gpui::Corners;
use std::{
    cell::RefCell,
    collections::HashMap,
    mem,
    ops::Range,
    rc::Rc,
    sync::{Arc, Mutex, Weak},
};

use gpui::{
    App, BorderStyle, Bounds, ClickEvent, CursorStyle, Edges, Element, ElementId, FontFeatures,
    GlobalElementId, Half, HighlightStyle, Hitbox, HitboxBehavior, InspectorElementId, IntoElement,
    LayoutId, MouseButton, MouseClickEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, SharedString, StyledText, TextAlign, TextLayout, TextRun, TextStyle, Window, WindowId,
    point, px, quad, size,
};

use crate::{
    GlobalState, TextSelection,
    input::Selection,
    text::TextViewMultiClickKind,
    text::announced::LinkPlaces,
    text::link_hover::{LinkAtPoint, LinkHover, LinkTargetFn},
    text::node::CodeBlockHighlights,
    text::node::LinkMark,
    text::range_highlight::{HighlightPaint, RevealAt},
    text::selection::word_range_at,
    text::state::LineSpan,
    text::text_view::{LinkClickHandlerFn, handle_link_click},
    text_selection::text_rows_extent,
};

/// The style applied to one range of inline text.
///
/// [`HighlightStyle`] has no font family. Store the family for inline code
/// separately. `None` inherits the enclosing text style's family.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct InlineHighlight {
    pub(super) style: HighlightStyle,
    pub(super) font_family: Option<SharedString>,
    /// The OpenType features of `font_family`. `None` keeps the features of
    /// the enclosing text style.
    pub(super) font_features: Option<FontFeatures>,
    pub(super) font_size_scale: Option<f32>,
}

impl InlineHighlight {
    /// Layers `other` over `self`, the way [`HighlightStyle::highlight`] does.
    fn highlight(mut self, other: &InlineHighlight) -> Self {
        self.style = self.style.highlight(other.style);
        if other.font_family.is_some() {
            self.font_family = other.font_family.clone();
        }
        if other.font_features.is_some() {
            self.font_features = other.font_features.clone();
        }
        if other.font_size_scale.is_some() {
            self.font_size_scale = other.font_size_scale;
        }
        self
    }
}

impl From<HighlightStyle> for InlineHighlight {
    fn from(style: HighlightStyle) -> Self {
        Self {
            style,
            font_family: None,
            font_features: None,
            font_size_scale: None,
        }
    }
}

/// Merges two highlight lists over one text into non-overlapping ranges,
/// cutting at every endpoint of every input range. Same sweep as
/// [`gpui::combine_highlights`], for [`InlineHighlight`] payloads.
pub(super) fn combine_highlights(
    a: impl IntoIterator<Item = (Range<usize>, InlineHighlight)>,
    b: impl IntoIterator<Item = (Range<usize>, InlineHighlight)>,
) -> Vec<(Range<usize>, InlineHighlight)> {
    let mut endpoints = Vec::new();
    let mut highlights = Vec::new();
    for (range, highlight) in a.into_iter().chain(b) {
        if !range.is_empty() {
            let id = highlights.len();
            endpoints.push((range.start, id, true));
            endpoints.push((range.end, id, false));
            highlights.push(highlight);
        }
    }
    endpoints.sort_unstable_by_key(|(position, _, _)| *position);

    let mut combined = Vec::new();
    let mut active: Vec<usize> = Vec::new();
    let mut ix = 0;
    for (position, id, is_start) in endpoints {
        if position > ix && !active.is_empty() {
            let style = active.iter().fold(InlineHighlight::default(), |acc, id| {
                acc.highlight(&highlights[*id])
            });
            combined.push((ix..position, style));
        }
        ix = position;
        if is_start {
            active.push(id);
        } else {
            active.retain(|active_id| *active_id != id);
        }
    }
    combined
}

/// Merge highlights from the next inline node (`next`) into the paragraph's
/// accumulated `highlights` as [`combine_highlights`] would.
///
/// The highlights of a node lie past those of the nodes before it, so they
/// are combined among themselves and appended. Combining every node's with
/// all of the paragraph's so far took time in proportion to the square of
/// the paragraph's length, tens of milliseconds a frame for a long one.
pub(super) fn append_highlights(
    highlights: &mut Vec<(Range<usize>, InlineHighlight)>,
    next: Vec<(Range<usize>, InlineHighlight)>,
) {
    if next.is_empty() {
        return;
    }
    let next = combine_highlights(Vec::new(), next);
    let follows = match (highlights.last(), next.first()) {
        (Some((last, _)), Some((first, _))) => last.end <= first.start,
        _ => true,
    };
    if follows {
        highlights.extend(next);
    } else {
        *highlights = combine_highlights(std::mem::take(highlights), next);
    }
}

/// Apply the streamed fade to `highlights`. Fade each range's text and
/// background together so an inline code background won't appear before the
/// text.
pub(super) fn fade_highlights(
    highlights: Vec<(Range<usize>, InlineHighlight)>,
    fades: &[(Range<usize>, f32)],
) -> Vec<(Range<usize>, InlineHighlight)> {
    if fades.is_empty() {
        return highlights;
    }
    let fade_highlights = fades.iter().map(|(range, fade_out)| {
        (
            range.clone(),
            InlineHighlight::from(HighlightStyle {
                fade_out: Some(*fade_out),
                ..Default::default()
            }),
        )
    });
    let mut combined = combine_highlights(highlights, fade_highlights);
    for (_, highlight) in &mut combined {
        if let Some(fade_out) = highlight.style.fade_out
            && let Some(background) = highlight.style.background_color.as_mut()
        {
            background.fade_out(fade_out);
        }
    }
    combined
}

/// Build [`TextRun`]s for `text_len` bytes of inline text. Each highlight
/// refines `default_style` over its range. Shape the run with the highlight's
/// font family or features if specified.
pub(super) fn text_runs(
    text_len: usize,
    default_style: &TextStyle,
    highlights: &[(Range<usize>, InlineHighlight)],
) -> Vec<TextRun> {
    runs_from(
        text_len,
        default_style,
        highlights.len(),
        highlights.iter().map(|(range, highlight)| {
            (
                range,
                &highlight.style,
                highlight.font_family.as_ref(),
                highlight.font_features.as_ref(),
            )
        }),
    )
}

/// [`text_runs`] for the ranges and styles `highlights` yields, of which
/// there are `count`.
fn runs_from<'a>(
    text_len: usize,
    default_style: &TextStyle,
    count: usize,
    highlights: impl Iterator<
        Item = (
            &'a Range<usize>,
            &'a HighlightStyle,
            Option<&'a SharedString>,
            Option<&'a FontFeatures>,
        ),
    >,
) -> Vec<TextRun> {
    // Highlights usually leave a few gaps between them, each one more run.
    // Twice their count was a large overestimate for a long code block,
    // whose highlights cover all of it.
    let mut runs = Vec::with_capacity(count + count / 8 + 1);
    let plain = default_style.to_run(0);
    let plain_run = |len: usize| TextRun {
        len,
        ..plain.clone()
    };
    let mut ix = 0;
    for (range, style, font_family, font_features) in highlights {
        if ix < range.start {
            runs.push(plain_run(range.start - ix));
        }
        let mut run = highlighted_run(&plain, style, range.len());
        if let Some(family) = font_family {
            run.font.family = family.clone();
        }
        if let Some(features) = font_features {
            run.font.features = features.clone();
        }
        runs.push(run);
        ix = range.end;
    }
    if ix < text_len {
        runs.push(plain_run(text_len - ix));
    }
    runs
}

/// `plain` with `style` over it, `len` bytes long. This is the run of
/// `TextStyle::highlight(style).to_run(len)` for the text style `plain` was
/// made of, without copying the whole text style for every highlight.
fn highlighted_run(plain: &TextRun, style: &HighlightStyle, len: usize) -> TextRun {
    let mut run = TextRun {
        len,
        ..plain.clone()
    };
    if let Some(weight) = style.font_weight {
        run.font.weight = weight;
    }
    if let Some(font_style) = style.font_style {
        run.font.style = font_style;
    }
    if let Some(color) = style.color {
        run.color = run.color.blend(color);
    }
    if let Some(factor) = style.fade_out {
        run.color.fade_out(factor);
    }
    if let Some(background_color) = style.background_color {
        run.background_color = Some(background_color);
    }
    if let Some(underline) = style.underline {
        run.underline = Some(underline);
    }
    if let Some(strikethrough) = style.strikethrough {
        run.strikethrough = Some(strikethrough);
    }
    run
}

/// What an [`Inline`] styles its text with.
pub(super) enum InlineStyles {
    /// Highlights built for this element.
    Highlights(Vec<(Range<usize>, InlineHighlight)>),
    /// A code block's syntax highlights, shared with the block, which keeps
    /// them between frames.
    Code(CodeBlockHighlights),
}

impl InlineStyles {
    fn runs(&self, text_len: usize, default_style: &TextStyle) -> Vec<TextRun> {
        match self {
            Self::Highlights(highlights) => text_runs(text_len, default_style, highlights),
            Self::Code(highlights) => runs_from(
                text_len,
                default_style,
                highlights.len(),
                highlights
                    .iter()
                    .map(|(range, style)| (range, style, None, None)),
            ),
        }
    }

    /// The code highlights, when these are the ones of a code block.
    fn code_highlights_id(&self) -> Option<u64> {
        match self {
            Self::Highlights(_) => None,
            Self::Code(highlights) => Some(highlights.id()),
        }
    }
}

impl From<Vec<(Range<usize>, InlineHighlight)>> for InlineStyles {
    fn from(highlights: Vec<(Range<usize>, InlineHighlight)>) -> Self {
        Self::Highlights(highlights)
    }
}

/// Splits text into contiguous ranges sharing one font size. GPUI runs can
/// vary the font but not its size, so each range needs its own shaped line.
pub(super) fn text_size_ranges(
    text_len: usize,
    highlights: &[(Range<usize>, InlineHighlight)],
) -> Vec<(Range<usize>, f32)> {
    let mut ranges: Vec<(Range<usize>, f32)> = Vec::new();
    let mut push = |range: Range<usize>, scale: f32| {
        if range.is_empty() {
            return;
        }
        if let Some((last, last_scale)) = ranges.last_mut()
            && *last_scale == scale
            && last.end == range.start
        {
            last.end = range.end;
        } else {
            ranges.push((range, scale));
        }
    };
    let mut cursor = 0;
    for (range, highlight) in highlights {
        push(cursor..range.start, 1.);
        push(range.clone(), highlight.font_size_scale.unwrap_or(1.));
        cursor = range.end;
    }
    push(cursor..text_len, 1.);
    ranges
}

/// A inline element used to render a inline text and support selectable.
///
/// All text in TextView (including the CodeBlock) used this for text rendering.
pub(super) struct Inline {
    text: SharedString,
    links: Rc<Vec<(Range<usize>, LinkMark)>>,
    styles: InlineStyles,
    styled_text: StyledText,
    /// The resolved style from a parent deferred layout, when there is one.
    text_style: Option<TextStyle>,
    paint_origin: Option<Point<Pixels>>,
    selection_bounds: Option<Bounds<Pixels>>,
    selection_source: Option<(Arc<Mutex<InlineState>>, Range<usize>)>,
    /// Range highlights, whose backgrounds are painted behind the text and
    /// whose text colors its glyphs are painted in.
    range_highlights: Vec<(Range<usize>, HighlightPaint)>,
    /// The start of a pending reveal, when it is in this text.
    reveal: Option<RevealAt>,
    link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    link_target: Option<Arc<LinkTargetFn>>,
    /// Tells this text from the others in the document, from one frame to the next.
    link_hover_id: ElementId,
    link_hover: Option<LinkHover>,
    /// Gets the places of the links for a screen reader.
    link_places: Option<LinkPlaces>,
    /// What this frame's layout was shaped with, to hand the shaped text to
    /// the next frame (see [`RetainedLayout`]).
    retained_key: Option<(Vec<TextRun>, TextStyle, Option<u64>)>,
    /// The shaped text is in the table, not in `styled_text`, until paint
    /// takes it back.
    handed_over: bool,

    state: Arc<Mutex<InlineState>>,
}

/// The inline text state, used RefCell to keep the selection state.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct InlineState {
    /// The text that actually rendering, matched with selection.
    pub(super) text: SharedString,
    pub(super) selection: Option<Selection>,
}

/// One frame's [`StyledText`], kept for the next frame's [`Inline`] of the
/// same [`InlineState`].
///
/// [`TextLayout`] caches the size and shaped lines from its last measurement.
/// Reuse the `StyledText` across frames so a measurement at the same wrap width
/// can use that cache. Otherwise each scroll frame would allocate a line
/// wrapper and hash every visible paragraph to look up its shaping.
///
/// Reuse requires the same text, runs (colors, fades, and fonts), and text
/// style (font size and line height). A different wrap width still makes
/// `TextLayout` reshape the text.
///
/// `InlineState` passes through the background parser, but `StyledText`
/// contains an `Rc` and stays on the main thread. Store layouts in a
/// thread-local table indexed by state address. A `Weak` distinguishes the
/// original state from a new one at the same address.
///
/// A layout no frame takes for [`RETAINED_UNUSED_FRAMES`] frames of its
/// window is dropped. A list keeps the states of rows it no longer lays out,
/// so without that a transcript scrolled from top to bottom kept the shaped
/// text of every row it passed.
struct RetainedLayout {
    state: Weak<Mutex<InlineState>>,
    styled_text: StyledText,
    text: SharedString,
    runs: Vec<TextRun>,
    text_style: TextStyle,
    /// The [`CodeBlockHighlights::id`] the runs were built from, when they
    /// were built from a code block's highlights. Next frame those are
    /// recognized by it, without building the runs again to compare them.
    code_highlights: Option<u64>,
    /// The window that laid the text out last, and its frame then.
    window: WindowId,
    frame: u64,
}

/// A window's frames that laid out text, counted at the end of each.
#[derive(Default)]
struct WindowFrames {
    frame: u64,
    end_scheduled: bool,
}

/// The layouts the previous frame left, by the address of their state, with
/// the bytes of text they hold.
#[derive(Default)]
struct RetainedLayouts {
    layouts: HashMap<usize, RetainedLayout>,
    frames: HashMap<WindowId, WindowFrames>,
    text_bytes: usize,
    /// The number of entries at which dead entries are swept next.
    sweep_at_count: usize,
    /// The text bytes at which dead entries are swept next.
    sweep_at_bytes: usize,
    /// How many sweeps there were.
    #[cfg(test)]
    sweeps: usize,
}

thread_local! {
    static RETAINED_LAYOUTS: RefCell<RetainedLayouts> = RefCell::default();
}

/// Dead entries (states that were dropped without a final paint, e.g. a
/// replaced document) are swept once the table holds this many entries, or
/// twice the entries that were live at the last sweep, whichever is more.
/// A long document on screen holds thousands of live entries, and a fixed
/// count swept the whole table on every insert past it.
const RETAINED_SWEEP_AT: usize = 4096;
/// Dead entries are also swept once the table holds this many bytes of
/// text, or twice the bytes the live entries held at the last sweep,
/// whichever is more. A streamed block is a new state with every chunk, and
/// the old state's layout stays behind dead. For a long code block that is
/// megabytes a chunk, which a count of entries alone let pile up by the
/// thousand.
const RETAINED_SWEEP_BYTES: usize = 256 * 1024;
/// A layout its window's frames haven't laid out for this many frames, a
/// second at 60 frames a second, is dropped. Only frames that lay out some
/// text count, so a window that animates nothing else keeps its layouts.
const RETAINED_UNUSED_FRAMES: u64 = 60;
/// How often, in a window's frames, its unused layouts are looked for.
const RETAINED_EVICT_EVERY: u64 = 20;

impl RetainedLayouts {
    /// The frame `window` is laying out, and whether the end of that frame
    /// is still to be scheduled.
    fn begin_frame(&mut self, window: WindowId) -> (u64, bool) {
        let frames = self.frames.entry(window).or_default();
        let schedule = !mem::replace(&mut frames.end_scheduled, true);
        (frames.frame, schedule)
    }

    /// Counts a frame of `window` that laid out text, and every few frames
    /// drops the window's layouts that have gone unused.
    fn end_frame(&mut self, window: WindowId) {
        let frames = self.frames.entry(window).or_default();
        frames.end_scheduled = false;
        frames.frame += 1;
        let frame = frames.frame;
        if frame % RETAINED_EVICT_EVERY != 0 {
            return;
        }
        self.layouts.retain(|_, retained| {
            retained.state.strong_count() > 0
                && (retained.window != window || frame - retained.frame <= RETAINED_UNUSED_FRAMES)
        });
        self.text_bytes = self
            .layouts
            .values()
            .map(|retained| retained.text.len())
            .sum();
        self.sweep_at_count = self.sweep_at_count.min(self.layouts.len() * 2);
        self.sweep_at_bytes = self.sweep_at_bytes.min(self.text_bytes * 2);
    }

    fn remove(&mut self, key: usize) -> Option<RetainedLayout> {
        let retained = self.layouts.remove(&key)?;
        self.text_bytes -= retained.text.len();
        Some(retained)
    }

    fn insert(&mut self, key: usize, retained: RetainedLayout) {
        if self.layouts.len() >= self.sweep_at_count.max(RETAINED_SWEEP_AT)
            || self.text_bytes >= self.sweep_at_bytes.max(RETAINED_SWEEP_BYTES)
        {
            self.layouts
                .retain(|_, retained| retained.state.strong_count() > 0);
            self.text_bytes = self
                .layouts
                .values()
                .map(|retained| retained.text.len())
                .sum();
            self.sweep_at_count = self.layouts.len() * 2;
            self.sweep_at_bytes = self.text_bytes * 2;
            #[cfg(test)]
            {
                self.sweeps += 1;
            }
        }
        self.text_bytes += retained.text.len();
        if let Some(replaced) = self.layouts.insert(key, retained) {
            self.text_bytes -= replaced.text.len();
        }
    }
}

fn state_key(state: &Arc<Mutex<InlineState>>) -> usize {
    Arc::as_ptr(state) as usize
}

/// Takes the layout retained for `state`, if the previous frame left one.
fn take_retained_layout(state: &Arc<Mutex<InlineState>>) -> Option<RetainedLayout> {
    RETAINED_LAYOUTS.with(|layouts| {
        let retained = layouts.borrow_mut().remove(state_key(state))?;
        // The address may belong to a new state by now.
        retained
            .state
            .upgrade()
            .is_some_and(|live| Arc::ptr_eq(&live, state))
            .then_some(retained)
    })
}

/// Whether the table already holds a layout for `state`. Layout takes the
/// previous frame's entry, so any entry found afterward came from another
/// element sharing this state in the current frame.
fn has_retained_layout(state: &Arc<Mutex<InlineState>>) -> bool {
    RETAINED_LAYOUTS.with(|layouts| layouts.borrow().layouts.contains_key(&state_key(state)))
}

fn retain_layout(state: &Arc<Mutex<InlineState>>, retained: RetainedLayout) {
    RETAINED_LAYOUTS.with(|layouts| layouts.borrow_mut().insert(state_key(state), retained));
}

/// The frame `window` is laying out. The first call in a frame schedules
/// the frame's end, which counts the frame and drops the window's unused
/// layouts.
fn retained_frame(window: &Window, cx: &mut App) -> (WindowId, u64) {
    let window = window.window_handle().window_id();
    let (frame, schedule) =
        RETAINED_LAYOUTS.with(|layouts| layouts.borrow_mut().begin_frame(window));
    if schedule {
        cx.defer(move |_| {
            RETAINED_LAYOUTS.with(|layouts| layouts.borrow_mut().end_frame(window));
        });
    }
    (window, frame)
}

impl InlineState {
    /// Save actually rendered text for selected text to use.
    pub(crate) fn set_text(&mut self, text: SharedString) {
        self.text = text;
    }
}

impl Inline {
    /// Save the shaped text for the next frame after prepaint (see
    /// [`RetainedLayout`]). This preserves the layout even if the element
    /// scrolls out of view before paint. Paint borrows the text back for the
    /// duration of the draw.
    ///
    /// When two elements display the same document, the table has room for only
    /// one layout per state. If another element already saved its layout this
    /// frame, keep this one locally so the element still has shaped text to
    /// paint.
    fn retain_styled_text(&mut self, window: &Window, cx: &mut App) {
        if self.handed_over || self.retained_key.is_none() || has_retained_layout(&self.state) {
            return;
        }
        let Some((runs, text_style, code_highlights)) = self.retained_key.take() else {
            return;
        };
        let (window, frame) = retained_frame(window, cx);
        retain_layout(
            &self.state,
            RetainedLayout {
                state: Arc::downgrade(&self.state),
                styled_text: mem::replace(&mut self.styled_text, StyledText::new("")),
                text: self.text.clone(),
                runs,
                text_style,
                code_highlights,
                window,
                frame,
            },
        );
        self.handed_over = true;
    }

    /// Takes the shaped text back from the table for painting. `false` when
    /// it is gone, in which case there is nothing to paint with.
    fn reclaim_styled_text(&mut self) -> bool {
        if !self.handed_over {
            return true;
        }
        let Some(retained) = take_retained_layout(&self.state) else {
            return false;
        };
        self.styled_text = retained.styled_text;
        self.retained_key = Some((retained.runs, retained.text_style, retained.code_highlights));
        self.handed_over = false;
        true
    }

    pub(super) fn new(
        state: Arc<Mutex<InlineState>>,
        links: Vec<(Range<usize>, LinkMark)>,
        styles: impl Into<InlineStyles>,
        link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    ) -> Self {
        let text = state
            .lock()
            .map(|state| state.text.clone())
            .unwrap_or_default();

        Self {
            links: Rc::new(links),
            styles: styles.into(),
            text: text.clone(),
            styled_text: StyledText::new(text),
            text_style: None,
            paint_origin: None,
            selection_bounds: None,
            selection_source: None,
            range_highlights: Vec::new(),
            reveal: None,
            link_click_handler,
            link_target: None,
            link_hover_id: ("text-links", Arc::as_ptr(&state) as usize).into(),
            link_hover: None,
            link_places: None,
            retained_key: None,
            handed_over: false,
            state,
        }
    }

    /// See [`crate::text::TextView::link_target`].
    pub(super) fn link_target(mut self, link_target: Option<Arc<LinkTargetFn>>) -> Self {
        self.link_target = link_target;
        self
    }

    pub(super) fn link_places(mut self, places: Option<LinkPlaces>) -> Self {
        self.link_places = places;
        self
    }

    /// Tells this text from the others in the document. Without it, the text loses the tooltip of a link when
    /// the document is parsed again.
    pub(super) fn link_hover_id(mut self, id: impl Into<ElementId>) -> Self {
        self.link_hover_id = id.into();
        self
    }

    /// Use the resolved style captured by a deferred parent layout.
    pub(super) fn text_style(mut self, text_style: TextStyle) -> Self {
        self.text_style = Some(text_style);
        self
    }

    /// Preserve the shared inline-flow baseline through GPUI's element-bound snapping.
    pub(super) fn paint_origin(mut self, origin: Point<Pixels>) -> Self {
        self.paint_origin = Some(origin);
        self
    }

    pub(super) fn selection_bounds(mut self, bounds: Bounds<Pixels>) -> Self {
        self.selection_bounds = Some(bounds);
        self
    }

    pub(super) fn selection_source(
        mut self,
        state: Arc<Mutex<InlineState>>,
        range: Range<usize>,
    ) -> Self {
        self.selection_source = Some((state, range));
        self
    }

    /// Paint the backgrounds of `range_highlights` behind the text, and the
    /// glyphs they cover in their text colors. Neither is part of the text
    /// runs, so changing them does not lay the text out again.
    pub(super) fn range_highlights(
        mut self,
        range_highlights: Vec<(Range<usize>, HighlightPaint)>,
    ) -> Self {
        self.range_highlights = range_highlights;
        self
    }

    /// Scroll the line `reveal` starts on into view during prepaint.
    pub(super) fn reveal(mut self, reveal: Option<RevealAt>) -> Self {
        self.reveal = reveal;
        self
    }

    /// Ask the enclosing list to scroll the line of the pending reveal into
    /// view, and report where it is and whether it is inside the visible
    /// area.
    fn request_reveal(&self, window: &mut Window) {
        let Some(reveal) = &self.reveal else {
            return;
        };
        let text_layout = self.styled_text.layout();
        let bounds = text_layout.bounds();
        let line_height = text_layout.line_height();
        let glyphs = glyph_boxes(
            text_layout,
            window.text_style().text_align,
            bounds.size.width,
        );
        // Glyph at the text offset. For a line break or other text without its
        // own glyph, use the next glyph or the last one if none follows.
        let offset = reveal.offset();
        let (row, left, right) = range_boxes(&glyphs, offset..offset + 1)
            .first()
            .copied()
            .or_else(|| {
                glyphs
                    .iter()
                    .find(|glyph| glyph.text.start >= offset)
                    .or(glyphs.last())
                    .map(|glyph| (glyph.row, glyph.left, glyph.right))
            })
            .unwrap_or((0, Pixels::ZERO, Pixels::ZERO));
        let line = Bounds::from_corners(
            point(
                bounds.left() + left,
                bounds.top() + line_height * row as f32,
            ),
            point(
                bounds.left() + right.max(left + px(1.)),
                bounds.top() + line_height * (row + 1) as f32,
            ),
        );
        window.request_autoscroll(line);
        // A list scrolls the line to its edge, which layout may miss by a
        // fraction of a pixel.
        let visible = window.content_mask().bounds.dilate(px(0.5));
        reveal.report(
            line,
            line.top() >= visible.top() && line.bottom() <= visible.bottom(),
        );
    }

    /// Get link at given mouse position.
    fn link_for_position(
        layout: &TextLayout,
        links: &Vec<(Range<usize>, LinkMark)>,
        position: Point<Pixels>,
    ) -> Option<LinkMark> {
        let offset = layout.index_for_position(position).ok()?;
        for (range, link) in links.iter() {
            if range.contains(&offset) {
                return Some(link.clone());
            }
        }

        None
    }

    /// Get the range of the link at given mouse position.
    fn link_range_for_position(
        layout: &TextLayout,
        links: &[(Range<usize>, LinkMark)],
        position: Point<Pixels>,
    ) -> Option<Range<usize>> {
        let offset = layout.index_for_position(position).ok()?;
        links
            .iter()
            .find(|(range, _)| range.contains(&offset))
            .map(|(range, _)| range.clone())
    }

    /// The bounds of `range` on each line that it's on.
    fn line_bounds(
        layout: &TextLayout,
        glyphs: &[GlyphBox],
        range: Range<usize>,
    ) -> Vec<Bounds<Pixels>> {
        let origin = layout.bounds().origin;
        let line_height = layout.line_height();
        range_boxes(glyphs, range)
            .into_iter()
            .map(|(row, left, right)| {
                let origin = origin + point(left, line_height * row as f32);
                Bounds::new(origin, size(right - left, line_height))
            })
            .collect()
    }

    /// Reports where the links are to `places`.
    fn report_links(&self, places: &LinkPlaces, align: TextAlign) {
        let layout = self.styled_text.layout();
        let glyphs = glyph_boxes(layout, align, layout.bounds().size.width);
        let (state, start) = match &self.selection_source {
            Some((state, range)) => (state, range.start),
            None => (&self.state, 0),
        };
        for (range, _) in self.links.iter() {
            let in_source = start + range.start..start + range.end;
            for bounds in Self::line_bounds(layout, &glyphs, range.clone()) {
                places.push((Arc::as_ptr(state) as usize, in_source.clone()), bounds);
            }
        }
    }

    /// The link at `position` with its whole range, and the bounds of its line there.
    fn whole_link_at(
        layout: &TextLayout,
        align: TextAlign,
        links: &[(Range<usize>, LinkMark)],
        position: Point<Pixels>,
    ) -> Option<LinkAtPoint> {
        let offset = layout.index_for_position(position).ok()?;
        let at = links
            .iter()
            .position(|(range, _)| range.contains(&offset))?;
        let (part, link) = &links[at];
        // A part in bold is a range of its own.
        let start = links[..at].iter().rev().fold(part.start, |start, other| {
            match other.0.end == start && other.1 == *link {
                true => other.0.start,
                false => start,
            }
        });
        let end = links[at + 1..].iter().fold(part.end, |end, other| {
            match other.0.start == end && other.1 == *link {
                true => other.0.end,
                false => end,
            }
        });
        let glyphs = glyph_boxes(layout, align, layout.bounds().size.width);
        let lines = Self::line_bounds(layout, &glyphs, start..end);
        let line = lines
            .iter()
            .find(|line| line.contains(&position))
            .or(lines.first())?;
        Some((start..end, *line, link.clone()))
    }

    /// Paint selected bounds for debug.
    #[allow(unused)]
    fn paint_selected_bounds(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        window.paint_quad(gpui::PaintQuad {
            bounds,
            background: gpui::hsla(0.58, 0.85, 0.62, 0.01).into(),
            corner_radii: Corners::default(),
            border_color: gpui::transparent_black(),
            border_style: BorderStyle::default(),
            border_widths: gpui::Edges::all(px(0.)),
        });
    }

    fn layout_selections(
        &self,
        text_layout: &TextLayout,
        bounds: &Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> (bool, bool, Option<Selection>) {
        let Some(text_view_state) = GlobalState::global(cx).text_view_state() else {
            return (false, false, None);
        };

        let text_view_state = text_view_state.read(cx);
        let is_selectable = text_view_state.is_selectable();
        if !is_selectable {
            return (false, false, None);
        }

        if text_view_state.is_all_selected() {
            return (is_selectable, true, Some((0..self.text.len()).into()));
        }

        if text_view_state.preserve_inline_selection {
            let selection = if let Some((source, range)) = &self.selection_source {
                source
                    .lock()
                    .ok()
                    .and_then(|state| state.selection)
                    .and_then(|selection| {
                        let start = selection.start.max(range.start);
                        let end = selection.end.min(range.end);
                        (start < end)
                            .then(|| Selection::new(start - range.start, end - range.start))
                    })
            } else {
                self.state.lock().ok().and_then(|state| state.selection)
            };
            return (true, selection.is_some(), selection);
        }

        if let Some(selection) = text_view_state.multi_click_selection() {
            if selection.kind == TextViewMultiClickKind::Line {
                return (
                    true,
                    true,
                    selection
                        .line_bounds
                        .filter(|row| row.contains(&bounds.center()))
                        .map(|_| Selection::new(0, self.text.len())),
                );
            }
            return (
                is_selectable,
                true,
                selection_for_multi_click(
                    &self.text,
                    text_layout,
                    *bounds,
                    selection.pos,
                    selection.kind,
                )
                .map(Selection::from),
            );
        }

        let Some((selection_start, selection_end)) = text_view_state.selection_points(cx) else {
            return (is_selectable, false, None);
        };
        let line_height = window.line_height();

        // Use for debug selection bounds
        // self.paint_selected_bounds(Bounds::from_corners(selection_start, selection_end), window, cx);

        // Compute the selection from the band between `selection_start` and
        // `selection_end`. For every painted element, `position_for_index`
        // works for all glyphs, even those outside an ancestor's viewport. The
        // content mask clips pixels, not layout.
        //
        // Copy uses `InlineState.selection`. Restricting it to `content_mask`
        // would drop selected text outside the viewport, for example in a long
        // chat message or during a drag with auto-scroll.
        //
        // This doesn't bring back the clipped hit testing in #2156. Window
        // selection checks hitbox hover against visible `Inline` bounds, so a
        // selection starts only on visible text and both ends of the band are
        // on screen. Content hidden by `overflow_hidden` without scrolling
        // stays outside the band. GPUI's content mask clips highlights for
        // offscreen glyphs.
        //
        // Each character uses its row's top and height. If every row misses the
        // band, or all lie strictly inside it without an endpoint, every
        // character has the same result. Handle these cases before the
        // per-character loop. Scanning the layout twice per character took tens
        // of milliseconds per paint for one long selected code block.
        if self.text.is_empty() {
            return (true, true, None);
        }
        let (rows_top, rows_bottom) = match self.selection_bounds {
            Some(bounds) => (bounds.top(), bounds.top() + bounds.size.height),
            None => text_rows_extent(text_layout, line_height),
        };
        let band_top = selection_start.y.min(selection_end.y);
        let band_bottom = selection_start.y.max(selection_end.y);
        if rows_bottom <= band_top || rows_top > band_bottom {
            return (true, true, None);
        }
        if band_top < rows_top && band_bottom >= rows_bottom && text_layout.len() >= self.text.len()
        {
            return (true, true, Some((0..self.text.len()).into()));
        }

        let mut selection: Option<Selection> = None;
        let mut offset = 0;
        let mut chars = self.text.chars().peekable();
        while let Some(c) = chars.next() {
            let Some(pos) = text_layout.position_for_index(offset) else {
                offset += c.len_utf8();
                continue;
            };

            let next_offset = offset + c.len_utf8();
            let mut char_width = line_height.half();
            if let Some(next_pos) = text_layout.position_for_index(next_offset) {
                if next_pos.y == pos.y {
                    char_width = next_pos.x - pos.x;
                }
            }

            let selection_pos = self
                .selection_bounds
                .map_or(pos, |bounds| point(pos.x, bounds.top()));
            let selection_height = self
                .selection_bounds
                .map_or(line_height, |bounds| bounds.size.height);
            if point_in_text_selection(
                selection_pos,
                char_width,
                selection_start,
                selection_end,
                selection_height,
            ) {
                if selection.is_none() {
                    selection = Some((offset..offset).into());
                }

                if let Some(selection) = selection.as_mut() {
                    selection.end = next_offset;
                }
            }

            offset = next_offset;
        }

        (true, true, selection)
    }

    /// One box per laid-out row, from the row's start to its last character,
    /// clipped to `mask_bounds`.
    ///
    /// Walk wrapped rows instead of characters. Each call to
    /// [`TextLayout::position_for_index`] scans a line's rows and glyphs.
    /// Calling it for every character cost O(chars × glyphs) per selectable
    /// inline per frame, the largest expense when scrolling long chat messages.
    ///
    /// Extend rows followed by a wrap or newline by half a line height beyond
    /// the last glyph. The selection geometry assumes that width for a
    /// character whose successor starts on the next row.
    fn text_line_bounds(
        text_layout: &TextLayout,
        line_height: Pixels,
        mask_bounds: Bounds<Pixels>,
    ) -> Vec<Bounds<Pixels>> {
        let origin = text_layout.bounds().origin;
        let lines = text_layout.line_layouts();
        let row_count: usize = lines
            .iter()
            .map(|line| line.wrap_boundaries.len() + 1)
            .sum();
        let mut line_bounds = Vec::with_capacity(row_count);
        let mut row_ix = 0;
        let mut y = origin.y;
        for line in &lines {
            let layout = &line.unwrapped_layout;
            let mut row_start = 0;
            let row_ends = line
                .wrap_boundaries
                .iter()
                .map(|boundary| layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index)
                .chain([line.len()]);
            for row_end in row_ends {
                let mut width = layout.x_for_index(row_end) - layout.x_for_index(row_start);
                row_ix += 1;
                if row_ix < row_count {
                    width += line_height.half();
                }
                let bounds = Bounds::new(point(origin.x, y), size(width, line_height))
                    .intersect(&mask_bounds);
                if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                    line_bounds.push(bounds);
                }
                y += line_height;
                row_start = row_end;
            }
        }
        line_bounds
    }

    /// The caret line boxes at the two ends of a painted selection, where the
    /// touch handles are drawn.
    fn selection_edges(
        selection: &Selection,
        text_layout: &TextLayout,
    ) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let (start, end) = (
            selection.start.min(selection.end),
            selection.start.max(selection.end),
        );
        let line_height = text_layout.line_height();
        Some((
            crate::touch_selection::caret_line_box(
                text_layout.position_for_index(start)?,
                line_height,
            ),
            crate::touch_selection::caret_line_box(
                text_layout.position_for_index(end)?,
                line_height,
            ),
        ))
    }

    /// Paint the selection background.
    fn paint_selection(
        selection: &Selection,
        text_layout: &TextLayout,
        bounds: &Bounds<Pixels>,
        window: &mut Window,
        color: gpui::Hsla,
    ) {
        let mut start = selection.start;
        let mut end = selection.end;
        if end < start {
            std::mem::swap(&mut start, &mut end);
        }
        let Some(start_position) = text_layout.position_for_index(start) else {
            return;
        };
        let Some(end_position) = text_layout.position_for_index(end) else {
            return;
        };

        let line_height = text_layout.line_height();
        if start_position.y == end_position.y {
            window.paint_quad(quad(
                Bounds::from_corners(
                    start_position,
                    point(end_position.x, end_position.y + line_height),
                ),
                px(0.),
                color,
                Edges::default(),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));
        } else {
            window.paint_quad(quad(
                Bounds::from_corners(
                    start_position,
                    point(bounds.right(), start_position.y + line_height),
                ),
                px(0.),
                color,
                Edges::default(),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));

            if end_position.y > start_position.y + line_height {
                window.paint_quad(quad(
                    Bounds::from_corners(
                        point(bounds.left(), start_position.y + line_height),
                        point(bounds.right(), end_position.y),
                    ),
                    px(0.),
                    color,
                    Edges::default(),
                    gpui::transparent_black(),
                    BorderStyle::default(),
                ));
            }

            window.paint_quad(quad(
                Bounds::from_corners(
                    point(bounds.left(), end_position.y),
                    point(end_position.x, end_position.y + line_height),
                ),
                px(0.),
                color,
                Edges::default(),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));
        }
    }

    /// Paint each range highlight behind the text of its range.
    fn paint_range_highlights(&self, text_layout: &TextLayout, window: &mut Window) {
        let glyphs = glyph_boxes(
            text_layout,
            window.text_style().text_align,
            text_layout.bounds().size.width,
        );
        let origin = text_layout.bounds().origin;
        let line_height = text_layout.line_height();
        for (range, paint) in &self.range_highlights {
            for (row, left, right) in range_boxes(&glyphs, range.clone()) {
                window.paint_quad(gpui::fill(
                    Bounds::from_corners(
                        point(origin.x + left, origin.y + line_height * row as f32),
                        point(origin.x + right, origin.y + line_height * (row + 1) as f32),
                    ),
                    paint.background,
                ));
            }
        }
    }
}

impl IntoElement for Inline {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Inline {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_element_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let text_style = self
            .text_style
            .clone()
            .unwrap_or_else(|| window.text_style());
        let code_highlights = self.styles.code_highlights_id();
        let retained = take_retained_layout(&self.state);

        // Reuse the previous frame's shaped text when the text, runs, and style
        // match. Pass the runs back in either way because `StyledText` consumes
        // them during layout. For code blocks, compare the highlights directly
        // to avoid rebuilding long lists of identical runs.
        let (styled_text, runs) = match retained {
            Some(retained)
                if code_highlights.is_some()
                    && retained.code_highlights == code_highlights
                    && retained.text_style == text_style
                    && retained.text == self.text =>
            {
                (Some(retained.styled_text), retained.runs)
            }
            retained => {
                let runs = self.styles.runs(self.text.len(), &text_style);
                let styled_text = retained
                    .filter(|retained| {
                        retained.text == self.text
                            && retained.runs == runs
                            && retained.text_style == text_style
                    })
                    .map(|retained| retained.styled_text);
                (styled_text, runs)
            }
        };
        self.styled_text = styled_text
            .unwrap_or_else(|| StyledText::new(self.text.clone()))
            .with_runs(runs.clone());
        self.retained_key = Some((runs, text_style, code_highlights));
        let (layout_id, _) =
            self.styled_text
                .request_layout(global_element_id, inspector_id, window, cx);

        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let bounds = Bounds::new(self.paint_origin.unwrap_or(bounds.origin), bounds.size);
        self.styled_text
            .prepaint(id, inspector_id, bounds, &mut (), window, cx);

        // Report this element's laid-out extent so an ancestor TextView with
        // `max_lines` can snap its clip to a whole-line boundary. The state
        // stack only holds an entry during prepaint when that view set
        // `max_lines`, so this is a no-op otherwise.
        if let Some(text_view_state) = GlobalState::global(cx).text_view_state().cloned() {
            let state = text_view_state.read(cx);
            if state.max_lines.is_some()
                && let Ok(mut line_spans) = state.line_spans.lock()
            {
                line_spans.push(LineSpan {
                    top: bounds.top(),
                    bottom: bounds.bottom(),
                    line_height: window.line_height(),
                });
            }
        }

        self.request_reveal(window);

        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        if !self.links.is_empty() {
            let layout = self.styled_text.layout();
            let align = window.text_style().text_align;
            let link_at = |position| Self::whole_link_at(layout, align, &self.links, position);
            let hover = LinkHover::prepaint(self.link_hover_id.clone(), link_at, window);
            self.link_hover = Some(hover);
            if let Some(places) = &self.link_places {
                self.report_links(places, align);
            }
        }
        self.retain_styled_text(window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let bounds = Bounds::new(self.paint_origin.unwrap_or(bounds.origin), bounds.size);
        let current_view = window.current_view();
        let hitbox = prepaint;
        if !self.reclaim_styled_text() {
            // Only this element can reclaim its layout and live states survive
            // cleanup. If the layout is missing anyway, skip this frame rather
            // than paint an unmeasured placeholder.
            return;
        }
        let text_layout = self.styled_text.layout().clone();
        if !self.range_highlights.is_empty() {
            self.paint_range_highlights(&text_layout, window);
        }
        if self
            .range_highlights
            .iter()
            .any(|(_, paint)| paint.text_color.is_some())
        {
            // The same two passes as `StyledText::paint`, with the glyphs in
            // the highlights' text colors. The text keeps its layout.
            let mut text_colors = Vec::with_capacity(self.range_highlights.len());
            text_colors.extend(
                self.range_highlights
                    .iter()
                    .filter_map(|(range, paint)| Some((range.clone(), paint.text_color?))),
            );
            if let Err(error) = text_layout
                .paint_background(window, cx)
                .and_then(|()| text_layout.paint_foreground_with_colors(&text_colors, window, cx))
            {
                tracing::warn!("failed to paint {}: {error:#}", self.text);
            }
        } else {
            self.styled_text
                .paint(global_id, None, bounds, &mut (), &mut (), window, cx);
        }

        // layout selections
        let (is_selectable, is_selection, selection) =
            self.layout_selections(&text_layout, &bounds, window, cx);

        let Ok(mut state) = self.state.lock() else {
            return;
        };

        state.selection = selection;
        if let Some((source, range)) = &self.selection_source
            && let Some(selection) = selection
            && let Ok(mut source) = source.lock()
        {
            let start = range.start + selection.start;
            let end = range.start + selection.end;
            source.selection = Some(match source.selection {
                Some(previous) => Selection::new(previous.start.min(start), previous.end.max(end)),
                None => Selection::new(start, end),
            });
        }

        if is_selection || is_selectable {
            window.set_cursor_style(CursorStyle::IBeam, &hitbox);
        }

        // link cursor pointer
        let hovered_link =
            Self::link_range_for_position(&text_layout, &self.links, window.mouse_position());
        if hovered_link.is_some() {
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
        }

        if let Some(selection) = &state.selection {
            let color = GlobalState::global(cx)
                .text_view_state()
                .map(|state| state.read(cx).text_view_style.selection())
                .unwrap_or_else(|| crate::Theme::global(cx).tokens.colors.selection);
            Self::paint_selection(selection, &text_layout, &bounds, window, color);
            if let Some((start, end)) = Self::selection_edges(selection, &text_layout)
                && let Some(text_view_state) = GlobalState::global(cx).text_view_state().cloned()
            {
                text_view_state.update(cx, |state, _| {
                    state.selection_adapter.register_selection_edges(start, end);
                });
            }
        }

        if is_selectable {
            if let Some(text_view_state) = GlobalState::global(cx).text_view_state().cloned() {
                let text_bounds = Self::text_line_bounds(
                    &text_layout,
                    text_layout.line_height(),
                    window.content_mask().bounds,
                );
                text_view_state.update(cx, |state, _| {
                    state.selection_adapter.register_inline(text_bounds);
                    state
                        .selection_adapter
                        .register_text_run(crate::TextSelectionRun::new(
                            self.text.clone(),
                            text_layout.clone(),
                            hitbox.bounds,
                        ));
                });
            }

            window.on_mouse_event({
                let hitbox = hitbox.clone();
                let text_layout = text_layout.clone();
                let inline_state = self.state.clone();
                let text = self.text.clone();
                let text_view_state = GlobalState::global(cx).text_view_state().cloned();
                let line_bounds = self.selection_bounds;
                move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble()
                        || !hitbox.is_hovered(window)
                        || event.button != MouseButton::Left
                    {
                        return;
                    }

                    if event.click_count == 3
                        && let Some(line_bounds) = line_bounds
                    {
                        GlobalState::suppress_text_selection(cx);
                        if let Some(view) = &text_view_state {
                            view.update(cx, |state, cx| {
                                state.set_multi_click_line(line_bounds, cx)
                            });
                        }
                        cx.notify(current_view);
                        return;
                    }

                    // Only a long press selects read-only text by touch. Ignore
                    // double taps here for both mouse word selection and window
                    // touch selection. `Input` handles its own double-tap
                    // handles and menu.
                    if event.click_count == 2 && GlobalState::is_touch_press(cx) {
                        GlobalState::suppress_text_selection(cx);
                        return;
                    }

                    let kind = match event.click_count {
                        2 => TextViewMultiClickKind::Word,
                        3 => TextViewMultiClickKind::Paragraph,
                        _ => return,
                    };

                    let Some(range) = selection_for_multi_click(
                        &text,
                        &text_layout,
                        hitbox.bounds,
                        event.position,
                        kind,
                    ) else {
                        return;
                    };

                    let selected_text = text[range.clone()].to_string();

                    // This renderer owns multi-click selection. Prevent the
                    // window selection layer from handling the same press.
                    GlobalState::suppress_text_selection(cx);

                    if let Ok(mut inline_state) = inline_state.lock() {
                        inline_state.selection = Some(range.into());
                    }
                    if let Some(text_view_state) = &text_view_state {
                        text_view_state.update(cx, |state, cx| {
                            state.set_multi_click_selection(
                                event.position,
                                kind,
                                selected_text,
                                cx,
                            );
                        });
                    }
                    cx.notify(current_view);
                }
            });
        }

        // Repaint when the pointer enters, leaves, or switches links so the
        // cursor follows the active link. Moving over plain text changes
        // nothing visible.
        if !self.links.is_empty() {
            window.on_mouse_event({
                let hitbox = hitbox.clone();
                let text_layout = text_layout.clone();
                let links = self.links.clone();
                let mut hovered_link = hovered_link;
                move |event: &MouseMoveEvent, phase, window, cx| {
                    if !phase.bubble() || !hitbox.is_hovered(window) {
                        return;
                    }

                    let updated =
                        Self::link_range_for_position(&text_layout, &links, event.position);
                    if hovered_link != updated {
                        hovered_link = updated;
                        cx.notify(current_view);
                    }
                }
            });
        }

        if let Some(hover) = self.link_hover.take() {
            let align = window.text_style().text_align;
            let (layout, links) = (text_layout.clone(), self.links.clone());
            let link_at = move |position| Self::whole_link_at(&layout, align, &links, position);
            hover.paint(hitbox, link_at, self.link_target.take(), window, cx);
        }

        if !is_selection {
            // click to open link
            window.on_mouse_event({
                let links = self.links.clone();
                let text_layout = text_layout.clone();
                let hitbox = hitbox.clone();
                let text_view_state = GlobalState::global(cx).text_view_state().cloned();
                let link_click_handler = self.link_click_handler.clone();

                move |event: &MouseUpEvent, phase, window, cx| {
                    if !phase.bubble() || !hitbox.is_hovered(window) {
                        return;
                    }
                    if text_view_state
                        .as_ref()
                        .is_some_and(|state| state.read(cx).has_selection(cx))
                    {
                        return;
                    }

                    if let Some(link) =
                        Self::link_for_position(&text_layout, &links, event.position)
                    {
                        // Without a handler a right-click opens nothing here,
                        // so it goes on to the menu of the selectable text.
                        if link_click_handler.is_none() && event.button == MouseButton::Right {
                            return;
                        }
                        TextSelection::end(window, cx);
                        cx.stop_propagation();
                        let click = ClickEvent::Mouse(MouseClickEvent {
                            down: MouseDownEvent {
                                button: event.button,
                                position: event.position,
                                modifiers: event.modifiers,
                                click_count: event.click_count,
                                first_mouse: false,
                            },
                            up: event.clone(),
                        });
                        handle_link_click(&link_click_handler, link.url, click, window, cx);
                    }
                }
            });
        }

        drop(state);
        self.retain_styled_text(window, cx);
    }
}

/// A glyph's row and horizontal extent relative to the text origin after
/// alignment. `text` is the byte range the glyph draws.
#[derive(Clone, Debug, PartialEq)]
struct GlyphBox {
    text: Range<usize>,
    row: usize,
    left: Pixels,
    right: Pixels,
}

/// Sort glyphs in `text_layout` by the text they draw. Match GPUI's placement
/// by applying `align` within `align_width` to each row. Each glyph extends to
/// the next glyph on its row or to the row end.
///
/// Glyphs are read in the order they paint, so right-to-left text, whose
/// glyphs paint in the reverse order of its text, is placed as it shows.
fn glyph_boxes(text_layout: &TextLayout, align: TextAlign, align_width: Pixels) -> Vec<GlyphBox> {
    let mut boxes = Vec::new();
    let mut row = 0;
    let mut line_start = 0;
    for line in text_layout.line_layouts() {
        let layout = &line.unwrapped_layout;
        let glyphs = layout
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .collect::<Vec<_>>();
        // Each row starts at a wrap boundary glyph, and ends where the next
        // row starts, or at the end of the line.
        let run_offsets = layout
            .runs
            .iter()
            .scan(0, |offset, run| {
                let start = *offset;
                *offset += run.glyphs.len();
                Some(start)
            })
            .collect::<Vec<_>>();
        let row_starts = line
            .wrap_boundaries
            .iter()
            .map(|boundary| run_offsets[boundary.run_ix] + boundary.glyph_ix)
            .collect::<Vec<_>>();
        let line_boxes = boxes.len();
        let mut from = 0;
        for (row_in_line, to) in row_starts.iter().copied().chain([glyphs.len()]).enumerate() {
            let start_x = if row_in_line == 0 {
                Pixels::ZERO
            } else {
                glyphs[from].position.x
            };
            let end_x = glyphs
                .get(to)
                .map_or(layout.width, |glyph| glyph.position.x);
            let shift = aligned_row_left(align, align_width, end_x - start_x) - start_x;
            for ix in from..to {
                let glyph = glyphs[ix];
                let right = if ix + 1 < to {
                    glyphs[ix + 1].position.x
                } else {
                    end_x
                };
                boxes.push(GlyphBox {
                    text: line_start + glyph.index..line_start + glyph.index,
                    row: row + row_in_line,
                    left: shift + glyph.position.x,
                    right: shift + right,
                });
            }
            from = to;
        }

        // A glyph draws its text up to where the next glyph's text starts.
        let line_boxes = &mut boxes[line_boxes..];
        line_boxes.sort_by_key(|glyph| glyph.text.start);
        let line_end = line_start + line.len();
        for ix in 0..line_boxes.len() {
            let start = line_boxes[ix].text.start;
            line_boxes[ix].text.end = line_boxes[ix + 1..]
                .iter()
                .map(|glyph| glyph.text.start)
                .find(|next| *next > start)
                .unwrap_or(line_end);
        }

        row += line.wrap_boundaries.len() + 1;
        line_start = line_end + 1;
    }
    boxes
}

fn aligned_row_left(align: TextAlign, align_width: Pixels, width: Pixels) -> Pixels {
    match align {
        TextAlign::Left => Pixels::ZERO,
        TextAlign::Center => (align_width - width) / 2.,
        TextAlign::Right => align_width - width,
    }
}

/// Find the boxes behind `range` in `glyphs` sorted by source text. Include
/// every glyph that draws part of the range. Join touching boxes on each row
/// and return the row and horizontal extent for each box.
fn range_boxes(glyphs: &[GlyphBox], range: Range<usize>) -> Vec<(usize, Pixels, Pixels)> {
    let first = glyphs.partition_point(|glyph| glyph.text.end <= range.start);
    let mut hits = glyphs[first..]
        .iter()
        .take_while(|glyph| glyph.text.start < range.end)
        .map(|glyph| (glyph.row, glyph.left, glyph.right))
        .collect::<Vec<_>>();
    hits.sort_by(|a, b| {
        (a.0, a.1)
            .partial_cmp(&(b.0, b.1))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut boxes: Vec<(usize, Pixels, Pixels)> = Vec::with_capacity(hits.len());
    for (row, left, right) in hits {
        match boxes.last_mut() {
            Some(last) if last.0 == row && left <= last.2 => last.2 = last.2.max(right),
            _ => boxes.push((row, left, right)),
        }
    }
    boxes
}

fn selection_for_multi_click(
    text: &str,
    text_layout: &TextLayout,
    bounds: Bounds<Pixels>,
    pos: Point<Pixels>,
    kind: TextViewMultiClickKind,
) -> Option<std::ops::Range<usize>> {
    if !bounds.contains(&pos) {
        return None;
    }

    let offset = text_layout.index_for_position(pos).ok()?;

    match kind {
        TextViewMultiClickKind::Word => word_range_at(text, offset),
        // Triple-click selects one Inline run. A paragraph usually has one run,
        // but an inline image splits it into several. In that case only the run
        // on the clicked side of the image is selected.
        TextViewMultiClickKind::Paragraph | TextViewMultiClickKind::Line => {
            (!text.is_empty()).then_some(0..text.len())
        }
    }
}

/// Check if a `pos` is within a `bounds`, considering multi-line selections.
pub(super) fn point_in_text_selection(
    pos: Point<Pixels>,
    char_width: Pixels,
    selection_start: Point<Pixels>,
    selection_end: Point<Pixels>,
    line_height: Pixels,
) -> bool {
    let point_in_line = |point: Point<Pixels>| point.y >= pos.y && point.y < pos.y + line_height;
    let top = selection_start.y.min(selection_end.y);
    let bottom = selection_start.y.max(selection_end.y);
    let x = pos.x + char_width.half();

    // Out of the vertical bounds
    if pos.y + line_height <= top || pos.y > bottom {
        return false;
    }

    // Treat the selection as single-line when both drag points fall within the
    // same rendered line, even if their y coordinates differ inside that line.
    if point_in_line(selection_start) && point_in_line(selection_end) {
        let left = selection_start.x.min(selection_end.x);
        let right = selection_start.x.max(selection_end.x);
        return x >= left && x <= right;
    }

    let (top_point, bottom_point) = if selection_start.y < selection_end.y {
        (selection_start, selection_end)
    } else {
        (selection_end, selection_start)
    };
    let is_top_line = point_in_line(top_point);
    let is_bottom_line = point_in_line(bottom_point);

    if is_top_line {
        return x >= top_point.x;
    } else if is_bottom_line {
        return x <= bottom_point.x;
    } else {
        return true;
    }
}

#[cfg(test)]
mod fade_highlights_tests {
    use super::*;

    #[test]
    fn fades_text_and_background_only_inside_the_range() {
        let code = InlineHighlight::from(HighlightStyle {
            background_color: Some(gpui::red()),
            ..Default::default()
        });
        let combined = fade_highlights(vec![(0..4, code)], &[(2..6, 0.5)]);

        let ranges: Vec<_> = combined.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, vec![0..2, 2..4, 4..6]);

        let (_, untouched) = &combined[0];
        assert_eq!(untouched.style.fade_out, None);
        assert_eq!(untouched.style.background_color.unwrap().a, 1.0);

        let (_, faded_code) = &combined[1];
        assert_eq!(faded_code.style.fade_out, Some(0.5));
        assert_eq!(faded_code.style.background_color.unwrap().a, 0.5);

        let (_, faded_text) = &combined[2];
        assert_eq!(faded_text.style.fade_out, Some(0.5));
        assert!(faded_text.style.background_color.is_none());
    }

    #[test]
    fn no_fades_leave_highlights_untouched() {
        let bold = InlineHighlight::from(HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            ..Default::default()
        });
        let highlights = vec![(1..3, bold)];
        assert_eq!(fade_highlights(highlights.clone(), &[]), highlights);
    }
}

#[cfg(test)]
mod line_bounds_tests {
    use super::*;
    use super::{
        test_draw::in_prepaint,
        test_fonts::{BODY, WideMonoTextSystem},
    };
    use gpui::{AvailableSpace, TestApp, size};

    /// Reference calculation using `position_for_index`. Find one box per
    /// character and take the union on each row.
    fn by_character(
        text: &str,
        text_layout: &TextLayout,
        line_height: Pixels,
        mask_bounds: Bounds<Pixels>,
    ) -> Vec<Bounds<Pixels>> {
        let mut line_bounds = Vec::new();
        let mut current_line_y = None;
        let mut current_bounds: Option<Bounds<Pixels>> = None;
        let mut offset = 0;
        for c in text.chars() {
            let next_offset = offset + c.len_utf8();
            let Some(pos) = text_layout.position_for_index(offset) else {
                offset = next_offset;
                continue;
            };
            let mut char_width = line_height.half();
            if let Some(next_pos) = text_layout.position_for_index(next_offset)
                && next_pos.y == pos.y
            {
                char_width = next_pos.x - pos.x;
            }
            let bounds = Bounds::from_corners(pos, point(pos.x + char_width, pos.y + line_height))
                .intersect(&mask_bounds);
            if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                if current_line_y == Some(pos.y) {
                    if let Some(current) = current_bounds.as_mut() {
                        *current = current.union(&bounds);
                    }
                } else {
                    if let Some(current) = current_bounds.take() {
                        line_bounds.push(current);
                    }
                    current_line_y = Some(pos.y);
                    current_bounds = Some(bounds);
                }
            }
            offset = next_offset;
        }
        if let Some(current) = current_bounds {
            line_bounds.push(current);
        }
        line_bounds
    }

    #[test]
    fn row_walk_matches_the_character_walk() {
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, |window, cx| {
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: px(16.).into(),
                ..Default::default()
            };
            let origin = point(px(7.), px(11.));
            let mask = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(1000.)));
            let clipped = Bounds::new(point(px(20.), px(30.)), size(px(50.), px(60.)));
            for text in [
                "",
                "one row",
                "a long paragraph that wraps onto several rows of eight pixel glyphs",
                "first line\nsecond line that also wraps around\n\nfourth",
                "中文与 English 混排的一段文字也会换行",
                "trailing newline\n",
            ] {
                for wrap_width in [40., 100., 1000.] {
                    let runs = text_runs(text.len(), &style, &[]);
                    let styled =
                        StyledText::new(SharedString::from(text.to_string())).with_runs(runs);
                    let layout = styled.layout().clone();
                    let mut element = styled.into_any_element();
                    element.layout_as_root(
                        size(
                            AvailableSpace::Definite(px(wrap_width)),
                            AvailableSpace::MinContent,
                        ),
                        window,
                        cx,
                    );
                    element.prepaint_at(origin, window, cx);
                    let line_height = layout.line_height();
                    for mask in [mask, clipped] {
                        let expected = by_character(text, &layout, line_height, mask);
                        let actual = Inline::text_line_bounds(&layout, line_height, mask);
                        let context = format!("{text:?} at {wrap_width}px in {mask:?}");
                        // Walking characters counted the first glyph of a
                        // wrapped row on the preceding row. That left a gap of
                        // one glyph at the start and missed single-glyph rows
                        // entirely. Walking rows starts at the first glyph. It
                        // may find more rows but must agree on every row the
                        // character walk found.
                        assert!(
                            actual.len() >= expected.len(),
                            "rows of {context}: {} < {}",
                            actual.len(),
                            expected.len()
                        );
                        for (row, expected) in expected.iter().enumerate() {
                            let actual = actual
                                .iter()
                                .find(|actual| actual.top() == expected.top())
                                .unwrap_or_else(|| panic!("row {row} of {context} is missing"));
                            assert_eq!(
                                actual.bottom(),
                                expected.bottom(),
                                "row {row} of {context}"
                            );
                            assert_eq!(actual.right(), expected.right(), "row {row} of {context}");
                            assert!(
                                actual.left() <= expected.left(),
                                "row {row} of {context} starts at {:?}, after {:?}",
                                actual.left(),
                                expected.left()
                            );
                        }
                        for actual in &actual {
                            assert_eq!(
                                actual.left(),
                                origin.x.max(mask.left()),
                                "left of {context}"
                            );
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod range_highlight_tests {
    use super::*;
    use super::{
        test_draw::in_prepaint,
        test_fonts::{BODY, WideMonoTextSystem},
    };
    use gpui::{AvailableSpace, TestApp, size};

    /// Lay out `text` at `wrap_width` with rows aligned by `align`. For each
    /// highlight box in `range`, return its row and the left and right edges
    /// relative to the text origin.
    fn boxes(
        text: &'static str,
        wrap_width: f32,
        align: TextAlign,
        range: Range<usize>,
    ) -> Vec<(Pixels, Pixels, usize)> {
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, move |window, cx| {
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: px(16.).into(),
                ..Default::default()
            };
            let styled = StyledText::new(SharedString::from(text)).with_runs(text_runs(
                text.len(),
                &style,
                &[],
            ));
            let layout = styled.layout().clone();
            let mut element = styled.into_any_element();
            element.layout_as_root(
                size(
                    AvailableSpace::Definite(px(wrap_width)),
                    AvailableSpace::MinContent,
                ),
                window,
                cx,
            );
            let origin = point(px(7.), px(11.));
            element.prepaint_at(origin, window, cx);
            let glyphs = glyph_boxes(&layout, align, layout.bounds().size.width);
            range_boxes(&glyphs, range)
                .into_iter()
                .map(|(row, left, right)| (left, right, row))
                .collect()
        })
    }

    /// Whole-inline selection checks rely on this extent. It must start exactly
    /// at the first row the per-character walk tests and reach at least the
    /// bottom of the last row tested. It can extend farther if the final row is
    /// empty or the walk places its only character at the end of the previous
    /// row.
    #[test]
    fn text_rows_extent_matches_the_character_walk() {
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, |window, cx| {
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: px(16.).into(),
                ..Default::default()
            };
            let origin = point(px(7.), px(11.3));
            for text in [
                "one row",
                "a long paragraph that wraps onto several rows of eight pixel glyphs",
                "first line\nsecond line that also wraps around\n\nfourth",
                "中文与 English 混排的一段文字也会换行",
                "trailing newline\n",
            ] {
                for wrap_width in [40., 100., 1000.] {
                    let runs = text_runs(text.len(), &style, &[]);
                    let styled =
                        StyledText::new(SharedString::from(text.to_string())).with_runs(runs);
                    let layout = styled.layout().clone();
                    let mut element = styled.into_any_element();
                    element.layout_as_root(
                        size(
                            AvailableSpace::Definite(px(wrap_width)),
                            AvailableSpace::MinContent,
                        ),
                        window,
                        cx,
                    );
                    element.prepaint_at(origin, window, cx);
                    // Taller than the layout's rows, as a window line height
                    // may be.
                    let line_height = layout.line_height() + px(3.);
                    let rows_y = text
                        .char_indices()
                        .filter_map(|(offset, _)| layout.position_for_index(offset))
                        .map(|position| position.y);
                    let top = rows_y.clone().fold(Pixels::MAX, Pixels::min);
                    let bottom = rows_y.fold(Pixels::MIN, Pixels::max) + line_height;

                    let (rows_top, rows_bottom) = text_rows_extent(&layout, line_height);
                    let context = format!("{text:?} at {wrap_width}px");
                    assert_eq!(rows_top, top, "top of {context}");
                    assert!(rows_bottom >= bottom, "bottom of {context}");
                }
            }
        });
    }

    #[test]
    fn a_highlight_starting_a_wrapped_row_paints_only_that_row() {
        // Three rows of "aaaa ", "bbbb ", "cccc".
        let text = "aaaa bbbb cccc";
        let rows = boxes(text, 45., TextAlign::Left, 0..text.len());
        assert_eq!(rows.len(), 3, "{rows:?}");

        let bbbb = text.find("bbbb").unwrap();
        let highlight = boxes(text, 45., TextAlign::Left, bbbb..bbbb + 4);
        assert_eq!(highlight.len(), 1, "{highlight:?}");
        assert_eq!(highlight[0].0, px(0.));
        assert_eq!(highlight[0].2, 1);

        // Across the wrap, each row only as far as its text.
        let across = boxes(text, 45., TextAlign::Left, 2..7);
        assert_eq!(across.len(), 2, "{across:?}");
        assert_eq!(across[0].1, rows[0].1);
        assert_eq!((across[1].0, across[1].2), (px(0.), 1));
    }

    #[test]
    fn highlights_after_a_hard_line_break_start_on_its_row() {
        // Rows "aa", "bbb cc": the break is one byte of the text, not a glyph.
        let text = "aa\nbbb cc";
        let bbb = text.find("bbb").unwrap();
        let aa = boxes(text, 1000., TextAlign::Left, 0..2);
        let highlight = boxes(text, 1000., TextAlign::Left, bbb..bbb + 3);
        assert_eq!(highlight.len(), 1, "{highlight:?}");
        assert_eq!(highlight[0].0, px(0.));
        assert_eq!(highlight[0].2, 1);
        // Three glyphs as wide as the two of "aa" and a half.
        assert_eq!(highlight[0].1, (aa[0].1 - aa[0].0) * 1.5);
    }

    #[test]
    fn highlights_follow_centered_and_right_aligned_rows() {
        // Rows "aaaa ", "bbbb ", "cc": the last is narrower than the text, so
        // alignment moves it.
        let text = "aaaa bbbb cc";
        let cc = text.find("cc").unwrap()..text.len();
        let widest = boxes(text, 45., TextAlign::Left, 0..5)[0].1;
        let left = boxes(text, 45., TextAlign::Left, cc.clone())[0];
        let center = boxes(text, 45., TextAlign::Center, cc.clone())[0];
        let right = boxes(text, 45., TextAlign::Right, cc)[0];
        let width = left.1 - left.0;
        assert!(width > px(0.) && width < widest, "{left:?} in {widest:?}");
        // GPUI aligns each row in the width of the laid-out text, the wrap
        // width here.
        let align_width = px(45.);
        assert_eq!(left.0, px(0.));
        assert_eq!(
            center,
            (
                (align_width - width) / 2.,
                (align_width + width) / 2.,
                left.2
            )
        );
        assert_eq!(right, (align_width - width, align_width, left.2));
    }
}

/// A platform text system for tests where the `Mono` family shapes twice as
/// wide as every other family, so a measurement that ignores the family of a
/// run comes out visibly short.
#[cfg(test)]
pub(super) mod test_draw {
    use gpui::{App, Context, IntoElement, Render, Styled as _, TestApp, Window, canvas, px};
    use std::{cell::RefCell, rc::Rc};

    struct Probe {
        body: Option<Box<dyn FnOnce(&mut Window, &mut App)>>,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let body = self.body.take();
            canvas(
                move |_, window, cx| {
                    if let Some(body) = body {
                        body(window, cx);
                    }
                },
                |_, _, _, _| {},
            )
            .w(px(1000.))
            .h(px(1000.))
        }
    }

    /// Runs `f` inside a real prepaint pass and returns its value.
    ///
    /// Measuring an inline object lays out its GPUI element through the window.
    /// GPUI allows this only while drawing a frame, so tests using real
    /// elements can't call the measurement helpers directly from
    /// `TestAppWindow::update`.
    pub(crate) fn in_prepaint<R: 'static>(
        app: &mut TestApp,
        f: impl FnOnce(&mut Window, &mut App) -> R + 'static,
    ) -> R {
        let slot: Rc<RefCell<Option<R>>> = Rc::new(RefCell::new(None));
        let out = slot.clone();
        let mut window = app.open_window(|_, _| Probe {
            body: Some(Box::new(move |window, cx| {
                *out.borrow_mut() = Some(f(window, cx));
            })),
        });
        window.draw();
        let value = slot.borrow_mut().take();
        value.expect("prepaint probe did not run")
    }
}

#[cfg(test)]
pub(super) mod test_fonts {
    use gpui::{
        Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, FontWeight, GlyphId, LineLayout,
        Pixels, PlatformTextSystem, RenderGlyphParams, ShapedGlyph, ShapedRun, Size,
        TextRenderingMode, point, px, size,
    };
    use std::{borrow::Cow, cell::RefCell};

    pub(crate) const BODY: &str = "Body";
    pub(crate) const MONO: &str = "Mono";
    const BODY_ID: FontId = FontId(1);
    const MONO_ID: FontId = FontId(2);
    const BOLD_BODY_ID: FontId = FontId(3);
    const BOLD_MONO_ID: FontId = FontId(4);
    const UNITS_PER_EM: f32 = 1000.;

    pub(crate) struct WideMonoTextSystem;

    impl WideMonoTextSystem {
        /// Advance of one glyph in `font_id`, in em units.
        fn advance_units(font_id: FontId) -> f32 {
            match font_id {
                MONO_ID => 1000.,
                BOLD_MONO_ID => 1250.,
                BODY_ID => 500.,
                BOLD_BODY_ID => 750.,
                _ => 500.,
            }
        }

        /// Width of `text` shaped entirely in `family` at `font_size`.
        pub(crate) fn width_of(text: &str, family: &str, font_size: Pixels) -> Pixels {
            let font_id = if family == MONO { MONO_ID } else { BODY_ID };
            font_size * (Self::advance_units(font_id) / UNITS_PER_EM) * text.chars().count() as f32
        }
    }

    thread_local! {
        static SHAPED_LINE_RECORDER: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
        static FONT_RECORDER: RefCell<Option<Vec<Font>>> = const { RefCell::new(None) };
    }

    struct FontRecorderGuard;

    impl Drop for FontRecorderGuard {
        fn drop(&mut self) {
            FONT_RECORDER.with(|recorder| recorder.borrow_mut().take());
        }
    }

    /// Runs `f` while recording the fonts looked up through
    /// [`PlatformTextSystem::font_id`]. GPUI remembers each font's id, so only
    /// fonts the app has not used before are recorded.
    pub(crate) fn record_fonts<R>(f: impl FnOnce() -> R) -> (R, Vec<Font>) {
        FONT_RECORDER.with(|recorder| *recorder.borrow_mut() = Some(Vec::new()));
        let _guard = FontRecorderGuard;
        let result = f();
        let fonts = FONT_RECORDER.with(|recorder| recorder.borrow_mut().take().unwrap_or_default());
        (result, fonts)
    }

    struct ShapeRecorderGuard;

    impl Drop for ShapeRecorderGuard {
        fn drop(&mut self) {
            SHAPED_LINE_RECORDER.with(|recorder| recorder.borrow_mut().take());
        }
    }

    /// Runs `f` while recording text submitted to [`PlatformTextSystem::layout_line`].
    pub(crate) fn record_shaped_lines<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
        SHAPED_LINE_RECORDER.with(|recorder| *recorder.borrow_mut() = Some(Vec::new()));
        let _guard = ShapeRecorderGuard;
        let result = f();
        let shaped_lines =
            SHAPED_LINE_RECORDER.with(|recorder| recorder.borrow_mut().take().unwrap_or_default());
        (result, shaped_lines)
    }

    impl PlatformTextSystem for WideMonoTextSystem {
        fn add_fonts(&self, _fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
            Ok(())
        }

        fn all_font_names(&self) -> Vec<String> {
            vec![BODY.into(), MONO.into()]
        }

        fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
            FONT_RECORDER.with(|recorder| {
                if let Some(fonts) = recorder.borrow_mut().as_mut() {
                    fonts.push(descriptor.clone());
                }
            });
            Ok(
                match (
                    descriptor.family.as_ref() == MONO,
                    descriptor.weight == FontWeight::BOLD,
                ) {
                    (true, true) => BOLD_MONO_ID,
                    (true, false) => MONO_ID,
                    (false, true) => BOLD_BODY_ID,
                    (false, false) => BODY_ID,
                },
            )
        }

        fn font_metrics(&self, _font_id: FontId) -> FontMetrics {
            FontMetrics {
                units_per_em: UNITS_PER_EM as u32,
                ascent: 800.,
                descent: -200.,
                line_gap: 0.,
                underline_position: -100.,
                underline_thickness: 50.,
                cap_height: 700.,
                x_height: 500.,
                bounding_box: Bounds {
                    origin: point(0., -200.),
                    size: size(1000., 1000.),
                },
            }
        }

        fn typographic_bounds(
            &self,
            font_id: FontId,
            _glyph_id: GlyphId,
        ) -> anyhow::Result<Bounds<f32>> {
            Ok(Bounds {
                origin: point(0., 0.),
                size: size(Self::advance_units(font_id), 700.),
            })
        }

        fn advance(&self, font_id: FontId, _glyph_id: GlyphId) -> anyhow::Result<Size<f32>> {
            Ok(size(Self::advance_units(font_id), 0.))
        }

        fn glyph_for_char(&self, _font_id: FontId, ch: char) -> Option<GlyphId> {
            Some(GlyphId(ch as u32))
        }

        fn glyph_raster_bounds(
            &self,
            _params: &RenderGlyphParams,
        ) -> anyhow::Result<Bounds<DevicePixels>> {
            Ok(Bounds::default())
        }

        fn rasterize_glyph(
            &self,
            _params: &RenderGlyphParams,
            raster_bounds: Bounds<DevicePixels>,
        ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
            Ok((raster_bounds.size, Vec::new()))
        }

        fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
            SHAPED_LINE_RECORDER.with(|recorder| {
                if let Some(lines) = recorder.borrow_mut().as_mut() {
                    lines.push(text.to_string());
                }
            });

            let mut position = px(0.);
            let mut shaped_runs = Vec::new();
            let mut run_start = 0;
            for run in runs {
                let run_text = &text[run_start..run_start + run.len];
                let advance = font_size * (Self::advance_units(run.font_id) / UNITS_PER_EM);
                let mut glyphs = Vec::new();
                for (ix, ch) in run_text.char_indices() {
                    glyphs.push(ShapedGlyph {
                        id: GlyphId(ch as u32),
                        position: point(position, px(0.)),
                        index: run_start + ix,
                        is_emoji: false,
                    });
                    position += advance;
                }
                shaped_runs.push(ShapedRun {
                    font_id: run.font_id,
                    glyphs,
                });
                run_start += run.len;
            }
            let metrics = self.font_metrics(BODY_ID);
            LineLayout {
                font_size,
                width: position,
                ascent: font_size * (metrics.ascent / UNITS_PER_EM),
                // Native backends normalize the signed font metric for shaped lines.
                descent: font_size * (-metrics.descent / UNITS_PER_EM),
                runs: shaped_runs,
                len: text.len(),
            }
        }

        fn recommended_rendering_mode(
            &self,
            _font_id: FontId,
            _font_size: Pixels,
        ) -> TextRenderingMode {
            TextRenderingMode::Grayscale
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GlyphBox, InlineHighlight, aligned_row_left, append_highlights, combine_highlights,
        point_in_text_selection, range_boxes, text_runs,
    };
    use gpui::{
        FontFeatures, FontWeight, HighlightStyle, SharedString, TextAlign, TextStyle, point, px,
    };
    use std::{ops::Range, sync::Arc};

    fn mono(style: HighlightStyle) -> InlineHighlight {
        InlineHighlight {
            style,
            font_family: Some(SharedString::from("Mono")),
            font_features: None,
            font_size_scale: None,
        }
    }

    #[test]
    fn a_highlighted_run_is_the_run_of_the_highlighted_text_style() {
        let style = TextStyle {
            color: gpui::rgb(0x336699).into(),
            ..Default::default()
        };
        let highlight = HighlightStyle {
            color: Some(gpui::rgba(0xff000080).into()),
            font_weight: Some(gpui::FontWeight::BOLD),
            font_style: Some(gpui::FontStyle::Italic),
            background_color: Some(gpui::rgb(0x00ff00).into()),
            underline: Some(gpui::UnderlineStyle::default()),
            strikethrough: Some(gpui::StrikethroughStyle::default()),
            fade_out: Some(0.25),
        };

        assert_eq!(
            super::highlighted_run(&style.to_run(0), &highlight, 7),
            style.clone().highlight(highlight).to_run(7)
        );
        assert_eq!(
            super::highlighted_run(&style.to_run(0), &HighlightStyle::default(), 3),
            style.to_run(3)
        );
    }

    #[test]
    fn code_highlights_build_the_runs_their_inline_highlights_build() {
        let style = TextStyle::default();
        let bold = HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            ..Default::default()
        };
        let code = vec![(0..2, HighlightStyle::default()), (4..8, bold)];
        let inline = code
            .iter()
            .map(|(range, style)| (range.clone(), InlineHighlight::from(*style)))
            .collect::<Vec<_>>();

        assert_eq!(
            super::InlineStyles::Code(code.into()).runs(12, &style),
            text_runs(12, &style, &inline)
        );
    }

    #[test]
    fn text_runs_shape_a_code_highlight_in_its_font_family() {
        let style = TextStyle {
            font_family: SharedString::from("Body"),
            ..Default::default()
        };
        let highlights = vec![(4..8, mono(HighlightStyle::default()))];

        let runs = text_runs(12, &style, &highlights);

        let families = runs
            .iter()
            .map(|run| (run.len, run.font.family.as_ref()))
            .collect::<Vec<_>>();
        assert_eq!(families, vec![(4, "Body"), (4, "Mono"), (4, "Body")]);
    }

    #[test]
    fn text_runs_shape_a_code_highlight_with_its_font_features() {
        let body_features = FontFeatures(Arc::new(vec![("ss01".into(), 1)]));
        let code_features = FontFeatures(Arc::new(vec![("calt".into(), 0), ("liga".into(), 0)]));
        let style = TextStyle {
            font_family: SharedString::from("Body"),
            font_features: body_features.clone(),
            ..Default::default()
        };
        let code = InlineHighlight {
            font_features: Some(code_features.clone()),
            ..mono(HighlightStyle::default())
        };
        // A bold mark over part of the code span keeps the code's features.
        let bold = InlineHighlight::from(HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        });
        let highlights = combine_highlights(vec![(4..8, code)], vec![(6..10, bold)]);

        let runs = text_runs(12, &style, &highlights);

        let features = runs
            .iter()
            .map(|run| (run.len, run.font.features.clone()))
            .collect::<Vec<_>>();
        assert_eq!(
            features,
            vec![
                (4, body_features.clone()),
                (2, code_features.clone()),
                (2, code_features),
                (2, body_features.clone()),
                (2, body_features),
            ]
        );
    }

    #[test]
    fn rows_align_the_way_gpui_paints_them() {
        let width = px(100.);
        assert_eq!(aligned_row_left(TextAlign::Left, width, px(40.)), px(0.));
        assert_eq!(aligned_row_left(TextAlign::Center, width, px(40.)), px(30.));
        assert_eq!(aligned_row_left(TextAlign::Right, width, px(40.)), px(60.));
    }

    fn glyph(text: Range<usize>, row: usize, left: f32, right: f32) -> GlyphBox {
        GlyphBox {
            text,
            row,
            left: px(left),
            right: px(right),
        }
    }

    #[test]
    fn range_boxes_join_the_glyphs_of_a_range_on_each_row() {
        // "ab cd" wrapped after the space, glyphs 8px wide.
        let glyphs = [
            glyph(0..1, 0, 0., 8.),
            glyph(1..2, 0, 8., 16.),
            glyph(2..3, 0, 16., 24.),
            glyph(3..4, 1, 0., 8.),
            glyph(4..5, 1, 8., 16.),
        ];
        let boxes = |range| range_boxes(&glyphs, range);
        assert_eq!(boxes(1..2), [(0, px(8.), px(16.))]);
        assert_eq!(boxes(0..5), [(0, px(0.), px(24.)), (1, px(0.), px(16.))]);
        // Starting at the wrap paints the next row only.
        assert_eq!(boxes(3..5), [(1, px(0.), px(16.))]);
        assert!(boxes(2..2).is_empty());
    }

    #[test]
    fn range_boxes_follow_right_to_left_glyphs() {
        // Three two-byte letters painted right to left: the first letter's
        // glyph is the rightmost.
        let glyphs = [
            glyph(0..2, 0, 16., 24.),
            glyph(2..4, 0, 8., 16.),
            glyph(4..6, 0, 0., 8.),
        ];
        assert_eq!(range_boxes(&glyphs, 0..2), [(0, px(16.), px(24.))]);
        assert_eq!(range_boxes(&glyphs, 2..6), [(0, px(0.), px(16.))]);
    }

    #[test]
    fn range_boxes_cover_a_glyph_drawing_part_of_the_range() {
        // A ligature drawing "fi" in one glyph.
        let glyphs = [glyph(0..2, 0, 0., 10.), glyph(2..3, 0, 10., 15.)];
        assert_eq!(range_boxes(&glyphs, 1..2), [(0, px(0.), px(10.))]);
    }

    #[test]
    fn appended_highlights_are_the_highlights_combined() {
        let style = |weight: f32| {
            InlineHighlight::from(HighlightStyle {
                font_weight: Some(FontWeight(weight)),
                ..Default::default()
            })
        };
        // Nodes of a paragraph, each with marks that can overlap one
        // another, at increasing offsets.
        let mut state = 7u64;
        let mut next = |max: usize| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize % max
        };
        let mut appended = Vec::new();
        let mut combined = Vec::new();
        let mut offset = 0;
        for _ in 0..200 {
            let len = 1 + next(20);
            let marks = (0..next(4))
                .map(|_| {
                    let start = offset + next(len);
                    let end = start + 1 + next(offset + len - start);
                    (start..end, style(100. * (1 + next(8)) as f32))
                })
                .collect::<Vec<_>>();
            append_highlights(&mut appended, marks.clone());
            combined = combine_highlights(combined, marks);
            offset += len;
        }
        assert_eq!(appended, combined);
    }

    #[test]
    fn combine_highlights_cuts_a_bold_span_at_the_code_boundary() {
        // `**bold `code`**`: the bold mark spans the code mark, so the
        // combined list carries the weight on both sides and the family on
        // the code side only.
        let bold = InlineHighlight::from(HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        });
        let combined = combine_highlights(
            vec![(0..10, bold)],
            vec![(6..10, mono(HighlightStyle::default()))],
        );

        assert_eq!(combined.len(), 2);
        assert_eq!(combined[0].0, 0..6);
        assert_eq!(combined[0].1.style.font_weight, Some(FontWeight::BOLD));
        assert_eq!(combined[0].1.font_family, None);
        assert_eq!(combined[1].0, 6..10);
        assert_eq!(combined[1].1.style.font_weight, Some(FontWeight::BOLD));
        assert_eq!(combined[1].1.font_family.as_deref(), Some("Mono"));
    }

    #[test]
    fn test_point_in_text_selection() {
        let line_height = px(20.);
        let char_width = px(10.);
        let start = point(px(50.), px(50.));
        let end = point(px(150.), px(150.));

        // First line but haft line height, true
        // | p --------|
        // | selection |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(50.), px(40.)),
            char_width,
            start,
            end,
            line_height
        ));

        // First line in selection, true
        // | p --------|
        // | selection |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(50.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
        // First line, but left out of selection, false
        // p |-----------|
        //   | selection |
        //   |-----------|
        assert!(!point_in_text_selection(
            point(px(40.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
        // First line but right out of selection, true
        // |-----------| p
        // | selection |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(160.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));

        // Middle line in selection, true
        // |-----------|
        // |     p     |
        // |-----------|
        assert!(point_in_text_selection(
            point(px(100.), px(70.)),
            char_width,
            start,
            end,
            line_height
        ));
        // Middle line, but left out of selection, true
        //   |-----------|
        // p | selection |
        //   |-----------|
        assert!(point_in_text_selection(
            point(px(40.), px(70.)),
            char_width,
            start,
            end,
            line_height
        ));
        // Middle line, but right out of selection, true
        // |-----------|
        // | selection | p
        // |-----------|
        assert!(point_in_text_selection(
            point(px(160.), px(70.)),
            char_width,
            start,
            end,
            line_height
        ));

        // Last line in selection, true
        // |-----------|
        // | selection |
        // |------- p -|
        assert!(point_in_text_selection(
            point(px(100.), px(140.)),
            char_width,
            start,
            end,
            line_height
        ));
        // Last line, but left out of selection, true
        //
        //   |-----------|
        //   | selection |
        // p |-----------|
        assert!(point_in_text_selection(
            point(px(40.), px(140.)),
            char_width,
            start,
            end,
            line_height
        ));
        // Last line, but right out of selection, false
        // |-----------|
        // | selection |
        // |-----------| p
        assert!(!point_in_text_selection(
            point(px(160.), px(140.)),
            char_width,
            start,
            end,
            line_height
        ));

        // Out of vertical bounds (top), false
        //       p
        // |-----------|
        // | selection |
        // |-----------|
        assert!(!point_in_text_selection(
            point(px(100.), px(20.)),
            char_width,
            start,
            end,
            line_height
        ));
        // Out of vertical bounds (bottom), false
        // |-----------|
        // | selection |
        // |-----------|
        //       p
        assert!(!point_in_text_selection(
            point(px(100.), px(160.)),
            char_width,
            start,
            end,
            line_height
        ));
    }

    #[test]
    fn test_point_in_text_selection_reversed_drag_direction() {
        let line_height = px(20.);
        let char_width = px(10.);

        // Mouse down on lower line then drag upward to x=150.
        // Top line should follow current mouse x, bottom line should keep anchor x.
        let start = point(px(80.), px(150.));
        let end = point(px(150.), px(50.));

        // On top line, selection starts from top cursor x (150), so x=140 should be excluded.
        assert!(!point_in_text_selection(
            point(px(140.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
        assert!(point_in_text_selection(
            point(px(150.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));

        // On bottom line, selection ends at anchor x (80), so x=90 should be excluded.
        assert!(point_in_text_selection(
            point(px(75.), px(140.)),
            char_width,
            start,
            end,
            line_height
        ));
        assert!(!point_in_text_selection(
            point(px(80.), px(140.)),
            char_width,
            start,
            end,
            line_height
        ));
    }

    #[test]
    fn test_point_in_text_selection_same_visual_line_with_different_y() {
        let line_height = px(20.);
        let char_width = px(10.);
        let start = point(px(100.), px(55.));
        let end = point(px(60.), px(58.));

        assert!(!point_in_text_selection(
            point(px(40.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
        assert!(point_in_text_selection(
            point(px(70.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
        assert!(!point_in_text_selection(
            point(px(110.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
    }

    #[test]
    fn test_point_in_text_selection_same_visual_line_with_reversed_y() {
        let line_height = px(20.);
        let char_width = px(10.);
        let start = point(px(60.), px(58.));
        let end = point(px(100.), px(55.));

        assert!(!point_in_text_selection(
            point(px(40.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
        assert!(point_in_text_selection(
            point(px(70.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
        assert!(!point_in_text_selection(
            point(px(110.), px(50.)),
            char_width,
            start,
            end,
            line_height
        ));
    }
}

#[cfg(test)]
mod retained_layout_tests {
    use std::sync::Arc;

    use gpui::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, SharedString, Styled as _, TestAppContext, TextRun, VisualTestContext, Window,
        WrappedLineLayout, div, prelude::FluentBuilder as _, px,
    };

    use super::RETAINED_LAYOUTS;
    use crate::text::{RangeHighlight, TextView, TextViewState};

    /// Showing the same document twice in one window, for example beside its
    /// preview, makes both `Inline`s share each `InlineState`.
    struct Twice {
        state: Entity<TextViewState>,
    }

    impl Render for Twice {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .child(div().id("text").child(TextView::new(&self.state)))
                .child(div().id("preview").child(TextView::new(&self.state)))
        }
    }

    /// Without the hand-over rule the second copy's prepaint replaced the
    /// first copy's entry, and the first copy painted with the second's
    /// layout — at the second's bounds.
    #[gpui::test]
    fn the_same_paragraph_rendered_twice_in_a_frame_keeps_one_layout_and_paints_both(
        cx: &mut TestAppContext,
    ) {
        cx.update(crate::init);
        let (_, cx) = cx.add_window_view(|_, cx| Twice {
            state: cx
                .new(|cx| TextViewState::markdown("First paragraph.\n\nSecond **paragraph**.", cx)),
        });
        cx.run_until_parked();

        // Frame 1 fills the table, frame 2 reuses it; neither may lose the
        // shaped text of either copy (painting an unmeasured placeholder
        // panics inside GPUI).
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        let retained = RETAINED_LAYOUTS.with(|layouts| layouts.borrow().layouts.len());
        assert_eq!(retained, 2, "one layout per paragraph state");
    }

    struct Once {
        state: Entity<TextViewState>,
    }

    impl Render for Once {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(300.)).child(TextView::new(&self.state))
        }
    }

    /// A paragraph with a code span is laid out by `InlineFlow`, as one
    /// `Inline` per wrapped fragment. The fragments' states have to outlive
    /// the frame, or every frame shapes the fragments again and leaves the
    /// table an entry nobody will take.
    #[gpui::test]
    fn inline_flow_fragments_keep_their_layouts_across_frames(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let (_, cx) = cx.add_window_view(|_, cx| Once {
            state: cx.new(|cx| TextViewState::markdown("Call `foo` now.", cx)),
        });
        cx.run_until_parked();

        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        // "Call ", "foo", and " now.": three fragments on one line.
        let (retained, alive) = RETAINED_LAYOUTS.with(|layouts| {
            let layouts = layouts.borrow();
            (
                layouts.layouts.len(),
                layouts
                    .layouts
                    .values()
                    .filter(|retained| retained.state.strong_count() > 0)
                    .count(),
            )
        });
        assert_eq!(retained, 3, "one layout per fragment");
        assert_eq!(
            alive, 3,
            "every retained layout belongs to a live fragment state"
        );
    }

    #[gpui::test]
    fn shortening_an_inline_flow_releases_obsolete_fragment_layouts(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let source = "word `code` ".repeat(100);
        let (view, cx) = cx.add_window_view(|_, cx| Once {
            state: cx.new(|cx| TextViewState::markdown(&source, cx)),
        });
        cx.run_until_parked();
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        view.update(cx, |view, cx| {
            view.state.update(cx, |state, cx| {
                state.set_text("word `code` now", cx);
            });
        });
        cx.run_until_parked();
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        let alive = RETAINED_LAYOUTS.with(|layouts| {
            layouts
                .borrow()
                .layouts
                .values()
                .filter(|retained| retained.state.strong_count() > 0)
                .count()
        });
        assert_eq!(alive, 3, "one live layout per remaining fragment");
    }

    /// The text, runs, and shaped lines the table holds for each element, in
    /// the order of their states.
    fn retained_shapes() -> Vec<(SharedString, Vec<TextRun>, Vec<Arc<WrappedLineLayout>>)> {
        RETAINED_LAYOUTS.with(|layouts| {
            let mut shapes = layouts
                .borrow()
                .layouts
                .iter()
                .map(|(key, retained)| {
                    let lines = retained.styled_text.layout().line_layouts();
                    let shape = (retained.text.clone(), retained.runs.clone(), lines.to_vec());
                    (*key, shape)
                })
                .collect::<Vec<_>>();
            shapes.sort_by_key(|(key, _)| *key);
            shapes.into_iter().map(|(_, shape)| shape).collect()
        })
    }

    /// Asserts that each element kept its text and runs, and the very lines
    /// its text was shaped into.
    fn assert_shaped_alike(
        actual: &[(SharedString, Vec<TextRun>, Vec<Arc<WrappedLineLayout>>)],
        expected: &[(SharedString, Vec<TextRun>, Vec<Arc<WrappedLineLayout>>)],
    ) {
        assert_eq!(actual.len(), expected.len());
        for ((text, runs, lines), (expected_text, expected_runs, expected_lines)) in
            actual.iter().zip(expected)
        {
            assert_eq!((text, runs), (expected_text, expected_runs));
            assert_eq!(lines.len(), expected_lines.len());
            assert!(
                lines
                    .iter()
                    .zip(expected_lines)
                    .all(|(line, expected)| Arc::ptr_eq(line, expected)),
                "{text:?} was shaped again"
            );
        }
    }

    /// Applying, moving, or removing a range highlight must leave text runs and
    /// shaped lines intact. Only the painted text color changes. Check links,
    /// paragraphs split by a code span, and syntax colors in code blocks.
    #[gpui::test]
    fn text_colors_keep_the_retained_layouts(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let markdown =
            "A [link](https://example.com) here.\n\nCall `foo` now.\n\n```rust\nlet x = 1;\n```";
        let (view, cx) = cx.add_window_view(|_, cx| Once {
            state: cx.new(|cx| TextViewState::markdown(markdown, cx)),
        });
        cx.run_until_parked();
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            retained_shapes()
        };
        draw(cx);
        let plain = draw(cx);
        // The paragraph with the link, the three fragments around `foo`, and the code block.
        assert!(plain.len() >= 5, "{} elements laid out", plain.len());

        let (yellow, black) = (gpui::yellow(), gpui::black());
        for (words, text_color) in [
            (["link", "foo now", "x = 1"], Some(black)),
            (["A li", "Call f", "let"], Some(black)),
            (["A li", "Call f", "let"], None),
            ([""; 3], None),
        ] {
            view.update(cx, |view, cx| {
                view.state.update(cx, |state, cx| {
                    let rendered = state.rendered_text();
                    let highlights = words
                        .into_iter()
                        .filter(|word| !word.is_empty())
                        .map(|word| {
                            let start = rendered.as_str().find(word).unwrap();
                            let highlight = RangeHighlight::new(start..start + word.len(), yellow);
                            match text_color {
                                Some(color) => highlight.with_text_color(color),
                                None => highlight,
                            }
                        })
                        .collect::<Vec<_>>();
                    state.set_range_highlights(highlights, cx).unwrap();
                })
            });
            cx.run_until_parked();
            assert_shaped_alike(&draw(cx), &plain);
        }
    }

    /// A paragraph much taller than the window lays out only the lines in
    /// view, and every line while a selection needs them.
    #[gpui::test]
    fn a_tall_flow_lays_out_only_the_lines_in_view(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let source = "word `code` ".repeat(300);
        let (view, cx) = cx.add_window_view(|_, cx| Once {
            state: cx.new(|cx| TextViewState::markdown(&source, cx)),
        });
        cx.simulate_resize(gpui::size(px(300.), px(120.)));
        cx.run_until_parked();
        let laid_out = |cx: &mut gpui::VisualTestContext| {
            RETAINED_LAYOUTS.with(|layouts| *layouts.borrow_mut() = Default::default());
            cx.update(|window, cx| window.draw(cx).clear(cx));
            RETAINED_LAYOUTS.with(|layouts| layouts.borrow().layouts.len())
        };
        laid_out(cx);
        let in_view = laid_out(cx);

        view.update(cx, |view, cx| {
            view.state.update(cx, |state, cx| state.select_all(cx))
        });
        let all = laid_out(cx);
        // "word ", "code", and " " per repeat, a few lines of them in view.
        assert!(all >= 600, "{all} fragments laid out with a selection");
        assert!(
            in_view > 0 && in_view * 10 < all,
            "{in_view} of {all} fragments laid out without one"
        );
    }

    /// Each streamed chunk creates a new block state. Retaining every earlier
    /// layout could leave four thousand complete layouts in memory, taking
    /// gigabytes for a long code block.
    #[gpui::test]
    fn a_streamed_block_does_not_keep_a_layout_per_chunk(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let code = "let value = compute(1, 2);\n".repeat(2000);
        let (view, cx) = cx.add_window_view(|_, cx| Once {
            state: cx.new(|cx| TextViewState::markdown(&format!("```\n{}", &code[..8000]), cx)),
        });
        cx.run_until_parked();
        for end in (8000..code.len()).step_by(4000) {
            let chunk = &code[end..(end + 4000).min(code.len())];
            view.update(cx, |view, cx| {
                view.state.update(cx, |state, cx| state.push_str(chunk, cx));
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        let (live, dead) = RETAINED_LAYOUTS.with(|layouts| {
            let layouts = layouts.borrow();
            let bytes = |alive: bool| -> usize {
                layouts
                    .layouts
                    .values()
                    .filter(|retained| (retained.state.strong_count() > 0) == alive)
                    .map(|retained| retained.text.len())
                    .sum()
            };
            (bytes(true), bytes(false))
        });
        assert!(live >= code.len() - 1, "the block's layout is kept");
        assert!(
            dead <= (2 * live).max(super::RETAINED_SWEEP_BYTES),
            "{dead} bytes of dead layouts beside {live} live ones"
        );
    }

    struct Toggle {
        shown: Entity<TextViewState>,
        hidden: Entity<TextViewState>,
        show_both: bool,
    }

    impl Render for Toggle {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .child(TextView::new(&self.shown))
                .when(self.show_both, |this| {
                    this.child(TextView::new(&self.hidden))
                })
        }
    }

    /// Text that frames no longer lay out, as a row a list scrolled past,
    /// lets its layout go once its window has drawn other text for a while,
    /// though its state lives on.
    #[gpui::test]
    fn layouts_left_unused_for_a_while_are_dropped(cx: &mut TestAppContext) {
        use super::{RETAINED_EVICT_EVERY, RETAINED_UNUSED_FRAMES};

        cx.update(crate::init);
        let (view, cx) = cx.add_window_view(|_, cx| Toggle {
            shown: cx.new(|cx| TextViewState::markdown("Shown paragraph.", cx)),
            hidden: cx.new(|cx| TextViewState::markdown("Hidden paragraph.", cx)),
            show_both: true,
        });
        cx.run_until_parked();
        let entries = || RETAINED_LAYOUTS.with(|layouts| layouts.borrow().layouts.len());
        /// The window's frames that laid out text so far.
        fn frame() -> u64 {
            RETAINED_LAYOUTS.with(|layouts| {
                let layouts = layouts.borrow();
                layouts.frames.values().map(|frames| frames.frame).sum()
            })
        }
        /// Draws until the window has laid out text for `frames` more frames.
        fn draw(view: &Entity<Toggle>, cx: &mut gpui::VisualTestContext, frames: u64) {
            let until = frame() + frames;
            while frame() < until {
                view.update(cx, |_, cx| cx.notify());
                cx.update(|window, cx| window.draw(cx).clear(cx));
            }
        }

        draw(&view, cx, 3);
        assert_eq!(entries(), 2);
        view.update(cx, |view, cx| {
            view.show_both = false;
            cx.notify();
        });
        draw(&view, cx, RETAINED_UNUSED_FRAMES - RETAINED_EVICT_EVERY);
        assert_eq!(entries(), 2, "the hidden text keeps its layout a while");
        draw(&view, cx, 2 * RETAINED_EVICT_EVERY + 1);
        assert_eq!(entries(), 1, "then only the text on screen keeps one");
    }

    /// A transcript keeps the states of the rows the reader scrolled past,
    /// and their layouts with them. Past 4096 live entries the table was
    /// swept on every insert, so every frame scanned the whole table.
    #[test]
    fn many_live_layouts_are_not_swept_on_every_insert() {
        use super::{InlineState, RetainedLayout, retain_layout};
        use gpui::{StyledText, TextStyle};
        use std::sync::{Arc, Mutex};

        fn insert(state: &Arc<Mutex<InlineState>>) {
            retain_layout(
                state,
                RetainedLayout {
                    state: Arc::downgrade(state),
                    styled_text: StyledText::new(""),
                    text: "x".into(),
                    runs: Vec::new(),
                    text_style: TextStyle::default(),
                    code_highlights: None,
                    window: gpui::WindowId::from(0),
                    frame: 0,
                },
            );
        }
        let reset = || RETAINED_LAYOUTS.with(|layouts| *layouts.borrow_mut() = Default::default());
        let sweeps = || RETAINED_LAYOUTS.with(|layouts| layouts.borrow().sweeps);
        let entries = || RETAINED_LAYOUTS.with(|layouts| layouts.borrow().layouts.len());

        reset();
        let live = (0..12_000)
            .map(|_| Arc::new(Mutex::new(InlineState::default())))
            .collect::<Vec<_>>();
        live.iter().for_each(insert);
        assert!(
            sweeps() <= 3,
            "{} sweeps for 12000 inserts of live layouts",
            sweeps()
        );
        assert_eq!(entries(), 12_000);

        // Dead entries beside them are still swept, once they double the
        // table.
        for _ in 0..30_000 {
            insert(&Arc::new(Mutex::new(InlineState::default())));
        }
        assert!(entries() <= 2 * 12_000, "{} entries", entries());
        drop(live);
        reset();
    }
}
