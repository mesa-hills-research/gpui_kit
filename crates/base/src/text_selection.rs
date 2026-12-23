use std::{
    any::TypeId,
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use gpui::{
    App, AppContext as _, Bounds, Context, DispatchPhase, Element, ElementId, Entity, EntityId,
    EventEmitter, FocusHandle, Global, GlobalElementId, Half, Hitbox, HitboxBehavior, Hsla,
    InputEvent as _, InspectorElementId, IntoElement, KeyContext, LayoutId, LongPressEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollWheelEvent, SharedString, Style, Subscription, TextLayout, TouchDragEvent, TouchPhase,
    WeakEntity, WeakFocusHandle, Window, point, px,
};

use crate::text_boundary::{line_range_at, word_range_at};
use crate::touch_selection::{
    EdgeDrag, SelectionEdge, TouchHandle, TouchSelectionSnapshot, caret_in_view,
};
use crate::{AutoScroll, GlobalState};

/// An opaque selection layer identifier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextSelectionScopeId(u64);

impl TextSelectionScopeId {
    /// Allocates a process-unique scope identifier.
    ///
    /// Keep the returned identifier for the lifetime of the logical scope
    /// rather than allocating a new one every frame.
    pub fn new() -> Self {
        static NEXT_SCOPE_ID: AtomicU64 = AtomicU64::new(1);
        let value = NEXT_SCOPE_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .expect("text selection scope identifiers exhausted");
        Self(value)
    }

    #[cfg(test)]
    const fn from_raw(value: u64) -> Self {
        Self(value)
    }
}

/// Stable participant-defined identity for virtualized participant content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextSelectionContentKey(u64);

impl TextSelectionContentKey {
    /// Creates a key from a participant-defined stable content identity.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the participant-defined value.
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// A group of participants that copy as one text. For example, the rows of a
/// document can share a group across several views.
///
/// Copy normally joins text from different participants with a line break.
/// Consecutive participants in document order that share a group use the
/// group's separator instead. It follows any trailing line breaks in the first
/// participant's text.
///
/// When the next participant belongs to a different group or none at all, Copy
/// uses the longer of the two separators if it's longer than a line break. This
/// keeps the Markdown source of one document's rows separate from surrounding
/// text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSelectionCopyGroup {
    id: u64,
    separator: SharedString,
}

impl TextSelectionCopyGroup {
    /// Creates a group with the given `id` and joins its participants' text
    /// with `separator` on copy.
    pub fn new(id: u64, separator: impl Into<SharedString>) -> Self {
        Self {
            id,
            separator: separator.into(),
        }
    }
}

/// A selection endpoint anchored to a participant's content coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSelectionEndpoint {
    entity_id: Option<EntityId>,
    point: Point<Pixels>,
    content_key: Option<TextSelectionContentKey>,
}

impl TextSelectionEndpoint {
    /// Creates an endpoint at a participant-relative content point.
    pub(crate) const fn new(entity_id: Option<EntityId>, point: Point<Pixels>) -> Self {
        Self {
            entity_id,
            point,
            content_key: None,
        }
    }

    /// Sets participant-defined endpoint metadata.
    pub(crate) const fn with_content_key(mut self, content_key: TextSelectionContentKey) -> Self {
        self.content_key = Some(content_key);
        self
    }

    /// Returns the participant which owns this endpoint, when it hit one.
    pub const fn entity_id(&self) -> Option<EntityId> {
        self.entity_id
    }

    /// Returns the participant-relative content point.
    pub const fn content_point(&self) -> Point<Pixels> {
        self.point
    }

    /// Returns participant-defined endpoint metadata captured when it hit a participant.
    pub const fn content_key(&self) -> Option<TextSelectionContentKey> {
        self.content_key
    }
}

/// Window-coordinate anchor and cursor points for painting a selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSelectionWindowPoints {
    anchor: Point<Pixels>,
    cursor: Point<Pixels>,
}

impl TextSelectionWindowPoints {
    /// Returns the stable anchor in window coordinates.
    pub const fn anchor(&self) -> Point<Pixels> {
        self.anchor
    }

    /// Returns the moving cursor in window coordinates.
    pub const fn cursor(&self) -> Point<Pixels> {
        self.cursor
    }
}

/// Participant-relative selection endpoints with an optional rendering projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSelectionSnapshot {
    anchor: TextSelectionEndpoint,
    cursor: TextSelectionEndpoint,
    is_selecting: bool,
    window_points: Option<TextSelectionWindowPoints>,
    coverage: TextSelectionCoverage,
}

/// How much of one participant participates in a window selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSelectionCoverage {
    /// Only the interval between this participant's two endpoints is selected.
    #[default]
    Bounded,
    /// The participant is selected from its beginning through its endpoint.
    FromStart,
    /// The participant is selected from its endpoint through its end.
    ToEnd,
    /// The entire participant lies between endpoints in other participants.
    Full,
}

impl TextSelectionSnapshot {
    /// Creates a snapshot from stable participant-relative endpoints.
    pub(crate) const fn new(anchor: TextSelectionEndpoint, cursor: TextSelectionEndpoint) -> Self {
        Self {
            anchor,
            cursor,
            is_selecting: false,
            window_points: None,
            coverage: TextSelectionCoverage::Bounded,
        }
    }

    /// Sets whether the pointer gesture is still active.
    pub(crate) const fn with_selecting(mut self, is_selecting: bool) -> Self {
        self.is_selecting = is_selecting;
        self
    }

    /// Sets the current window-coordinate rendering projection.
    pub(crate) const fn with_window_points(
        mut self,
        window_points: Option<TextSelectionWindowPoints>,
    ) -> Self {
        self.window_points = window_points;
        self
    }

    /// Sets the portion of the receiving participant covered by this selection.
    #[cfg(test)]
    pub(crate) const fn with_coverage(mut self, coverage: TextSelectionCoverage) -> Self {
        self.coverage = coverage;
        self
    }

    /// Returns the stable anchor endpoint.
    pub const fn anchor(&self) -> TextSelectionEndpoint {
        self.anchor
    }

    /// Returns the moving cursor endpoint.
    pub const fn cursor(&self) -> TextSelectionEndpoint {
        self.cursor
    }

    /// Returns whether the pointer gesture is still active.
    pub const fn is_selecting(&self) -> bool {
        self.is_selecting
    }

    /// Returns the window-coordinate endpoints for participants that need them.
    pub const fn window_points(&self) -> Option<TextSelectionWindowPoints> {
        self.window_points
    }

    /// Returns the portion of the receiving participant covered by this selection.
    pub const fn coverage(&self) -> TextSelectionCoverage {
        self.coverage
    }
}

/// Retained element state proving a participant is still in the window.
///
/// Participants report their geometry during `paint`. For an `Entity::cached`
/// view, GPUI replays the recorded frame and retained element state instead of
/// painting again. This marker survives those frames until the frame that drops
/// the element.
struct RenderedMarker;

/// Per-frame geometry reported by a [`TextSelectionHandle`] participant.
pub struct TextSelectionRegistration {
    hitbox: Hitbox,
    bounds: Bounds<Pixels>,
    scroll_offset: Point<Pixels>,
    scope: TextSelectionScopeId,
    document_order: u64,
    text_bounds: Vec<Bounds<Pixels>>,
    self_scroll: bool,
    selection_edges: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
    rendered: Option<WeakEntity<RenderedMarker>>,
    document_position: Option<(u64, u64)>,
}

impl TextSelectionRegistration {
    /// Creates a registration with default scope, order, and scroll offset.
    pub fn new(hitbox: Hitbox, bounds: Bounds<Pixels>) -> Self {
        Self {
            hitbox,
            bounds,
            scroll_offset: Point::default(),
            scope: TextSelectionScopeId::default(),
            document_order: 0,
            text_bounds: Vec::new(),
            self_scroll: false,
            selection_edges: None,
            rendered: None,
            document_position: None,
        }
    }

    /// Places the participant at `position` within `document`, such as the
    /// rows of one long text shown as separate views in a list.
    ///
    /// Participants of one document are ordered by position, frame after
    /// frame, where others are ordered by [`Self::with_document_order`] in
    /// each frame. A participant of a document that stops being drawn while
    /// a selection covers it stays in the selection. An end of the selection
    /// in it holds, its selected text is copied with the rest, and it shows
    /// as selected again when it comes back. Any `u64` can be a position.
    pub fn with_document_position(mut self, document: u64, position: u64) -> Self {
        self.document_position = Some((document, position));
        self
    }

    /// Ties this registration to the retained state of the element reporting
    /// it, so that a frame replayed from that element's cached view keeps it.
    ///
    /// Call this from the reporting element's `prepaint` or `paint`. A
    /// registration made outside a drawing element cannot be tied to one and
    /// is swept the first frame it misses, as every registration used to be.
    pub fn with_rendered_element(
        mut self,
        participant: &TextSelectionHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        self.rendered = Some(
            window
                .use_keyed_state(
                    ElementId::NamedInteger(
                        "text-selection-participant".into(),
                        participant.entity_id().as_u64(),
                    ),
                    cx,
                    |_, _| RenderedMarker,
                )
                .downgrade(),
        );
        self
    }

    /// Whether the element that reported this registration is still part of
    /// the window, even if it did not paint the frame that just finished.
    fn is_rendered(&self) -> bool {
        self.rendered
            .as_ref()
            .is_some_and(|marker| marker.upgrade().is_some())
    }

    /// Marks a participant that scrolls its own content in response to
    /// [`TextSelectionEvent::AutoScroll`]. Drag auto-scroll then drives it
    /// directly, measured against its own bounds, instead of synthesizing a
    /// wheel event for the nearest scrollable ancestor.
    pub(crate) fn with_self_scroll(mut self, self_scroll: bool) -> Self {
        self.self_scroll = self_scroll;
        self
    }

    /// Sets the participant's content scroll offset.
    pub fn with_scroll_offset(mut self, scroll_offset: Point<Pixels>) -> Self {
        self.scroll_offset = scroll_offset;
        self
    }

    /// Sets the opaque selection scope.
    pub fn with_scope(mut self, scope: TextSelectionScopeId) -> Self {
        self.scope = scope;
        self
    }

    /// Sets the stable logical document order.
    pub fn with_document_order(mut self, document_order: u64) -> Self {
        self.document_order = document_order;
        self
    }

    /// Sets the glyph-bearing bounds used to reject blank-only gestures.
    pub fn with_text_bounds(mut self, text_bounds: Vec<Bounds<Pixels>>) -> Self {
        self.text_bounds = text_bounds;
        self
    }

    /// Sets the positions of the touch handles in window coordinates. Pass the
    /// caret line boxes painted before the first selected character and after
    /// the last.
    pub fn with_selection_edges(mut self, start: Bounds<Pixels>, end: Bounds<Pixels>) -> Self {
        self.selection_edges = Some((start, end));
        self
    }

    /// Returns the participant hitbox.
    pub fn hitbox(&self) -> &Hitbox {
        &self.hitbox
    }

    /// Returns the participant's window-coordinate bounds.
    pub const fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// Returns the participant's content scroll offset.
    pub const fn scroll_offset(&self) -> Point<Pixels> {
        self.scroll_offset
    }

    /// Returns the opaque selection scope.
    pub const fn scope(&self) -> TextSelectionScopeId {
        self.scope
    }

    /// Returns the stable logical document order.
    pub const fn document_order(&self) -> u64 {
        self.document_order
    }

    /// Returns the glyph-bearing bounds used to reject blank-only gestures.
    pub fn text_bounds(&self) -> &[Bounds<Pixels>] {
        &self.text_bounds
    }

    /// Returns the caret line boxes at the participant's selection ends.
    pub const fn selection_edges(&self) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        self.selection_edges
    }

    /// Returns the participant's document and position in it, if it has one.
    pub const fn document_position(&self) -> Option<(u64, u64)> {
        self.document_position
    }
}

/// A participant's place in reading order. The rows of a document sit
/// together, in the order of their positions, where the document order of
/// its first drawn row puts them. Any other participant sits at its document
/// order.
type ReadingKey = (u64, u64, u64);

/// Laid-out text reported by a plain selection participant during paint.
#[derive(Clone)]
pub struct TextSelectionRun {
    /// Logical order within the containing participant.
    document_order: u64,
    /// The exact text used to produce `layout`.
    text: SharedString,
    /// Laid-out glyph geometry in window coordinates.
    layout: TextLayout,
    /// The run's window-coordinate paint bounds.
    bounds: Bounds<Pixels>,
}

impl TextSelectionRun {
    /// Creates a laid-out text run.
    pub fn new(text: impl Into<SharedString>, layout: TextLayout, bounds: Bounds<Pixels>) -> Self {
        Self {
            document_order: 0,
            text: text.into(),
            layout,
            bounds,
        }
    }

    /// Sets the run's logical order within the participant.
    pub const fn with_document_order(mut self, document_order: u64) -> Self {
        self.document_order = document_order;
        self
    }

    /// Returns the run's logical order within its participant.
    pub const fn document_order(&self) -> u64 {
        self.document_order
    }

    /// Returns the exact text used to produce the layout.
    pub fn text(&self) -> &SharedString {
        &self.text
    }

    /// Returns the laid-out glyph geometry.
    pub fn layout(&self) -> &TextLayout {
        &self.layout
    }

    /// Returns the run's window-coordinate paint bounds.
    pub const fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }
}

/// Selection projected onto a participant's laid-out text runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSelectionProjection {
    /// Selected UTF-8 byte ranges paired with the input runs.
    ranges: Vec<Option<Range<usize>>>,
    /// Whether the participant participates in the current selection.
    is_active: bool,
}

impl TextSelectionProjection {
    /// Returns selected UTF-8 byte ranges paired with the input runs.
    pub fn ranges(&self) -> &[Option<Range<usize>>] {
        &self.ranges
    }

    /// Returns whether the participant participates in the selection.
    pub const fn is_active(&self) -> bool {
        self.is_active
    }
}

/// Projects a participant selection snapshot onto laid-out plain-text runs.
///
/// The states follow input order so callers can match each state to its run.
/// Every range starts and ends at character boundaries. Only participants that
/// cache selected text for copying use `order`.
fn project_ranges(
    snapshot: Option<TextSelectionSnapshot>,
    runs: &[TextSelectionRun],
) -> TextSelectionProjection {
    let Some(snapshot) = snapshot else {
        return TextSelectionProjection {
            ranges: vec![None; runs.len()],
            is_active: false,
        };
    };
    let Some(window_points) = snapshot.window_points() else {
        return TextSelectionProjection {
            ranges: vec![None; runs.len()],
            is_active: true,
        };
    };

    TextSelectionProjection {
        ranges: runs
            .iter()
            .map(|run| selection_range_for_run(run, window_points.anchor, window_points.cursor))
            .collect(),
        is_active: true,
    }
}

fn selection_range_for_run(
    run: &TextSelectionRun,
    selection_start: Point<Pixels>,
    selection_end: Point<Pixels>,
) -> Option<Range<usize>> {
    if run.text.len() != run.layout.len() {
        return None;
    }

    if run.text.is_empty() {
        return None;
    }

    let line_height = run.layout.line_height();
    // Selection tests use each character's row top and height. If every row
    // misses the band, or all rows lie strictly inside it without either
    // endpoint, every character has the same result. Handle those cases before
    // the loop that scans the layout twice per character.
    let (rows_top, rows_bottom) = text_rows_extent(&run.layout, line_height);
    let band_top = selection_start.y.min(selection_end.y);
    let band_bottom = selection_start.y.max(selection_end.y);
    if rows_bottom <= band_top || rows_top > band_bottom {
        return None;
    }
    if band_top < rows_top && band_bottom >= rows_bottom {
        return Some(0..run.text.len());
    }

    let mut range = None;
    for (offset, character) in run.text.char_indices() {
        let next_offset = offset + character.len_utf8();
        let Some(position) = run.layout.position_for_index(offset) else {
            continue;
        };

        let char_width = run
            .layout
            .position_for_index(next_offset)
            .filter(|next| next.y == position.y)
            .map_or_else(|| line_height.half(), |next| next.x - position.x);

        if point_in_selection_band(
            position,
            char_width,
            selection_start,
            selection_end,
            line_height,
        ) {
            range.get_or_insert(offset..offset).end = next_offset;
        }
    }
    range
}

/// The top of the first laid-out row of `text_layout` and the bottom of its
/// last one, each row `line_height` tall as a selection band test sees it.
///
/// Accumulate both endpoints exactly as [`TextLayout::position_for_index`]
/// places rows so comparisons match the character-by-character walk bit for
/// bit. This extent is an upper bound. The last row may be empty or contain
/// only a character positioned at the previous row's end.
pub(crate) fn text_rows_extent(text_layout: &TextLayout, line_height: Pixels) -> (Pixels, Pixels) {
    let top = text_layout.bounds().top();
    let layout_line_height = text_layout.line_height();
    let lines = text_layout.line_layouts();
    let mut last_line_top = top;
    for line in lines.iter().take(lines.len().saturating_sub(1)) {
        last_line_top += line.size(layout_line_height).height;
    }
    let last_row_top = lines.last().map_or(top, |line| {
        last_line_top + line.wrap_boundaries.len() as f32 * layout_line_height
    });
    (top, last_row_top + line_height)
}

fn points_for_multi_click(
    runs: &[TextSelectionRun],
    position: Point<Pixels>,
    click_count: usize,
) -> Option<(Point<Pixels>, Point<Pixels>)> {
    let run = runs.iter().find(|run| run.bounds.contains(&position))?;
    if run.text.len() != run.layout.len() {
        return None;
    }
    let offset = run.layout.index_for_position(position).ok()?;
    let range = match click_count {
        2 => word_range_at(&run.text, offset)?,
        3.. => line_range_at(&run.text, offset),
        _ => return None,
    };
    if range.is_empty() {
        return None;
    }
    Some((
        run.layout.position_for_index(range.start)?,
        run.layout.position_for_index(range.end)?,
    ))
}

fn point_in_selection_band(
    position: Point<Pixels>,
    char_width: Pixels,
    selection_start: Point<Pixels>,
    selection_end: Point<Pixels>,
    line_height: Pixels,
) -> bool {
    let point_in_line =
        |point: Point<Pixels>| point.y >= position.y && point.y < position.y + line_height;
    let top = selection_start.y.min(selection_end.y);
    let bottom = selection_start.y.max(selection_end.y);
    let x = position.x + char_width.half();

    if position.y + line_height <= top || position.y > bottom {
        return false;
    }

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
    if point_in_line(top_point) {
        x >= top_point.x
    } else if point_in_line(bottom_point) {
        x <= bottom_point.x
    } else {
        true
    }
}

type FocusCallback = Rc<dyn Fn(&mut Window, &mut App)>;
type ClearHandler = Rc<dyn Fn(&mut App)>;
type CopyCallback = Rc<dyn Fn(&mut App) -> String>;
type CopyGroupCallback = Rc<dyn Fn(&App) -> Option<TextSelectionCopyGroup>>;
type ContentKeyResolver = Rc<dyn Fn(Point<Pixels>, &App) -> Option<TextSelectionContentKey>>;

/// Notifications emitted by a text-selection participant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextSelectionEvent {
    /// The participant's window-selection projection changed.
    SelectionChanged(Option<TextSelectionSnapshot>),
    /// The active drag requests vertical auto-scroll, or `None` to stop.
    AutoScroll(Option<Pixels>),
    /// Window selection cleared the participant's participant-local state.
    Cleared,
    /// The participant's touch selection appeared, moved, or disappeared, or a
    /// handle drag started or ended. Render the participant again because it
    /// paints the handles and computes hitboxes from the endpoints painted in
    /// the previous frame.
    TouchSelectionChanged,
}

struct CopyItem {
    document_order: u64,
    callback: Option<CopyCallback>,
    group: Option<CopyGroupCallback>,
    fallback: String,
}

fn resolve_copy_items(mut items: Vec<CopyItem>, cx: &mut App) -> String {
    items.sort_by_key(|item| item.document_order);
    let mut copied = String::new();
    let mut last_group: Option<TextSelectionCopyGroup> = None;
    for item in items {
        let text = item
            .callback
            .map(|callback| callback(cx))
            .unwrap_or(item.fallback);
        if text.trim().is_empty() {
            continue;
        }
        let group = item.group.and_then(|group| group(cx));
        if !copied.is_empty() {
            let separator = match (&last_group, &group) {
                (Some(last), Some(group)) if last.id == group.id => Some(&group.separator),
                _ => last_group
                    .iter()
                    .chain(&group)
                    .map(|group| &group.separator)
                    .max_by_key(|separator| separator.len())
                    .filter(|separator| separator.len() > 1),
            };
            match separator {
                Some(separator) => {
                    copied.truncate(copied.trim_end_matches('\n').len());
                    copied.push_str(separator);
                }
                None => copied.push('\n'),
            }
        }
        copied.push_str(&text);
        last_group = group;
    }
    copied
}

/// The text of the selected ranges of `runs`, in the order of the runs.
fn selected_copy_text(runs: &[TextSelectionRun], states: &TextSelectionProjection) -> String {
    let mut selected_runs = runs
        .iter()
        .zip(states.ranges())
        .enumerate()
        .filter_map(|(index, (run, state))| {
            state.as_ref().map(|range| {
                debug_assert!(run.text.is_char_boundary(range.start));
                debug_assert!(run.text.is_char_boundary(range.end));
                (
                    run.document_order,
                    index,
                    run.text[range.clone()].to_string(),
                )
            })
        })
        .collect::<Vec<_>>();
    selected_runs.sort_by_key(|(order, index, _)| (*order, *index));
    selected_runs.into_iter().map(|(_, _, text)| text).collect()
}

