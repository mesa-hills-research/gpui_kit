use std::{cell::Cell, ops::Range, rc::Rc, time::Duration};

use gpui::{
    AccessibleAction, AnyElement, App, Axis, ClickEvent, Context, ElementId, Entity, FocusHandle,
    Focusable, FollowMode, Hsla, InteractiveElement as _, IntoElement, KeyBinding, ListAlignment,
    ListOffset, ListState, ParentElement as _, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, accesskit::ActionData,
    canvas, div, linear_color_stop, linear_gradient, list, prelude::FluentBuilder as _, px, rems,
};
use gpui_base::{
    TestSupportExt as _,
    motion::{Transition, transition},
};

use crate::{ActiveTheme as _, Disableable as _, IconName, StyledExt as _, button::Button};
use crate::{
    actions::{SelectDown, SelectFirst, SelectLast, SelectPageDown, SelectPageUp, SelectUp},
    button::ButtonVariants as _,
    scroll::{ScrollableElement as _, ScrollableMask},
    styled::{focus_ring_inside, is_focus_visible},
};

mod news;

use news::News;

const LIST_OVERDRAW: gpui::Pixels = px(400.);
const JUMP_BUTTON_TRANSITION: Duration = Duration::from_millis(200);
const BOTTOM_FADE_TRANSITION: Duration = Duration::from_millis(200);
/// How far an arrow key scrolls.
const LINE: Pixels = px(40.);
/// The share of the view that a page key scrolls by. The rest stays in sight.
const PAGE: f32 = 0.875;

const CONTEXT: &str = "MessageScroller";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("pageup", SelectPageUp, Some(CONTEXT)),
        KeyBinding::new("pagedown", SelectPageDown, Some(CONTEXT)),
        KeyBinding::new("shift-space", SelectPageUp, Some(CONTEXT)),
        KeyBinding::new("space", SelectPageDown, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
    ]);
}

/// Returns the text of the row at an index.
type ItemText = Rc<dyn Fn(usize, &App) -> SharedString>;

/// What identifies each row while others come and go before it.
#[derive(Default)]
struct RowIds {
    ids: Rc<Vec<u64>>,
    next: u64,
}

impl RowIds {
    /// Replaces the rows in `range` with `count` others. The first of them keep the IDs, so a row that's
    /// replaced by its newer self stays the same one.
    fn splice(&mut self, range: Range<usize>, count: usize) {
        let kept = range.len().min(count);
        let new = self.next..self.next + (count - kept) as u64;
        self.next = new.end;
        Rc::make_mut(&mut self.ids).splice(range.start + kept..range.end, new);
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.ids.iter().rposition(|other| *other == id)
    }
}

/// Which way a key goes.
#[derive(Clone, Copy)]
enum Step {
    Line(i8),
    Page(i8),
    First,
    Last,
}

/// The entity-owned scrolling state for a [`MessageScroller`].
///
/// The state owns GPUI's virtual-list bookkeeping, the focus, and what a screen
/// reader is told. Message data remains with the caller and is read by the row
/// renderer passed to [`MessageScroller::new`].
pub struct MessageScrollerState {
    list_state: ListState,
    focus_handle: FocusHandle,
    rows: RowIds,
    /// Whether a screen reader runs.
    has_reader: bool,
    /// The row that the screen reader reads.
    read_row: Option<u64>,
    /// The text that this row had when the reader got to it, if more was still coming in. A reader would say
    /// the name of the row again with every word.
    read_text: Option<SharedString>,
    news: News,
}

