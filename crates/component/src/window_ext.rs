use crate::root::WindowState;
use crate::{
    Placement,
    dialog::{AlertDialog, Dialog},
    image_viewer::{ImageViewerItem, ImageViewerState},
    input::AnyInputState,
    notification::Notification,
    sheet::Sheet,
};
use gpui::{App, ElementId, Entity, Window};
use std::rc::Rc;

/// Methods on [`Window`] for dialogs, sheets, image viewers, notifications, and input focus.
pub trait WindowExt: Sized {
    /// Opens a sheet on the right.
    fn open_sheet<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static;

    /// Opens a sheet at the given placement.
    fn open_sheet_at<F>(&mut self, placement: Placement, cx: &mut App, build: F)
    where
        F: Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static;

    /// Returns `true` if a sheet is active.
    fn has_active_sheet(&mut self, cx: &mut App) -> bool;

    /// Closes the active sheet.
    fn close_sheet(&mut self, cx: &mut App);

    /// Opens a dialog.
    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static;

    /// Opens an `AlertDialog`. By default the footer aligns the buttons to the end.
    /// Use `.icon(...)` to add an icon to the header.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// use sitka_gpui::component::{AlertDialog, alert::AlertVariant};
    ///
    /// window.open_alert_dialog(cx, |alert, _, _| {
    ///     alert.warning()
    ///         .title("Unsaved Changes")
    ///         .description("You have unsaved changes. Are you sure you want to leave?")
    ///         .show_cancel(true)
    /// });
    /// ```
    fn open_alert_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static;

    /// Returns `true` if a dialog is active.
    fn has_active_dialog(&mut self, cx: &mut App) -> bool;

    /// Closes the last active dialog.
    fn close_dialog(&mut self, cx: &mut App);

    /// Closes all active dialogs.
    fn close_all_dialogs(&mut self, cx: &mut App);

    /// Opens an [`ImageViewer`](crate::image_viewer::ImageViewer) at `items[selected_index]`.
    /// The viewer fills the window below the title bar and replaces any open viewer.
    /// Use the returned state to track or change the displayed image.
    ///
    /// The viewer takes focus. Press Escape or click the close button to close
    /// it and restore focus to the previous element, usually the thumbnail.
    fn open_image_viewer(
        &mut self,
        items: impl IntoIterator<Item = ImageViewerItem>,
        selected_index: usize,
        cx: &mut App,
    ) -> Entity<ImageViewerState>;

    /// Returns `true` if an image viewer is open.
    fn has_active_image_viewer(&mut self, cx: &mut App) -> bool;

    /// Closes the image viewer and restores focus to the previous element.
    fn close_image_viewer(&mut self, cx: &mut App);

    /// Pushes a notification to the notification list.
    fn push_notification(&mut self, note: impl Into<Notification>, cx: &mut App);

    /// Removes all notifications whose id matches `T`, including ones registered with
    /// either `Notification::id` or `Notification::id1` (any key).
    fn remove_notification<T: Sized + 'static>(&mut self, cx: &mut App);

    /// Removes a single notification matching the given type `T` and `key` (paired with `Notification::id1`).
    fn remove_notification1<T: Sized + 'static>(&mut self, key: impl Into<ElementId>, cx: &mut App);

    /// Clears all notifications.
    fn clear_notifications(&mut self, cx: &mut App);

    /// Returns the window's notifications.
    fn notifications(&mut self, cx: &mut App) -> Rc<Vec<Entity<Notification>>>;

    /// Returns the state of the focused `Input`, `Textarea`, `Editor`, or `OtpInput`.
    /// Use [`AnyInputState::as_input`] or the corresponding method for the
    /// other input types to get the concrete state.
    ///
    /// Returns `None` if the registered input no longer has focus. This can
    /// happen if the input was removed from the tree while focused.
    fn focused_input(&mut self, cx: &mut App) -> Option<AnyInputState>;
    /// Returns `true` if an input has focus.
    fn has_focused_input(&mut self, cx: &mut App) -> bool;
}

