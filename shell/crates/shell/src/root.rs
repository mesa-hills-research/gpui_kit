//! Window overlays and their stacking and dismissal order.
//!
//! `gpui-base` provides the overlay components. [`Dialog`] and [`Sheet`] each
//! create a viewport-sized host. [`ToastManager`] and [`ToastStackState`]
//! manage the toast stack and its lifecycle. [`gpui_base::FocusTrapElement`]
//! keeps focus inside an overlay.
//!
//! [`ShellRoot`] determines how these components interact when several are
//! open and supplies their basic styling. The shell depends only on
//! `gpui-base`, so it cannot use `gpui_component::Root` (see
//! `docs/gpui-shell.md` §4.2).

use std::{path::PathBuf, rc::Rc, time::Duration};

use gpui::{
    Anchor, AnyElement, AnyView, App, AppContext as _, ClickEvent, ClipboardItem, Context,
    ElementId, Entity, FocusHandle, Global, Hsla, InteractiveElement as _, IntoElement, KeyBinding,
    MouseButton, MouseDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, WeakFocusHandle, Window,
    actions, deferred, div, hsla, prelude::FluentBuilder as _, px,
};
use gpui_base::{
    ColorTokens, Dialog, POPUP_PRIORITY, Placement, RadiusTokens, Sheet, SpacingTokens,
    StyledExt as _, TextSelection, TextSelectionLayer, Theme, Toast, ToastManager, ToastMotion,
    ToastOptions, ToastStack, ToastStackState, TooltipOverlay, TooltipTransition,
    active_focus_trap,
    animation::{EffectTransition, ease_in_out_cubic, ease_out_cubic},
    v_flex,
};

use crate::{scope, view::ScriptView};

actions!(shell_root, [Tab, TabPrev, Copy]);

/// Overlays nest their key contexts (`Dialog`, `Sheet`) under the root. Root
/// bindings work in overlays, but overlay bindings apply only inside the
/// overlay.
const CONTEXT: &str = "ShellRoot";

/// Check toast deadlines against elapsed time every 50 ms, independently of
/// the frame rate.
const TOAST_TICK: Duration = Duration::from_millis(50);

/// How many active toasts are mounted at once. Older toasts stay in the manager
/// and reappear as newer ones leave, so a burst is throttled rather than lost.
const TOAST_VISIBLE_LIMIT: usize = 3;

/// Paint priority of the toast layer. Keeping it above [`POPUP_PRIORITY`] lets
/// the user see the result of an action even with a dropdown open.
const TOAST_PRIORITY: usize = POPUP_PRIORITY + 1;

/// Toasts occupy a fixed-width column in a corner of the viewport.
const TOAST_WIDTH: gpui::Pixels = px(320.);

/// The root view of a shell window. It hosts the content, one sheet, a
/// dialog stack, and toasts.
///
/// Every shell window starts with a `ShellRoot` just as every `gpui-component`
/// window starts with a `Root`. Scripts use [`ShellRoot::update`] to access
/// the root instead of constructing overlays themselves.
///
/// # Stacking order
///
/// Overlays paint from back to front:
///
/// 1. The script's root view provides the window content.
/// 2. A window has at most one sheet. It attaches to a viewport edge and
///    stays below every dialog even if opened later. A dialog opened from
///    the sheet remains visible.
/// 3. Dialogs stack in the order they opened, oldest first. Each dialog
///    defers painting at priority `10 + index` so a later dialog always
///    appears above earlier ones regardless of element construction order.
/// 4. Toasts appear above the overlay stack at the root's toast priority.
/// 5. Base defers the single tooltip layer above all the root's priorities.
///    The root cannot change its position in the stack.
///
/// Only the topmost dialog draws a backdrop. Even three dialogs dim the window
/// just once. The backdrop separates the active dialog from the inactive ones
/// behind it.
///
/// # Dismissal order
///
/// Each dismissal closes one layer:
///
/// - Escape closes only the topmost dialog. Lower dialogs ignore keyboard
///   input, so repeated presses close one dialog at a time. Escape cannot
///   reach the sheet while a dialog is open.
/// - Disabling [`DialogOptions::escape_dismissable`] removes the key binding
///   but keeps the cancel action, so a close control inside the dialog still
///   works. The user must respond to the dialog but isn't trapped in it.
/// - Pressing the backdrop closes the topmost dialog only if
///   [`DialogOptions::backdrop_dismissable`] is enabled. Otherwise the
///   backdrop still dims the window but ignores presses.
/// - Enter has no effect at the root. The root suppresses Base's built-in
///   confirm and close action so the script can handle confirmation through
///   the dialog's primary button.
/// - Escape or a press on the sheet's overlay can dismiss the sheet only when
///   no dialog is open. An open dialog holds focus above the sheet.
///
/// Only [`ShellRoot::close_all_dialogs`] closes the whole dialog stack at
/// once. It leaves the sheet open.
///
/// # Focus
///
/// Opening an overlay saves the current focus handle and moves focus to the
/// overlay. Closing it restores the saved focus. For example, closing the
/// second dialog returns focus to the first. Closing the first returns focus
/// to the control that had it before either dialog opened.
///
/// Base's dialog and sheet hosts register focus traps. Tab and Shift-Tab cycle
/// within the overlay instead of reaching the content behind it.
///
/// # Presentation
///
/// The root positions and layers the overlays. It uses semantic tokens from
/// [`gpui_base::Theme`] only for the backdrop, surface, and spacing. The
/// script styles the contents.
pub struct ShellRoot {
    content: AnyView,
    application: Option<MountedApplication>,
    /// Retains a script application's policy and cancels its work when this
    /// window root is dropped. Ordinary Rust content leaves it empty.
    application_policy: Option<Rc<crate::policy::Policy>>,
    application_generation: Option<Rc<crate::runtime::ApplicationGeneration>>,
    /// The dialog stack. The oldest dialog is at the bottom. Only the top
    /// dialog accepts input.
    dialogs: Vec<ActiveDialog>,
    sheet: Option<ActiveSheet>,
    toasts: ToastManager<SharedString, ToastRequest>,
    toast_state: ToastStackState,
    toast_focus_handle: FocusHandle,
    /// Counter for assigning consecutive IDs to toasts without an explicit ID.
    next_toast_ordinal: u64,
    /// The root provides the window's tooltip layer and draws each tooltip.
    /// Base controls the delay, grace period between triggers, and paint
    /// order.
    tooltip_overlay: Entity<TooltipOverlay>,
    /// The optional performance HUD. See [`ShellRoot::show_fps_monitor`].
    fps_hud: Option<FpsHudRequest>,
}