impl Focusable for MessageScrollerState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MessageScrollerState {
    /// Create a state for `item_count` rows and enable tail following.
    ///
    /// The constructor receives the entity context so the list's scroll
    /// handler can safely defer its entity update until GPUI has released the
    /// list's internal borrow.
    pub fn new(item_count: usize, cx: &mut Context<Self>) -> Self {
        let list_state = ListState::new(item_count, ListAlignment::Top, LIST_OVERDRAW);
        list_state.set_follow_mode(FollowMode::Tail);

        let weak_state = cx.weak_entity();
        list_state.set_scroll_handler(move |_, _, cx| {
            let weak_state = weak_state.clone();

            cx.defer(move |cx| {
                let _ = weak_state.update(cx, |_, cx| cx.notify());
            });
        });

        let mut rows = RowIds::default();
        rows.splice(0..0, item_count);
        Self {
            list_state,
            focus_handle: cx.focus_handle(),
            rows,
            has_reader: false,
            read_row: None,
            read_text: None,
            news: News::default(),
        }
    }

    /// Return the current number of rows known by the virtual list.
    pub fn item_count(&self) -> usize {
        self.list_state.item_count()
    }

    /// Return whether the user has scrolled away from the latest content.
    pub fn is_scrolled_up(&self) -> bool {
        self.list_state.max_offset_for_scrollbar().y > px(0.)
            && !self.list_state.is_following_tail()
            && !self.list_state.is_scrolled_to_end().unwrap_or(false)
    }

    /// Return whether the list is actively following its tail.
    pub fn is_following_tail(&self) -> bool {
        self.list_state.is_following_tail()
    }

    /// Reset the list to `item_count` rows, such as those of another conversation.
    pub fn reset(&mut self, item_count: usize, cx: &mut Context<Self>) {
        self.rows.splice(0..self.rows.ids.len(), item_count);
        self.news.clear();
        self.read_row = None;
        self.list_state.reset(item_count);
        self.list_state.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    /// Replace `old_range` with `count` new rows.
    ///
    /// Returns `false` when the range is outside the current list and leaves
    /// the state unchanged.
    pub fn splice(
        &mut self,
        old_range: Range<usize>,
        count: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.valid_range(&old_range) {
            return false;
        }

        let is_at_end = old_range.end == self.rows.ids.len();
        let first_new = old_range.start + old_range.len().min(count);
        self.rows.splice(old_range.clone(), count);
        if is_at_end {
            self.news.expect(&self.rows.ids[first_new..]);
        }

        let neighbor = old_range.start.checked_sub(1);
        self.list_state.splice(old_range, count);

        // The default row wrapper pads every row except the last, so a row
        // whose "last" status may have flipped carries a stale measured
        // height. Remeasure the new last row and the survivor next to the
        // splice.
        if let Some(last) = self.list_state.item_count().checked_sub(1) {
            self.list_state.remeasure_items(last..last + 1);
            if let Some(neighbor) = neighbor.filter(|neighbor| *neighbor != last) {
                self.list_state.remeasure_items(neighbor..neighbor + 1);
            }
        }

        cx.notify();
        true
    }

    /// Append `count` rows to the end of the list.
    pub fn append(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        let item_count = self.list_state.item_count();
        self.splice(item_count..item_count, count, cx)
    }

    /// Prepend `count` rows while preserving the current scroll anchor.
    pub fn prepend(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        self.splice(0..0, count, cx)
    }

    /// Mark all rows for remeasurement while preserving a proportional anchor.
    pub fn remeasure(&mut self, cx: &mut Context<Self>) {
        self.list_state.remeasure();
        cx.notify();
    }

    /// Mark rows in `range` for remeasurement while preserving an item anchor.
    ///
    /// Returns `false` when the range is outside the current list.
    pub fn remeasure_items(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> bool {
        if !self.valid_range(&range) {
            return false;
        }

        self.list_state.remeasure_items(range);
        cx.notify();
        true
    }

    /// Scroll to the row at `index`, if it exists.
    pub fn scroll_to_item(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if index >= self.list_state.item_count() {
            return false;
        }

        self.list_state.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(0.),
        });
        cx.notify();
        true
    }

