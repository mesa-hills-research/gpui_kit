//! Behavior and infrastructure foundations for GPUI applications.
//!
//! Primitives deliberately avoid presentation styles. Layout, positioning,
//! colors, sizing, and motion belong to applications or the
//! `gpui-component` façade.

mod accordion;
pub mod actions;
mod alert_dialog;
pub mod animation;
mod annotated;
mod announcement;
#[doc(hidden)]
pub mod async_util;
mod auto_scroll;
mod avatar;
pub mod behavior;
mod button;
mod calendar;
mod checkbox;
mod collapsible;
mod color_picker;
mod combobox;
pub mod component_traits;
mod date_picker;
mod dialog;
pub mod dock;
mod edge_scrolling;
mod element_ext;
mod enter;
mod event;
mod focus_trap;
mod geometry;
mod global_state;
mod held_button;
mod history;
mod hover_card;
pub mod image_cache;
mod index_path;
pub mod ink;
pub mod input;
mod key_press;
mod link;
mod list_settings;
#[cfg(all(target_os = "macos", not(test)))]
mod macos_accessibility;
mod measure;
pub mod motion;
mod nav_stack;
mod number_input;
mod observe;
mod open_link;
mod otp_input;
mod pagination;
pub mod plot;
mod popover;
mod popup;
mod positioner;
mod press_guard;
mod progress;
pub mod questionnaire;
mod radio;
mod radio_group;
mod reduce_motion;
mod resizable;
mod root;
mod roving_focus;
mod scroll_bounce;
mod scrollable_mask;
mod scrollbar;
mod search_text;
mod select;
mod selectable_text;
mod sheet;
pub mod slider;
mod state_style;
mod styled;
mod switch;
mod table;
mod tabs;
pub mod text;
mod text_boundary;
mod text_selection;
mod theme;
pub mod theme_tokens;
mod time_field;
mod toast;
mod toggle;
mod toggle_group;
mod toolbar;
mod tooltip;
mod touch_selection;
mod tree;
mod undo_history;
mod virtual_list;