/// The position and behavior of the performance HUD.
///
/// Scripts pass these options to `show_fps_monitor(options)`. The defaults
/// match those of `gpui_fps` overlays created directly in Rust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FpsHudRequest {
    /// Corner or edge of the window.
    pub anchor: Anchor,
    /// The time budget for each frame. The HUD compares frame times to this
    /// value. `None` uses the HUD's default.
    pub frame_budget: Option<Duration>,
}

impl Default for FpsHudRequest {
    fn default() -> Self {
        Self {
            anchor: Anchor::TopRight,
            frame_budget: None,
        }
    }
}

pub(crate) struct MountedApplication {
    pub(crate) view: gpui::Entity<ScriptView>,
    pub(crate) root: PathBuf,
    pub(crate) entry: String,
}

struct ActiveDialog {
    content: AnyView,
    focus_handle: FocusHandle,
    /// The previous focus target. Keep a weak handle because the view may be
    /// gone when the dialog closes.
    restore_focus: Option<WeakFocusHandle>,
    options: DialogOptions,
}

struct ActiveSheet {
    content: AnyView,
    placement: Placement,
    focus_handle: FocusHandle,
    restore_focus: Option<WeakFocusHandle>,
}

/// The first `ShellRoot` installs the key bindings even without
/// `gpui_shell::init`. This app global keeps later windows from adding
/// duplicates.
struct KeyBindingsInstalled;

impl Global for KeyBindingsInstalled {}

impl ShellRoot {
    /// Wraps a view as the content of a window.
    ///
    /// An [`AnyView`] can hold either a script view or a Rust view. This lets
    /// the host display a Rust error screen if the script fails to load.
    pub fn new(content: AnyView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        install_key_bindings(cx);
        Self::spawn_toast_clock(window, cx);

        Self {
            content,
            application: None,
            application_policy: None,
            application_generation: None,
            dialogs: Vec::new(),
            sheet: None,
            toasts: ToastManager::new(ToastMotion::sonner()),
            toast_state: ToastStackState::default(),
            toast_focus_handle: cx.focus_handle().tab_stop(true),
            next_toast_ordinal: 0,
            tooltip_overlay: cx.new(|_| TooltipOverlay::new().render_with(render_tooltip)),
            fps_hud: None,
        }
    }

    pub(crate) fn with_application(
        view: gpui::Entity<ScriptView>,
        root: PathBuf,
        entry: String,
        policy: Rc<crate::policy::Policy>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell_root = Self::new(view.clone().into(), window, cx);
        shell_root.application_generation = view.read(cx).application_generation();
        shell_root.application = Some(MountedApplication { view, root, entry });
        shell_root.application_policy = Some(policy);
        shell_root
    }