impl WindowExt for Window {
    #[inline]
    fn open_sheet<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
    {
        self.open_sheet_at(Placement::Right, cx, build)
    }

    #[inline]
    fn open_sheet_at<F>(&mut self, placement: Placement, cx: &mut App, build: F)
    where
        F: Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
    {
        WindowState::update(self, cx, move |root, window, cx| {
            root.open_sheet_at(placement, build, window, cx);
        })
    }

    #[inline]
    fn has_active_sheet(&mut self, cx: &mut App) -> bool {
        WindowState::read(self, cx).active_sheet.is_some()
    }

    #[inline]
    fn close_sheet(&mut self, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.close_sheet(window, cx);
        })
    }

    #[inline]
    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    {
        WindowState::update(self, cx, move |root, window, cx| {
            root.open_dialog(build, window, cx);
        })
    }

    #[inline]
    fn open_alert_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
    {
        self.open_dialog(cx, move |_, window, cx| {
            build(AlertDialog::new(cx), window, cx).build_surface(window, cx)
        })
    }

    #[inline]
    fn has_active_dialog(&mut self, cx: &mut App) -> bool {
        !WindowState::read(self, cx).active_dialogs.is_empty()
    }

    #[inline]
    fn close_dialog(&mut self, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.close_dialog(window, cx);
        })
    }

    #[inline]
    fn close_all_dialogs(&mut self, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.close_all_dialogs(window, cx);
        })
    }

    fn open_image_viewer(
        &mut self,
        items: impl IntoIterator<Item = ImageViewerItem>,
        selected_index: usize,
        cx: &mut App,
    ) -> Entity<ImageViewerState> {
        let items = items.into_iter().collect();
        WindowState::update(self, cx, move |root, window, cx| {
            root.open_image_viewer(items, selected_index, window, cx)
        })
    }

    #[inline]
    fn has_active_image_viewer(&mut self, cx: &mut App) -> bool {
        WindowState::read(self, cx).active_image_viewer.is_some()
    }

    #[inline]
    fn close_image_viewer(&mut self, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.close_image_viewer(window, cx);
        })
    }

    #[inline]
    fn push_notification(&mut self, note: impl Into<Notification>, cx: &mut App) {
        let note = note.into();
        WindowState::update(self, cx, |root, window, cx| {
            root.push_notification(note, window, cx);
        })
    }

    #[inline]
    fn remove_notification<T: Sized + 'static>(&mut self, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.remove_notification::<T>(window, cx);
        })
    }

    #[inline]
    fn remove_notification1<T: Sized + 'static>(
        &mut self,
        key: impl Into<ElementId>,
        cx: &mut App,
    ) {
        let key = key.into();
        WindowState::update(self, cx, |root, window, cx| {
            root.remove_notification1::<T>(key, window, cx);
        })
    }

    #[inline]
    fn clear_notifications(&mut self, cx: &mut App) {
        WindowState::update(self, cx, |root, window, cx| {
            root.clear_notifications(window, cx);
        })
    }

    #[inline]
    fn notifications(&mut self, cx: &mut App) -> Rc<Vec<Entity<Notification>>> {
        Rc::new(
            WindowState::read(self, cx)
                .notification
                .read(cx)
                .notifications(),
        )
    }

    #[inline]
    fn has_focused_input(&mut self, cx: &mut App) -> bool {
        self.focused_input(cx).is_some()
    }

    fn focused_input(&mut self, cx: &mut App) -> Option<AnyInputState> {
        let state = WindowState::read(self, cx).focused_input.clone()?;
        if state.focus_handle(cx).is_focused(self) {
            return Some(state);
        }

        // An input removed while focused never renders again to unregister
        // itself. Drop the stale registration on demand.
        WindowState::try_update(self, cx, |root, _, cx| {
            if root.focused_input.as_ref() == Some(&state) {
                root.focused_input = None;
                cx.notify();
            }
        });
        None
    }
}