pub use accordion::{Accordion, AccordionHeader, AccordionItem, AccordionPanel, AccordionTrigger};
pub use alert_dialog::{
    AlertDialog, AlertDialogAction, AlertDialogBackdrop, AlertDialogCancel, AlertDialogClose,
    AlertDialogDescription, AlertDialogPopup, AlertDialogTitle, AlertDialogTrigger,
};
#[doc(hidden)]
pub use annotated::{Annotated, busy, require};
pub use announcement::{Announce, push_announcement};
pub use auto_scroll::AutoScroll;
pub use avatar::{Avatar, AvatarFallback, AvatarImage};
pub use button::{Button, ButtonStyles};
pub use calendar::{
    Calendar, CalendarEvent, CalendarItem, CalendarItemKind, CalendarItemState, CalendarRangePart,
    CalendarState, CalendarView, Date, IntervalMatcher, Matcher, RangeMatcher,
};
pub use checkbox::{
    Checkbox, CheckboxIndicator, CheckboxIndicatorStyles, CheckboxState, CheckboxStyles,
};
pub use collapsible::Collapsible;
pub use color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState, ColorSwatch, HslaSliders};
pub use combobox::Combobox;
pub use component_traits::FocusableExt;
pub use component_traits::{Disableable, Selectable};
pub use date_picker::DatePicker;
pub use dialog::{
    Dialog, DialogBackdrop, DialogChangeReason, DialogClose, DialogDescription, DialogHandle,
    DialogPopup, DialogTitle, DialogTrigger,
};
#[doc(hidden)]
pub use edge_scrolling::{DragKind, EdgeScrolling, drag_adjusts};
pub use element_ext::ElementExt;
pub use enter::FORM_FIELD_CONTEXT;
#[doc(hidden)]
pub use enter::{container_context, enter_confirms, field_context, press_by_key};
pub use event::{InteractiveElementExt, OngoingScrollExt};
pub use focus_trap::FocusTrapElement;
#[doc(hidden)]
pub use focus_trap::active_focus_trap;
pub use geometry::*;
pub use global_state::{DeferredPopover, GlobalState};
#[doc(hidden)]
pub use held_button::{StepHandler, repeat_while_held};
pub use history::History;
pub use hover_card::{HoverCard, HoverCardState};
pub use image_cache::LruImageCache;
pub use index_path::IndexPath;
pub use input::{Editor, Input, InputBase, InputStyles, Textarea};
#[doc(hidden)]
pub use key_press::{is_key_repeat, is_key_spent, is_opened_by_key, last_press_was_key, spend_key};
pub use link::{Link, LinkStyles};
pub use list_settings::ListSettings;
#[cfg(all(target_os = "macos", not(test)))]
#[doc(hidden)]
pub use macos_accessibility::install_window_hit_test_forwarder;
#[doc(hidden)]
pub use measure::measurement_enabled;
pub use measure::{Measure, measure, measure_if};
pub use motion::{
    Discrete, DiscreteError, Easing, EasingError, Interpolate, IterationCount, Keyframe,
    KeyframeError, Keyframes, LinearStop, MotionPhase, MotionReveal, MotionStatus, MotionTransform,
    MotionValue, PlaybackDirection, Presence, PresencePhase, PresenceSample, Sequence,
    SequenceSample, SequenceStep, SignedDuration, Spring, SpringError, Stagger, StaggerOrigin,
    StepPosition, Timing, TimingSample, Transition, TransitionId, animate_keyframes, spring,
    transition, transition_with_status,
};
pub use nav_stack::{NavMotion, NavOperation, NavPage, NavStack, NavStackEvent, NavStackState};
pub use number_input::{
    Decrement, Increment, NumberInput, NumberInputEvent, NumberInputText, NumberStep, StepAction,
    step_value,
};
pub use observe::{ObservedElement, TestSupportExt};
pub use open_link::open_link;
pub use otp_input::{OtpEvent, OtpInput, OtpState};
pub use pagination::{Pagination, PaginationItem, PaginationState};
pub use plot::PlotMotion;
pub use popover::{Popover, PopoverState};
pub use popup::{POPUP_PRIORITY, Popup};
pub use positioner::{Align, Positioner, ResolvedPosition, popup_room};
#[doc(hidden)]
pub use press_guard::AppearanceGuard;
pub use progress::{Progress, ProgressIndicator, ProgressTrack};
pub use radio::{Radio, RadioStyles};
pub use radio_group::RadioGroup;
pub use reduce_motion::apply_system_reduce_motion;
pub use resizable::{
    HandleEdge, ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState,
    ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, h_resizable, resizable_panel,
    v_resizable,
};
#[doc(hidden)]
pub use resizable::{PANEL_MIN_SIZE, resize_handle};
pub use root::{Root, RootPlugin};
#[doc(hidden)]
pub use root::{TabStep, before_tab, tell_reached_by_tab};
pub use roving_focus::{RovingFocus, RovingStep};
pub use scroll_bounce::{ScrollBounce, ScrollBounceMotion};
pub use scrollable_mask::ScrollableMask;
pub use scrollbar::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
pub use search_text::{text_match_ranges, text_matches, text_prefix_range};
pub use select::Select;
pub use selectable_text::SelectableText;
pub use sheet::Sheet;
pub use slider::{Slider, SliderIndicator, SliderThumb, SliderTrack};
pub use state_style::StateStyle;
#[cfg(any(feature = "inspector", debug_assertions))]
pub use styled::styled_ext_reflection_methods;
pub use styled::{
    RoleOverride, StyledExt, box_shadow, concentric_radius, enclosing_radius, h_flex,
    nested_radius, v_flex,
};
pub use switch::{
    Switch, SwitchStyles, SwitchThumb, SwitchThumbStyles, SwitchTrack, SwitchTrackStyles,
};
pub use table::{Table, TableBody, TableCaption, TableCell, TableHead, TableHeader, TableRow};
pub use tabs::{Tab, TabStyles, Tabs};
pub use text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, RangeHighlight, RangeHighlightError, RenderedText, SelectionFormat, TableData,
    Text, TextView, TextViewDefaults, TextViewMotion, TextViewPlugin, TextViewState, TextViewStyle,
    html, markdown, markdown_ast,
};
pub use text_selection::{
    CopyTextSelection, SelectAllText, TextSelection, TextSelectionContentKey,
    TextSelectionCopyGroup, TextSelectionCoverage, TextSelectionEndpoint, TextSelectionEvent,
    TextSelectionHandle, TextSelectionLayer, TextSelectionMenuRequest, TextSelectionProjection,
    TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId, TextSelectionSnapshot,
    TextSelectionWindowPoints, TouchHandleLayout,
};
pub use theme::{PlotTheme, ResizableTheme, ScrollbarTheme, Theme, ThemeAppearance};
pub use theme_tokens::{
    ColorTokens, RadiusTokens, SemanticThemeTokens, ShadowTokens, SpacingTokens, TextStyleToken,
    TypographyTokens,
};
pub use time_field::{
    HourCycle, TimeField, TimeFieldEvent, TimeFieldSegment, TimeFieldSegmentState, TimeFieldState,
    TimePrecision, TimeSegment,
};
pub use toast::{
    Toast, ToastAdvance, ToastManager, ToastMotion, ToastOptions, ToastStack, ToastStackState,
    ToastTransitionStatus,
};
pub use toggle::{Toggle, ToggleStyles};
pub use toggle_group::ToggleGroup;
pub use toolbar::{Toolbar, ToolbarGroup};
pub use tooltip::{
    Tooltip, TooltipOverlay, TooltipPositioner, TooltipRequest, TooltipTransition, TooltipTrigger,
    prepaint_popup_trigger,
};
pub use touch_selection::{SelectionEdge, TouchHandle, TouchSelectionSnapshot};
pub use tree::{Tree, TreeEntry, TreeEntryState, TreeEvent, TreeItem, TreeState};
#[doc(hidden)]
pub use tree::{init as init_tree, key_context as tree_key_context};
pub use undo_history::UndoHistory;
#[doc(hidden)]
pub use virtual_list::{NearItem, virtual_list};
pub use virtual_list::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};

use gpui::App;

/// Returns whether the application is compiled for iOS or Android.
///
/// This is a compile-time platform check, not a screen-size or input-device check.
#[inline]
pub const fn is_mobile() -> bool {
    cfg!(any(target_os = "ios", target_os = "android"))
}

/// Initializes global infrastructure owned by the base layer.
pub fn init(cx: &mut App) {
    let _ = Theme::global_mut(cx);
    GlobalState::init(cx);
    key_press::init(cx);
    reduce_motion::init(cx);
    dialog::init(cx);
    focus_trap::init(cx);
    popover::init(cx);
    sheet::init(cx);
    combobox::init(cx);
    color_picker::init(cx);
    select::init(cx);
    slider::init(cx);
    calendar::init(cx);
    number_input::init(cx);
    time_field::init(cx);
    input::init(cx);
    tree::init(cx);
    tabs::init(cx);
    radio_group::init(cx);
    text::init(cx);
    root::init(cx);
}

#[cfg(feature = "test-support")]
pub mod test_support;