    /// Updates the root of the current window.
    ///
    /// A binding uses the `&mut Window` from the call scope to reach the
    /// overlay host without exposing the root to the script. Returns `None` if
    /// the host installed a different root view. This is a host configuration
    /// error rather than a script error, so the binding can handle it without
    /// a panic.
    pub fn update<R>(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> Option<R> {
        let root = window.root::<Self>().flatten()?;
        Some(root.update(cx, |root, cx| f(root, window, cx)))
    }

    /// Returns the current window's tooltip layer.
    ///
    /// A script never opens a tooltip directly. The trigger's hover listener
    /// uses `&mut Window` rather than a script call scope. Like
    /// [`ShellRoot::update`], this method returns `None` instead of panicking
    /// if the host installed a different root view.
    pub fn tooltip_overlay(window: &mut Window, cx: &mut App) -> Option<Entity<TooltipOverlay>> {
        let root = window.root::<Self>().flatten()?;
        Some(root.read(cx).tooltip_overlay.clone())
    }

    /// Returns the original content view below all overlays.
    pub fn content(&self) -> &AnyView {
        &self.content
    }

    pub(crate) fn application(&self) -> Option<&MountedApplication> {
        self.application.as_ref()
    }

    /// Returns the number of open dialogs. Only the topmost accepts input.
    pub fn dialog_count(&self) -> usize {
        self.dialogs.len()
    }

    /// Returns the dialog that owns focus, keyboard dismissal, and the
    /// backdrop.
    pub fn topmost_dialog(&self) -> Option<&AnyView> {
        self.dialogs.last().map(|dialog| &dialog.content)
    }

    /// Returns the open sheet, if any. A window has room for one sheet at a
    /// time.
    pub fn sheet(&self) -> Option<&AnyView> {
        self.sheet.as_ref().map(|sheet| &sheet.content)
    }

    /// Returns the number of mounted toasts, including those still closing.
    pub fn toast_count(&self) -> usize {
        self.toasts.len()
    }

    /// Shows the performance HUD over the window content until you call
    /// [`hide_fps_monitor`](Self::hide_fps_monitor). Call again to move or
    /// reconfigure it.
    ///
    /// The script chooses whether and where to show the HUD. The root owns it,
    /// so rendering the script tree cannot move or rebuild it. Each window has
    /// one `gpui_fps` monitor that retains its history while the HUD is
    /// hidden.
    ///
    /// Returns `false` during a render pass (see `overlay_mutation_allowed`).
    pub fn show_fps_monitor(&mut self, request: FpsHudRequest, cx: &mut Context<Self>) -> bool {
        if !overlay_mutation_allowed("show_fps_monitor") {
            return false;
        }
        self.fps_hud = Some(request);
        cx.notify();
        true
    }

    /// Hides the performance HUD. Returns `true` if it was visible and this
    /// call hid it.
    pub fn hide_fps_monitor(&mut self, cx: &mut Context<Self>) -> bool {
        if !overlay_mutation_allowed("hide_fps_monitor") {
            return false;
        }
        let was_visible = self.fps_hud.take().is_some();
        if was_visible {
            cx.notify();
        }
        was_visible
    }

    /// Returns whether the performance HUD is visible.
    pub fn fps_monitor_visible(&self) -> bool {
        self.fps_hud.is_some()
    }

    /// Draw the optional FPS display above all other layers so a dialog can't
    /// hide the effect it has on frame rate.
    fn fps_layer(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_fps::FpsOverlay> {
        let request = self.fps_hud?;
        let mut overlay = gpui_fps::fps_monitor(window, cx).anchor(request.anchor);
        if let Some(budget) = request.frame_budget {
            overlay = overlay.frame_budget(budget);
        }
        Some(overlay)
    }

    /// Opens a dialog on top of the stack with the default dismissal options.
    ///
    /// The previous dialog stays mounted and visible but stops accepting
    /// input. Closing the new dialog restores the previous one in place.
    pub fn open_dialog(&mut self, content: AnyView, window: &mut Window, cx: &mut Context<Self>) {
        self.open_dialog_with(content, DialogOptions::default(), window, cx);
    }

    /// Opens a dialog with custom dismissal options.
    ///
    /// Use [`ShellRoot::open_dialog`] for the usual dismissible dialog. Use
    /// this method to require an explicit answer, for instance on a
    /// confirmation prompt.
    pub fn open_dialog_with(
        &mut self,
        content: AnyView,
        options: DialogOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !overlay_mutation_allowed("open_dialog") {
            return;
        }

        let focus_handle = cx.focus_handle();
        let restore_focus = window.focused(cx).map(|handle| handle.downgrade());
        focus_handle.focus(window, cx);

        self.dialogs.push(ActiveDialog {
            content,
            focus_handle,
            restore_focus,
            options,
        });
        cx.notify();
    }

    /// Closes the topmost dialog and restores the previous focus.
    ///
    /// Returns `true` if a dialog closed. Callers can unwind the stack without
    /// first checking its depth.
    pub fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !overlay_mutation_allowed("close_dialog") {
            return false;
        }

        let Some(dialog) = self.dialogs.pop() else {
            return false;
        };
        restore_focus(dialog.restore_focus, window, cx);
        cx.notify();
        true
    }

    /// Closes all dialogs and restores focus to the control that had it before
    /// the first dialog opened.
    ///
    /// Restoring focus directly avoids flicker as intermediate dialogs close.
    /// A sheet is separate from the dialog stack and stays open.
    pub fn close_all_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !overlay_mutation_allowed("close_all_dialogs") {
            return;
        }
        if self.dialogs.is_empty() {
            return;
        }

        let restore = self
            .dialogs
            .first()
            .and_then(|dialog| dialog.restore_focus.clone());
        self.dialogs.clear();
        restore_focus(restore, window, cx);
        cx.notify();
    }

    /// Opens a sheet on the given edge and replaces any existing sheet.
    ///
    /// The new sheet inherits the focus target of the old one. Closing it
    /// returns focus to the window rather than to a sheet that no longer
    /// exists.
    pub fn open_sheet(
        &mut self,
        placement: Placement,
        content: AnyView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !overlay_mutation_allowed("open_sheet") {
            return;
        }

        let focus_handle = cx.focus_handle();
        let restore_focus = self
            .sheet
            .take()
            .and_then(|sheet| sheet.restore_focus)
            .or_else(|| window.focused(cx).map(|handle| handle.downgrade()));
        focus_handle.focus(window, cx);

        self.sheet = Some(ActiveSheet {
            content,
            placement,
            focus_handle,
            restore_focus,
        });
        cx.notify();
    }

    /// Closes the sheet. Returns `true` if this call closed an open sheet.
    pub fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !overlay_mutation_allowed("close_sheet") {
            return false;
        }