fn dispatch_clear_handlers(handlers: Vec<ClearHandler>, cx: &mut App) {
    for handler in handlers {
        handler(cx);
    }
}

struct SelectableTextState {
    fallback_copy_text: String,
    projected_copy_text: Option<String>,
    runs: Vec<TextSelectionRun>,
    /// The runs of a participant that stopped being drawn while it held an
    /// end of the selection, kept to copy only the part that is selected.
    undrawn_runs: Vec<TextSelectionRun>,
    local_selection: bool,
    snapshot: Option<TextSelectionSnapshot>,
    on_focus: Option<FocusCallback>,
    clear: Option<ClearHandler>,
    copy: Option<CopyCallback>,
    copy_group: Option<CopyGroupCallback>,
    content_key_resolver: Option<ContentKeyResolver>,
    select_all: Option<FocusCallback>,
    /// The focus handle of the view showing this text, and the key context
    /// its keys are bound in. See [`TextSelectionFocus`].
    view_focus: Option<(WeakFocusHandle, KeyContext)>,
    /// The selection of the window it was last registered in.
    window_selection: Option<WeakEntity<WindowSelectionState>>,
}

impl EventEmitter<TextSelectionEvent> for SelectableTextState {}

impl SelectableTextState {
    fn new(fallback_copy_text: impl Into<String>) -> Self {
        Self {
            fallback_copy_text: fallback_copy_text.into(),
            projected_copy_text: None,
            runs: Vec::new(),
            undrawn_runs: Vec::new(),
            local_selection: false,
            snapshot: None,
            on_focus: None,
            clear: None,
            copy: None,
            copy_group: None,
            content_key_resolver: None,
            select_all: None,
            view_focus: None,
            window_selection: None,
        }
    }

    /// The current geometry selection snapshot for this participant.
    fn snapshot(&self) -> Option<TextSelectionSnapshot> {
        self.snapshot
    }

    /// Sets the text copied by this participant when it participates in selection.
    fn set_fallback_copy_text(&mut self, text: impl Into<String>) {
        self.fallback_copy_text = text.into();
        self.projected_copy_text = None;
    }

    /// Marks participant-local selection (for example select-all) as active.
    fn set_local_selection(&mut self, active: bool) {
        self.local_selection = active;
    }

    /// Projects this participant's current snapshot onto plain-text runs and caches
    /// their selected substrings for the window selection query.
    ///
    /// Call this once per painted run. A snapshot change or
    /// Clearing window selection invalidates the cache immediately, so copy
    /// never returns text from a previous projection while waiting to repaint.
    fn update_runs(&mut self, runs: &[TextSelectionRun]) -> TextSelectionProjection {
        self.runs = runs.to_vec();
        self.undrawn_runs = Vec::new();
        let states = project_ranges(self.snapshot, runs);
        self.projected_copy_text = Some(selected_copy_text(runs, &states));
        states
    }

    /// The text it adds to a copy, unless a callback makes that.
    fn projected_copy(&self) -> Option<&str> {
        ((self.snapshot.is_some() || self.local_selection) && self.copy.is_none()).then(|| {
            self.projected_copy_text
                .as_deref()
                .unwrap_or(&self.fallback_copy_text)
        })
    }

    /// Keeps the runs of a participant that stops being drawn while it holds
    /// an end of the selection, so that it goes on copying only the part of
    /// them that is selected.
    fn keep_runs_undrawn(&mut self) {
        self.undrawn_runs = std::mem::take(&mut self.runs);
    }

    /// Projects the runs kept by [`Self::keep_runs_undrawn`] onto `points`
    /// and caches their selected text, unless the cache still holds the
    /// text of the current snapshot.
    fn project_undrawn(&mut self, points: TextSelectionWindowPoints) {
        let Some(snapshot) = self.snapshot else {
            return;
        };
        if self.projected_copy_text.is_some() || self.undrawn_runs.is_empty() {
            return;
        }
        let snapshot = snapshot.with_window_points(Some(points));
        let states = project_ranges(Some(snapshot), &self.undrawn_runs);
        self.projected_copy_text = Some(selected_copy_text(&self.undrawn_runs, &states));
    }

    /// Installs the callback which focuses the participant when a drag begins in it.
    fn set_focus_handler(&mut self, callback: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_focus = Some(Rc::new(callback));
    }

    fn clear_with(&mut self, callback: impl Fn(&mut App) + 'static) {
        self.clear = Some(Rc::new(callback));
    }

    /// Installs a participant-specific copy projection.
    fn copy_with(&mut self, callback: impl Fn(&mut App) -> String + 'static) {
        self.copy = Some(Rc::new(callback));
    }

    fn copy_group_with(
        &mut self,
        callback: impl Fn(&App) -> Option<TextSelectionCopyGroup> + 'static,
    ) {
        self.copy_group = Some(Rc::new(callback));
    }

    /// Installs a participant-specific lookup for stable virtualized content keys.
    fn resolve_content_key_with(
        &mut self,
        callback: impl Fn(Point<Pixels>, &App) -> Option<TextSelectionContentKey> + 'static,
    ) {
        self.content_key_resolver = Some(Rc::new(callback));
    }

    fn set_snapshot(&mut self, snapshot: Option<TextSelectionSnapshot>, cx: &mut Context<Self>) {
        if self.snapshot == snapshot {
            return;
        }
        self.snapshot = snapshot;
        self.projected_copy_text = None;
        cx.emit(TextSelectionEvent::SelectionChanged(snapshot));
    }

    fn clear_state(&mut self, cx: &mut Context<Self>) -> Option<ClearHandler> {
        self.snapshot = None;
        self.projected_copy_text = None;
        self.undrawn_runs = Vec::new();
        self.local_selection = false;
        cx.emit(TextSelectionEvent::Cleared);
        cx.emit(TextSelectionEvent::SelectionChanged(None));
        self.clear.clone()
    }

    fn set_auto_scroll(&self, delta: Option<Pixels>, cx: &mut Context<Self>) {
        cx.emit(TextSelectionEvent::AutoScroll(delta));
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(callback) = self.on_focus.clone() {
            window.defer(cx, move |window, cx| callback(window, cx));
        }
    }

    fn copy_item(&self, document_order: u64) -> Option<CopyItem> {
        (self.snapshot.is_some() || self.local_selection).then(|| CopyItem {
            document_order,
            callback: self.copy.clone(),
            group: self.copy_group.clone(),
            fallback: self
                .projected_copy_text
                .clone()
                .unwrap_or_else(|| self.fallback_copy_text.clone()),
        })
    }
}

/// The touch handles a participant laid out for a frame, with their hitboxes.
#[derive(Default)]
pub struct TouchHandleLayout {
    hitboxes: Vec<(SelectionEdge, Hitbox)>,
}

/// A stable, participant-neutral handle for text that participates in window selection.
#[derive(Clone)]
pub struct TextSelectionHandle(Entity<SelectableTextState>);

impl TextSelectionHandle {
    /// Creates a selection participant handle with fallback text for copying.
    pub fn new(fallback_copy_text: impl Into<String>, cx: &mut App) -> Self {
        Self(cx.new(|_| SelectableTextState::new(fallback_copy_text)))
    }

    /// Returns this participant's stable identity.
    pub fn entity_id(&self) -> EntityId {
        self.0.entity_id()
    }

    /// Returns the current geometry selection snapshot for this participant.
    pub fn snapshot(&self, cx: &App) -> Option<TextSelectionSnapshot> {
        self.unpublished_snapshot(cx)
            .unwrap_or_else(|| self.0.read(cx).snapshot())
    }

    /// Sets the fallback text copied while this participant participates.
    pub fn set_fallback_copy_text(&self, text: impl Into<String>, cx: &mut App) {
        self.0
            .update(cx, |state, _| state.set_fallback_copy_text(text));
    }

    /// Marks participant-local selection, such as select-all, as active.
    pub fn set_local_selection(&self, active: bool, cx: &mut App) {
        self.0
            .update(cx, |state, _| state.set_local_selection(active));
    }

    /// Returns whether participant-local selection is active.
    pub fn has_local_selection(&self, cx: &App) -> bool {
        self.0.read(cx).local_selection
    }

    /// Registers this participant and its geometry for the current frame.
    pub fn register(
        &self,
        mut registration: TextSelectionRegistration,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(scope) = current_text_selection_scope(window.window_handle().window_id(), cx) {
            registration.scope = scope;
        }
        let Some(state) = WindowSelectionState::existing(window, cx) else {
            return;
        };
        let window_selection = state.downgrade();
        self.0.update(cx, |participant, _| {
            participant.window_selection = Some(window_selection);
        });
        state.update(cx, |state, cx| {
            state.record_participant(self.clone(), registration, cx)
        });
    }

    /// The snapshot this participant has since the registrations of this
    /// frame, or `None` while the published one still holds.
    fn unpublished_snapshot(&self, cx: &App) -> Option<Option<TextSelectionSnapshot>> {
        let window_selection = self.0.read(cx).window_selection.as_ref()?.upgrade()?;
        window_selection
            .read(cx)
            .unpublished_snapshot(self.entity_id())
    }

    /// Projects the current snapshot onto plain-text runs and caches their copy text.
    pub fn update_runs(&self, runs: &[TextSelectionRun], cx: &mut App) -> TextSelectionProjection {
        self.project_runs(runs, cx).0
    }

    /// The same as [`Self::update_runs`], with whether the text to copy from
    /// this participant changed.
    pub(crate) fn project_runs(
        &self,
        runs: &[TextSelectionRun],
        cx: &mut App,
    ) -> (TextSelectionProjection, bool) {
        let unpublished = self.unpublished_snapshot(cx);
        self.0.update(cx, |state, cx| {
            if let Some(snapshot) = unpublished {
                state.set_snapshot(snapshot, cx);
            }
            let before = state.projected_copy().map(String::from);
            let projection = state.update_runs(runs);
            let changed = before.as_deref() != state.projected_copy();
            (projection, changed)
        })
    }

    // Rich text paints its own selection. Keep geometry only for word hit
    // testing.
    pub(crate) fn set_hit_test_runs(&self, runs: &[TextSelectionRun], cx: &mut App) {
        self.0.update(cx, |state, _| state.runs = runs.to_vec());
    }

    #[cfg(test)]
    pub(crate) fn hit_test_run_count(&self, cx: &App) -> usize {
        self.0.read(cx).runs.len()
    }

    /// Subscribes to participant selection notifications.
    pub fn subscribe(
        &self,
        mut callback: impl FnMut(&TextSelectionEvent, &mut App) + 'static,
        cx: &mut App,
    ) -> Subscription {
        cx.subscribe(&self.0, move |_, event, cx| callback(event, cx))
    }

    /// Subscribes `window` to refresh whenever this participant's selection changes.
    #[must_use = "retain the subscription or explicitly detach it"]
    pub fn refresh_window_on_change(&self, window: &Window, cx: &mut App) -> Subscription {
        let window = window.window_handle();
        self.subscribe(
            move |event, cx| {
                if matches!(event, TextSelectionEvent::SelectionChanged(_)) {
                    _ = window.update(cx, |_, window, _| window.refresh());
                }
            },
            cx,
        )
    }

    /// Sets the callback which focuses the participant when a drag begins in it.
    pub fn focus_with(&self, callback: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) {
        self.0
            .update(cx, |state, _| state.set_focus_handler(callback));
    }

    /// Sets the synchronous participant cleanup command used by window clear.
    pub fn clear_with(&self, callback: impl Fn(&mut App) + 'static, cx: &mut App) {
        self.0.update(cx, |state, _| state.clear_with(callback));
    }

    /// Sets a participant-specific copy projection.
    pub fn copy_with(&self, callback: impl Fn(&mut App) -> String + 'static, cx: &mut App) {
        self.0.update(cx, |state, _| state.copy_with(callback));
    }

    /// Sets the callback that selects all of the participant's text, which
    /// puts Select All in the context menu that opens on it. See
    /// [`TextSelection::on_context_menu`].
    pub fn select_all_with(
        &self,
        callback: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |state, _| state.select_all = Some(Rc::new(callback)));
    }

    /// Names the focus handle of the view showing this text, and the key
    /// context its keys are bound in, so its keys keep working while it
    /// holds focus but isn't drawn. See [`TextSelectionFocus`].
    pub(crate) fn set_view_focus(
        &self,
        focus_handle: &FocusHandle,
        key_context: KeyContext,
        cx: &mut App,
    ) {
        let focus_handle = focus_handle.downgrade();
        self.0.update(cx, |state, _| {
            state.view_focus = Some((focus_handle, key_context))
        });
    }

    /// Sets the [`TextSelectionCopyGroup`] the participant's copied text
    /// joins its neighbours' by, asked for at every copy.
    pub fn copy_group_with(
        &self,
        callback: impl Fn(&App) -> Option<TextSelectionCopyGroup> + 'static,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |state, _| state.copy_group_with(callback));
    }

    /// Lays out the touch handles at the selection endpoints painted in the
    /// previous frame. Each handle gets a hitbox at its grip. Call this during
    /// the participant's prepaint and pass the result to
    /// [`Self::paint_touch_handles`].
    pub fn prepaint_touch_handles(&self, window: &mut Window, cx: &App) -> TouchHandleLayout {
        let Some(state) = WindowSelectionState::existing(window, cx) else {
            return TouchHandleLayout::default();
        };
        let hitboxes = state
            .read(cx)
            .touch_handles_of(self.entity_id())
            .into_iter()
            .map(|(edge, caret)| {
                let hitbox = window.insert_hitbox(
                    TouchHandle::hit_bounds(edge, caret),
                    HitboxBehavior::BlockMouse,
                );
                (edge, hitbox)
            })
            .collect();
        TouchHandleLayout { hitboxes }
    }

    /// Paints the handles at the selection endpoints in `color`. Call this at
    /// the end of the participant's paint pass after [`Self::register`] for the
    /// frame. This keeps the handles with the participant in paint order so
    /// anything drawn over the text also covers its handles.
    ///
    /// When a finger drags a handle, Base moves the selection with it.
    pub fn paint_touch_handles(
        &self,
        layout: &TouchHandleLayout,
        color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(state) = WindowSelectionState::existing(window, cx) else {
            return;
        };
        for (edge, caret) in state.read(cx).touch_handles_of(self.entity_id()) {
            TouchHandle::paint(edge, caret, color, window);
        }
        for (edge, hitbox) in &layout.hitboxes {
            let edge = *edge;
            state.update(cx, |state, _| state.register_touch_ui(hitbox.bounds));
            // Offer the drag at first contact before it becomes a tap, a long
            // press, or a pan.
            window.on_mouse_event({
                let hitbox = hitbox.clone();
                let state = state.downgrade();
                move |event: &TouchDragEvent, phase, window, cx| {
                    if !phase.bubble()
                        || event.phase != TouchPhase::Started
                        || window.default_prevented()
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    window.prevent_default();
                    cx.stop_propagation();
                    state.update(cx, |state, cx| {
                        state.begin_edge_drag(edge, event.position, window, cx)
                    });
                    WindowSelectionState::resolve_content_keys(&state, cx);
                }
            });
            // Offer the same drag for a mouse pointer.
            window.on_mouse_event({
                let hitbox = hitbox.clone();
                let state = state.downgrade();
                move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble()
                        || event.button != MouseButton::Left
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    cx.stop_propagation();
                    state.update(cx, |state, cx| {
                        state.begin_edge_drag(edge, event.position, window, cx)
                    });
                    WindowSelectionState::resolve_content_keys(&state, cx);
                }
            });
        }
    }

    /// Sets a participant-specific lookup for stable virtualized content keys.
    pub fn resolve_content_key_with(
        &self,
        callback: impl Fn(Point<Pixels>, &App) -> Option<TextSelectionContentKey> + 'static,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |state, _| state.resolve_content_key_with(callback));
    }

    fn downgrade(&self) -> WeakEntity<SelectableTextState> {
        self.0.downgrade()
    }
}

#[derive(Clone)]
struct ParticipantRegistration {
    participant: WeakEntity<SelectableTextState>,
    registration: Rc<TextSelectionRegistration>,
    generation: u64,
    /// No longer drawn, and kept because the selection covers it (see
    /// [`TextSelectionRegistration::with_document_position`]). Its geometry
    /// is where it was last drawn, so it takes no part in hit testing.
    offscreen: bool,
}

#[derive(Clone)]
struct SelectionEndpoint {
    participant: Option<WeakEntity<SelectableTextState>>,
    point: Point<Pixels>,
    inside: bool,
    inside_text: bool,
    content_key: Option<TextSelectionContentKey>,
    content_key_resolver: Option<(ContentKeyResolver, Point<Pixels>)>,
}

impl SelectionEndpoint {
    fn snapshot(&self) -> TextSelectionEndpoint {
        let snapshot = TextSelectionEndpoint::new(self.entity_id(), self.point);
        if let Some(content_key) = self.content_key {
            snapshot.with_content_key(content_key)
        } else {
            snapshot
        }
    }

    fn resolve(
        &self,
        participants: &HashMap<EntityId, ParticipantRegistration>,
    ) -> Option<Point<Pixels>> {
        let participant = self.participant.as_ref()?;
        let registration = participants.get(&participant.entity_id())?;
        participant.upgrade()?;
        Some(
            self.point
                + registration.registration.scroll_offset
                + registration.registration.bounds.origin,
        )
    }

    fn entity_id(&self) -> Option<EntityId> {
        self.participant
            .as_ref()
            .map(|participant| participant.entity_id())
    }
}

/// How far above or below the drawn text an end in a row no longer drawn is
/// placed. It only has to lie beyond any text that can be drawn.
const BEYOND_DRAWN: Pixels = px(1_000_000.);

/// Where a selection end is, for the rows that paint the selection.
///
/// In long documents a row position can exceed the precision of a pixel
/// coordinate. For an endpoint outside the drawn rows, record which side of the
/// drawn text it lies on rather than its distance.
#[derive(Clone, Copy, Debug, PartialEq)]
enum EndPlacement {
    /// At a point in window coordinates.
    At(Point<Pixels>),
    /// In a row that comes before every drawn row of its document.
    BeforeDrawn,
    /// In a row that comes after every drawn row of its document.
    AfterDrawn,
}

impl EndPlacement {
    fn point(self) -> Point<Pixels> {
        match self {
            Self::At(point) => point,
            Self::BeforeDrawn => point(px(0.), -BEYOND_DRAWN),
            Self::AfterDrawn => point(px(0.), BEYOND_DRAWN),
        }
    }

    fn is_beyond_drawn(self) -> bool {
        !matches!(self, Self::At(_))
    }
}

/// Touch handles and edit menu left by a long press.
///
/// The presentation layer draws both and reports their bounds every frame. A
/// press on a handle or menu item mustn't also reach the text underneath and
/// clear the selection.
#[derive(Default)]
struct TouchSelection {
    /// The current selection was made by touch and carries handles.
    active: bool,
    menu_open: bool,
    drag: Option<EdgeDrag>,
    /// Handle and menu bounds for the current and previous frames. A press can
    /// arrive between frames before the new positions have been painted.
    ui_bounds: Vec<Bounds<Pixels>>,
    previous_ui_bounds: Vec<Bounds<Pixels>>,
    /// Last known endpoints `(start, end, start_visible, end_visible)`. During
    /// a drag the cursor may fall between characters and no participant may
    /// paint a selection that frame. Keep the endpoints so the handle under the
    /// finger and the drag survive.
    last_edges: std::cell::Cell<Option<(Bounds<Pixels>, Bounds<Pixels>, bool, bool)>>,
}

impl TouchSelection {
    fn covers(&self, position: Point<Pixels>) -> bool {
        self.active
            && self
                .ui_bounds
                .iter()
                .chain(&self.previous_ui_bounds)
                .any(|bounds| bounds.contains(&position))
    }

    /// Keep the previous frame's painted bounds for one more frame.
    fn begin_frame(&mut self) {
        self.previous_ui_bounds = std::mem::take(&mut self.ui_bounds);
    }

    /// Clear the handles and menu and report whether any were present.
    fn reset(&mut self) -> bool {
        let had = self.active;
        self.active = false;
        self.menu_open = false;
        self.drag = None;
        self.last_edges.set(None);
        had
    }
}