    /// Resume tail following and scroll to the latest row.
    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.list_state.set_follow_mode(FollowMode::Tail);
        self.list_state.scroll_to_end();
        cx.notify();
    }

    /// Scroll by `distance`, down when it's positive.
    ///
    /// Scrolling up stops following the tail, as the scroll wheel does, and
    /// reaching the end again resumes it. Page Up and Page Down can scroll by
    /// a share of [`Self::viewport_height`].
    pub fn scroll_by(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        if distance == px(0.) {
            return;
        }
        self.list_state.scroll_by(distance);
        cx.notify();
    }

    /// The row at the top of the viewport, and how far into that row the
    /// viewport starts.
    ///
    /// Keep it to restore the reader's place later with
    /// [`Self::scroll_to_offset`].
    pub fn logical_scroll_top(&self) -> ListOffset {
        self.list_state.logical_scroll_top()
    }

    /// Scroll so that `offset` is at the top of the viewport. An offset past
    /// the last row scrolls to the end.
    pub fn scroll_to_offset(&mut self, offset: ListOffset, cx: &mut Context<Self>) {
        self.list_state.scroll_to(offset);
        cx.notify();
    }

    /// The height of the viewport as last laid out, or zero before the
    /// scroller is first drawn.
    pub fn viewport_height(&self) -> Pixels {
        self.list_state.viewport_bounds().size.height
    }

    fn valid_range(&self, range: &Range<usize>) -> bool {
        range.start <= range.end && range.end <= self.list_state.item_count()
    }

    /// Goes one step for a key. A person who sees the messages scrolls, and a screen reader goes from message
    /// to message, because it reads a whole one and can't tell what a scroll brought into view.
    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.has_reader {
            return self.read(step, cx);
        }
        match step {
            Step::Line(by) => self.scroll_by(LINE * f32::from(by), cx),
            Step::Page(by) => self.scroll_by(self.viewport_height() * PAGE * f32::from(by), cx),
            Step::First => {
                self.scroll_to_item(0, cx);
            }
            Step::Last => self.scroll_to_end(cx),
        }
    }

    /// Keeps up with a screen reader as the rows are drawn.
    fn follow_reader(&mut self, text: Option<ItemText>, is_focused: bool, cx: &mut Context<Self>) {
        self.follow_news(text, cx);
        // Once it's in the conversation, new messages don't take it along.
        if self.has_reader
            && is_focused
            && self.read_row.is_none()
            && let Some(index) = self.read_index()
        {
            let id = self.rows.ids[index];
            self.read_row = Some(id);
            self.read_text = self.news.unfinished_text(id);
        }
    }

    /// The row that a screen reader is on.
    fn read_index(&self) -> Option<usize> {
        let last = self.rows.ids.len().checked_sub(1)?;
        let index = self.read_row.and_then(|id| self.rows.index_of(id));
        Some(index.unwrap_or_else(|| {
            if self.is_following_tail() {
                last
            } else {
                self.logical_scroll_top().item_ix.min(last)
            }
        }))
    }

    fn read(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(index) = self.read_index() else {
            return;
        };
        let last = self.rows.ids.len() - 1;
        let index = match step {
            Step::Line(by) => index.saturating_add_signed(by.into()),
            // Ten messages, whatever their height.
            Step::Page(by) => index.saturating_add_signed(isize::from(by) * 10),
            Step::First => 0,
            Step::Last => last,
        }
        .min(last);
        self.go_to_row(self.rows.ids[index], cx);
    }

    /// Goes to the row with this ID.
    fn go_to_row(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(index) = self.rows.index_of(id) {
            self.read_row = Some(id);
            self.read_text = self.news.unfinished_text(id);
            self.reveal(index, cx);
        }
    }

    /// Scrolls just enough to show the row at `index`, or its beginning if it's taller than the view.
    fn reveal(&mut self, index: usize, cx: &mut Context<Self>) {
        let view = self.list_state.viewport_bounds();
        let row = self.list_state.bounds_for_item(index);
        let fits = row.is_some_and(|row| row.size.height <= view.size.height);
        if index + 1 == self.rows.ids.len() && fits {
            self.scroll_to_end(cx);
            return;
        }
        // Messages that come in don't take the row away.
        self.list_state.pause_following_tail();
        match row {
            Some(row) if fits && row.top() >= view.top() => {
                self.list_state.scroll_to_reveal_item(index);
            }
            _ => self.list_state.scroll_to(ListOffset {
                item_ix: index,
                offset_in_item: px(0.),
            }),
        }
        cx.notify();
    }
}