        let Some(sheet) = self.sheet.take() else {
            return false;
        };
        restore_focus(sheet.restore_focus, window, cx);
        cx.notify();
        true
    }

    /// Adds a toast to the stack. Toasts never take focus because they
    /// report something that already happened.
    ///
    /// The method doesn't use `_window`, but requiring a `&mut Window`
    /// restricts script calls to `Event` or `Task` scopes
    /// (`docs/gpui-shell.md` §16.2).
    pub fn push_toast(
        &mut self,
        toast: ToastRequest,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !overlay_mutation_allowed("push_toast") {
            return;
        }

        let id = toast.id.clone().unwrap_or_else(|| {
            self.next_toast_ordinal += 1;
            SharedString::from(format!("shell-toast-{}", self.next_toast_ordinal))
        });
        let options = ToastOptions {
            timeout: toast.timeout,
        };
        self.toasts
            .push(id, toast, options, cx.background_executor().now());
        cx.notify();
    }

    /// Starts closing a toast and returns whether it was mounted and active.
    ///
    /// The toast stays mounted until its exit transition finishes. Check
    /// [`ShellRoot::toast_count`] to see when the count drops.
    pub fn remove_toast(&mut self, id: impl Into<SharedString>, cx: &mut Context<Self>) -> bool {
        let dismissed = self
            .toasts
            .dismiss(&id.into(), cx.background_executor().now());
        if dismissed {
            cx.notify();
        }
        dismissed
    }

    /// Starts closing every active toast when a script clears its own
    /// notifications.
    pub fn clear_toasts(&mut self, cx: &mut Context<Self>) {
        if !self
            .toasts
            .dismiss_all(cx.background_executor().now())
            .is_empty()
        {
            cx.notify();
        }
    }

    /// Checks toast timeouts even when the window receives no input. Stops
    /// when the root is dropped.
    fn spawn_toast_clock(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TOAST_TICK).await;
                if this.update(cx, |this, cx| this.advance_toasts(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn advance_toasts(&mut self, cx: &mut Context<Self>) {
        // Pause while the toast stack is expanded. An inactive window may
        // still be visible alongside another window.
        let paused = self.toast_state.is_expanded();
        if self
            .toasts
            .advance(cx.background_executor().now(), paused)
            .changed
        {
            cx.notify();
        }
    }

    fn on_action_tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        cycle_focus(true, window, cx);
    }

    fn on_action_tab_prev(&mut self, _: &TabPrev, window: &mut Window, cx: &mut Context<Self>) {
        cycle_focus(false, window, cx);
    }

    /// Builds the dialog stack from oldest to newest.
    ///
    /// Base handles the focus trap, Escape, and backdrop presses for each
    /// dialog. The root assigns layer indices, decides which dialog is on top
    /// and which draws the backdrop, and handles close requests.
    fn dialog_layer(
        &self,
        colors: &ColorTokens,
        radius: &RadiusTokens,
        spacing: &SpacingTokens,
        cx: &mut Context<Self>,
    ) -> Vec<Dialog> {
        let root = cx.entity();
        let topmost_index = self.dialogs.len().saturating_sub(1);

        self.dialogs
            .iter()
            .enumerate()
            .map(|(index, dialog)| {
                let topmost = index == topmost_index;
                let root = root.clone();
                rebuild_script_overlay(&dialog.content, cx);

                Dialog::new(cx)
                    .focus_handle(dialog.focus_handle.clone())
                    .layer(index, topmost)
                    // Keyboard dismissal belongs to the topmost dialog alone,
                    // stated here rather than left to focus placement.
                    .close_on_escape(topmost && dialog.options.is_escape_dismissable())
                    .close_on_backdrop_press(dialog.options.is_backdrop_dismissable())
                    // The script handles the primary action. Don't let Base
                    // confirm and close on Enter.
                    .on_ok(|_, _, _| false)
                    .request_close(move |_, window, cx| {
                        root.update(cx, |root, cx| {
                            root.close_dialog(window, cx);
                        });
                    })
                    .when(topmost, |this| {
                        this.backdrop(div().absolute().inset_0().bg(backdrop_color()))
                    })
                    .popup(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                v_flex()
                                    .occlude()
                                    .bg(colors.surface)
                                    .text_color(colors.surface_foreground)
                                    .border_1()
                                    .border_color(colors.border)
                                    .rounded(radius.lg)
                                    .p(spacing.lg)
                                    .child(dialog.content.clone()),
                            ),
                    )
            })
            .collect()
    }

    fn sheet_layer(
        &self,
        colors: &ColorTokens,
        spacing: &SpacingTokens,
        cx: &mut Context<Self>,
    ) -> Option<Sheet> {
        let sheet = self.sheet.as_ref()?;
        let root = cx.entity();
        let placement = sheet.placement;
        rebuild_script_overlay(&sheet.content, cx);

        Some(
            Sheet::new(cx)
                .focus_handle(sheet.focus_handle.clone())
                .request_close(move |window, cx| {
                    root.update(cx, |root, cx| {
                        root.close_sheet(window, cx);
                    });
                })
                .overlay(div().absolute().inset_0().bg(backdrop_color()))
                .surface(
                    v_flex()
                        .occlude()
                        .absolute()
                        .map(|this| match placement {
                            Placement::Left => {
                                this.top_0().bottom_0().left_0().w_1_3().border_r_1()
                            }
                            Placement::Right => {
                                this.top_0().bottom_0().right_0().w_1_3().border_l_1()
                            }
                            Placement::Top => this.left_0().right_0().top_0().h_1_3().border_b_1(),
                            Placement::Bottom => {
                                this.left_0().right_0().bottom_0().h_1_3().border_t_1()
                            }
                        })
                        .bg(colors.surface)
                        .text_color(colors.surface_foreground)
                        .border_color(colors.border)
                        .p(spacing.lg)
                        .child(sheet.content.clone()),
                ),
        )
    }

    fn toast_layer(
        &self,
        colors: &ColorTokens,
        radius: &RadiusTokens,
        spacing: &SpacingTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Clone before building dismissal listeners because they need mutable
        // access to `cx`.
        let items = self
            .toasts
            .visible(TOAST_VISIBLE_LIMIT)
            .map(|(id, toast, status)| (id.clone(), toast.clone(), status))
            .collect::<Vec<_>>();

        deferred(
            items
                .into_iter()
                .fold(
                    ToastStack::new("shell-toasts", self.toast_state.clone()),
                    |stack, (id, toast, status)| {
                        let dismiss_id = id.clone();
                        stack.item(
                            id.clone(),
                            Toast::new(id)
                                .transition_status(status)
                                .occlude()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.remove_toast(dismiss_id.clone(), cx);
                                }))
                                .v_flex()
                                .gap(spacing.xxs)
                                .p(spacing.md)
                                .rounded(radius.md)
                                .bg(colors.surface)
                                .text_color(colors.surface_foreground)
                                .border_1()
                                .border_color(level_color(toast.level, colors))
                                .child(toast.title.clone())
                                .children(toast.description.clone().map(|description| {
                                    div().text_color(colors.muted_foreground).child(description)
                                })),
                        )
                    },
                )
                .placement(Anchor::TopRight)
                .focus_handle(self.toast_focus_handle.clone())
                .v_flex()
                .absolute()
                .top(spacing.lg)
                .right(spacing.lg)
                .w(TOAST_WIDTH),
        )
        .with_priority(TOAST_PRIORITY)
    }
}