/// Window-local generic text-selection state.
#[derive(Default)]
struct WindowSelectionState {
    participants: HashMap<EntityId, ParticipantRegistration>,
    active_scope: TextSelectionScopeId,
    anchor: Option<SelectionEndpoint>,
    cursor: Option<SelectionEndpoint>,
    pending_extension_anchor: Option<SelectionEndpoint>,
    is_selecting: bool,
    did_hit_text: bool,
    frame_generation: u64,
    finish_frame_scheduled: bool,
    refresh_held_cursor: bool,
    mouse_down_prepared: bool,
    auto_scroll: AutoScroll,
    /// Record the anchor text's position at the last synthetic wheel event and
    /// count the events that failed to move it. Continuing to scroll a
    /// container at its limit could make it stretch and snap back on every
    /// tick.
    auto_scroll_stall: (Option<(Bounds<Pixels>, Point<Pixels>)>, u8),
    touch: TouchSelection,
    /// This entity, so that touch changes can notify observers from paths that
    /// only hold an [`App`].
    entity_id: Option<EntityId>,
    /// Where a right-click was pressed on selectable text, and on which
    /// participant. Letting it go opens the context menu.
    pending_context_menu: Option<(Point<Pixels>, WeakEntity<SelectableTextState>)>,
    /// The participant the last context menu opened on, which
    /// [`SelectAllText`] selects.
    menu_target: Option<WeakEntity<SelectableTextState>>,
    /// Where a menu acting on the selection was painted this frame, so that
    /// pressing it keeps the selection.
    menu_bounds: Vec<Bounds<Pixels>>,
    /// Some participant may hold a snapshot.
    published: bool,
    /// Registrations changed the snapshots since they were last published.
    /// [`Self::finish_frame`] publishes them for the whole frame at once. A
    /// participant that paints before that reads its own from `reading`.
    unpublished: bool,
    reading: RefCell<Option<Rc<Reading>>>,
    /// The painted ends of a touch selection moved this frame.
    touch_moved: bool,
    /// How many participants were looked at, for tests of what a frame costs.
    #[cfg(test)]
    visits: std::cell::Cell<usize>,
}

/// The selection, with what places each participant in it.
struct Reading {
    snapshot: Option<TextSelectionSnapshot>,
    keys: HashMap<EntityId, ReadingKey>,
}

impl WindowSelectionState {
    fn resolve_content_keys(state: &Entity<Self>, cx: &mut App) {
        let pending = state.update(cx, |state, _| {
            [
                state
                    .anchor
                    .as_ref()
                    .and_then(|endpoint| endpoint.content_key_resolver.clone()),
                state
                    .cursor
                    .as_ref()
                    .and_then(|endpoint| endpoint.content_key_resolver.clone()),
            ]
        });
        let resolved =
            pending.map(|pending| pending.and_then(|(callback, point)| callback(point, cx)));
        state.update(cx, |state, cx| {
            if let (Some(endpoint), Some(key)) = (state.anchor.as_mut(), resolved[0]) {
                endpoint.content_key = Some(key);
                endpoint.content_key_resolver = None;
            }
            if let (Some(endpoint), Some(key)) = (state.cursor.as_mut(), resolved[1]) {
                endpoint.content_key = Some(key);
                endpoint.content_key_resolver = None;
            }
            state.publish_snapshots(cx);
        });
    }
    fn acquire(window_id: gpui::WindowId, cx: &mut App) -> Entity<Self> {
        if !cx.has_global::<SelectionStateRegistry>() {
            cx.set_global(SelectionStateRegistry::default());
        }
        if let Some(state) = cx
            .global::<SelectionStateRegistry>()
            .0
            .get(&window_id)
            .and_then(WeakEntity::upgrade)
        {
            return state;
        }

        let active_scope = if cx.has_global::<PendingTextSelectionScopes>() {
            cx.global_mut::<PendingTextSelectionScopes>()
                .0
                .remove(&window_id)
                .unwrap_or_default()
        } else {
            TextSelectionScopeId::default()
        };

        let state = cx.new(move |cx| {
            let entity_id = cx.entity_id();
            cx.on_release(move |state: &mut WindowSelectionState, cx| {
                let handlers = state.clear_state(cx);
                if cx.has_global::<SelectionStateRegistry>() {
                    let registry = &mut cx.global_mut::<SelectionStateRegistry>().0;
                    if registry
                        .get(&window_id)
                        .is_some_and(|state| state.entity_id() == entity_id)
                    {
                        registry.remove(&window_id);
                    }
                }
                if !handlers.is_empty() {
                    cx.defer(move |cx| dispatch_clear_handlers(handlers, cx));
                }
            })
            .detach();
            Self {
                active_scope,
                entity_id: Some(entity_id),
                ..Self::default()
            }
        });
        cx.global_mut::<SelectionStateRegistry>()
            .0
            .insert(window_id, state.downgrade());
        state
    }

    #[cfg(test)]
    fn ensure(window: &Window, cx: &mut App) -> Entity<Self> {
        Self::acquire(window.window_handle().window_id(), cx)
    }

    fn existing(window: &Window, cx: &App) -> Option<Entity<Self>> {
        if !cx.has_global::<SelectionStateRegistry>() {
            return None;
        }
        cx.global::<SelectionStateRegistry>()
            .0
            .get(&window.window_handle().window_id())
            .and_then(WeakEntity::upgrade)
    }

    /// Updates the active scope. Participants from other scopes cannot participate.
    #[cfg(test)]
    fn set_active_scope(&mut self, scope: TextSelectionScopeId, cx: &mut App) {
        let handlers = self.set_active_scope_state(scope, cx);
        dispatch_clear_handlers(handlers, cx);
    }

    fn set_active_scope_state(
        &mut self,
        scope: TextSelectionScopeId,
        cx: &mut App,
    ) -> Vec<ClearHandler> {
        if self.active_scope == scope {
            return Vec::new();
        }
        let handlers = self.clear_state(cx);
        self.active_scope = scope;
        self.publish_snapshots(cx);
        handlers
    }

    /// Sweeps participants after a rendered frame has completed.
    ///
    /// Registrations are stamped with the current generation while any sibling
    /// is painting. Sweeping only after paint makes registration independent of
    /// whether a participant or the lifecycle element paints first.
    ///
    /// A participant can miss a generation and still be visible. A cached view
    /// replays its frame without running its elements, so the text stays in
    /// place and its last registration remains valid. Only registrations for
    /// elements that GPUI has dropped are removed.
    pub fn finish_frame(&mut self, cx: &mut App) -> Vec<ClearHandler> {
        self.finish_frame_scheduled = false;
        self.prune_dead_participants();
        self.visit(self.participants.len());
        let stale = self
            .participants
            .iter()
            .filter(|(_, registration)| {
                !registration.offscreen
                    && registration.generation != self.frame_generation
                    && !registration.registration.is_rendered()
            })
            .map(|(id, registration)| (*id, registration.participant.clone()))
            .collect::<Vec<_>>();
        let kept = self.kept_offscreen(stale.iter().map(|(id, _)| *id));
        let mut handlers = Vec::new();
        for (id, participant) in stale {
            // A row of a document the selection covers keeps its part of the
            // selection while it is scrolled away.
            if kept.contains(&id) {
                if let Some(registration) = self.participants.get_mut(&id) {
                    registration.offscreen = true;
                }
                // A row holding an end of the selection goes on copying its
                // selected part, which needs its text as it was laid out. The
                // other rows are copied whole, and hold nothing shaped. A row
                // with a copy of its own, like a text view, makes its text.
                let holds_end = [self.anchor.as_ref(), self.cursor.as_ref()]
                    .into_iter()
                    .flatten()
                    .any(|end| end.entity_id() == Some(id));
                if let Some(participant) = participant.upgrade() {
                    participant.update(cx, |state, _| {
                        if holds_end && state.copy.is_none() {
                            state.keep_runs_undrawn();
                        } else {
                            state.runs = Vec::new();
                        }
                    });
                }
                continue;
            }
            self.participants.remove(&id);
            if let Some(participant) = participant.upgrade() {
                // Its runs describe text no longer drawn, and hold the text
                // shaped, which a long list would otherwise keep for every
                // row it scrolled past.
                if let Some(handler) = participant.update(cx, |state, cx| {
                    state.runs = Vec::new();
                    state.clear_state(cx)
                }) {
                    handlers.push(handler);
                }
            }
        }
        // Rows kept for a selection that has since lost an end go with it.
        if self.snapshot().is_none() {
            self.drop_offscreen_participants(cx);
        }
        self.publish_snapshots(cx);
        if std::mem::take(&mut self.touch_moved) {
            self.touch_changed(cx);
        }
        self.frame_generation = self.frame_generation.wrapping_add(1);
        handlers
    }

    fn schedule_finish_frame(&mut self) -> bool {
        if self.finish_frame_scheduled {
            return false;
        }
        self.finish_frame_scheduled = true;
        true
    }

    /// Registers this frame's geometry for a participant and publishes what
    /// follows from it.
    #[cfg(test)]
    fn register_participant(
        &mut self,
        selection: TextSelectionHandle,
        registration: TextSelectionRegistration,
        cx: &mut App,
    ) {
        self.record_participant(selection, registration, cx);
        self.publish_snapshots(cx);
    }

    /// Registers this frame's geometry for a participant. A window can have
    /// thousands, so this looks at no other.
    fn record_participant(
        &mut self,
        selection: TextSelectionHandle,
        registration: TextSelectionRegistration,
        cx: &mut App,
    ) {
        if self.is_selecting
            && registration.self_scroll
            && self.anchor.as_ref().and_then(SelectionEndpoint::entity_id)
                == Some(selection.entity_id())
            && self
                .participants
                .get(&selection.entity_id())
                .is_some_and(|previous| {
                    previous.registration.scroll_offset != registration.scroll_offset
                        || previous.registration.bounds != registration.bounds
                })
        {
            self.refresh_held_cursor = true;
        }
        // Notify the handle renderer if scrolling, reflow, or Select All moved
        // the painted endpoints.
        self.touch_moved |= self.touch.active
            && self
                .participants
                .get(&selection.entity_id())
                .is_none_or(|previous| {
                    previous.registration.selection_edges != registration.selection_edges
                });
        if !self.registers_alike(selection.entity_id(), &registration) {
            self.unpublished = true;
            self.reading.take();
        }
        self.published |= selection.0.read(cx).snapshot.is_some();
        self.participants.insert(
            selection.entity_id(),
            ParticipantRegistration {
                participant: selection.downgrade(),
                registration: Rc::new(registration),
                generation: self.frame_generation,
                offscreen: false,
            },
        );
    }

    /// Whether `registration` leaves every participant's snapshot as it is,
    /// since `id` stands where it did among the others, and any end of the
    /// selection in it is where it was in the window.
    fn registers_alike(&self, id: EntityId, registration: &TextSelectionRegistration) -> bool {
        let Some(previous) = self.participants.get(&id) else {
            return false;
        };
        let origin = |registration: &TextSelectionRegistration| {
            registration.bounds.origin + registration.scroll_offset
        };
        let holds_end = [&self.anchor, &self.cursor]
            .into_iter()
            .flatten()
            .any(|end| end.entity_id() == Some(id));
        let before = &previous.registration;
        !previous.offscreen
            && before.scope == registration.scope
            && before.document_order == registration.document_order
            && before.document_position == registration.document_position
            && (!holds_end || origin(before) == origin(registration))
    }

    /// Counts `participants` looked at.
    fn visit(&self, participants: usize) {
        #[cfg(test)]
        self.visits.set(self.visits.get() + participants);
        #[cfg(not(test))]
        let _ = participants;
    }

    /// Starts a selection gesture using bounds hit testing (useful to adapters/tests).
    #[cfg(test)]
    fn begin(&mut self, position: Point<Pixels>, extend: bool, cx: &mut App) {
        self.begin_impl(position, extend, false, None, cx);
    }

    /// Updates the current gesture using bounds hit testing.
    #[cfg(test)]
    fn update(&mut self, position: Point<Pixels>, cx: &mut App) {
        self.update_impl(position, None, cx);
    }

    /// Ends the current gesture and keeps its selection visible.
    pub fn end(&mut self, cx: &mut App) {
        self.pending_extension_anchor = None;
        if !self.is_selecting {
            return;
        }
        self.is_selecting = false;
        if !self.did_hit_text {
            self.anchor = None;
            self.cursor = None;
        }
        self.stop_anchor_auto_scroll(cx);
        self.publish_snapshots(cx);
    }

    /// Clears both window selection and every participant's local selection.
    pub fn clear(&mut self, cx: &mut App) {
        let handlers = self.clear_state(cx);
        dispatch_clear_handlers(handlers, cx);
    }

    fn clear_state(&mut self, cx: &mut App) -> Vec<ClearHandler> {
        self.stop_anchor_auto_scroll(cx);
        self.anchor = None;
        self.cursor = None;
        self.pending_extension_anchor = None;
        self.is_selecting = false;
        self.did_hit_text = false;
        self.reading.take();
        if self.touch.reset() {
            self.touch_changed(cx);
        }
        self.prune_dead_participants();
        let handlers = self
            .participants
            .values()
            .filter_map(|registration| registration.participant.upgrade())
            .filter_map(|participant| participant.update(cx, |state, cx| state.clear_state(cx)))
            .collect();
        self.drop_offscreen_participants(cx);
        handlers
    }

    /// Tells whoever draws the handles and the menu that they changed.
    ///
    /// Defer the notification because a participant can change the endpoints
    /// while painting. Notifying during a draw marks the view dirty without
    /// starting another frame. The handles could stay in their old positions
    /// until something else redrew the window.
    ///
    /// Notify the participants too. They paint the handles and lay out hitboxes
    /// using the endpoints painted last frame. Without another render a cached
    /// view could replay a frame that lacks a hitbox at the handle.
    fn touch_changed(&self, cx: &mut App) {
        let participants = self
            .participants
            .values()
            .filter_map(|registration| registration.participant.upgrade())
            .filter(|participant| participant.read(cx).snapshot.is_some())
            .collect::<Vec<_>>();
        let entity_id = self.entity_id;
        cx.defer(move |cx| {
            for participant in participants {
                participant.update(cx, |_, cx| {
                    cx.emit(TextSelectionEvent::TouchSelectionChanged)
                });
            }
            if let Some(entity_id) = entity_id {
                cx.notify(entity_id);
            }
        });
    }

    fn copy_items(&self, cx: &App) -> Vec<CopyItem> {
        let keys = self.reading_keys();
        let mut participants = self.participants.iter().collect::<Vec<_>>();
        participants.sort_by_key(|(id, _)| keys.get(*id));
        participants
            .into_iter()
            .enumerate()
            .filter_map(|(order, (_, registration))| {
                let participant = registration.participant.upgrade()?;
                participant.read(cx).copy_item(order as u64)
            })
            .collect()
    }

    #[cfg(test)]
    fn selected_text(&self, cx: &mut App) -> String {
        resolve_copy_items(self.copy_items(cx), cx)
    }

    /// Whether the current endpoints take in at least one character of some
    /// participant's painted text, as opposed to two points with nothing
    /// between them.
    fn selects_text(&self, cx: &App) -> bool {
        self.snapshot().is_some()
            && self.participants.values().any(|registration| {
                registration
                    .participant
                    .upgrade()
                    .is_some_and(|participant| {
                        let participant = participant.read(cx);
                        project_ranges(participant.snapshot, &participant.runs)
                            .ranges()
                            .iter()
                            .any(|range| range.as_ref().is_some_and(|range| !range.is_empty()))
                    })
            })
    }

    /// Returns whether a drag or a participant-local selection is active.
    pub fn has_selection(&self, cx: &App) -> bool {
        self.snapshot().is_some()
            || self.participants.values().any(|registration| {
                registration
                    .participant
                    .upgrade()
                    .is_some_and(|participant| participant.read(cx).local_selection)
            })
    }

    /// The participant whose view holds the window's focus, while the
    /// window has a selection, with the view's focus handle and key context.
    fn focused_participant(&self, window: &Window, cx: &App) -> Option<FocusedParticipant> {
        let focused = window.focused(cx)?;
        let (participant, key_context) = self.participants.values().find_map(|registration| {
            let participant = registration.participant.upgrade()?;
            let (focus_handle, key_context) = participant.read(cx).view_focus.as_ref()?;
            (*focus_handle == focused).then(|| (participant.downgrade(), key_context.clone()))
        })?;
        self.has_selection(cx).then_some(FocusedParticipant {
            participant,
            focus_handle: focused,
            key_context,
        })
    }

    /// Under the end of the selected text drawn last frame, the last in
    /// reading order, where the keyboard opens a context menu for a
    /// participant that isn't drawn.
    fn drawn_selection_end(&self) -> Option<Point<Pixels>> {
        let keys = self.reading_keys();
        self.participants
            .iter()
            .filter(|(_, registration)| {
                !registration.offscreen
                    && registration.registration.scope == self.active_scope
                    && registration.participant.upgrade().is_some()
            })
            .filter_map(|(id, registration)| {
                let (_, end) = registration.registration.selection_edges?;
                Some((keys.get(id), end))
            })
            .max_by_key(|(key, _)| *key)
            .map(|(_, end)| end.bottom_left())
    }

    /// Returns the current resolved selection endpoints.
    pub fn snapshot(&self) -> Option<TextSelectionSnapshot> {
        if !self.did_hit_text {
            return None;
        }
        let anchor_endpoint = self.anchor.as_ref()?;
        let cursor_endpoint = self.cursor.as_ref()?;
        let anchor = self.place_endpoint(anchor_endpoint, cursor_endpoint)?;
        let cursor = self.place_endpoint(cursor_endpoint, anchor_endpoint)?;
        // Two ends beyond the drawn text on the same side are in different
        // rows, and there is text between them.
        (anchor != cursor || anchor.is_beyond_drawn()).then(|| {
            TextSelectionSnapshot::new(anchor_endpoint.snapshot(), cursor_endpoint.snapshot())
                .with_selecting(self.is_selecting)
                .with_window_points(Some(TextSelectionWindowPoints {
                    anchor: anchor.point(),
                    cursor: cursor.point(),
                }))
        })
    }

    /// Returns whether a drag is currently in progress.
    #[cfg(test)]
    fn is_selecting(&self) -> bool {
        self.is_selecting
    }

    fn prepare_for_mouse_down(&mut self, extend: bool, cx: &mut App) -> Vec<ClearHandler> {
        let pending_extension_anchor = extend.then(|| self.anchor.clone()).flatten();
        // A selection that is extended goes on from the rows no longer drawn.
        // They can't paint it again, so they keep it, and the anchor in one
        // of them stays registered.
        let extending = pending_extension_anchor.is_some();
        self.stop_anchor_auto_scroll(cx);
        self.anchor = None;
        self.cursor = None;
        self.pending_extension_anchor = None;
        self.is_selecting = false;
        self.did_hit_text = false;
        self.reading.take();
        if self.touch.reset() {
            self.touch_changed(cx);
        }
        self.prune_dead_participants();
        let handlers = self
            .participants
            .values()
            .filter(|registration| !(extending && registration.offscreen))
            .filter_map(|registration| registration.participant.upgrade())
            .filter_map(|participant| participant.update(cx, |state, cx| state.clear_state(cx)))
            .collect();
        if !extending {
            self.drop_offscreen_participants(cx);
        }
        self.pending_extension_anchor = pending_extension_anchor;
        handlers
    }

    /// The touch selection laid out for its handles and edit menu.
    ///
    /// Use the first selected character of the earliest participant in document
    /// order and the last selected character of the latest. A participant with
    /// a selection entirely outside its viewport paints no endpoints, so its
    /// handles disappear with the text.
    fn touch_selection(&self) -> Option<TouchSelectionSnapshot> {
        if !self.touch.active {
            return None;
        }
        // Check each endpoint against its owner's viewport. Hide the handle if
        // the endpoint has scrolled out.
        let mut start: Option<(u64, Bounds<Pixels>, bool)> = None;
        let mut end: Option<(u64, Bounds<Pixels>, bool)> = None;
        for registration in self.participants.values() {
            let geometry = &registration.registration;
            if registration.offscreen
                || geometry.scope != self.active_scope
                || registration.participant.upgrade().is_none()
            {
                continue;
            }
            let Some((edge_start, edge_end)) = geometry.selection_edges else {
                continue;
            };
            let order = geometry.document_order;
            let viewport = geometry.hitbox.bounds;
            if start.is_none_or(|(best, ..)| order < best) {
                start = Some((order, edge_start, caret_in_view(edge_start, viewport)));
            }
            if end.is_none_or(|(best, ..)| order >= best) {
                end = Some((order, edge_end, caret_in_view(edge_end, viewport)));
            }
        }
        let edges = match (start, end) {
            (Some((_, start, start_visible)), Some((_, end, end_visible))) => {
                let edges = (start, end, start_visible, end_visible);
                self.touch.last_edges.set(Some(edges));
                edges
            }
            _ if self.touch.drag.is_some() => self.touch.last_edges.get()?,
            _ => return None,
        };
        let (start, end, start_visible, end_visible) = edges;
        Some(
            TouchSelectionSnapshot::new(start, end)
                .with_edge_visible(SelectionEdge::Start, start_visible)
                .with_edge_visible(SelectionEdge::End, end_visible)
                .with_menu_open(self.touch.menu_open)
                .with_dragging(self.touch.drag.map(|drag| drag.edge())),
        )
    }

    /// `participant` paints the start handle if no earlier participant has a
    /// selection endpoint and the end handle if none later does. Participants
    /// paint in document order, so a later participant registers its endpoints
    /// before asking which handles it owns.
    fn touch_handles_of(&self, participant: EntityId) -> Vec<(SelectionEdge, Bounds<Pixels>)> {
        if !self.touch.active {
            return Vec::new();
        }
        let Some(own) = self.participants.get(&participant) else {
            return Vec::new();
        };
        let Some((start, end)) = own.registration.selection_edges else {
            return Vec::new();
        };
        if start == end {
            return Vec::new();
        }
        let order = own.registration.document_order;
        let others = self.participants.iter().filter(|(id, registration)| {
            **id != participant
                && !registration.offscreen
                && registration.registration.scope == self.active_scope
                && registration.registration.selection_edges.is_some()
                && registration.participant.upgrade().is_some()
        });
        let (mut earlier, mut later) = (false, false);
        for (_, registration) in others {
            let other = registration.registration.document_order;
            earlier |= other < order;
            later |= other > order;
        }
        let viewport = own.registration.hitbox.bounds;
        let mut handles = Vec::with_capacity(2);
        if !earlier && caret_in_view(start, viewport) {
            handles.push((SelectionEdge::Start, start));
        }
        if !later && caret_in_view(end, viewport) {
            handles.push((SelectionEdge::End, end));
        }
        handles
    }