/// A virtualized message list with optional scrollbar and jump-to-latest UI.
#[derive(IntoElement)]
pub struct MessageScroller {
    id: ElementId,
    state: Entity<MessageScrollerState>,
    renderer: Box<dyn FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static>,
    style: StyleRefinement,
    content_style: StyleRefinement,
    list_style: StyleRefinement,
    row_style: StyleRefinement,
    jump_button_style: StyleRefinement,
    jump_button_renderer: Option<Box<dyn FnOnce(Button) -> Button>>,
    jump_button_transition: Duration,
    bottom_fade: Option<Hsla>,
    scrollbar: bool,
    jump_button: bool,
    jump_button_label: SharedString,
    tab_stop: bool,
    accessibility_label: Option<SharedString>,
    item_text: Option<ItemText>,
}

impl MessageScroller {
    /// Create a message scroller with a renderer for each row.
    pub fn new<E>(
        id: impl Into<ElementId>,
        state: Entity<MessageScrollerState>,
        renderer: impl FnMut(usize, &mut Window, &mut App) -> E + 'static,
    ) -> Self
    where
        E: IntoElement,
    {
        let mut renderer = renderer;
        Self {
            id: id.into(),
            state,
            renderer: Box::new(move |index, window, cx| {
                renderer(index, window, cx).into_any_element()
            }),
            style: StyleRefinement::default(),
            content_style: StyleRefinement::default(),
            list_style: StyleRefinement::default(),
            row_style: StyleRefinement::default(),
            jump_button_style: StyleRefinement::default(),
            jump_button_renderer: None,
            jump_button_transition: JUMP_BUTTON_TRANSITION,
            bottom_fade: None,
            scrollbar: true,
            jump_button: true,
            jump_button_label: "Jump to latest".into(),
            tab_stop: true,
            accessibility_label: None,
            item_text: None,
        }
    }

    /// Set whether Tab reaches the messages. By default it does, and then the arrow keys, Page Up, Page Down,
    /// Space, Home, and End scroll.
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// Set what assistive technology calls the conversation.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Set the text of each row for screen readers, such as "Ada: Can you review this?".
    ///
    /// Only the rows near the view are drawn. With their text, a screen reader reads all of them one after
    /// another with the arrow keys, and says a new one once its text has stood still for a second. Text that's
    /// added to the last row later is said by itself. Rows that come with [`MessageScrollerState::reset`] or
    /// before others aren't new. The function is called only while a screen reader runs.
    pub fn item_text<T: Into<SharedString>>(
        mut self,
        text: impl Fn(usize, &App) -> T + 'static,
    ) -> Self {
        self.item_text = Some(Rc::new(move |index, cx| text(index, cx).into()));
        self
    }

    /// Enable or disable the virtual-list scrollbar.
    pub fn scrollbar(mut self, scrollbar: bool) -> Self {
        self.scrollbar = scrollbar;
        self
    }

    /// Enable or disable the built-in jump-to-latest button.
    pub fn jump_button(mut self, jump_button: bool) -> Self {
        self.jump_button = jump_button;
        self
    }

    /// Set the label used by the built-in jump-to-latest button.
    pub fn with_jump_button_label(mut self, label: impl Into<SharedString>) -> Self {
        self.jump_button_label = label.into();
        self
    }

    /// Refine the viewport that contains the list and scrollbar.
    pub fn with_content_style(mut self, style: StyleRefinement) -> Self {
        self.content_style = style;
        self
    }

    /// Refine the GPUI list element used to render rows.
    pub fn with_list_style(mut self, style: StyleRefinement) -> Self {
        self.list_style = style;
        self
    }