impl Drop for ShellRoot {
    fn drop(&mut self) {
        if let Some(application) = self.application_generation.take() {
            crate::engine::quickjs::cancel_application_tasks(&application);
        }
        if let Some(policy) = self.application_policy.take() {
            crate::engine::quickjs::cancel_policy_tasks(&policy);
        }
    }
}

impl ShellRoot {
    /// Removes focus when a click lands on the background. Otherwise a text
    /// field keeps its blinking caret until another element takes focus.
    ///
    /// GPUI's `track_focus` handler calls `prevent_default` when it takes
    /// focus on mouse down. The event bubbles to the root last, so the root
    /// can check that flag before clearing focus.
    ///
    /// Leave focus to the modal while a focus trap is active, even on a
    /// backdrop press. Skip `Window::blur` if nothing has focus because it
    /// always refreshes the window.
    fn blur_on_background_press(
        _: &mut Self,
        _: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() {
            return;
        }
        if window.focused(cx).is_none() {
            return;
        }
        if active_focus_trap(window, cx).is_some() {
            return;
        }
        window.blur(cx);
    }
}

impl Render for ShellRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Theme::global(cx).tokens;
        let (colors, radius, spacing) = (tokens.colors, tokens.radius, tokens.spacing);

        div()
            .id("shell-root")
            // Toasts, sheets, and dialog chrome inherit this size. Use the
            // theme's `md` size to match `gpui_component::Theme::font_size`
            // rather than always using GPUI's default of 16 px. The default
            // theme also sets `md` to 16 px.
            .text_size(tokens.typography.md.size)
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::on_action_tab))
            .on_action(cx.listener(Self::on_action_tab_prev))
            .on_action(cx.listener(|_, _: &Copy, window, cx| {
                let text = TextSelection::selected_text(window, cx).trim().to_owned();
                if text.is_empty() {
                    cx.propagate();
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(Self::blur_on_background_press),
            )
            .relative()
            .size_full()
            .bg(colors.background)
            .text_color(colors.foreground)
            // Paint back to front in the order documented on `ShellRoot`.
            .child(TextSelectionLayer)
            .child(
                self.content
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
            .children(self.sheet_layer(&colors, &spacing, cx))
            .children(self.dialog_layer(&colors, &radius, &spacing, cx))
            .child(self.toast_layer(&colors, &radius, &spacing, cx))
            .child(self.tooltip_overlay.clone())
            .children(self.fps_layer(window, cx))
    }
}

/// How long a tooltip takes to slide and fade in.
const TOOLTIP_ENTER: Duration = Duration::from_millis(150);

/// How long the box takes to travel when the pointer moves straight from one
/// trigger to the next one beside it.
const TOOLTIP_SLIDE: Duration = Duration::from_millis(200);

/// How far apart two triggers may sit vertically and still count as the same
/// row. Past that the box is somewhere else entirely and sliding it there reads
/// as a stray element rather than as one label following the pointer.
const TOOLTIP_SAME_ROW: gpui::Pixels = px(10.);

/// Base chooses when and where to show a tooltip and supplies the transition.
/// A new tooltip slides up and fades in. When the pointer moves between
/// triggers in a row, the visible tooltip slides across.
fn render_tooltip(
    content: AnyView,
    transition: TooltipTransition,
    _: &mut Window,
    _: &mut App,
) -> AnyElement {
    div().child(content).map(|element| match transition {
        TooltipTransition::Switch {
            epoch,
            previous,
            current,
        } => {
            if (current.origin.y - previous.origin.y).abs() >= TOOLTIP_SAME_ROW {
                return element.into_any_element();
            }
            let travelled = current.center().x - previous.center().x;
            EffectTransition::new(TOOLTIP_SLIDE)
                .ease(ease_in_out_cubic)
                .slide_x(-travelled, px(0.))
                .apply(
                    element,
                    ElementId::NamedInteger("shell-tooltip-slide".into(), epoch as u64),
                )
                .into_any_element()
        }
        TooltipTransition::Enter { epoch } => EffectTransition::new(TOOLTIP_ENTER)
            .ease(ease_out_cubic)
            .slide_y(px(4.), px(0.))
            .fade(0.0, 1.0)
            .apply(
                element,
                ElementId::NamedInteger("shell-tooltip-enter".into(), epoch as u64),
            )
            .into_any_element(),
    })
}

/// Dismissal options for a dialog.
///
/// Escape and backdrop dismissal both default to `true`. Disable them
/// explicitly when the user must answer a question.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DialogOptions {
    escape_dismissable: bool,
    backdrop_dismissable: bool,
}

impl Default for DialogOptions {
    fn default() -> Self {
        Self {
            escape_dismissable: true,
            backdrop_dismissable: true,
        }
    }
}

impl DialogOptions {
    /// Sets whether Escape closes this dialog while it is topmost.
    pub fn escape_dismissable(mut self, dismissable: bool) -> Self {
        self.escape_dismissable = dismissable;
        self
    }

    /// Sets whether pressing the backdrop closes this dialog.
    pub fn backdrop_dismissable(mut self, dismissable: bool) -> Self {
        self.backdrop_dismissable = dismissable;
        self
    }

    /// Returns whether Escape closes this dialog.
    pub fn is_escape_dismissable(self) -> bool {
        self.escape_dismissable
    }

    /// Returns whether pressing the backdrop closes this dialog.
    pub fn is_backdrop_dismissable(self) -> bool {
        self.backdrop_dismissable
    }
}

/// The four urgency levels accepted by `window.push_toast`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ToastLevel {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl ToastLevel {
    /// Returns the level name for scripts, as in `window.push_toast({ title:
    /// "Saved", level: "success" })`.
    pub fn as_str(self) -> &'static str {
        match self {
            ToastLevel::Info => "info",
            ToastLevel::Success => "success",
            ToastLevel::Warning => "warning",
            ToastLevel::Error => "error",
        }
    }

    /// Parses the level name supplied by a script. Returns `None` for an
    /// unknown name so the binding can report it rather than downgrade an
    /// error to an informational toast.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "info" => Some(ToastLevel::Info),
            "success" => Some(ToastLevel::Success),
            "warning" => Some(ToastLevel::Warning),
            "error" => Some(ToastLevel::Error),
            _ => None,
        }
    }
}