    /// Keeps the selection a long press made, and opens the edit menu over it.
    fn keep_touch_selection(&mut self, cx: &mut App) {
        self.touch.active = self.snapshot().is_some();
        self.touch.menu_open = self.touch.active;
        self.touch.drag = None;
        self.touch_changed(cx);
    }

    /// Records where the handles and the menu are painted this frame.
    fn register_touch_ui(&mut self, bounds: Bounds<Pixels>) {
        self.touch.ui_bounds.push(bounds);
    }

    /// Whether `position` is on a menu that acts on the selection.
    fn covers_menu(&self, position: Point<Pixels>) -> bool {
        self.menu_bounds
            .iter()
            .any(|bounds| bounds.contains(&position))
    }

    /// The participant under `position` that a context menu can open on.
    fn context_menu_participant(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Option<WeakEntity<SelectableTextState>> {
        let hit = self.endpoint(position, Some(window), cx);
        hit.inside.then_some(hit.participant).flatten()
    }

    fn close_edit_menu(&mut self, cx: &mut App) {
        if !self.touch.menu_open {
            return;
        }
        self.touch.menu_open = false;
        self.touch_changed(cx);
    }

    /// Handles follow the text. Hide the menu while the finger scrolls to avoid
    /// covering the moving text. Show it above the handles when the finger
    /// lifts.
    fn edit_menu_on_scroll(&mut self, phase: TouchPhase, cx: &mut App) {
        if !self.touch.active || self.touch.drag.is_some() {
            return;
        }
        match phase {
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if !self.touch.menu_open {
                    self.touch.menu_open = true;
                    self.touch_changed(cx);
                }
            }
            _ => self.close_edit_menu(cx),
        }
    }

    /// Selects all of the participant the touch selection started in.
    ///
    /// Use a point selection from the participant's first text line to its
    /// last instead of switching to a local Select All mode. This preserves the
    /// usual painting, reporting, and copying behavior and lets a handle drag
    /// continue from either endpoint.
    fn select_all_touched(&mut self, cx: &mut App) {
        if !self.touch.active {
            return;
        }
        let Some((participant, registration)) = self.anchor_registration() else {
            return;
        };
        // Use text runs rather than painted line bounds. The bounds are clipped
        // to the viewport and would select only the visible part of a message
        // taller than the screen.
        let (anchor, cursor) = {
            let runs = &participant.read(cx).runs;
            let (Some(first), Some(last)) = (
                runs.iter().min_by_key(|run| run.document_order),
                runs.iter().max_by_key(|run| run.document_order),
            ) else {
                return;
            };
            let (Some(start), Some(end)) = (
                first.layout.position_for_index(0),
                last.layout.position_for_index(last.text.len()),
            ) else {
                return;
            };
            // Just inside the first and the last glyph, mid-line, so both
            // land on text.
            let inset = px(1.);
            (
                point(start.x + inset, start.y + first.layout.line_height() / 2.),
                point(end.x - inset, end.y + last.layout.line_height() / 2.),
            )
        };
        let content_key_resolver = participant.read(cx).content_key_resolver.clone();
        let to_endpoint = |window_point: Point<Pixels>| {
            let content_point =
                window_point - registration.bounds.origin - registration.scroll_offset;
            SelectionEndpoint {
                participant: Some(participant.downgrade()),
                point: content_point,
                inside: true,
                inside_text: true,
                content_key: None,
                content_key_resolver: content_key_resolver
                    .clone()
                    .map(|resolver| (resolver, content_point)),
            }
        };
        self.anchor = Some(to_endpoint(anchor));
        self.cursor = Some(to_endpoint(cursor));
        self.did_hit_text = true;
        self.is_selecting = false;
        self.touch.menu_open = true;
        self.publish_snapshots(cx);
        self.touch_changed(cx);
    }

    /// Starts dragging one end of the touch selection from `finger`.
    ///
    /// Rebuild a point selection from the painted endpoints and anchor it at
    /// the stationary end. Dragging can then extend a word selection or Select
    /// All just like any other selection.
    fn begin_edge_drag(
        &mut self,
        edge: SelectionEdge,
        finger: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(snapshot) = self.touch_selection() else {
            return;
        };
        let handlers = self.prepare_for_mouse_down(false, cx);
        dispatch_clear_handlers(handlers, cx);
        let held = snapshot.edge(edge.opposite());
        // Just inside the held end, so the anchor lands on the character it
        // marks rather than on the boundary between two participants.
        let nudge = px(1.);
        let anchor_point = match edge {
            SelectionEdge::Start => point(held.left() - nudge, held.center().y),
            SelectionEdge::End => point(held.left() + nudge, held.center().y),
        };
        let anchor = self.endpoint(anchor_point, None, cx);
        let drag = EdgeDrag::begin(edge, snapshot.edge(edge), finger);
        let cursor = self.endpoint(drag.text_position(finger), Some(window), cx);
        self.did_hit_text = anchor.inside_text || cursor.inside_text;
        self.anchor = Some(anchor);
        self.cursor = Some(cursor);
        self.is_selecting = true;
        self.touch.active = true;
        self.touch.menu_open = false;
        self.touch.drag = Some(drag);
        self.publish_snapshots(cx);
        self.touch_changed(cx);
    }

    fn update_edge_drag(&mut self, finger: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(drag) = self.touch.drag else {
            return;
        };
        let before = self.cursor.clone();
        self.update_in_window(drag.text_position(finger), window, cx);
        // Stop at the opposite endpoint to avoid collapsing the selection. Swap
        // the handles only after the finger crosses that endpoint onto text.
        if !self.selects_text(cx) {
            self.cursor = before;
            self.publish_snapshots(cx);
            return;
        }
        // Crossing the other end puts the cursor before the anchor, so the
        // finger now holds the start handle.
        if let Some(points) = self
            .snapshot()
            .and_then(|snapshot| snapshot.window_points())
        {
            let (anchor, cursor) = (points.anchor(), points.cursor());
            let cursor_first = cursor.y < anchor.y || (cursor.y == anchor.y && cursor.x < anchor.x);
            let edge = if cursor_first {
                SelectionEdge::Start
            } else {
                SelectionEdge::End
            };
            if let Some(drag) = self.touch.drag.as_mut() {
                drag.set_edge(edge);
            }
        }
        self.touch_changed(cx);
    }

    fn end_edge_drag(&mut self, cx: &mut App) {
        if self.touch.drag.take().is_none() {
            return;
        }
        self.end(cx);
        self.keep_touch_selection(cx);
    }

    fn begin_in_window(
        &mut self,
        position: Point<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.begin_impl(position, extend, true, Some(window), cx);
    }

    fn update_in_window(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !cx.has_active_drag() {
            self.update_impl(position, Some(window), cx);
            self.update_auto_scroll(position, window, cx);
        }
    }

    fn select_at(
        &mut self,
        position: Point<Pixels>,
        click_count: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        GlobalState::init(cx);
        if GlobalState::is_text_selection_suppressed(cx) {
            return;
        }
        let hit = self.endpoint(position, Some(window), cx);
        if !hit.inside_text {
            return;
        }
        let Some(participant) = hit
            .participant
            .and_then(|participant| participant.upgrade())
        else {
            return;
        };
        let points = points_for_multi_click(&participant.read(cx).runs, position, click_count);
        let Some((anchor, cursor)) = points else {
            return;
        };
        let Some(registration) = self.participants.get(&participant.entity_id()) else {
            return;
        };
        let content_key_resolver = participant.read(cx).content_key_resolver.clone();
        let to_endpoint = |point: Point<Pixels>| {
            let content_point = point
                - registration.registration.bounds.origin
                - registration.registration.scroll_offset;
            SelectionEndpoint {
                participant: Some(participant.downgrade()),
                point: content_point,
                inside: true,
                inside_text: true,
                content_key: None,
                content_key_resolver: content_key_resolver
                    .clone()
                    .map(|resolver| (resolver, content_point)),
            }
        };
        self.anchor = Some(to_endpoint(anchor));
        self.cursor = Some(to_endpoint(cursor));
        self.did_hit_text = true;
        self.is_selecting = false;
        participant.update(cx, |state, cx| state.focus(window, cx));
        self.publish_snapshots(cx);
    }

    #[cfg(test)]
    fn update_in_window_with_active_drag(
        &mut self,
        position: Point<Pixels>,
        active_drag: bool,
        window: &Window,
        cx: &mut App,
    ) {
        if !active_drag {
            self.update_impl(position, Some(window), cx);
        }
    }

    fn begin_impl(
        &mut self,
        position: Point<Pixels>,
        extend: bool,
        already_prepared: bool,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        GlobalState::init(cx);
        if GlobalState::is_text_selection_suppressed(cx) {
            self.pending_extension_anchor = None;
            return;
        }
        let previous_anchor = extend
            .then(|| {
                self.pending_extension_anchor
                    .take()
                    .or_else(|| self.anchor.clone())
            })
            .flatten()
            .filter(|anchor| anchor.resolve(&self.participants).is_some());
        if !extend && !already_prepared {
            self.clear(cx);
        }
        let endpoint = self.endpoint(position, window.as_deref(), cx);
        let focus_participant = endpoint
            .inside
            .then(|| endpoint.participant.clone())
            .flatten();
        let anchor = previous_anchor.unwrap_or_else(|| endpoint.clone());
        self.anchor = Some(anchor.clone());
        self.cursor = Some(endpoint.clone());
        self.did_hit_text = anchor.inside_text || endpoint.inside_text;
        self.is_selecting = true;
        if let Some(participant) = focus_participant.and_then(|participant| participant.upgrade()) {
            if let Some(window) = window {
                participant.update(cx, |state, cx| state.focus(window, cx));
            }
        }
        self.publish_snapshots(cx);
    }

    fn update_impl(&mut self, position: Point<Pixels>, window: Option<&Window>, cx: &mut App) {
        if !self.is_selecting {
            return;
        }
        let endpoint = self.endpoint(position, window, cx);
        self.did_hit_text |= endpoint.inside_text;
        self.cursor = Some(endpoint);
        if window.is_none() {
            self.update_participant_auto_scroll(position, cx);
        }
        self.publish_snapshots(cx);
    }

    fn endpoint(
        &mut self,
        position: Point<Pixels>,
        window: Option<&Window>,
        cx: &App,
    ) -> SelectionEndpoint {
        self.prune_dead_participants();
        let mut hit: Option<(
            WeakEntity<SelectableTextState>,
            Rc<TextSelectionRegistration>,
            f32,
        )> = None;
        let mut predecessor: Option<(
            WeakEntity<SelectableTextState>,
            Rc<TextSelectionRegistration>,
        )> = None;
        let mut first: Option<(
            WeakEntity<SelectableTextState>,
            Rc<TextSelectionRegistration>,
        )> = None;

        for registration in self.participants.values() {
            if registration.offscreen
                || registration.registration.scope != self.active_scope
                || registration.participant.upgrade().is_none()
            {
                continue;
            }
            let participant_geometry = &registration.registration;
            let hovered = window.map_or_else(
                || participant_geometry.bounds.contains(&position),
                |window| participant_geometry.hitbox.is_hovered(window),
            );
            if hovered {
                let area = f32::from(participant_geometry.bounds.size.width)
                    * f32::from(participant_geometry.bounds.size.height);
                if hit.as_ref().is_none_or(|(_, best, best_area)| {
                    area < *best_area
                        || (area == *best_area
                            && participant_geometry.document_order < best.document_order)
                }) {
                    hit = Some((
                        registration.participant.clone(),
                        participant_geometry.clone(),
                        area,
                    ));
                }
            }
            if participant_geometry.bounds.top() <= position.y
                && predecessor.as_ref().is_none_or(|(_, best)| {
                    participant_geometry.bounds.top() > best.bounds.top()
                        || (participant_geometry.bounds.top() == best.bounds.top()
                            && participant_geometry.document_order < best.document_order)
                })
            {
                predecessor = Some((
                    registration.participant.clone(),
                    participant_geometry.clone(),
                ));
            }
            if first.as_ref().is_none_or(|(_, best)| {
                participant_geometry.bounds.top() < best.bounds.top()
                    || (participant_geometry.bounds.top() == best.bounds.top()
                        && participant_geometry.document_order < best.document_order)
            }) {
                first = Some((
                    registration.participant.clone(),
                    participant_geometry.clone(),
                ));
            }
        }

        let selection = hit
            .map(|(participant, registration, _)| (participant, registration, true))
            .or_else(|| {
                predecessor
                    .or(first)
                    .map(|(participant, registration)| (participant, registration, false))
            });
        match selection {
            Some((participant, registration, inside)) => {
                let point = position - registration.bounds.origin - registration.scroll_offset;
                let content_key_resolver = participant.upgrade().and_then(|participant| {
                    participant
                        .read(cx)
                        .content_key_resolver
                        .clone()
                        .map(|callback| (callback, point))
                });
                SelectionEndpoint {
                    point,
                    participant: Some(participant),
                    inside,
                    inside_text: inside
                        && registration
                            .text_bounds
                            .iter()
                            .any(|bounds| bounds.contains(&position)),
                    content_key: None,
                    content_key_resolver,
                }
            }
            None => SelectionEndpoint {
                participant: None,
                point: position,
                inside: false,
                inside_text: false,
                content_key: None,
                content_key_resolver: None,
            },
        }
    }

    /// Gives every participant its snapshot. Does nothing while there is no
    /// selection and there was none.
    fn publish_snapshots(&mut self, cx: &mut App) {
        self.prune_dead_participants();
        self.reading.take();
        self.unpublished = false;
        let reading = self.read_selection();
        if reading.snapshot.is_none() && !self.published {
            return;
        }
        self.published = reading.snapshot.is_some();
        self.visit(self.participants.len());
        for (id, registration) in &self.participants {
            let Some(participant) = registration.participant.upgrade() else {
                continue;
            };
            let participant_snapshot = self.snapshot_for(*id, registration, &reading);
            // A row no longer drawn can't paint the part of it that is
            // selected, so the selection projects its retained text again.
            let undrawn_points = participant_snapshot
                .filter(|_| registration.offscreen)
                .and_then(|snapshot| self.undrawn_points(*id, snapshot.coverage));
            participant.update(cx, |state, cx| {
                state.set_snapshot(participant_snapshot, cx);
                if let Some(points) = undrawn_points {
                    state.project_undrawn(points);
                }
            });
        }
    }

    /// The selection as the registrations so far place it.
    fn read_selection(&self) -> Rc<Reading> {
        if let Some(reading) = self.reading.borrow().clone() {
            return reading;
        }
        let snapshot = self.snapshot();
        let keys = match snapshot {
            Some(_) => self.reading_keys(),
            None => HashMap::default(),
        };
        let reading = Rc::new(Reading { snapshot, keys });
        self.reading.replace(Some(reading.clone()));
        reading
    }

    /// The part of the selection that `id` has.
    fn snapshot_for(
        &self,
        id: EntityId,
        registration: &ParticipantRegistration,
        reading: &Reading,
    ) -> Option<TextSelectionSnapshot> {
        let mut snapshot = reading.snapshot?;
        let has_part = registration.registration.scope == self.active_scope
            && self.participates(id, &reading.keys)
            && self.single_participant().is_none_or(|single| single == id);
        snapshot.coverage = self.coverage_for(id, &reading.keys);
        has_part.then_some(snapshot)
    }

    /// The snapshot of `id` when registrations changed what was published.
    fn unpublished_snapshot(&self, id: EntityId) -> Option<Option<TextSelectionSnapshot>> {
        if !self.unpublished {
            return None;
        }
        let registration = self.participants.get(&id)?;
        Some(self.snapshot_for(id, registration, &self.read_selection()))
    }

    /// Each participant's [`ReadingKey`].
    fn reading_keys(&self) -> HashMap<EntityId, ReadingKey> {
        self.visit(self.participants.len());
        // The least document order of each document's drawn rows, and of all
        // its rows.
        let mut documents = HashMap::<u64, (Option<u64>, u64)>::default();
        for registration in self.participants.values() {
            let Some((document, _)) = registration.registration.document_position else {
                continue;
            };
            let order = registration.registration.document_order;
            let (drawn, any) = documents.entry(document).or_insert((None, order));
            *any = (*any).min(order);
            if !registration.offscreen {
                *drawn = Some(drawn.map_or(order, |drawn| drawn.min(order)));
            }
        }
        self.participants
            .iter()
            .map(|(id, registration)| {
                let order = registration.registration.document_order;
                let key = match registration.registration.document_position {
                    Some((document, position)) => {
                        let (drawn, any) = documents[&document];
                        (drawn.unwrap_or(any), position, order)
                    }
                    None => (order, 0, order),
                };
                (*id, key)
            })
            .collect()
    }