    /// Refine the full-width wrapper around every rendered row.
    pub fn with_row_style(mut self, style: StyleRefinement) -> Self {
        self.row_style = style;
        self
    }

    /// Refine the built-in jump-to-latest button after its defaults.
    pub fn with_jump_button_style(mut self, style: StyleRefinement) -> Self {
        self.jump_button_style = style;
        self
    }

    /// Customize the built-in jump button without replacing its scroll action.
    ///
    /// The callback receives a fully configured `Button`. You can change its
    /// variant, semantic size, icon, tooltip, or instance styling.
    pub fn with_jump_button_renderer(
        mut self,
        renderer: impl FnOnce(Button) -> Button + 'static,
    ) -> Self {
        self.jump_button_renderer = Some(Box::new(renderer));
        self
    }

    /// Set how long the built-in jump button takes to enter or leave.
    ///
    /// A zero duration disables its transition. Reduced-motion preferences
    /// always adopt the final state immediately.
    pub fn with_jump_button_transition(mut self, duration: Duration) -> Self {
        self.jump_button_transition = duration;
        self
    }

    /// Fade the transcript's bottom edge into `color`.
    ///
    /// Pass the color of the surface behind the scroller. While the reader is
    /// away from the bottom, the last partially visible row fades into that
    /// surface instead of being cut off mid-line. At the bottom nothing is
    /// clipped. The fade sits under the jump button and is off by default.
    pub fn with_bottom_fade(mut self, color: impl Into<Hsla>) -> Self {
        self.bottom_fade = Some(color.into());
        self
    }
}

impl Styled for MessageScroller {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MessageScroller {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let root_id = self.id.clone();
        let item_text = self.item_text;
        self.state.update(cx, |state, cx| {
            let is_focused = state.focus_handle.is_focused(window);
            state.follow_reader(item_text.clone(), is_focused, cx);
        });
        let state = self.state.read(cx);
        let list_state = state.list_state.clone();
        let scrolled_up = state.is_scrolled_up();
        let focus_handle = state.focus_handle.clone().tab_stop(self.tab_stop);
        let is_focused = focus_handle.is_focused(window);
        let shows_focus = is_focus_visible(&focus_handle, window, cx);
        let has_reader = state.has_reader;
        let read_index = state
            .read_index()
            .filter(|_| state.has_reader && is_focused);
        let read_text = state.read_text.clone();
        let news = state.news.nodes();
        let show_jump_button = self.jump_button && scrolled_up;
        let jump_button_visibility = if self.jump_button {
            transition(
                (root_id.clone(), "jump-button-visibility"),
                if show_jump_button { 1. } else { 0. },
                Transition::new(self.jump_button_transition),
                window,
                cx,
            )
        } else {
            0.
        };
        // At the live edge nothing is clipped below, so a visible fade would
        // suggest more content than there is.
        let bottom_fade_visibility = if self.bottom_fade.is_some() {
            transition(
                (root_id.clone(), "bottom-fade-visibility"),
                if scrolled_up { 1. } else { 0. },
                Transition::new(BOTTOM_FADE_TRANSITION),
                window,
                cx,
            )
        } else {
            0.
        };
        let tokens = cx.theme().semantic_tokens();
        let row_style = self.row_style;
        let jump_button_style = self.jump_button_style;
        let jump_button_renderer = self.jump_button_renderer;
        let mut renderer = self.renderer;

        // GPUI's `list` lays rows out at the full list width and offsets them
        // only by vertical padding, so the horizontal component of the list
        // style must be carried by every row wrapper instead.
        let mut list_style = self.list_style;
        let row_inset_left = list_style.padding.left.take();
        let row_inset_right = list_style.padding.right.take();