/// The message and options for one toast.
///
/// Scripts supply data rather than a view. The root manages the layout and
/// lifetime of the stack without calling the script to render it.
#[derive(Clone, Debug)]
pub struct ToastRequest {
    title: SharedString,
    description: Option<SharedString>,
    level: ToastLevel,
    /// `None` means the toast stays until it is dismissed.
    timeout: Option<Duration>,
    /// Reusing an ID replaces the existing toast.
    id: Option<SharedString>,
}

impl ToastRequest {
    /// Creates a toast with the default level and timeout.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            level: ToastLevel::default(),
            timeout: Some(Self::DEFAULT_TIMEOUT),
            id: None,
        }
    }

    /// The default time before dismissal. It leaves time to read a sentence
    /// without letting toasts accumulate.
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

    /// Sets the secondary line shown under the title.
    pub fn with_description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the urgency level.
    pub fn with_level(mut self, level: ToastLevel) -> Self {
        self.level = level;
        self
    }

    /// Sets how long the toast stays visible. Use `None` to keep it until
    /// dismissed.
    pub fn with_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the identity used to replace and to dismiss this toast.
    pub fn with_id(mut self, id: impl Into<SharedString>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn title(&self) -> &SharedString {
        &self.title
    }

    pub fn description(&self) -> Option<&SharedString> {
        self.description.as_ref()
    }

    pub fn level(&self) -> ToastLevel {
        self.level
    }

    pub fn timeout(&self) -> Option<Duration> {
        self.timeout
    }

    pub fn id(&self) -> Option<&SharedString> {
        self.id.as_ref()
    }
}

/// Binds root navigation and selected-text copy once per `App`.
fn install_key_bindings(cx: &mut App) {
    if cx.has_global::<KeyBindingsInstalled>() {
        return;
    }
    cx.bind_keys([
        KeyBinding::new("tab", Tab, Some(CONTEXT)),
        KeyBinding::new("shift-tab", TabPrev, Some(CONTEXT)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-c", Copy, Some(CONTEXT)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-c", Copy, Some(CONTEXT)),
    ]);
    cx.set_global(KeyBindingsInstalled);
}

/// Invalidates a script overlay so it rebuilds in the current frame.
///
/// The closures passed to `open_dialog` and `open_sheet` can read state that
/// changes while an overlay is open. Neither call returns a view handle to
/// notify. Instead, `window.refresh()` redraws the root, and each time the
/// root draws, it marks script overlays dirty without scheduling another
/// frame. Other overlays manage their own state.
fn rebuild_script_overlay(content: &AnyView, cx: &mut App) {
    if let Ok(view) = content.clone().downcast::<ScriptView>() {
        view.update(cx, |view, _| view.invalidate());
    }
}

/// Host code outside a script scope can open or close overlays at any time.
/// Scripts can do so only in an event or task. Log and ignore attempts during
/// render or layout instead of panicking (`docs/gpui-shell.md` §5.8).
fn overlay_mutation_allowed(operation: &str) -> bool {
    match scope::current_phase() {
        None => true,
        Some(phase) if phase.allows_notify() => true,
        Some(phase) => {
            tracing::warn!(
                "`{operation}` is not allowed during the `{}` phase; \
                 overlays may only be opened or closed while handling an event or a task",
                phase.as_str()
            );
            false
        }
    }
}

fn restore_focus(handle: Option<WeakFocusHandle>, window: &mut Window, cx: &mut App) {
    if let Some(handle) = handle.and_then(|handle| handle.upgrade()) {
        window.focus(&handle, cx);
    }
}

/// Moves focus one step within the active trap.
///
/// GPUI's focus order spans the whole window. If focus leaves the overlay,
/// keep stepping until it wraps back inside. Stop after a full cycle or at the
/// step limit in case the trap has no focusable children.
fn cycle_focus(forward: bool, window: &mut Window, cx: &mut App) {
    let step = |window: &mut Window, cx: &mut App| {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
    };

    let Some(trap) = active_focus_trap(window, cx) else {
        step(window, cx);
        return;
    };

    let before = window.focused(cx);
    step(window, cx);

    // Bound the search in case no element inside the trap can take focus.
    const MAX_STEPS: usize = 100;
    let mut steps = 0;
    while !trap.contains_focused(window, cx) && steps < MAX_STEPS {
        step(window, cx);
        steps += 1;
        if window.focused(cx) == before {
            break;
        }
    }
}

/// Dims the window behind a sheet or dialog with translucent black.
/// [`ColorTokens`] has no overlay color, and `foreground` would turn the
/// backdrop white in a dark theme.
fn backdrop_color() -> Hsla {
    hsla(0., 0., 0., 0.5)
}