    fn coverage_for(
        &self,
        id: EntityId,
        keys: &HashMap<EntityId, ReadingKey>,
    ) -> TextSelectionCoverage {
        let Some(anchor) = self.anchor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return TextSelectionCoverage::Bounded;
        };
        let Some(cursor) = self.cursor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return TextSelectionCoverage::Bounded;
        };
        if anchor == cursor {
            return TextSelectionCoverage::Bounded;
        }
        let anchor_first = keys.get(&anchor) < keys.get(&cursor);
        if id != anchor && id != cursor {
            TextSelectionCoverage::Full
        } else if (id == anchor) == anchor_first {
            TextSelectionCoverage::ToEnd
        } else {
            TextSelectionCoverage::FromStart
        }
    }

    fn single_participant(&self) -> Option<EntityId> {
        let anchor = self.anchor.as_ref()?.entity_id()?;
        let cursor = self.cursor.as_ref()?.entity_id()?;
        (anchor == cursor).then_some(anchor)
    }

    fn participates(&self, id: EntityId, keys: &HashMap<EntityId, ReadingKey>) -> bool {
        let Some(anchor) = self.anchor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return false;
        };
        let Some(cursor) = self.cursor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return false;
        };
        let (Some(anchor_key), Some(cursor_key), Some(own)) =
            (keys.get(&anchor), keys.get(&cursor), keys.get(&id))
        else {
            return false;
        };
        (anchor_key.min(cursor_key)..=anchor_key.max(cursor_key)).contains(&own)
            || id == anchor
            || id == cursor
    }

    /// Those of the participants `gone`, no longer drawn, that stay in the
    /// selection, as rows of a document it runs through. None does when the
    /// selection loses an end with them.
    fn kept_offscreen(&self, gone: impl Iterator<Item = EntityId>) -> HashSet<EntityId> {
        let reading = self.read_selection();
        if reading.snapshot.is_none() {
            return HashSet::default();
        }
        let ends = [&self.anchor, &self.cursor]
            .map(|end| end.as_ref().and_then(SelectionEndpoint::entity_id));
        let mut kept = HashSet::default();
        for id in gone {
            let is_row = self
                .participants
                .get(&id)
                .is_some_and(|gone| gone.registration.document_position.is_some());
            if is_row && self.participates(id, &reading.keys) {
                kept.insert(id);
            } else if ends.contains(&Some(id)) {
                return HashSet::default();
            }
        }
        kept
    }

    /// Locate `endpoint`. If its participant is no longer drawn, use document
    /// order to place it before or after the drawn text. The visible rows can
    /// then show the part of the selection that reaches them.
    fn place_endpoint(
        &self,
        endpoint: &SelectionEndpoint,
        other: &SelectionEndpoint,
    ) -> Option<EndPlacement> {
        let resolved = EndPlacement::At(endpoint.resolve(&self.participants)?);
        let id = endpoint.entity_id()?;
        let registration = &self.participants.get(&id)?.registration;
        if !self.participants[&id].offscreen || other.entity_id() == Some(id) {
            return Some(resolved);
        }
        let Some((document, position)) = registration.document_position else {
            return Some(resolved);
        };
        let drawn = self.participants.values().find_map(|other| {
            let (other_document, other_position) = other.registration.document_position?;
            (!other.offscreen && other_document == document).then_some(other_position)
        });
        Some(match drawn {
            Some(drawn) if position < drawn => EndPlacement::BeforeDrawn,
            Some(_) => EndPlacement::AfterDrawn,
            None => resolved,
        })
    }

    /// Window coordinates for projecting the retained text of a participant
    /// that is no longer drawn. Use its last painted endpoint positions and the
    /// side on which the other endpoint lies.
    fn undrawn_points(
        &self,
        id: EntityId,
        coverage: TextSelectionCoverage,
    ) -> Option<TextSelectionWindowPoints> {
        let place = |endpoint: &SelectionEndpoint| {
            if endpoint.entity_id() == Some(id) {
                endpoint.resolve(&self.participants)
            } else {
                match coverage {
                    TextSelectionCoverage::ToEnd => Some(EndPlacement::AfterDrawn.point()),
                    TextSelectionCoverage::FromStart => Some(EndPlacement::BeforeDrawn.point()),
                    TextSelectionCoverage::Bounded | TextSelectionCoverage::Full => None,
                }
            }
        };
        Some(TextSelectionWindowPoints {
            anchor: place(self.anchor.as_ref()?)?,
            cursor: place(self.cursor.as_ref()?)?,
        })
    }

    /// Drops the participants kept only because the selection covered them.
    fn drop_offscreen_participants(&mut self, cx: &mut App) {
        self.participants.retain(|_, registration| {
            if registration.offscreen
                && let Some(participant) = registration.participant.upgrade()
            {
                participant.update(cx, |state, _| state.undrawn_runs = Vec::new());
            }
            !registration.offscreen
        });
    }

    fn update_auto_scroll(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Keep the anchor after the gesture ends for Shift-click extension.
        // Only an active drag can scroll.
        if !self.is_selecting {
            return;
        }
        let Some((_, registration)) = self.anchor_registration() else {
            return;
        };
        // Use one scroll source per drag. Notify the participant directly if it
        // scrolls its own content. Otherwise send a synthetic wheel event.
        if registration.self_scroll {
            self.auto_scroll.stop();
            self.update_participant_auto_scroll(position, cx);
            return;
        }
        // The content mask is the nearest clipping viewport established by a
        // scrollable ancestor. It remains stable as the participant itself
        // moves, so selection keeps scrolling the same related region even
        // after the anchor text has moved out of view.
        let visible_bounds = registration.hitbox.content_mask.bounds;
        // Keeps the synthesized wheel event hit-testing inside the mask.
        const HIT_TEST_INSET: Pixels = px(1.);
        // A collapsed mask leaves an empty clamp range below — stop.
        if visible_bounds.size.width < HIT_TEST_INSET * 2.
            || visible_bounds.size.height < HIT_TEST_INSET * 2.
        {
            self.stop_anchor_auto_scroll(cx);
            return;
        }
        let delta = AutoScroll::compute_delta(position.y, visible_bounds);
        let event_position = point(
            position.x.clamp(
                visible_bounds.left() + HIT_TEST_INSET,
                visible_bounds.right() - HIT_TEST_INSET,
            ),
            position.y.clamp(
                visible_bounds.top() + HIT_TEST_INSET,
                visible_bounds.bottom() - HIT_TEST_INSET,
            ),
        );
        self.auto_scroll.last_drag_position = Some(event_position);
        self.auto_scroll_stall = (None, 0);
        let window = window.window_handle();
        self.auto_scroll.set(delta, cx, move |delta, state, cx| {
            let Some(position) = state.auto_scroll.last_drag_position else {
                return;
            };
            // Stop after a few ticks without movement at the container's limit.
            // Try again on the next finger movement.
            const STALLED_TICKS: u8 = 3;
            let geometry = state
                .anchor_registration()
                .map(|(_, registration)| (registration.bounds, registration.scroll_offset));
            let (last, stalled) = &mut state.auto_scroll_stall;
            if *last == geometry {
                *stalled = stalled.saturating_add(1);
                if *stalled >= STALLED_TICKS {
                    return;
                }
            } else {
                *last = geometry;
                *stalled = 0;
            }
            let window = window;
            cx.defer(move |cx| {
                _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(
                        ScrollWheelEvent {
                            position,
                            delta: ScrollDelta::Pixels(point(px(0.), -delta)),
                            ..Default::default()
                        }
                        .to_platform_input(),
                        cx,
                    );
                });
            });
        });
    }

    /// Drives the anchor participant's own scrolling, measured against the
    /// visible portion of the participant's element bounds.
    fn update_participant_auto_scroll(&self, position: Point<Pixels>, cx: &mut App) {
        let Some((participant, registration)) = self.anchor_registration() else {
            return;
        };
        let visible_bounds = registration
            .bounds
            .intersect(&registration.hitbox.content_mask.bounds);
        let delta = if visible_bounds.size.width > px(0.) && visible_bounds.size.height > px(0.) {
            AutoScroll::compute_delta(position.y, visible_bounds)
        } else {
            None
        };
        participant.update(cx, |state, cx| state.set_auto_scroll(delta, cx));
    }

    fn stop_anchor_auto_scroll(&mut self, cx: &mut App) {
        self.auto_scroll.stop();
        let Some(participant) = self.anchor_participant() else {
            return;
        };
        participant.update(cx, |state, cx| state.set_auto_scroll(None, cx));
    }

    /// The live participant owning the anchor of the current gesture.
    fn anchor_participant(&self) -> Option<Entity<SelectableTextState>> {
        self.anchor
            .as_ref()
            .filter(|anchor| anchor.inside)?
            .participant
            .as_ref()?
            .upgrade()
    }

    /// The anchor participant together with its current frame registration.
    fn anchor_registration(
        &self,
    ) -> Option<(Entity<SelectableTextState>, Rc<TextSelectionRegistration>)> {
        let participant = self.anchor_participant()?;
        let registration = self
            .participants
            .get(&participant.entity_id())
            .filter(|registration| !registration.offscreen)?;
        Some((participant, registration.registration.clone()))
    }

    fn prune_dead_participants(&mut self) {
        self.visit(self.participants.len());
        self.participants
            .retain(|_, registration| registration.participant.upgrade().is_some());
    }
}

#[derive(Default)]
/// Non-owning window locator. Retained [`TextSelection`] element state owns
/// each live selection entity.
struct SelectionStateRegistry(HashMap<gpui::WindowId, WeakEntity<WindowSelectionState>>);

impl Global for SelectionStateRegistry {}

#[derive(Default)]
struct PendingTextSelectionScopes(HashMap<gpui::WindowId, TextSelectionScopeId>);

impl Global for PendingTextSelectionScopes {}

#[derive(Default)]
struct TextSelectionScopeStacks(HashMap<gpui::WindowId, Vec<TextSelectionScopeId>>);

impl Global for TextSelectionScopeStacks {}

fn push_text_selection_scope(window_id: gpui::WindowId, scope: TextSelectionScopeId, cx: &mut App) {
    if !cx.has_global::<TextSelectionScopeStacks>() {
        cx.set_global(TextSelectionScopeStacks::default());
    }
    cx.global_mut::<TextSelectionScopeStacks>()
        .0
        .entry(window_id)
        .or_default()
        .push(scope);
}

fn pop_text_selection_scope(window_id: gpui::WindowId, cx: &mut App) {
    let stacks = &mut cx.global_mut::<TextSelectionScopeStacks>().0;
    let remove_stack = stacks.get_mut(&window_id).is_some_and(|stack| {
        stack.pop();
        stack.is_empty()
    });
    if remove_stack {
        stacks.remove(&window_id);
    }
}

fn current_text_selection_scope(
    window_id: gpui::WindowId,
    cx: &App,
) -> Option<TextSelectionScopeId> {
    cx.has_global::<TextSelectionScopeStacks>()
        .then(|| {
            cx.global::<TextSelectionScopeStacks>()
                .0
                .get(&window_id)
                .and_then(|stack| stack.last().copied())
        })
        .flatten()
}

fn with_text_selection_scope<T>(
    window_id: gpui::WindowId,
    scope: TextSelectionScopeId,
    cx: &mut App,
    callback: impl FnOnce(&mut App) -> T,
) -> T {
    push_text_selection_scope(window_id, scope, cx);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(cx)));
    pop_text_selection_scope(window_id, cx);
    match result {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Window-level operations for text selection.
pub struct TextSelection;

gpui::actions!(
    text_selection,
    [
        /// Copy the window's text selection, as Cmd-C or Ctrl-C does outside a
        /// text field. The context menu of selectable text dispatches it, and
        /// the window's [`crate::Root`] handles it, wherever focus is.
        CopyTextSelection,
        /// Select all of the text the context menu of selectable text opened
        /// on. See [`TextSelectionMenuRequest::supports_select_all`].
        SelectAllText,
    ]
);

/// A context menu asked for on selectable text, by a right-click or by
/// Shift-F10 and the Menu key. See [`TextSelection::on_context_menu`].
#[derive(Clone, Debug, PartialEq)]
pub struct TextSelectionMenuRequest {
    position: Point<Pixels>,
    selected_text: SharedString,
    supports_select_all: bool,
}

impl TextSelectionMenuRequest {
    /// Where the menu opens, in window coordinates.
    pub fn position(&self) -> Point<Pixels> {
        self.position
    }

    /// The text [`CopyTextSelection`] copies, as Cmd-C or Ctrl-C would copy
    /// it now, or empty when nothing is selected.
    pub fn selected_text(&self) -> &SharedString {
        &self.selected_text
    }

    /// Whether any text is selected for Copy to copy.
    pub fn has_selection(&self) -> bool {
        !self.selected_text.is_empty()
    }

    /// Whether the text the menu opened on can select all of itself, which
    /// [`SelectAllText`] does. A text view can, and a plain
    /// [`SelectableText`](crate::SelectableText) can't.
    pub fn supports_select_all(&self) -> bool {
        self.supports_select_all
    }
}

/// The application's [`TextSelection::on_context_menu`] handler.
#[derive(Clone)]
struct ContextMenuHandler(Rc<dyn Fn(&TextSelectionMenuRequest, &mut Window, &mut App)>);

impl Global for ContextMenuHandler {}

/// Asks the application's handler for the context menu of `participant`'s
/// text at `position`, after the current update, so the handler can read
/// any entity.
fn open_context_menu(
    state: &Entity<WindowSelectionState>,
    position: Point<Pixels>,
    participant: WeakEntity<SelectableTextState>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(ContextMenuHandler(handler)) = cx.try_global::<ContextMenuHandler>().cloned() else {
        return;
    };
    state.update(cx, |state, _| state.menu_target = Some(participant.clone()));
    window.defer(cx, move |window, cx| {
        let supports_select_all = participant
            .upgrade()
            .is_some_and(|participant| participant.read(cx).select_all.is_some());
        let selected_text = TextSelection::selected_text(window, cx);
        let request = TextSelectionMenuRequest {
            position,
            selected_text: selected_text.trim().to_string().into(),
            supports_select_all,
        };
        handler(&request, window, cx);
    });
}

impl TextSelection {
    /// Returns the currently selected text in logical document order.
    pub fn selected_text(window: &mut Window, cx: &mut App) -> String {
        let Some(state) = live_text_selection_state(window, cx) else {
            return String::new();
        };
        let items = state.read(cx).copy_items(cx);
        resolve_copy_items(items, cx)
    }

    /// Returns whether the window has a geometry selection or any participant
    /// has an active participant-local selection such as select-all.
    pub fn has_selection(window: &mut Window, cx: &mut App) -> bool {
        live_text_selection_state(window, cx).is_some_and(|state| state.read(cx).has_selection(cx))
    }

    /// Clears window selection and every participant's local selection.
    pub fn clear(window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            let handlers = state.update(cx, |state, cx| state.clear_state(cx));
            dispatch_clear_handlers(handlers, cx);
        }
    }

    /// Clears selection for a known window identifier.
    ///
    /// Prefer [`Self::clear`] when a window reference is available. This
    /// narrow entry point supports hosts retiring deprecated window wrappers.
    pub fn clear_for_window(window_id: gpui::WindowId, cx: &mut App) {
        clear_window_text_selection(window_id, cx);
    }

    /// Ends the current drag while leaving its selection visible.
    pub fn end(window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            state.update(cx, |state, cx| state.end(cx));
        }
    }

    /// Calls `callback` when a touch selection appears or disappears, a handle
    /// moves, or the menu opens or closes. Use it to redraw the handles and
    /// menu.
    pub fn observe_touch_selection(
        window: &Window,
        cx: &mut App,
        callback: impl Fn(&mut App) + 'static,
    ) -> Subscription {
        let state = WindowSelectionState::acquire(window.window_handle().window_id(), cx);
        cx.observe(&state, move |_, cx| callback(cx))
    }

    /// Returns the selection a long press made, laid out for its handles and
    /// edit menu, or `None` when the selection was made with a pointer.
    pub fn touch_selection(window: &Window, cx: &App) -> Option<TouchSelectionSnapshot> {
        WindowSelectionState::existing(window, cx)?
            .read(cx)
            .touch_selection()
    }

    /// Records where a touch handle or the edit menu is painted this frame, so
    /// that pressing it does not clear the selection it belongs to. Call from
    /// paint, every frame the surface is shown.
    pub fn register_touch_ui(bounds: Bounds<Pixels>, window: &Window, cx: &mut App) {
        if let Some(state) = WindowSelectionState::existing(window, cx) {
            state.update(cx, |state, _| state.register_touch_ui(bounds));
        }
    }

    /// Closes the edit menu and keeps the selection with its handles.
    pub fn close_edit_menu(window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            state.update(cx, |state, cx| state.close_edit_menu(cx));
        }
    }

    /// Selects all of the text the touch selection started in, keeping the
    /// handles and the edit menu over the result.
    pub fn select_all(window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            state.update(cx, |state, cx| state.select_all_touched(cx));
        }
    }

    /// Starts dragging one end of the touch selection from `finger`. The other
    /// end stays in place. The menu closes until [`Self::end_edge_drag`].
    pub fn begin_edge_drag(
        edge: SelectionEdge,
        finger: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(state) = live_text_selection_state(window, cx) {
            state.update(cx, |state, cx| {
                state.begin_edge_drag(edge, finger, window, cx)
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    }

    /// Moves the dragged end to the text under `finger`.
    pub fn update_edge_drag(finger: Point<Pixels>, window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            state.update(cx, |state, cx| state.update_edge_drag(finger, window, cx));
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    }

    /// Ends the handle drag and reopens the edit menu over the result.
    pub fn end_edge_drag(window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            state.update(cx, |state, cx| state.end_edge_drag(cx));
        }
    }

    /// Registers an application-wide `handler` for the context menu of
    /// selectable text. A new handler replaces the old one. `gpui-component`
    /// installs a menu with Copy and Select All.
    ///
    /// The handler runs when an unhandled right-click ends over a participant
    /// like a selectable [`TextView`](crate::TextView) or
    /// [`SelectableText`](crate::SelectableText). It also runs on
    /// [`Self::show_context_menu`], including Shift-F10 and the Menu key in a
    /// focused text view.
    ///
    /// A right-click anywhere preserves the selection so the menu can act on
    /// it. Copy dispatches [`CopyTextSelection`] to copy the same text as Cmd-C
    /// or Ctrl-C. Select All dispatches [`SelectAllText`] when
    /// [`TextSelectionMenuRequest::supports_select_all`] is true. The window's
    /// [`crate::Root`] handles both.
    pub fn on_context_menu(
        handler: impl Fn(&TextSelectionMenuRequest, &mut Window, &mut App) + 'static,
        cx: &mut App,
    ) {
        cx.set_global(ContextMenuHandler(Rc::new(handler)));
    }

    /// Opens the context menu of `handle`'s text at `position`, a window
    /// position, as a right-click there would. See [`Self::on_context_menu`].
    pub fn show_context_menu(
        handle: &TextSelectionHandle,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(state) = live_text_selection_state(window, cx) {
            open_context_menu(&state, position, handle.0.downgrade(), window, cx);
        }
    }

    /// Records where a menu that acts on the selection is painted this frame,
    /// such as a context menu GPUI draws, so that pressing it keeps the
    /// selection as pressing an operating system menu does. Call from
    /// prepaint or paint, every frame the menu shows.
    pub fn register_menu(bounds: Bounds<Pixels>, window: &Window, cx: &mut App) {
        if let Some(state) = WindowSelectionState::existing(window, cx) {
            state.update(cx, |state, _| state.menu_bounds.push(bounds));
        }
    }

    /// Selects all of the text the last context menu opened on, when it can,
    /// and focuses it.
    pub(crate) fn select_all_in_menu_target(window: &mut Window, cx: &mut App) {
        let Some(state) = live_text_selection_state(window, cx) else {
            return;
        };
        let Some(participant) = state
            .read(cx)
            .menu_target
            .as_ref()
            .and_then(WeakEntity::upgrade)
        else {
            return;
        };
        let (focus, select_all) = {
            let participant = participant.read(cx);
            (participant.on_focus.clone(), participant.select_all.clone())
        };
        let Some(select_all) = select_all else {
            return;
        };
        Self::clear(window, cx);
        if let Some(focus) = focus {
            focus(window, cx);
        }
        select_all(window, cx);
    }

    /// Activates the opaque selection scope for this window.
    pub fn activate_scope(scope: TextSelectionScopeId, window: &mut Window, cx: &mut App) {
        let Some(state) = WindowSelectionState::existing(window, cx) else {
            if !cx.has_global::<PendingTextSelectionScopes>() {
                cx.set_global(PendingTextSelectionScopes::default());
            }
            cx.global_mut::<PendingTextSelectionScopes>()
                .0
                .insert(window.window_handle().window_id(), scope);
            return;
        };
        let handlers = state.update(cx, |state, cx| state.set_active_scope_state(scope, cx));
        dispatch_clear_handlers(handlers, cx);
    }
}

/// A zero-sized root layer which enables text selection for a window.
///
/// Mount one as the root's first child. Its stable `"window-text-selection"`
/// element identity retains the window-local selection entity across frames.
pub struct TextSelectionLayer;

pub(crate) fn text_selection_scope(
    scope: TextSelectionScopeId,
    element: impl IntoElement,
) -> impl IntoElement {
    TextSelectionScopeMarker {
        scope,
        element: element.into_element(),
    }
}

struct TextSelectionScopeMarker<E> {
    scope: TextSelectionScopeId,
    element: E,
}

impl<E: Element> IntoElement for TextSelectionScopeMarker<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl<E: Element> Element for TextSelectionScopeMarker<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.element.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let window_id = window.window_handle().window_id();
        with_text_selection_scope(window_id, self.scope, cx, |cx| {
            self.element.request_layout(id, inspector_id, window, cx)
        })
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let window_id = window.window_handle().window_id();
        with_text_selection_scope(window_id, self.scope, cx, |cx| {
            self.element
                .prepaint(id, inspector_id, bounds, request_layout, window, cx)
        })
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let window_id = window.window_handle().window_id();
        with_text_selection_scope(window_id, self.scope, cx, |cx| {
            self.element.paint(
                id,
                inspector_id,
                bounds,
                request_layout,
                prepaint,
                window,
                cx,
            );
        });
    }
}

#[doc(hidden)]
pub struct TextSelectionLayerPrepaintState(Entity<WindowSelectionState>);

impl IntoElement for TextSelectionLayer {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextSelectionLayer {
    type RequestLayoutState = ();
    type PrepaintState = TextSelectionLayerPrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some("window-text-selection".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Automatic participant order is paint order within this frame. Keep
        // this lifecycle in base so base-only applications do not need a
        // separate root component to reset it. Otherwise, registering the
        // first of two selected TextViews temporarily reverses their order
        // against the previous frame and alternates coverage forever.
        GlobalState::init(cx);
        GlobalState::global_mut(cx).begin_selection_frame();
        let state = retain_text_selection_state(global_id, window, cx);
        // The handles and the menus register again as they paint this frame.
        state.update(cx, |state, _| {
            state.touch.begin_frame();
            state.menu_bounds.clear();
        });
        TextSelectionLayerPrepaintState(state)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        paint_text_selection(&state.0, window, cx);
    }
}

/// A participant whose view holds focus, found for [`TextSelectionFocus`].
pub(crate) struct FocusedParticipant {
    participant: WeakEntity<SelectableTextState>,
    focus_handle: FocusHandle,
    key_context: KeyContext,
}

/// Keeps keyboard commands working when a focused view scrolls out of sight
/// during a selection.
///
/// GPUI dispatches keys along the path from the window root to the focused
/// element. If the element isn't drawn, only the window root receives keys.
/// That skips the view's shortcuts and the window's [`crate::Root`], which
/// handles Cmd-C or Ctrl-C for the window selection.
///
/// `Root` draws this element before its content. During a selection, if a
/// participating view has focus, this element tracks its focus handle and key
/// context. A visible view tracks its own handle later in the frame and takes
/// back the keys.
///
/// For an offscreen view, Copy can now reach `Root`. This element handles
/// Select All for the participant and opens its context menu.
pub(crate) struct TextSelectionFocus;

impl IntoElement for TextSelectionFocus {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextSelectionFocus {
    type RequestLayoutState = ();
    type PrepaintState = Option<FocusedParticipant>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let focused = WindowSelectionState::existing(window, cx)?
            .read(cx)
            .focused_participant(window, cx)?;
        window.set_focus_handle(&focused.focus_handle, cx);
        Some(focused)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        focused: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let Some(focused) = focused.take() else {
            return;
        };
        window.set_key_context(focused.key_context);
        let participant = focused.participant;
        let select_all = participant.clone();
        window.on_action(
            TypeId::of::<crate::input::SelectAll>(),
            move |_, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let Some(select_all) = select_all
                    .upgrade()
                    .and_then(|participant| participant.read(cx).select_all.clone())
                else {
                    cx.propagate();
                    return;
                };
                select_all(window, cx);
            },
        );
        window.on_action(
            TypeId::of::<crate::input::ShowContextMenu>(),
            move |_, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let Some(state) = live_text_selection_state(window, cx) else {
                    cx.propagate();
                    return;
                };
                let position = state.read(cx).drawn_selection_end().unwrap_or_else(|| {
                    let viewport = window.viewport_size();
                    point(viewport.width.half(), viewport.height.half())
                });
                open_context_menu(&state, position, participant.clone(), window, cx);
            },
        );
    }
}