        // Read the count before rendering rows. The list borrows its state
        // mutably while rendering, so the row closure can't borrow it again.
        // The count stays fixed throughout the pass.
        let item_count = list_state.item_count();
        let row_ids = self.state.read(cx).rows.ids.clone();
        let row_state = self.state.clone();
        let list = list(list_state.clone(), move |index, window, cx| {
            let id = row_ids.get(index).copied().unwrap_or(u64::MAX);
            let read = |focuses: bool| {
                let state = row_state.clone();
                move |_: Option<&ActionData>, window: &mut Window, cx: &mut App| {
                    state.update(cx, |state, cx| {
                        if focuses {
                            state.focus_handle.focus(window, cx);
                        }
                        state.go_to_row(id, cx)
                    });
                }
            };
            let is_read = read_index == Some(index);
            let text = item_text
                .as_ref()
                .filter(|_| has_reader)
                .map(|text| match &read_text {
                    Some(text) if is_read => text.clone(),
                    _ => text(index, cx),
                });
            div()
                .id(id)
                .role(Role::Article)
                .aria_position_in_set(index + 1)
                .aria_size_of_set(item_count)
                .when_some(text, |this, text| this.aria_label(text))
                .when(has_reader, |this| {
                    // A screen reader with a cursor of its own takes the view along.
                    this.on_a11y_action(AccessibleAction::ScrollIntoView, read(false))
                        .on_a11y_action(AccessibleAction::Focus, read(true))
                })
                .when(is_read, |this| this.aria_active_descendant())
                .w_full()
                .min_w_0()
                .px_3()
                // Space only adjacent rows like a CSS gap. Bottom padding
                // provides the space after the last row.
                .when(index + 1 < item_count, |this| this.pb_8())
                .when_some(row_inset_left, |this, left| this.pl(left))
                .when_some(row_inset_right, |this, right| this.pr(right))
                .refine_style(&row_style)
                .child(renderer(index, window, cx))
                .into_any_element()
        })
        .size_full()
        .min_h_0()
        .py_2()
        .refine_style(&list_style);

        // GPUI builds the accessibility tree only while a screen reader runs.
        let tree_is_built = Rc::new(Cell::new(false));
        let on_step = |step: Step| {
            let state = self.state.clone();
            move |cx: &mut App| state.update(cx, |state, cx| state.step(step, cx))
        };
        let [up, down] = [-1, 1].map(|by| on_step(Step::Line(by)));
        let [page_up, page_down] = [-1, 1].map(|by| on_step(Step::Page(by)));
        let [first, last] = [Step::First, Step::Last].map(on_step);