/// The toast's border indicates urgency without changing the fill. Base has a
/// `destructive` color for errors but no warning color, so warnings use the
/// accent foreground.
fn level_color(level: ToastLevel, colors: &ColorTokens) -> Hsla {
    match level {
        ToastLevel::Info => colors.border,
        ToastLevel::Success => colors.primary,
        ToastLevel::Warning => colors.accent_foreground,
        ToastLevel::Error => colors.destructive,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Entity, TestAppContext, VisualTestContext};

    struct Content;

    impl Render for Content {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn shell_root(cx: &mut TestAppContext) -> (Entity<ShellRoot>, &mut VisualTestContext) {
        cx.update(crate::init);
        cx.add_window_view(|window, cx| {
            let content = cx.new(|_| Content).into();
            ShellRoot::new(content, window, cx)
        })
    }

    fn view(cx: &mut VisualTestContext) -> AnyView {
        cx.update(|_, cx| cx.new(|_| Content).into())
    }

    struct Field {
        handle: FocusHandle,
    }

    impl Render for Field {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Only the box in the top-left corner can take focus.
            div().size_full().child(
                div()
                    .id("field")
                    .track_focus(&self.handle)
                    .w(px(100.))
                    .h(px(50.)),
            )
        }
    }

    fn shell_root_with_field(cx: &mut TestAppContext) -> (FocusHandle, &mut VisualTestContext) {
        cx.update(crate::init);
        let handle = std::rc::Rc::new(std::cell::RefCell::new(None));
        let (_, cx) = cx.add_window_view({
            let handle = handle.clone();
            move |window, cx| {
                let content = cx
                    .new(|cx| {
                        let focus = cx.focus_handle();
                        *handle.borrow_mut() = Some(focus.clone());
                        Field { handle: focus }
                    })
                    .into();
                ShellRoot::new(content, window, cx)
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let handle = handle.borrow().clone().expect("field focus handle");
        (handle, cx)
    }

    #[gpui::test]
    fn a_press_on_the_background_clears_the_keyboard(cx: &mut TestAppContext) {
        let (field, cx) = shell_root_with_field(cx);

        cx.update(|window, cx| window.focus(&field, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.update(|window, _| field.is_focused(window)));

        // Click outside the field.
        cx.simulate_click(gpui::point(px(400.), px(400.)), gpui::Modifiers::default());

        assert!(
            !cx.update(|window, _| field.is_focused(window)),
            "a press on the background must not leave a caret blinking in a field the pointer has left"
        );
    }

    #[gpui::test]
    fn a_press_on_a_focusable_element_does_not_clear_it(cx: &mut TestAppContext) {
        let (field, cx) = shell_root_with_field(cx);

        // Clicking a focused field must not blur and refocus it. The extra
        // blur event could interrupt IME composition.
        cx.simulate_click(gpui::point(px(10.), px(10.)), gpui::Modifiers::default());
        assert!(cx.update(|window, _| field.is_focused(window)));

        cx.simulate_click(gpui::point(px(20.), px(20.)), gpui::Modifiers::default());
        assert!(
            cx.update(|window, _| field.is_focused(window)),
            "the root must leave focus alone when the press landed on something that took it"
        );
    }

    #[gpui::test]
    fn closing_the_top_dialog_leaves_the_one_below(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let (first, second) = (view(cx), view(cx));

        root.update_in(cx, |root, window, cx| {
            root.open_dialog(first.clone(), window, cx)
        });
        root.update_in(cx, |root, window, cx| {
            root.open_dialog(second.clone(), window, cx)
        });
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 2);

        assert!(root.update_in(cx, |root, window, cx| root.close_dialog(window, cx)));
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 1);
        assert_eq!(
            root.read_with(cx, |root, _| root.topmost_dialog().map(|v| v.entity_id())),
            Some(first.entity_id())
        );

        assert!(root.update_in(cx, |root, window, cx| root.close_dialog(window, cx)));
        assert!(!root.update_in(cx, |root, window, cx| root.close_dialog(window, cx)));
    }

    #[gpui::test]
    fn escape_closes_only_the_topmost_dialog(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let (first, second) = (view(cx), view(cx));

        root.update_in(cx, |root, window, cx| {
            root.open_dialog(first.clone(), window, cx)
        });
        root.update_in(cx, |root, window, cx| root.open_dialog(second, window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("escape");
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 1);
        assert_eq!(
            root.read_with(cx, |root, _| root.topmost_dialog().map(|v| v.entity_id())),
            Some(first.entity_id())
        );
    }

    #[gpui::test]
    fn a_dialog_that_refuses_escape_stays_open(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let content = view(cx);

        root.update_in(cx, |root, window, cx| {
            root.open_dialog_with(
                content,
                DialogOptions::default().escape_dismissable(false),
                window,
                cx,
            )
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("escape");
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 1);
    }

    #[gpui::test]
    fn closing_a_dialog_restores_the_previous_focus(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let content = view(cx);

        let before = cx.update(|window, cx| {
            let handle = cx.focus_handle();
            handle.focus(window, cx);
            handle
        });

        root.update_in(cx, |root, window, cx| root.open_dialog(content, window, cx));
        assert_ne!(
            cx.update(|window, cx| window.focused(cx)),
            Some(before.clone())
        );

        root.update_in(cx, |root, window, cx| root.close_dialog(window, cx));
        assert_eq!(cx.update(|window, cx| window.focused(cx)), Some(before));
    }

    #[gpui::test]
    fn a_nested_dialog_restores_focus_to_the_one_below(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let (first, second) = (view(cx), view(cx));

        root.update_in(cx, |root, window, cx| root.open_dialog(first, window, cx));
        let outer_focus = cx.update(|window, cx| window.focused(cx));

        root.update_in(cx, |root, window, cx| root.open_dialog(second, window, cx));
        root.update_in(cx, |root, window, cx| root.close_dialog(window, cx));

        assert_eq!(cx.update(|window, cx| window.focused(cx)), outer_focus);
    }

    #[gpui::test]
    fn closing_all_dialogs_restores_the_focus_the_stack_started_from(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let (first, second) = (view(cx), view(cx));

        let before = cx.update(|window, cx| {
            let handle = cx.focus_handle();
            handle.focus(window, cx);
            handle
        });

        root.update_in(cx, |root, window, cx| root.open_dialog(first, window, cx));
        root.update_in(cx, |root, window, cx| root.open_dialog(second, window, cx));
        root.update_in(cx, |root, window, cx| root.close_all_dialogs(window, cx));

        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 0);
        assert_eq!(cx.update(|window, cx| window.focused(cx)), Some(before));
    }

    #[gpui::test]
    fn a_sheet_is_replaced_rather_than_stacked(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let (first, second) = (view(cx), view(cx));

        let before = cx.update(|window, cx| {
            let handle = cx.focus_handle();
            handle.focus(window, cx);
            handle
        });

        root.update_in(cx, |root, window, cx| {
            root.open_sheet(Placement::Right, first, window, cx)
        });
        root.update_in(cx, |root, window, cx| {
            root.open_sheet(Placement::Left, second.clone(), window, cx)
        });
        assert_eq!(
            root.read_with(cx, |root, _| root.sheet().map(|v| v.entity_id())),
            Some(second.entity_id())
        );

        // The replacement inherits the original sheet's focus target. Closing
        // it should restore focus to the window.
        assert!(root.update_in(cx, |root, window, cx| root.close_sheet(window, cx)));
        assert_eq!(cx.update(|window, cx| window.focused(cx)), Some(before));
        assert!(!root.update_in(cx, |root, window, cx| root.close_sheet(window, cx)));
    }

    /// Drawing the layers together can reveal duplicate element IDs or missing
    /// hitboxes.
    #[gpui::test]
    fn every_layer_draws_together(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        let (sheet, first, second) = (view(cx), view(cx), view(cx));

        root.update_in(cx, |root, window, cx| {
            root.open_sheet(Placement::Right, sheet, window, cx);
            root.open_dialog(first, window, cx);
            root.open_dialog(second, window, cx);
            root.push_toast(ToastRequest::new("Saved"), window, cx);
        });

        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(root.read_with(cx, |root, _| root.dialog_count()), 2);
        assert!(root.read_with(cx, |root, _| root.sheet().is_some()));
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 1);
    }

    #[gpui::test]
    fn a_dismissed_toast_is_unmounted_once_its_exit_completes(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);

        root.update_in(cx, |root, window, cx| {
            root.push_toast(ToastRequest::new("Saved").with_id("saved"), window, cx)
        });
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 1);

        assert!(root.update(cx, |root, cx| root.remove_toast("saved", cx)));
        // Keep the toast mounted during its exit transition.
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 1);

        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 0);
    }

    #[gpui::test]
    fn a_toast_retires_itself_when_its_timeout_elapses(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();

        root.update_in(cx, |root, window, cx| {
            root.push_toast(
                ToastRequest::new("Saved").with_timeout(Some(Duration::from_secs(1))),
                window,
                cx,
            )
        });

        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 0);
    }

    #[gpui::test]
    fn a_toast_expires_while_the_window_is_in_the_background(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);

        root.update_in(cx, |root, window, cx| {
            assert!(!window.is_window_active());
            root.push_toast(
                ToastRequest::new("Saved").with_timeout(Some(Duration::from_secs(1))),
                window,
                cx,
            )
        });

        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 0);
    }

    #[gpui::test]
    fn pushing_the_same_toast_id_replaces_it(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);

        for _ in 0..3 {
            root.update_in(cx, |root, window, cx| {
                root.push_toast(ToastRequest::new("Saved").with_id("saved"), window, cx)
            });
        }
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 1);
    }

    #[gpui::test]
    fn toasts_pushed_without_an_id_stack(cx: &mut TestAppContext) {
        let (root, cx) = shell_root(cx);

        for _ in 0..3 {
            root.update_in(cx, |root, window, cx| {
                root.push_toast(ToastRequest::new("Saved"), window, cx)
            });
        }
        assert_eq!(root.read_with(cx, |root, _| root.toast_count()), 3);
    }

    #[test]
    fn script_facing_names_round_trip() {
        for level in [
            ToastLevel::Info,
            ToastLevel::Success,
            ToastLevel::Warning,
            ToastLevel::Error,
        ] {
            assert_eq!(ToastLevel::from_name(level.as_str()), Some(level));
        }
        assert!(ToastLevel::from_name("fatal").is_none());
    }

    #[test]
    fn toast_request_builder_keeps_every_field() {
        let toast = ToastRequest::new("Saved")
            .with_description("3 files written")
            .with_level(ToastLevel::Success)
            .with_timeout(None)
            .with_id("saved");

        assert_eq!(toast.title(), "Saved");
        assert_eq!(
            toast.description().map(|d| d.as_ref()),
            Some("3 files written")
        );
        assert_eq!(toast.level(), ToastLevel::Success);
        assert_eq!(toast.timeout(), None);
        assert_eq!(toast.id().map(|id| id.as_ref()), Some("saved"));
        assert_eq!(
            ToastRequest::new("Saved").timeout(),
            Some(ToastRequest::DEFAULT_TIMEOUT)
        );
    }

    #[test]
    fn dialog_options_default_to_dismissable() {
        let options = DialogOptions::default();
        assert!(options.is_escape_dismissable());
        assert!(options.is_backdrop_dismissable());

        let options = options
            .escape_dismissable(false)
            .backdrop_dismissable(false);
        assert!(!options.is_escape_dismissable());
        assert!(!options.is_backdrop_dismissable());
    }
}