fn retain_text_selection_state(
    global_id: Option<&GlobalElementId>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<WindowSelectionState> {
    let window_id = window.window_handle().window_id();
    let state = window.with_element_state::<Entity<WindowSelectionState>, _>(
        global_id.expect("TextSelection has a stable element id"),
        |retained, _| {
            let state = retained.unwrap_or_else(|| WindowSelectionState::acquire(window_id, cx));
            (state.clone(), state)
        },
    );
    if !cx.has_global::<SelectionStateRegistry>() {
        cx.set_global(SelectionStateRegistry::default());
    }
    cx.global_mut::<SelectionStateRegistry>()
        .0
        .insert(window_id, state.downgrade());
    state
}

fn paint_text_selection(state: &Entity<WindowSelectionState>, window: &mut Window, cx: &mut App) {
    if state.update(cx, |state, _| state.schedule_finish_frame()) {
        let state = state.downgrade();
        window.defer(cx, move |window, cx| {
            let Some(state) = state.upgrade() else {
                return;
            };
            let handlers = state.update(cx, |state, cx| state.finish_frame(cx));
            dispatch_clear_handlers(handlers, cx);
            // Direct participant scrolling produces no wheel event. Refresh
            // the held cursor after paint registers the new scroll geometry.
            let refresh_cursor = state.update(cx, |state, cx| {
                if std::mem::take(&mut state.refresh_held_cursor) && state.is_selecting {
                    // Keep the offset between the finger and the text during a
                    // handle drag so the cursor doesn't jump between them.
                    let position = window.mouse_position();
                    let position = state
                        .touch
                        .drag
                        .map_or(position, |drag| drag.text_position(position));
                    state.update_in_window(position, window, cx);
                    true
                } else {
                    false
                }
            });
            if refresh_cursor {
                WindowSelectionState::resolve_content_keys(&state, cx);
            }
        });
    }

    let mouse_down_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(state) = mouse_down_state.upgrade() else {
            return;
        };
        // A press on a handle, on the edit menu, or on a context menu acts on
        // the selection, so it must not clear it.
        if state.read(cx).touch.covers(event.position) || state.read(cx).covers_menu(event.position)
        {
            return;
        }
        if phase.capture() {
            GlobalState::init(cx);
            GlobalState::reset_text_selection_suppression(cx);
            let handlers = state.update(cx, |state, cx| {
                if state.mouse_down_prepared {
                    return Vec::new();
                }
                state.mouse_down_prepared = true;
                state.prepare_for_mouse_down(event.click_count == 1 && event.modifiers.shift, cx)
            });
            dispatch_clear_handlers(handlers, cx);
        } else if event.click_count == 1 {
            if GlobalState::is_text_selection_suppressed(cx) {
                // The press kept the rows no longer drawn to extend the
                // selection, and nothing extends it now.
                let handlers = state.update(cx, |state, cx| {
                    if state.pending_extension_anchor.take().is_some() {
                        state.clear_state(cx)
                    } else {
                        Vec::new()
                    }
                });
                dispatch_clear_handlers(handlers, cx);
                return;
            }
            state.update(cx, |state, cx| {
                if !state.is_selecting {
                    state.begin_in_window(event.position, event.modifiers.shift, window, cx)
                }
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        } else if event.click_count >= 2 {
            if GlobalState::is_text_selection_suppressed(cx) {
                return;
            }
            let touch = GlobalState::is_touch_press(cx);
            state.update(cx, |state, cx| {
                state.select_at(event.position, event.click_count, window, cx);
                // A double tap is touch's other way to select a word, and it
                // gets the handles and the menu like a long press does.
                if touch {
                    state.keep_touch_selection(cx);
                }
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    });

    // Right-clicking selectable text opens its context menu on release and
    // preserves the selection. Skip the menu if the press went to an input or
    // another control with its own context menu.
    let context_menu_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if event.button != MouseButton::Right {
            return;
        }
        let Some(state) = context_menu_state.upgrade() else {
            return;
        };
        if phase.capture() {
            GlobalState::init(cx);
            GlobalState::reset_text_selection_suppression(cx);
            state.update(cx, |state, _| state.pending_context_menu = None);
            return;
        }
        if !phase.bubble()
            || GlobalState::is_text_selection_suppressed(cx)
            || GlobalState::is_in_deferred_context(cx)
            || state.read(cx).covers_menu(event.position)
        {
            return;
        }
        state.update(cx, |state, cx| {
            state.pending_context_menu = state
                .context_menu_participant(event.position, window, cx)
                .map(|participant| (event.position, participant));
        });
    });
    let context_menu_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if event.button != MouseButton::Right || !phase.bubble() {
            return;
        }
        let Some(state) = context_menu_state.upgrade() else {
            return;
        };
        let pending = state.update(cx, |state, _| state.pending_context_menu.take());
        if let Some((position, participant)) = pending {
            open_context_menu(&state, position, participant, window, cx);
        }
    });

    // Every touch starts as a potential drag. Record it to distinguish a tap's
    // mouse events from a physical mouse.
    window.on_mouse_event(move |event: &TouchDragEvent, phase, _, cx| {
        if phase.capture() && event.phase == TouchPhase::Started {
            GlobalState::note_touch(cx);
        }
    });

    // Touch panning remains scrolling until a long press actually hits text.
    // Claiming the gesture keeps subsequent moves out of the pan recognizer.
    let long_press_state = state.downgrade();
    window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
        if !phase.bubble() {
            return;
        }
        let Some(state) = long_press_state.upgrade() else {
            return;
        };
        if event.phase == TouchPhase::Started {
            if window.default_prevented()
                || state.read(cx).touch.covers(event.start_position)
                || !state.update(cx, |state, cx| {
                    state
                        .endpoint(event.start_position, Some(window), cx)
                        .inside_text
                })
            {
                return;
            }
            GlobalState::init(cx);
            GlobalState::reset_text_selection_suppression(cx);
            let handlers = state.update(cx, |state, cx| state.prepare_for_mouse_down(false, cx));
            dispatch_clear_handlers(handlers, cx);
            let selected = state.update(cx, |state, cx| {
                state.select_at(event.start_position, 2, window, cx);
                state.anchor.is_some()
            });
            if !selected {
                return;
            }
            window.capture_long_press(&state);
        } else if !window.has_long_press_capture(&state) {
            return;
        } else {
            state.update(cx, |state, cx| match event.phase {
                TouchPhase::Moved => {
                    state.is_selecting = true;
                    state.update_in_window(event.position, window, cx);
                }
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    state.end(cx);
                    // Show the selection handles and edit menu when the finger
                    // lifts.
                    state.keep_touch_selection(cx);
                }
                _ => {}
            });
        }
        window.prevent_default();
        cx.stop_propagation();
        WindowSelectionState::resolve_content_keys(&state, cx);
    });

    // A handle drag in progress follows the finger or the pointer wherever
    // it goes, whether or not the handle it took is laid out this frame.
    let drag_state = state.downgrade();
    window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
        if !phase.bubble() || event.phase == TouchPhase::Started {
            return;
        }
        let Some(state) = drag_state.upgrade() else {
            return;
        };
        if state.read(cx).touch.drag.is_none() {
            return;
        }
        cx.stop_propagation();
        state.update(cx, |state, cx| match event.phase {
            TouchPhase::Moved => state.update_edge_drag(event.position, window, cx),
            _ => state.end_edge_drag(cx),
        });
        WindowSelectionState::resolve_content_keys(&state, cx);
    });
    let drag_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble()
            && event.pressed_button == Some(MouseButton::Left)
            && let Some(state) = drag_state.upgrade()
            && state.read(cx).touch.drag.is_some()
        {
            state.update(cx, |state, cx| {
                state.update_edge_drag(event.position, window, cx)
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    });
    let drag_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase.bubble()
            && event.button == MouseButton::Left
            && let Some(state) = drag_state.upgrade()
        {
            state.update(cx, |state, cx| state.end_edge_drag(cx));
        }
    });

    let mouse_move_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble()
            && let Some(state) = mouse_move_state.upgrade()
        {
            state.update(cx, |state, cx| {
                // The handle drag already adjusts for its offset. Ignore the
                // unadjusted pointer position.
                if state.touch.drag.is_some() {
                    return;
                }
                state.update_in_window(event.position, window, cx)
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    });

    // On capture, so a drop target or any other handler that stops the
    // release can't leave the selection following the pointer.
    let mouse_up_state = state.downgrade();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase.capture()
            && let Some(state) = mouse_up_state.upgrade()
        {
            state.update(cx, |state, cx| {
                state.mouse_down_prepared = false;
                state.end(cx)
            });
        }
    });

    let scroll_state = state.downgrade();
    window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
        let Some(state) = scroll_state.upgrade() else {
            return;
        };
        // Listen during capture. A scroll container stretched past its limit
        // can swallow every event including the lift, leaving the menu hidden.
        if phase.capture() {
            state.update(cx, |state, cx| {
                state.edit_menu_on_scroll(event.touch_phase, cx)
            });
            return;
        }
        if phase.bubble() {
            let position = window.mouse_position();
            state.update(cx, |state, cx| {
                // A handle drag holds the finger off the text; keep its offset.
                let position = state
                    .touch
                    .drag
                    .map_or(position, |drag| drag.text_position(position));
                state.update_in_window(position, window, cx)
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    });
}

fn live_text_selection_state(
    window: &Window,
    cx: &mut App,
) -> Option<Entity<WindowSelectionState>> {
    WindowSelectionState::existing(window, cx)
}