        let viewport = div()
            .id((root_id.clone(), "viewport"))
            .test_support()
            .track_focus(&focus_handle)
            // A control inside a message has its own use for these keys.
            .when(is_focused, |this| {
                this.key_context(CONTEXT)
                    .on_action(move |_: &SelectUp, _, cx| up(cx))
                    .on_action(move |_: &SelectDown, _, cx| down(cx))
                    .on_action(move |_: &SelectPageUp, _, cx| page_up(cx))
                    .on_action(move |_: &SelectPageDown, _, cx| page_down(cx))
                    .on_action(move |_: &SelectFirst, _, cx| first(cx))
                    .on_action(move |_: &SelectLast, _, cx| last(cx))
            })
            // A log is a live region in ARIA, but not in AccessKit. New rows are said by `News`, because
            // the rows that a scroll draws aren't new.
            .role(Role::Log)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .a11y_synthetic_children({
                let tree_is_built = tree_is_built.clone();
                move |builder| {
                    tree_is_built.set(true);
                    news::push(news, builder);
                }
            })
            .size_full()
            .min_h_0()
            .min_w_0()
            .child(list)
            // The fade sits above the rows but below the scrollbar and the
            // jump button, so neither control is washed out by it.
            .when_some(
                self.bottom_fade.filter(|_| bottom_fade_visibility > 0.),
                |this, color| {
                    this.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(rems(3.))
                            .opacity(bottom_fade_visibility)
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(color.opacity(0.), 0.),
                                linear_color_stop(color, 1.),
                            )),
                    )
                },
            )
            .when(self.scrollbar, |this| this.vertical_scrollbar(&list_state))
            .child({
                let state = self.state.clone();
                canvas(
                    |_, _, _| (),
                    move |_, _, _, cx| {
                        let has_reader = tree_is_built.get();
                        if state.read(cx).has_reader != has_reader {
                            state.update(cx, |state, cx| {
                                state.has_reader = has_reader;
                                cx.notify();
                            });
                        }
                    },
                )
                .absolute()
                .size_0()
            })
            .refine_style(&self.content_style)
            .when(shows_focus, |this| focus_ring_inside(this, window, cx));

        div()
            .id(root_id.clone())
            .relative()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(viewport)
            // As in Table, consume wheel events with a dominant vertical
            // component while the list can scroll. Pass them to the ancestor
            // only at the edges.
            .child(ScrollableMask::new(Axis::Vertical, &list_state).id(root_id.clone()))
            .when(self.jump_button && jump_button_visibility > 0., |this| {
                let state = self.state.clone();

                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(rems(0.5 + jump_button_visibility * 0.5))
                        .flex()
                        .justify_center()
                        .opacity(jump_button_visibility)
                        .child(
                            // Leave width and height unset. `Button` already
                            // makes an icon-only button square. A custom
                            // renderer may need room for a label or a different
                            // semantic size.
                            Button::new((root_id, "jump-to-latest"))
                                .secondary()
                                .icon(IconName::ArrowDown)
                                .tooltip(self.jump_button_label)
                                .rounded(cx.theme().radius_full())
                                .border_1()
                                .border_color(tokens.colors.border)
                                .bg(tokens.colors.background)
                                .text_color(tokens.colors.foreground)
                                .refine_style(&jump_button_style)
                                .on_click(move |event, window, cx| {
                                    // The button goes away, and the keys go on in the messages.
                                    if let ClickEvent::Keyboard(_) = event {
                                        focus_handle.focus(window, cx);
                                    }
                                    state.update(cx, |state, cx| {
                                        state.scroll_to_end(cx);
                                        state.read_row = state.rows.ids.last().copied();
                                        state.read_text = None;
                                    });
                                })
                                .when_some(jump_button_renderer, |button, renderer| {
                                    renderer(button)
                                })
                                .when(!show_jump_button, |button| button.disabled(true)),
                        ),
                )
            })
            .refine_style(&self.style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sizable as _;
    use gpui::AppContext as _;

    #[gpui::test]
    fn test_message_scroller_state_builder(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|cx| MessageScrollerState::new(3, cx));

        cx.update(|cx| {
            assert_eq!(state.read(cx).item_count(), 3);
            assert!(!state.read(cx).is_scrolled_up());
            assert!(state.read(cx).is_following_tail());

            state.update(cx, |state, cx| {
                assert!(!state.scroll_to_item(3, cx));
                assert!(state.append(2, cx));
                assert_eq!(state.item_count(), 5);
                assert!(state.prepend(1, cx));
                assert_eq!(state.item_count(), 6);
                assert!(!state.splice(5..7, 0, cx));
                assert!(state.remeasure_items(0..6, cx));
                assert!(!state.remeasure_items(6..7, cx));
                assert!(state.scroll_to_item(2, cx));
                assert!(!state.is_scrolled_up());
                assert!(!state.is_following_tail());
                state.scroll_to_end(cx);
                assert!(state.is_following_tail());
                state.reset(2, cx);
                assert_eq!(state.item_count(), 2);
                assert!(state.is_following_tail());
            });
        });
    }

    #[gpui::test]
    fn test_message_scroller_builder(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|cx| MessageScrollerState::new(0, cx));
        let scroller = MessageScroller::new("message-scroller", state, |_, _, _| div())
            .scrollbar(false)
            .jump_button(false)
            .with_jump_button_label("Latest")
            .with_content_style(StyleRefinement::default())
            .with_list_style(StyleRefinement::default())
            .with_row_style(StyleRefinement::default())
            .with_jump_button_style(StyleRefinement::default())
            .with_jump_button_renderer(|button| button.large())
            .with_jump_button_transition(Duration::from_millis(300))
            .with_bottom_fade(gpui::white());

        assert!(!scroller.scrollbar);
        assert!(!scroller.jump_button);
        assert_eq!(scroller.jump_button_label, "Latest");
        assert!(scroller.jump_button_renderer.is_some());
        assert_eq!(scroller.jump_button_transition, Duration::from_millis(300));
        assert_eq!(scroller.bottom_fade, Some(gpui::white()));
    }

    #[test]
    fn a_row_keeps_its_id_while_others_come_and_go() {
        let mut rows = RowIds::default();
        rows.splice(0..0, 3);
        assert_eq!(*rows.ids, [0, 1, 2]);
        // Two more before the first one.
        rows.splice(0..0, 2);
        assert_eq!(*rows.ids, [3, 4, 0, 1, 2]);
        // The last one is replaced by its newer self, and another one comes after it.
        rows.splice(4..5, 2);
        assert_eq!(*rows.ids, [3, 4, 0, 1, 2, 5]);
        rows.splice(1..3, 0);
        assert_eq!(*rows.ids, [3, 1, 2, 5]);
        assert_eq!(rows.index_of(2), Some(2));
        assert_eq!(rows.index_of(4), None);
    }

    /// Twenty rows of 50px, spaced apart, in a 200px window.
    fn paged(
        cx: &mut gpui::TestAppContext,
    ) -> (Entity<MessageScrollerState>, &mut gpui::VisualTestContext) {
        struct Host(Entity<MessageScrollerState>);
        impl gpui::Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(
                    MessageScroller::new("paged", self.0.clone(), |ix, _, _| {
                        div().h(px(50.)).child(format!("Row {ix}"))
                    })
                    .size_full()
                    .scrollbar(false)
                    .jump_button(false),
                )
            }
        }

        cx.update(crate::init);
        let state = cx.new(|cx| MessageScrollerState::new(20, cx));
        let (_, cx) = cx.add_window_view({
            let state = state.clone();
            move |_, _| Host(state)
        });
        cx.simulate_resize(gpui::size(px(300.), px(200.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (state, cx)
    }

    fn top(
        state: &Entity<MessageScrollerState>,
        cx: &mut gpui::VisualTestContext,
    ) -> (usize, Pixels) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let top = state.read_with(cx, |state, _| state.logical_scroll_top());
        (top.item_ix, top.offset_in_item)
    }

    #[gpui::test]
    fn pages_through_the_rows(cx: &mut gpui::TestAppContext) {
        let (state, cx) = paged(cx);
        let page = state.read_with(cx, |state, _| state.viewport_height());
        assert_eq!(page, px(200.));
        assert!(state.read_with(cx, |state, _| state.is_following_tail()));

        // A page up from the end stops following the tail.
        let end = top(&state, cx);
        state.update(cx, |state, cx| state.scroll_by(-page, cx));
        let place = top(&state, cx);
        assert_ne!(place, end);
        state.read_with(cx, |state, _| {
            assert!(!state.is_following_tail());
            assert!(state.is_scrolled_up());
        });

        // A page down from there is back at the end.
        state.update(cx, |state, cx| state.scroll_by(page, cx));
        assert_eq!(top(&state, cx), end);

        // A place kept with `logical_scroll_top` comes back after scrolling
        // elsewhere.
        state.update(cx, |state, cx| state.scroll_to_item(0, cx));
        assert_eq!(top(&state, cx), (0, px(0.)));
        state.update(cx, |state, cx| state.scroll_by(px(25.), cx));
        assert_eq!(top(&state, cx), (0, px(25.)));
        state.update(cx, |state, cx| {
            state.scroll_to_offset(
                ListOffset {
                    item_ix: place.0,
                    offset_in_item: place.1,
                },
                cx,
            )
        });
        assert_eq!(top(&state, cx), place);
    }
}