pub(crate) fn clear_window_text_selection(window_id: gpui::WindowId, cx: &mut App) {
    if !cx.has_global::<SelectionStateRegistry>() {
        return;
    }
    let Some(state) = cx
        .global::<SelectionStateRegistry>()
        .0
        .get(&window_id)
        .and_then(WeakEntity::upgrade)
    else {
        return;
    };
    let handlers = state.update(cx, |state, cx| state.clear_state(cx));
    dispatch_clear_handlers(handlers, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ElementExt as _;
    use gpui::{
        Bounds, ContentMask, Context, Hitbox, HitboxBehavior, HitboxId, InteractiveElement as _,
        IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
        Styled as _, StyledText, TestAppContext, TextLayout, Window, div, point,
        prelude::FluentBuilder as _, px, size,
    };
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    struct FakeParticipant {
        selection: TextSelectionHandle,
    }

    struct WindowSelectionView {
        selection: TextSelectionHandle,
    }

    struct SelectionElementOnlyView;
    struct ToggleSelectionElementView {
        enabled: bool,
        selection: TextSelectionHandle,
    }

    struct DoubleSelectionElementView {
        selection: TextSelectionHandle,
    }

    struct WindowOwnedSelectionView {
        selection: TextSelectionHandle,
    }

    struct FirstFrameScopedSelectionView {
        selection: TextSelectionHandle,
    }

    /// A splitter handle on the left and selectable text on the right, under a
    /// root that takes the drop, the way an application resizes a pane.
    struct SplitterView {
        selection: TextSelectionHandle,
        drops: Rc<Cell<usize>>,
    }

    struct SplitterDrag;

    impl Render for SplitterDrag {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    impl Render for SplitterView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selection = self.selection.clone();
            let drops = self.drops.clone();
            div().size_full().child(TextSelectionLayer).child(
                div()
                    .size_full()
                    .on_drop(move |_: &SplitterDrag, _, _| drops.set(drops.get() + 1))
                    .child(
                        div()
                            .id("handle")
                            .absolute()
                            .left(px(90.))
                            .w(px(10.))
                            .h_full()
                            .on_drag(SplitterDrag, |_, _, _, cx| cx.new(|_| SplitterDrag)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(100.))
                            .w(px(100.))
                            .h_full()
                            .on_prepaint(move |bounds, window, cx| {
                                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                                selection.register(
                                    TextSelectionRegistration::new(hitbox, bounds)
                                        .with_text_bounds(vec![bounds]),
                                    window,
                                    cx,
                                );
                            }),
                    ),
            )
        }
    }

    struct PlainRunLayoutView {
        texts: Vec<SharedString>,
        layouts: Vec<TextLayout>,
    }

    impl Render for WindowSelectionView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    impl Render for SelectionElementOnlyView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(TextSelectionLayer)
                .child(
                    div()
                        .size_full()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            GlobalState::suppress_text_selection(cx);
                        }),
                )
        }
    }

    impl Render for ToggleSelectionElementView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selection = self.selection.clone();
            div().when(self.enabled, |this| {
                this.child(TextSelectionLayer)
                    .child(div().size_full().on_prepaint(move |bounds, window, cx| {
                        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                        selection.register(
                            TextSelectionRegistration::new(hitbox, bounds)
                                .with_text_bounds(vec![bounds]),
                            window,
                            cx,
                        );
                    }))
            })
        }
    }

    impl Render for DoubleSelectionElementView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selection = self.selection.clone();
            div()
                .size_full()
                .child(TextSelectionLayer)
                .child(TextSelectionLayer)
                .on_prepaint(move |bounds, window, cx| {
                    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                    selection.register(
                        TextSelectionRegistration::new(hitbox, bounds)
                            .with_text_bounds(vec![bounds]),
                        window,
                        cx,
                    );
                })
        }
    }

    impl Render for WindowOwnedSelectionView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selection = self.selection.clone();
            div()
                .size_full()
                .child(TextSelectionLayer)
                .child(div().size_full().on_prepaint(move |bounds, window, cx| {
                    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                    selection.register(
                        TextSelectionRegistration::new(hitbox, bounds)
                            .with_text_bounds(vec![bounds]),
                        window,
                        cx,
                    );
                }))
        }
    }

    impl Render for FirstFrameScopedSelectionView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scope = TextSelectionScopeId::from_raw(23);
            TextSelection::activate_scope(scope, window, cx);
            let selection = self.selection.clone();

            div().child(TextSelectionLayer).child(
                div()
                    .size_full()
                    .on_prepaint(move |bounds, window, cx| {
                        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                        selection.register(
                            TextSelectionRegistration::new(hitbox, bounds)
                                .with_text_bounds(vec![bounds]),
                            window,
                            cx,
                        );
                    })
                    .text_selection_scope(scope),
            )
        }
    }

    impl Render for PlainRunLayoutView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.layouts.clear();
            let children = self
                .texts
                .iter()
                .enumerate()
                .map(|(index, text)| {
                    let text = StyledText::new(text.clone());
                    self.layouts.push(text.layout().clone());
                    div().absolute().top(px(index as f32 * 40.)).child(text)
                })
                .collect::<Vec<_>>();
            div().size_full().children(children)
        }
    }

    impl FakeParticipant {
        fn new(text: &str, cx: &mut gpui::App) -> Self {
            let selection = TextSelectionHandle::new(text, cx);
            Self { selection }
        }

        fn register(
            &self,
            selection_state: &mut WindowSelectionState,
            y: f32,
            scope: TextSelectionScopeId,
            document_order: u64,
            cx: &mut gpui::App,
        ) {
            let bounds = Bounds::new(point(px(0.), px(y)), size(px(100.), px(10.)));
            selection_state.register_participant(
                self.selection.clone(),
                TextSelectionRegistration::new(
                    Hitbox {
                        id: HitboxId::placeholder(),
                        bounds,
                        content_mask: ContentMask { bounds },
                        behavior: HitboxBehavior::Normal,
                    },
                    bounds,
                )
                .with_scope(scope)
                .with_document_order(document_order)
                .with_text_bounds(vec![bounds]),
                cx,
            );
        }
    }

    fn laid_out_runs(texts: &[&str], cx: &mut TestAppContext) -> Vec<(SharedString, TextLayout)> {
        let texts = texts
            .iter()
            .map(|text| SharedString::from(*text))
            .collect::<Vec<_>>();
        let view = cx.add_window({
            let texts = texts.clone();
            move |_, _| PlainRunLayoutView {
                texts,
                layouts: Vec::new(),
            }
        });
        cx.update_window(*view, |_, window, cx| {
            let _ = window.draw(cx);
        })
        .unwrap();
        let layouts = cx.update(|cx| view.read(cx).unwrap().layouts.clone());
        texts.into_iter().zip(layouts).collect()
    }

    fn plain_snapshot(anchor: Point<Pixels>, cursor: Point<Pixels>) -> TextSelectionSnapshot {
        TextSelectionSnapshot::new(
            TextSelectionEndpoint::new(None, anchor),
            TextSelectionEndpoint::new(None, cursor),
        )
        .with_window_points(Some(TextSelectionWindowPoints { anchor, cursor }))
    }

    #[gpui::test]
    fn scope_stack_is_cleaned_after_panicking_subtree(cx: &mut TestAppContext) {
        let window_id = {
            let (_, window_cx) = cx.add_window_view(|_, _| SelectionElementOnlyView);
            window_cx.update(|window, _| window.window_handle().window_id())
        };
        let scope = TextSelectionScopeId::from_raw(41);

        cx.update(|cx| {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                with_text_selection_scope(window_id, scope, cx, |_| panic!("subtree failed"));
            }));

            assert!(result.is_err());
            assert_eq!(current_text_selection_scope(window_id, cx), None);
        });
    }

    #[gpui::test]
    fn reentrant_scope_from_one_window_does_not_pollute_another(cx: &mut TestAppContext) {
        let first_window_id = {
            let (_, window_cx) = cx.add_window_view(|_, _| SelectionElementOnlyView);
            window_cx.update(|window, _| window.window_handle().window_id())
        };
        let second_window_id = {
            let (_, window_cx) = cx.add_window_view(|_, _| SelectionElementOnlyView);
            window_cx.update(|window, _| window.window_handle().window_id())
        };
        let scope = TextSelectionScopeId::from_raw(42);

        cx.update(|cx| {
            with_text_selection_scope(first_window_id, scope, cx, |cx| {
                assert_eq!(current_text_selection_scope(second_window_id, cx), None);
                assert_eq!(
                    current_text_selection_scope(first_window_id, cx),
                    Some(scope)
                );
            });
        });
    }

    #[gpui::test]
    fn selection_callback_can_reenter_its_selection_state(cx: &mut TestAppContext) {
        let called = Rc::new(Cell::new(false));
        let called_from_callback = called.clone();
        let (selection_state, participant) = cx.update(|cx| {
            let selection_state = cx.new(|_| WindowSelectionState::default());
            let selection_state_for_callback = selection_state.clone();
            let participant = FakeParticipant::new("participant", cx);
            participant
                .selection
                .subscribe(
                    move |event, cx| {
                        if matches!(event, TextSelectionEvent::SelectionChanged(Some(_))) {
                            selection_state_for_callback
                                .update(cx, |_, _| called_from_callback.set(true));
                        }
                    },
                    cx,
                )
                .detach();
            (selection_state, participant)
        });
        cx.run_until_parked();
        cx.update(|cx| {
            selection_state.update(cx, |selection_state, cx| {
                participant.register(selection_state, 0., TextSelectionScopeId::default(), 0, cx);
                selection_state.begin(point(px(1.), px(1.)), false, cx);
                selection_state.update(point(px(20.), px(1.)), cx);
            });
        });
        cx.run_until_parked();
        assert!(called.get());
    }

    #[gpui::test]
    fn selection_events_preserve_snapshot_then_clear_order(cx: &mut TestAppContext) {
        let observed = Rc::new(RefCell::new(Vec::new()));
        let observed_for_callback = observed.clone();
        let selection = cx.update(|cx| {
            let selection = TextSelectionHandle::new("selection", cx);
            selection
                .subscribe(
                    move |event, _| {
                        if let TextSelectionEvent::SelectionChanged(snapshot) = event {
                            observed_for_callback.borrow_mut().push(snapshot.is_some());
                        }
                    },
                    cx,
                )
                .detach();
            selection
        });
        cx.run_until_parked();
        cx.update(|cx| {
            selection.0.update(cx, |state, cx| {
                state.set_snapshot(
                    Some(plain_snapshot(point(px(1.), px(1.)), point(px(8.), px(1.)))),
                    cx,
                );
                state.clear_state(cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(&*observed.borrow(), &[true, false]);
    }

    fn text_run(order: u64, text: SharedString, layout: TextLayout) -> TextSelectionRun {
        let bounds = layout.bounds();
        TextSelectionRun::new(text, layout, bounds).with_document_order(order)
    }

    #[gpui::test]
    fn public_selection_data_uses_builders_and_readers(cx: &mut TestAppContext) {
        let bounds = Bounds::new(point(px(1.), px(2.)), size(px(30.), px(10.)));
        let hitbox = Hitbox {
            id: HitboxId::placeholder(),
            bounds,
            content_mask: ContentMask { bounds },
            behavior: HitboxBehavior::Normal,
        };
        let scope = TextSelectionScopeId::from_raw(7);
        let endpoint = TextSelectionEndpoint::new(None, bounds.origin)
            .with_content_key(TextSelectionContentKey::new(11));
        let snapshot = TextSelectionSnapshot::new(endpoint, endpoint)
            .with_selecting(true)
            .with_window_points(Some(TextSelectionWindowPoints {
                anchor: bounds.origin,
                cursor: bounds.bottom_right(),
            }))
            .with_coverage(TextSelectionCoverage::Full);
        let registration = TextSelectionRegistration::new(hitbox, bounds)
            .with_scroll_offset(point(px(3.), px(4.)))
            .with_scope(scope)
            .with_document_order(9)
            .with_text_bounds(vec![bounds]);

        assert_eq!(endpoint.entity_id(), None);
        assert_eq!(endpoint.content_point(), bounds.origin);
        assert_eq!(
            endpoint.content_key(),
            Some(TextSelectionContentKey::new(11))
        );
        assert_eq!(snapshot.anchor(), endpoint);
        assert_eq!(snapshot.cursor(), endpoint);
        assert!(snapshot.is_selecting());
        assert_eq!(snapshot.coverage(), TextSelectionCoverage::Full);
        assert_eq!(
            snapshot.window_points(),
            Some(TextSelectionWindowPoints {
                anchor: bounds.origin,
                cursor: bounds.bottom_right(),
            })
        );
        assert_eq!(registration.bounds(), bounds);
        assert_eq!(registration.scroll_offset(), point(px(3.), px(4.)));
        assert_eq!(registration.scope(), scope);
        assert_eq!(registration.document_order(), 9);
        assert_eq!(registration.text_bounds(), &[bounds]);

        let (text, layout) = laid_out_runs(&["aé"], cx).pop().unwrap();
        let text_run = TextSelectionRun::new(text.clone(), layout.clone(), layout.bounds())
            .with_document_order(3);
        assert_eq!(text_run.document_order(), 3);
        assert_eq!(text_run.text(), &text);
        assert_eq!(text_run.layout().len(), layout.len());
        assert_eq!(text_run.bounds(), layout.bounds());

        let projection = TextSelectionProjection {
            ranges: vec![Some(1..3)],
            is_active: true,
        };
        assert_eq!(projection.ranges(), &[Some(1..3)]);
        assert!(projection.is_active());
    }

    #[gpui::test]
    fn selection_handle_is_the_public_adapter_seam(cx: &mut TestAppContext) {
        let selected = Rc::new(Cell::new(false));
        let selected_from_callback = selected.clone();
        cx.update(|cx| {
            let selection = TextSelectionHandle::new("initial", cx);
            let entity_id = selection.entity_id();
            selection.set_fallback_copy_text("updated", cx);
            selection.set_local_selection(true, cx);
            selection
                .subscribe(
                    move |event, _| {
                        if let TextSelectionEvent::SelectionChanged(snapshot) = event {
                            selected_from_callback.set(snapshot.is_some());
                        }
                    },
                    cx,
                )
                .detach();
            selection.focus_with(|_, _| {}, cx);
            selection.copy_with(|_| "copied".to_string(), cx);
            selection.resolve_content_key_with(|_, _| Some(TextSelectionContentKey::new(3)), cx);

            assert_eq!(selection.entity_id(), entity_id);
            assert_eq!(selection.snapshot(cx), None);
            assert_eq!(
                selection.update_runs(&[], cx),
                TextSelectionProjection::default()
            );
        });
        assert!(!selected.get());
    }

    #[gpui::test]
    fn selection_handle_can_subscribe_its_window_to_refresh(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, cx| WindowSelectionView {
            selection: TextSelectionHandle::new("refresh", cx),
        });
        cx.update(|window, cx| {
            let selection = TextSelectionHandle::new("refresh", cx);
            selection.refresh_window_on_change(window, cx).detach();
        });
    }

    #[gpui::test]
    fn plain_projection_preserves_forward_reversed_and_unicode_ranges(cx: &mut TestAppContext) {
        let (text, layout) = laid_out_runs(&["aé🙂z"], cx).pop().unwrap();
        let run = text_run(0, text, layout.clone());
        let start = layout.position_for_index(1).unwrap();
        let end = layout.position_for_index(7).unwrap();

        let forward = project_ranges(Some(plain_snapshot(start, end)), std::slice::from_ref(&run));
        let reversed = project_ranges(Some(plain_snapshot(end, start)), &[run]);

        assert_eq!(forward.ranges(), &[Some(1..7)]);
        assert_eq!(reversed.ranges(), &[Some(1..7)]);
        assert!(forward.is_active());
        assert!(reversed.is_active());
    }

    #[gpui::test]
    fn double_click_expands_a_plain_run_to_the_input_word_boundary(cx: &mut TestAppContext) {
        let (text, layout) = laid_out_runs(&["one café, three"], cx).pop().unwrap();
        let run = text_run(0, text, layout.clone());
        let click = layout.position_for_index(6).unwrap();

        let (anchor, cursor) =
            points_for_multi_click(std::slice::from_ref(&run), click, 2).unwrap();
        let states = project_ranges(Some(plain_snapshot(anchor, cursor)), &[run]);

        assert_eq!(states.ranges(), &[Some(4..9)]);
    }

    #[gpui::test]
    fn multi_click_uses_text_layout_window_coordinates_at_a_nonzero_origin(
        cx: &mut TestAppContext,
    ) {
        let mut runs = laid_out_runs(&["above", "alpha beta"], cx);
        let (text, layout) = runs.pop().unwrap();
        assert!(layout.bounds().origin.y > px(0.));
        let run = text_run(0, text, layout.clone());
        let click = layout.position_for_index(7).unwrap();

        let (anchor, cursor) =
            points_for_multi_click(std::slice::from_ref(&run), click, 2).unwrap();
        let projection = project_ranges(Some(plain_snapshot(anchor, cursor)), &[run]);

        assert_eq!(projection.ranges(), &[Some(6..10)]);
    }

    #[gpui::test]
    fn triple_click_expands_to_the_input_logical_line_not_the_visual_row(cx: &mut TestAppContext) {
        let (text, layout) = laid_out_runs(&["second line"], cx).pop().unwrap();
        let run = text_run(0, text, layout.clone());
        let click = layout.position_for_index(4).unwrap();

        let (anchor, cursor) =
            points_for_multi_click(std::slice::from_ref(&run), click, 4).unwrap();
        let states = project_ranges(Some(plain_snapshot(anchor, cursor)), &[run]);

        assert_eq!(states.ranges(), &[Some(0..11)]);
        assert_eq!(line_range_at("first line\nsecond line\nthird", 15), 11..22);
    }

    #[gpui::test]
    fn plain_projection_spans_multiple_runs_and_leaves_empty_gutters_unselected(
        cx: &mut TestAppContext,
    ) {
        let mut runs = laid_out_runs(&["first", "", "second"], cx);
        let (first_text, first_layout) = runs.remove(0);
        let (gutter_text, gutter_layout) = runs.remove(0);
        let (second_text, second_layout) = runs.remove(0);
        let start = first_layout.position_for_index(2).unwrap();
        let end = second_layout.position_for_index(3).unwrap();
        let states = project_ranges(
            Some(plain_snapshot(start, end)),
            &[
                text_run(2, second_text, second_layout),
                text_run(1, gutter_text, gutter_layout),
                text_run(0, first_text, first_layout),
            ],
        );

        assert_eq!(states.ranges(), &[Some(0..3), None, Some(2..5)]);
        assert!(states.is_active());
    }

    #[gpui::test]
    fn plain_projection_caches_multiple_participant_copies_in_document_order(
        cx: &mut TestAppContext,
    ) {
        let mut runs = laid_out_runs(&["one", "two"], cx);
        let (first_text, first_layout) = runs.remove(0);
        let (second_text, second_layout) = runs.remove(0);
        let snapshot = plain_snapshot(
            first_layout.position_for_index(1).unwrap(),
            second_layout.position_for_index(2).unwrap(),
        );
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let first = FakeParticipant::new("", cx);
            let second = FakeParticipant::new("", cx);
            first.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                1,
                cx,
            );
            second.register(
                &mut selection_state,
                20.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );

            first
                .selection
                .0
                .update(cx, |state, cx| state.set_snapshot(Some(snapshot), cx));
            let projection = first
                .selection
                .update_runs(&[text_run(0, first_text, first_layout)], cx);
            assert_eq!(projection.ranges(), &[Some(1..3)]);
            assert!(projection.is_active());
            second
                .selection
                .0
                .update(cx, |state, cx| state.set_snapshot(Some(snapshot), cx));
            let projection = second
                .selection
                .update_runs(&[text_run(0, second_text, second_layout)], cx);
            assert_eq!(projection.ranges(), &[Some(0..2)]);
            assert!(projection.is_active());

            assert_eq!(selection_state.selected_text(cx), "tw\nne");
        });
    }

    #[gpui::test]
    fn plain_projection_invalidates_cached_copy_when_the_snapshot_changes(cx: &mut TestAppContext) {
        let (text, layout) = laid_out_runs(&["first"], cx).pop().unwrap();
        let first_snapshot = plain_snapshot(
            layout.position_for_index(1).unwrap(),
            layout.position_for_index(3).unwrap(),
        );
        let changed_snapshot = plain_snapshot(
            layout.position_for_index(3).unwrap(),
            layout.position_for_index(5).unwrap(),
        );
        let run = text_run(0, text, layout);
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let participant = FakeParticipant::new("", cx);
            participant.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            participant.selection.0.update(cx, |state, cx| {
                state.set_snapshot(Some(first_snapshot), cx);
                state.update_runs(std::slice::from_ref(&run));
            });
            assert_eq!(selection_state.selected_text(cx), "ir");

            participant.selection.0.update(cx, |state, cx| {
                state.set_snapshot(Some(changed_snapshot), cx);
            });
            assert_eq!(selection_state.selected_text(cx), "");

            participant.selection.update_runs(&[run], cx);
            assert_eq!(selection_state.selected_text(cx), "st");
            selection_state.clear(cx);
            participant.selection.set_local_selection(true, cx);
            assert_eq!(selection_state.selected_text(cx), "");
        });
    }

    #[gpui::test]
    fn plain_projection_orders_cached_runs_by_frame_order_not_input_order(cx: &mut TestAppContext) {
        let mut runs = laid_out_runs(&["one", "two"], cx);
        let (first_text, first_layout) = runs.remove(0);
        let (second_text, second_layout) = runs.remove(0);
        let snapshot = plain_snapshot(
            first_layout.position_for_index(1).unwrap(),
            second_layout.position_for_index(2).unwrap(),
        );
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let participant = FakeParticipant::new("", cx);
            participant.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            participant.selection.0.update(cx, |state, cx| {
                state.set_snapshot(Some(snapshot), cx);
                state.update_runs(&[
                    text_run(1, first_text, first_layout),
                    text_run(0, second_text, second_layout),
                ]);
            });

            assert_eq!(selection_state.selected_text(cx), "twne");
        });
    }

    #[gpui::test]
    fn plain_projection_safely_rejects_a_text_layout_length_mismatch(cx: &mut TestAppContext) {
        let (_, layout) = laid_out_runs(&["short"], cx).pop().unwrap();
        let start = layout.position_for_index(0).unwrap();
        let end = layout.position_for_index(5).unwrap();
        let states = project_ranges(
            Some(plain_snapshot(start, end)),
            &[text_run(0, SharedString::from("longer"), layout)],
        );

        assert_eq!(states.ranges(), &[None]);
        assert!(states.is_active());
    }

    #[gpui::test]
    fn begin_update_and_end_publish_a_cross_participant_selection(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let first = FakeParticipant::new("first", cx);
            let second = FakeParticipant::new("second", cx);
            first.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            second.register(
                &mut selection_state,
                20.,
                TextSelectionScopeId::default(),
                1,
                cx,
            );

            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(1.), px(25.)), cx);
            assert!(selection_state.has_selection(cx));
            assert_eq!(selection_state.selected_text(cx), "first\nsecond");

            selection_state.end(cx);
            assert!(!selection_state.is_selecting());
        });
    }

    #[gpui::test]
    fn shift_extension_keeps_its_original_anchor_when_reversed(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let participant = FakeParticipant::new("participant", cx);
            participant.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );

            selection_state.begin(point(px(2.), px(2.)), false, cx);
            selection_state.end(cx);
            selection_state.begin(point(px(8.), px(2.)), true, cx);
            selection_state.end(cx);
            let first_anchor = selection_state.snapshot().unwrap().anchor();

            selection_state.begin(point(px(0.), px(2.)), true, cx);
            selection_state.end(cx);
            let reversed = selection_state.snapshot().unwrap();
            assert_eq!(reversed.anchor(), first_anchor);
            assert!(reversed.cursor().content_point().x < reversed.anchor().content_point().x);
        });
    }

    #[gpui::test]
    fn content_key_resolver_runs_outside_the_window_state_lease(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let state = cx.new(|_| WindowSelectionState::default());
            let participant = FakeParticipant::new("virtual", cx);
            let state_for_callback = state.clone();
            participant.selection.resolve_content_key_with(
                move |_, cx| {
                    let _ = state_for_callback.read(cx).snapshot();
                    Some(TextSelectionContentKey::new(7))
                },
                cx,
            );
            state.update(cx, |state, cx| {
                participant.register(state, 0., TextSelectionScopeId::default(), 0, cx);
                state.begin(point(px(1.), px(1.)), false, cx);
                state.update(point(px(8.), px(1.)), cx);
            });

            WindowSelectionState::resolve_content_keys(&state, cx);

            assert_eq!(
                state.read(cx).snapshot().unwrap().cursor().content_key(),
                Some(TextSelectionContentKey::new(7))
            );
        });
    }

    #[gpui::test]
    fn active_dnd_does_not_move_a_text_selection_cursor(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| WindowSelectionView {
            selection: TextSelectionHandle::new("unused", cx),
        });
        window
            .update(cx, |_, window, cx| {
                let mut state = WindowSelectionState::default();
                let participant = FakeParticipant::new("participant", cx);
                participant.register(&mut state, 0., TextSelectionScopeId::default(), 0, cx);
                state.begin(point(px(1.), px(1.)), false, cx);
                let before = state.cursor.as_ref().unwrap().point;
                state.update_in_window_with_active_drag(point(px(80.), px(1.)), true, window, cx);
                assert_eq!(state.cursor.as_ref().unwrap().point, before);
            })
            .unwrap();
    }

    #[gpui::test]
    fn shift_extension_falls_back_when_the_anchor_participant_was_swept(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let first = FakeParticipant::new("first", cx);
            let second = FakeParticipant::new("second", cx);
            first.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(8.), px(1.)), cx);
            selection_state.end(cx);

            selection_state.finish_frame(cx);
            selection_state.finish_frame(cx);
            second.register(
                &mut selection_state,
                20.,
                TextSelectionScopeId::default(),
                1,
                cx,
            );
            selection_state.begin(point(px(1.), px(21.)), true, cx);
            selection_state.update(point(px(8.), px(21.)), cx);
            selection_state.end(cx);

            assert_eq!(selection_state.selected_text(cx), "second");
        });
    }

    #[gpui::test]
    fn scope_and_suppression_prevent_unrelated_participants_from_participating(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let base = FakeParticipant::new("base", cx);
            let modal = FakeParticipant::new("modal", cx);
            base.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            modal.register(&mut selection_state, 20., TextSelectionScopeId(1), 1, cx);

            selection_state.set_active_scope(TextSelectionScopeId(1), cx);
            selection_state.begin(point(px(1.), px(21.)), false, cx);
            selection_state.update(point(px(8.), px(21.)), cx);
            selection_state.end(cx);
            assert_eq!(selection_state.selected_text(cx), "modal");

            selection_state.clear(cx);
            GlobalState::init(cx);
            GlobalState::suppress_text_selection(cx);
            selection_state.begin(point(px(1.), px(21.)), false, cx);
            selection_state.update(point(px(8.), px(21.)), cx);
            assert!(!selection_state.has_selection(cx));
        });
    }

    #[gpui::test]
    fn dead_participants_are_pruned_and_empty_selection_falls_back_safely(cx: &mut TestAppContext) {
        let selection_state = cx.update(|cx| {
            let selection_state = cx.new(|_| WindowSelectionState::default());
            let participant = FakeParticipant::new("gone", cx);
            selection_state.update(cx, |selection_state, cx| {
                participant.register(selection_state, 0., TextSelectionScopeId::default(), 0, cx)
            });
            selection_state
        });
        cx.update(|cx| {
            selection_state.update(cx, |selection_state, cx| {
                selection_state.begin(point(px(1.), px(1.)), false, cx);
                selection_state.update(point(px(8.), px(1.)), cx);
                selection_state.end(cx);

                assert_eq!(selection_state.selected_text(cx), "");
                assert!(!selection_state.has_selection(cx));
            });
        });
    }

    #[gpui::test]
    fn text_selection_namespace_reports_copies_ends_and_clears_selection(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| WindowSelectionView {
            selection: TextSelectionHandle::new("copied", cx),
        });
        cx.update(|window, cx| {
            let selection = view.read(cx).selection.clone();
            let selection_state = WindowSelectionState::ensure(window, cx);
            selection_state.update(cx, |selection_state, cx| {
                FakeParticipant { selection }.register(
                    selection_state,
                    0.,
                    TextSelectionScopeId::default(),
                    0,
                    cx,
                );
                selection_state.begin(point(px(1.), px(1.)), false, cx);
                selection_state.update(point(px(8.), px(1.)), cx);
            });

            assert!(TextSelection::has_selection(window, cx));
            assert_eq!(TextSelection::selected_text(window, cx), "copied");
            TextSelection::end(window, cx);
            assert!(TextSelection::has_selection(window, cx));
            TextSelection::clear(window, cx);
            assert!(!TextSelection::has_selection(window, cx));
            assert_eq!(TextSelection::selected_text(window, cx), "");
        });
    }

    #[gpui::test]
    fn two_windows_isolate_selection_copy_clear_and_release_ownership(cx: &mut TestAppContext) {
        let first = cx.add_window(|_, cx| WindowOwnedSelectionView {
            selection: TextSelectionHandle::new("first", cx),
        });
        let second = cx.add_window(|_, cx| WindowOwnedSelectionView {
            selection: TextSelectionHandle::new("second", cx),
        });
        let first_selection = cx.update(|cx| first.read(cx).unwrap().selection.clone());
        let second_selection = cx.update(|cx| second.read(cx).unwrap().selection.clone());

        let first_state = cx
            .update_window(*first, |_, window, cx| {
                let _ = window.draw(cx);
                first_selection.set_local_selection(true, cx);
                assert_eq!(TextSelection::selected_text(window, cx), "first");
                WindowSelectionState::existing(window, cx)
                    .unwrap()
                    .downgrade()
            })
            .unwrap();
        cx.update_window(*second, |_, window, cx| {
            let _ = window.draw(cx);
            second_selection.set_local_selection(true, cx);
            assert_eq!(TextSelection::selected_text(window, cx), "second");
        })
        .unwrap();

        cx.update_window(*first, |_, window, cx| {
            TextSelection::clear(window, cx);
            assert_eq!(TextSelection::selected_text(window, cx), "");
        })
        .unwrap();
        cx.update_window(*second, |_, window, cx| {
            assert_eq!(TextSelection::selected_text(window, cx), "second");
        })
        .unwrap();

        cx.update_window(*first, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();

        assert!(first_state.upgrade().is_none());
        cx.update_window(*second, |_, window, cx| {
            assert_eq!(TextSelection::selected_text(window, cx), "second");
        })
        .unwrap();
        cx.update(|cx| {
            assert_eq!(cx.global::<SelectionStateRegistry>().0.len(), 1);
        });
    }

    #[gpui::test]
    fn copy_callback_can_reenter_window_and_handle_selection(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| SelectionElementOnlyView);
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            let state = WindowSelectionState::existing(window, cx).unwrap();
            let selection = TextSelectionHandle::new("fallback", cx);
            let state_for_copy = state.clone();
            let selection_for_copy = selection.clone();
            selection.copy_with(
                move |cx: &mut App| {
                    state_for_copy.update(cx, |state, _| {
                        assert!(state.snapshot().is_some());
                    });
                    assert!(selection_for_copy.snapshot(cx).is_some());
                    selection_for_copy.set_fallback_copy_text("reentered", cx);
                    "reentrant copy".to_string()
                },
                cx,
            );
            state.update(cx, |state, cx| {
                FakeParticipant {
                    selection: selection.clone(),
                }
                .register(state, 0., TextSelectionScopeId::default(), 0, cx);
                state.begin(point(px(1.), px(1.)), false, cx);
                state.update(point(px(8.), px(1.)), cx);
                state.end(cx);
            });

            assert_eq!(TextSelection::selected_text(window, cx), "reentrant copy");
        });
    }

    #[gpui::test]
    fn cross_participant_selection_excludes_participants_outside_its_document_interval(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let first = FakeParticipant::new("first", cx);
            let second = FakeParticipant::new("second", cx);
            let third = FakeParticipant::new("third", cx);
            first.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            second.register(
                &mut selection_state,
                20.,
                TextSelectionScopeId::default(),
                1,
                cx,
            );
            third.register(
                &mut selection_state,
                40.,
                TextSelectionScopeId::default(),
                2,
                cx,
            );

            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(1.), px(25.)), cx);
            selection_state.end(cx);

            assert_eq!(selection_state.selected_text(cx), "first\nsecond");
            assert!(third.selection.snapshot(cx).is_none());
        });
    }

    #[gpui::test]
    fn changing_scope_clears_the_previous_scope_selection(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let base = FakeParticipant::new("base", cx);
            let modal = FakeParticipant::new("modal", cx);
            base.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            modal.register(
                &mut selection_state,
                20.,
                TextSelectionScopeId::from_raw(1),
                1,
                cx,
            );

            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(8.), px(1.)), cx);
            selection_state.end(cx);
            selection_state.set_active_scope(TextSelectionScopeId::from_raw(1), cx);

            assert!(!selection_state.has_selection(cx));
            assert!(base.selection.snapshot(cx).is_none());
        });
    }

    #[gpui::test]
    fn blank_only_drag_never_publishes_or_copies_selection(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let participant = FakeParticipant::new("participant", cx);
            participant.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );

            selection_state.begin(point(px(200.), px(1.)), false, cx);
            selection_state.update(point(px(200.), px(8.)), cx);
            selection_state.end(cx);

            assert!(!selection_state.has_selection(cx));
            assert_eq!(selection_state.selected_text(cx), "");
            assert!(participant.selection.snapshot(cx).is_none());
        });
    }

    #[gpui::test]
    fn stale_live_participants_are_removed_when_the_next_frame_begins(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let participant = FakeParticipant::new("stale", cx);
            participant.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(8.), px(1.)), cx);
            selection_state.end(cx);

            selection_state.finish_frame(cx);
            selection_state.finish_frame(cx);
            assert_eq!(selection_state.selected_text(cx), "");
            assert!(participant.selection.snapshot(cx).is_none());
        });
    }

    #[gpui::test]
    fn clear_stops_anchor_auto_scroll_before_discarding_the_anchor(cx: &mut TestAppContext) {
        let commands = Rc::new(RefCell::new(Vec::new()));
        let observed = commands.clone();
        let (mut selection_state, participant) = cx.update(|cx| {
            let selection_state = WindowSelectionState::default();
            let participant = FakeParticipant::new("scroll", cx);
            participant
                .selection
                .subscribe(
                    move |event, _| {
                        if let TextSelectionEvent::AutoScroll(delta) = event {
                            observed.borrow_mut().push(*delta);
                        }
                    },
                    cx,
                )
                .detach();
            (selection_state, participant)
        });
        cx.run_until_parked();
        cx.update(|cx| {
            participant.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );

            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(1.), px(25.)), cx);
            selection_state.clear(cx);
        });
        cx.run_until_parked();
        assert!(commands.borrow().iter().any(Option::is_some));
        assert_eq!(commands.borrow().last(), Some(&None));
    }

    #[gpui::test]
    fn drag_auto_scroll_stops_when_the_content_mask_collapses(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| WindowSelectionView {
            selection: TextSelectionHandle::new("unused", cx),
        });
        window
            .update(cx, |_, window, cx| {
                let state = cx.new(|_| WindowSelectionState::default());
                let participant = FakeParticipant::new("participant", cx);
                state.update(cx, |state, cx| {
                    participant.register(state, 0., TextSelectionScopeId::default(), 0, cx);
                    state.begin(point(px(1.), px(1.)), false, cx);
                });
                // The scrollable ancestor got clipped away mid-drag, so the
                // refreshed registration carries a collapsed content mask.
                let collapsed = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(0.)));
                state.update(cx, |state, cx| {
                    state.register_participant(
                        participant.selection.clone(),
                        TextSelectionRegistration::new(
                            Hitbox {
                                id: HitboxId::placeholder(),
                                bounds: collapsed,
                                content_mask: ContentMask { bounds: collapsed },
                                behavior: HitboxBehavior::Normal,
                            },
                            collapsed,
                        )
                        .with_text_bounds(vec![collapsed]),
                        cx,
                    );
                    state.update_in_window(point(px(1.), px(50.)), window, cx);
                    assert!(!state.auto_scroll.is_active());
                    assert!(state.auto_scroll.last_drag_position.is_none());
                });
            })
            .unwrap();
    }

    #[gpui::test]
    fn pointer_moves_after_a_click_do_not_auto_scroll(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| WindowSelectionView {
            selection: TextSelectionHandle::new("unused", cx),
        });
        window
            .update(cx, |_, window, cx| {
                let state = cx.new(|_| WindowSelectionState::default());
                let participant = FakeParticipant::new("participant", cx);
                state.update(cx, |state, cx| {
                    participant.register(state, 0., TextSelectionScopeId::default(), 0, cx);
                    // A click on text keeps its anchor so shift-click can extend it.
                    state.begin(point(px(1.), px(1.)), false, cx);
                    state.end(cx);
                    assert!(state.anchor.is_some());

                    state.update_in_window(point(px(1.), px(50.)), window, cx);
                    assert!(!state.auto_scroll.is_active());
                });
            })
            .unwrap();
    }

    #[gpui::test]
    fn proxy_endpoints_break_equal_position_ties_by_document_order(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let later = FakeParticipant::new("later", cx);
            let earlier = FakeParticipant::new("earlier", cx);
            later.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                2,
                cx,
            );
            earlier.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                1,
                cx,
            );

            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(200.), px(25.)), cx);
            let endpoint = selection_state.snapshot().unwrap().cursor();

            assert_eq!(endpoint.entity_id(), Some(earlier.selection.entity_id()));
        });
    }

    #[gpui::test]
    fn equal_area_hovered_participants_break_ties_by_document_order(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for _ in 0..64 {
                let mut selection_state = WindowSelectionState::default();
                let later = FakeParticipant::new("later", cx);
                let earliest = FakeParticipant::new("earliest", cx);
                let middle = FakeParticipant::new("middle", cx);
                later.register(
                    &mut selection_state,
                    0.,
                    TextSelectionScopeId::default(),
                    30,
                    cx,
                );
                earliest.register(
                    &mut selection_state,
                    0.,
                    TextSelectionScopeId::default(),
                    10,
                    cx,
                );
                middle.register(
                    &mut selection_state,
                    0.,
                    TextSelectionScopeId::default(),
                    20,
                    cx,
                );

                selection_state.begin(point(px(1.), px(1.)), false, cx);
                selection_state.update(point(px(8.), px(1.)), cx);

                assert_eq!(
                    selection_state.snapshot().unwrap().anchor().entity_id(),
                    Some(earliest.selection.entity_id())
                );
            }
        });
    }

    #[gpui::test]
    fn text_selection_namespace_is_a_safe_no_op_until_the_element_is_rendered(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, cx| WindowSelectionView {
            selection: TextSelectionHandle::new("not enabled", cx),
        });
        cx.update(|window, cx| {
            assert!(!TextSelection::has_selection(window, cx));
            assert_eq!(TextSelection::selected_text(window, cx), "");
            TextSelection::clear(window, cx);
            TextSelection::end(window, cx);
            assert!(!TextSelection::has_selection(window, cx));
        });
    }

    #[gpui::test]
    fn unit_selection_element_supports_scope_and_registration_on_the_first_frame(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = cx.add_window_view(|_, cx| FirstFrameScopedSelectionView {
            selection: TextSelectionHandle::new("first frame", cx),
        });
        let selection = cx.update(|_, cx| view.read(cx).selection.clone());

        cx.update(|window, cx| {
            let _ = window.draw(cx);
            let state = WindowSelectionState::existing(window, cx).unwrap();
            assert_eq!(
                state.read(cx).active_scope,
                TextSelectionScopeId::from_raw(23)
            );
            assert!(
                state
                    .read(cx)
                    .participants
                    .contains_key(&selection.entity_id())
            );
        });
    }

    #[gpui::test]
    fn lazy_registration_does_not_enable_queries_without_the_element(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, cx| WindowSelectionView {
            selection: TextSelectionHandle::new("registered", cx),
        });
        cx.update(|window, cx| {
            let selection = TextSelectionHandle::new("registered", cx);
            selection.set_local_selection(true, cx);
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(20.)));
            let hitbox = Hitbox {
                id: HitboxId::placeholder(),
                bounds,
                content_mask: ContentMask { bounds },
                behavior: HitboxBehavior::Normal,
            };
            selection.register(
                TextSelectionRegistration::new(hitbox, bounds).with_text_bounds(vec![bounds]),
                window,
                cx,
            );
            assert_eq!(TextSelection::selected_text(window, cx), "");
            assert!(!TextSelection::has_selection(window, cx));
            TextSelection::clear(window, cx);
            assert_eq!(TextSelection::selected_text(window, cx), "");
        });
    }

    #[gpui::test]
    fn retained_selection_state_releases_and_does_not_resurrect_selection(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| ToggleSelectionElementView {
            enabled: true,
            selection: TextSelectionHandle::new("local", cx),
        });
        let selection = cx.update(|_, cx| view.read(cx).selection.clone());
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            selection.set_local_selection(true, cx);
            assert!(TextSelection::has_selection(window, cx));

            window.simulate_next_frame(cx);
            assert!(TextSelection::has_selection(window, cx));
            let _ = window.draw(cx);
            assert!(TextSelection::has_selection(window, cx));
        });
        view.update(cx, |view, cx| {
            view.enabled = false;
            cx.notify();
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(!TextSelection::has_selection(window, cx));
            assert_eq!(TextSelection::selected_text(window, cx), "");
            assert!(!selection.has_local_selection(cx));
            TextSelection::clear(window, cx);
        });

        view.update(cx, |view, cx| {
            view.enabled = true;
            cx.notify();
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            assert!(!TextSelection::has_selection(window, cx));
            assert_eq!(TextSelection::selected_text(window, cx), "");
        });
    }

    #[gpui::test]
    fn mounted_selection_element_does_not_keep_an_idle_frame_queue_alive(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| SelectionElementOnlyView);
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            assert_eq!(window.simulate_next_frame(cx), 0);
            assert_eq!(window.simulate_next_frame(cx), 0);
            assert!(live_text_selection_state(window, cx).is_some());
        });
    }

    #[gpui::test]
    fn selection_element_initializes_suppression_and_respects_bubble_suppression(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| SelectionElementOnlyView);
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        cx.simulate_mouse_down(
            point(px(1.), px(1.)),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(1.), px(1.)),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.update(|window, cx| {
            assert!(GlobalState::is_text_selection_suppressed(cx));
            assert!(!TextSelection::has_selection(window, cx));
        });
    }

    #[gpui::test]
    fn frame_sweep_keeps_a_participant_registered_before_the_selection_element_paints(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let mut selection_state = WindowSelectionState::default();
            let participant = FakeParticipant::new("painted first", cx);
            participant.register(
                &mut selection_state,
                0.,
                TextSelectionScopeId::default(),
                0,
                cx,
            );
            selection_state.begin(point(px(1.), px(1.)), false, cx);
            selection_state.update(point(px(8.), px(1.)), cx);
            selection_state.end(cx);

            selection_state.finish_frame(cx);

            assert_eq!(selection_state.selected_text(cx), "painted first");
            assert!(participant.selection.snapshot(cx).is_some());
        });
    }

    #[gpui::test]
    fn two_selection_elements_schedule_only_one_post_frame_sweep(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| DoubleSelectionElementView {
            selection: TextSelectionHandle::new("once", cx),
        });
        cx.update(|window, cx| {
            let selection_state = WindowSelectionState::ensure(window, cx);
            let selection = view.read(cx).selection.clone();
            selection_state.update(cx, |selection_state, cx| {
                FakeParticipant { selection }.register(
                    selection_state,
                    0.,
                    TextSelectionScopeId::default(),
                    0,
                    cx,
                );
                selection_state.begin(point(px(1.), px(1.)), false, cx);
                selection_state.update(point(px(8.), px(1.)), cx);
                selection_state.end(cx);
            });

            let _ = window.draw(cx);
            window.simulate_next_frame(cx);

            let items = selection_state.read(cx).copy_items(cx);
            assert_eq!(resolve_copy_items(items, cx), "once");
        });
    }

    #[gpui::test]
    fn duplicate_selection_elements_gate_real_pointer_gestures_and_reentrant_clear(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = cx.add_window_view(|_, cx| DoubleSelectionElementView {
            selection: TextSelectionHandle::new("once", cx),
        });
        let clear_count = Rc::new(Cell::new(0));
        cx.update(|window, cx| {
            let state = WindowSelectionState::ensure(window, cx);
            let state_for_clear = state.clone();
            let count = clear_count.clone();
            let selection = view.read(cx).selection.clone();
            selection
                .subscribe(
                    move |event, cx| {
                        if matches!(event, TextSelectionEvent::Cleared) {
                            count.set(count.get() + 1);
                            let _ = state_for_clear.read(cx).snapshot();
                        }
                    },
                    cx,
                )
                .detach();
            let _ = window.draw(cx);
        });

        cx.simulate_mouse_down(
            point(px(10.), px(10.)),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(10.), px(10.)),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.simulate_mouse_down(
            point(px(70.), px(10.)),
            MouseButton::Left,
            gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        cx.simulate_mouse_up(
            point(px(70.), px(10.)),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.update(|window, cx| assert!(TextSelection::has_selection(window, cx)));

        cx.simulate_mouse_down(
            point(px(15.), px(10.)),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.simulate_mouse_move(
            point(px(85.), px(10.)),
            Some(MouseButton::Left),
            gpui::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(85.), px(10.)),
            MouseButton::Left,
            gpui::Modifiers::default(),
        );
        cx.update(|window, cx| assert!(TextSelection::has_selection(window, cx)));
        assert_eq!(clear_count.get(), 3);
    }

    #[gpui::test]
    fn selection_layer_handles_real_double_and_triple_click_events(cx: &mut TestAppContext) {
        let (text, layout) = laid_out_runs(&["alpha beta"], cx).pop().unwrap();
        let (view, cx) = cx.add_window_view(|_, cx| DoubleSelectionElementView {
            selection: TextSelectionHandle::new("", cx),
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            let selection = view.read(cx).selection.clone();
            selection.resolve_content_key_with(|_, _| Some(TextSelectionContentKey::new(17)), cx);
            selection.update_runs(&[text_run(0, text.clone(), layout.clone())], cx);
        });

        let position = layout.position_for_index(7).unwrap();
        cx.simulate_event(MouseDownEvent {
            position,
            modifiers: gpui::Modifiers::default(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            modifiers: gpui::Modifiers::default(),
            button: MouseButton::Left,
            click_count: 2,
        });
        cx.update(|window, cx| {
            let selection = view.read(cx).selection.clone();
            selection.update_runs(&[text_run(0, text.clone(), layout.clone())], cx);
            assert_eq!(TextSelection::selected_text(window, cx), "beta");
            let snapshot = selection.snapshot(cx).unwrap();
            assert_eq!(
                snapshot.anchor().content_key(),
                Some(TextSelectionContentKey::new(17))
            );
            assert_eq!(
                snapshot.cursor().content_key(),
                Some(TextSelectionContentKey::new(17))
            );
        });

        cx.simulate_event(MouseDownEvent {
            position,
            modifiers: gpui::Modifiers::default(),
            button: MouseButton::Left,
            click_count: 3,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            modifiers: gpui::Modifiers::default(),
            button: MouseButton::Left,
            click_count: 3,
        });
        cx.update(|window, cx| {
            let selection = view.read(cx).selection.clone();
            selection.update_runs(&[text_run(0, text, layout)], cx);
            assert_eq!(TextSelection::selected_text(window, cx), "alpha beta");
        });
    }

    #[gpui::test]
    fn a_drag_that_drops_on_an_ancestor_does_not_leave_the_selection_following_the_pointer(
        cx: &mut TestAppContext,
    ) {
        let drops = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, cx| SplitterView {
            selection: TextSelectionHandle::new("text", cx),
            drops: drops.clone(),
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let modifiers = gpui::Modifiers::default();
        let handle = point(px(95.), px(10.));

        cx.simulate_mouse_down(handle, MouseButton::Left, modifiers);
        cx.simulate_mouse_move(point(px(60.), px(10.)), Some(MouseButton::Left), modifiers);
        cx.simulate_mouse_move(point(px(40.), px(10.)), Some(MouseButton::Left), modifiers);
        // The ancestor's drop takes the release.
        cx.simulate_mouse_up(point(px(40.), px(10.)), MouseButton::Left, modifiers);
        assert_eq!(drops.get(), 1);
        cx.simulate_mouse_move(point(px(150.), px(10.)), None, modifiers);
        cx.simulate_mouse_move(point(px(180.), px(10.)), None, modifiers);

        cx.update(|window, cx| assert!(!TextSelection::has_selection(window, cx)));
    }

    /// Texts one under the other, some of them shown.
    struct Column {
        texts: usize,
        /// The top of the column, as when it is scrolled.
        top: Pixels,
        document: Option<u64>,
    }

    const LINE: Pixels = px(10.);

    impl Render for Column {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(TextSelectionLayer)
                .children((0..self.texts).map(|n| {
                    let text = crate::SelectableText::new(("text", n), format!("text {n}"))
                        .document_order(n as u64);
                    let text = match self.document {
                        Some(document) => text.document_position(document, n as u64),
                        None => text,
                    };
                    div()
                        .absolute()
                        .top(self.top + LINE * n as f32)
                        .w(px(100.))
                        .h(LINE)
                        .text_size(px(8.))
                        .line_height(LINE)
                        .child(text)
                }))
        }
    }

    /// Draws `texts` texts, does `change` to them, and returns how many
    /// participants the next frame looks at.
    fn visits_of_a_frame(
        texts: usize,
        selects: bool,
        document: Option<u64>,
        change: impl FnOnce(&mut Column),
        cx: &mut TestAppContext,
    ) -> usize {
        let (view, cx) = cx.add_window_view(|_, _| Column {
            texts,
            top: px(0.),
            document,
        });
        cx.simulate_resize(size(px(200.), LINE * texts as f32 + px(50.)));
        cx.run_until_parked();
        let state = cx.update(|window, cx| WindowSelectionState::ensure(window, cx));
        if selects {
            cx.simulate_mouse_down(point(px(2.), px(5.)), MouseButton::Left, Default::default());
            let end = point(px(90.), LINE * (texts as f32 - 0.5));
            cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
            cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
            let selected = cx.update(TextSelection::selected_text);
            assert_eq!(selected.lines().count(), texts, "{selected:?}");
        }
        cx.run_until_parked();
        state.read_with(cx, |state, _| state.visits.set(0));
        view.update(cx, |view, cx| {
            change(view);
            cx.notify();
        });
        cx.run_until_parked();
        state.read_with(cx, |state, _| state.visits.get())
    }

    #[gpui::test]
    fn a_frame_costs_the_same_for_each_text(cx: &mut TestAppContext) {
        type Change = fn(&mut Column);
        let changes: [(&str, Change); 4] = [
            ("nothing", |_| {}),
            ("scrolled", |column| column.top = px(-30.)),
            ("grown", |column| column.texts *= 2),
            ("gone", |column| column.texts = 1),
        ];
        for (name, change) in changes {
            for selects in [false, true] {
                for document in [None, Some(1)] {
                    let [few, many] = [50, 200]
                        .map(|texts| visits_of_a_frame(texts, selects, document, change, cx));
                    assert!(few > 0);
                    assert!(
                        many <= few * 5,
                        "{name}, selected {selects}, {document:?}: {few} for 50 texts and {many} \
                         for 200"
                    );
                    assert!(many <= 200 * 40, "{name}, selected {selects}: {many}");
                }
            }
        }
    }

    /// A text that paints reads where the selection is in this frame, also
    /// when it moved with a text registered after it.
    #[gpui::test]
    fn a_text_reads_the_selection_of_its_own_frame(cx: &mut TestAppContext) {
        struct Moving {
            handles: [TextSelectionHandle; 2],
            /// How far the second text, which holds an end, has moved.
            by: Pixels,
            seen: Rc<Cell<Option<TextSelectionSnapshot>>>,
        }
        impl Render for Moving {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let place = |n: usize, top: Pixels| {
                    let handle = self.handles[n].clone();
                    let seen = self.seen.clone();
                    div().absolute().top(top).w(px(100.)).h(px(20.)).child(
                        gpui::canvas(
                            move |bounds, window, cx| {
                                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                                let registration = TextSelectionRegistration::new(hitbox, bounds)
                                    .with_document_order(n as u64)
                                    .with_text_bounds(vec![bounds]);
                                handle.register(registration, window, cx);
                                handle
                            },
                            move |_, handle, _, cx| {
                                if n == 0 {
                                    seen.set(handle.snapshot(cx));
                                }
                            },
                        )
                        .size_full(),
                    )
                };
                div()
                    .size_full()
                    .child(TextSelectionLayer)
                    .child(place(0, px(0.)))
                    .child(place(1, px(30.) + self.by))
            }
        }
        let seen = Rc::new(Cell::new(None));
        let (view, cx) = cx.add_window_view(|_, cx| Moving {
            handles: [0, 1].map(|_| TextSelectionHandle::new("", cx)),
            by: px(0.),
            seen: seen.clone(),
        });
        cx.run_until_parked();
        cx.simulate_mouse_down(point(px(5.), px(5.)), MouseButton::Left, Default::default());
        let end = point(px(50.), px(40.));
        cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let cursor = |snapshot: Option<TextSelectionSnapshot>| {
            snapshot.unwrap().window_points().unwrap().cursor()
        };
        assert_eq!(cursor(seen.get()), end);
        view.update(cx, |view, cx| {
            view.by = px(25.);
            cx.notify();
        });
        seen.set(None);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let moved = point(px(50.), px(65.));
        assert_eq!(cursor(seen.get()), moved);
        // The frame published the same to both.
        cx.run_until_parked();
        for handle in view.read_with(cx, |view, _| view.handles.clone()) {
            assert_eq!(
                cursor(handle.0.read_with(cx, |state, _| state.snapshot)),
                moved
            );
        }
    }
}
