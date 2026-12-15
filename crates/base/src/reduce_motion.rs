//! Honors the operating system's reduced-motion preference.
//!
//! Base checks [`App::reduce_motion`] for every transition, spring, presence,
//! and reveal. GPUI leaves this flag at `false` until something sets it. Base
//! reads the platform setting in [`init`], so calling `gpui_base::init` or
//! `gpui_component::init` applies the user's preference.
//!
//! Base reads the setting on the following platforms and leaves the flag
//! unchanged elsewhere:
//!
//! - On macOS, `NSWorkspace.accessibilityDisplayShouldReduceMotion` reports the
//!   “Reduce motion” setting under Accessibility > Display. Base tracks changes
//!   through `NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification`.
//! - On Windows, `SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION)` reports
//!   the “Animation effects” setting under Accessibility > Visual effects.
//!   Turning it off requests reduced motion. Windows sends change notifications
//!   only to windows and GPUI handles those messages. Base checks again
//!   whenever a window with a Base [`crate::Root`] becomes active, so changes
//!   in Settings take effect when the user returns.
//! - On Linux, Base reads `reduced-motion` in the `org.freedesktop.appearance`
//!   namespace of the XDG desktop portal's Settings interface. GNOME and KDE
//!   use their own animation switches for this setting. The D-Bus reply arrives
//!   shortly after `init` returns. Base listens for the portal's change signal
//!   throughout the application's lifetime.
//!
//! Base updates the flag only if it still matches the last value Base applied
//! or GPUI's initial `false` before the first update. Setting a different value
//! with [`App::set_reduce_motion`] after `init` prevents subsequent readings
//! from overriding it. To resume tracking, restore the last value and call
//! [`apply_system_reduce_motion`].
//!
//! Under GPUI's test scheduler, Base skips platform queries in every crate's
//! tests. A response from another thread would make the scheduler
//! nondeterministic. Tests that need reduced motion set the flag directly.

use gpui::{App, Global};

/// What Base last wrote into [`App::set_reduce_motion`], and whether it is
/// already listening for the platform to change its mind.
#[derive(Default)]
struct SystemReduceMotion {
    applied: Option<bool>,
    following: bool,
}

impl Global for SystemReduceMotion {}

/// Applies the system's reduced-motion preference during `gpui_base::init`.
pub(crate) fn init(cx: &mut App) {
    apply_system_reduce_motion(cx);
}

/// Reads the operating system's reduced-motion preference into
/// [`App::set_reduce_motion`].
///
/// `gpui_base::init` calls this once, and a window with a Base
/// [`crate::Root`] calls it again each time it becomes active. Base follows
/// changes on its own on macOS and on Linux. Call this to re-read the
/// preference at other moments, such as on Windows without a Base root.
///
/// If the application has changed the flag since Base last set it, this call
/// leaves it alone. The flag also stays unchanged on wasm, unsupported desktops,
/// and Linux sessions without the portal. Under GPUI's test scheduler this call
/// skips the platform query entirely.
pub fn apply_system_reduce_motion(cx: &mut App) {
    if is_test_scheduler(cx) {
        #[cfg(test)]
        if let Some(preference) = tests::system_preference() {
            apply_preference(preference, cx);
        }
        return;
    }
    apply_preference(platform::read(), cx);
    let state = cx.default_global::<SystemReduceMotion>();
    if !state.following {
        state.following = true;
        platform::follow(cx);
    }
}

/// Whether the application runs on GPUI's deterministic test scheduler,
/// which must not be woken by a platform answering from its own thread.
fn is_test_scheduler(cx: &App) -> bool {
    cx.background_executor()
        .scheduler_executor()
        .scheduler()
        .as_test()
        .is_some()
}

/// Writes one reading of the system preference into the flag, unless the
/// application has taken the flag over since the reading Base last applied.
fn apply_preference(preference: Option<bool>, cx: &mut App) {
    let Some(reduce) = preference else {
        return;
    };
    let applied = cx
        .try_global::<SystemReduceMotion>()
        .and_then(|state| state.applied);
    if cx.reduce_motion() != applied.unwrap_or(false) {
        return;
    }
    cx.set_reduce_motion(reduce);
    cx.default_global::<SystemReduceMotion>().applied = Some(reduce);
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use futures::StreamExt as _;
    use gpui::App;
    use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
    use objc2_foundation::NSNotification;

    pub(super) fn read() -> Option<bool> {
        Some(NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion())
    }

    /// Reads the preference again whenever the workspace says the
    /// accessibility display options changed.
    pub(super) fn follow(cx: &mut App) {
        let (changed, mut changes) = futures::channel::mpsc::unbounded::<()>();
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            let _ = changed.unbounded_send(());
        });
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: the name is AppKit's, no object filters the notifications,
        // and the block only sends on a channel, which any thread may do.
        // The notification center keeps the observer, and the block with it,
        // for the life of the application.
        let _observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
                None,
                &block,
            )
        };
        cx.spawn(async move |cx| {
            while changes.next().await.is_some() {
                cx.update(|cx| super::apply_preference(read(), cx));
            }
        })
        .detach();
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use gpui::App;
    use windows::Win32::{
        Foundation::BOOL,
        UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        },
    };

    pub(super) fn read() -> Option<bool> {
        let mut animations_enabled = BOOL(0);
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through `pvParam`
        // and ignores `uiParam`; the BOOL outlives the call.
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut animations_enabled as *mut BOOL).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .ok()?;
        Some(!animations_enabled.as_bool())
    }

    pub(super) fn follow(_cx: &mut App) {}
}

#[cfg(target_os = "linux")]
mod platform {
    use ashpd::desktop::settings::{ReducedMotion, Settings};
    use futures::StreamExt as _;
    use gpui::App;

    /// The portal responds asynchronously. [`follow`] applies the first
    /// reading.
    pub(super) fn read() -> Option<bool> {
        None
    }

    pub(super) fn follow(cx: &mut App) {
        cx.spawn(async move |cx| {
            let settings = Settings::new().await.ok()?;
            let current = settings.reduced_motion().await.ok()?;
            cx.update(|cx| super::apply_preference(Some(reduces(current)), cx));
            let mut changes = settings.receive_reduced_motion_changed().await.ok()?;
            while let Some(preference) = changes.next().await {
                cx.update(|cx| super::apply_preference(Some(reduces(preference)), cx));
            }
            Some(())
        })
        .detach();
    }

    fn reduces(preference: ReducedMotion) -> bool {
        matches!(preference, ReducedMotion::ReducedMotion)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod platform {
    use gpui::App;

    pub(super) fn read() -> Option<bool> {
        None
    }

    pub(super) fn follow(_cx: &mut App) {}
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use gpui::{AppContext as _, TestAppContext, VisualTestContext, div};

    use super::{apply_preference, apply_system_reduce_motion};

    thread_local! {
        /// Simulated system preference for tests. The test scheduler skips the
        /// platform query.
        static SYSTEM_PREFERENCE: Cell<Option<Option<bool>>> = const { Cell::new(None) };
    }

    /// The preference a test's system holds, if the test set one.
    pub(crate) fn system_preference() -> Option<Option<bool>> {
        SYSTEM_PREFERENCE.with(Cell::get)
    }

    fn set_system_preference(preference: Option<bool>) {
        SYSTEM_PREFERENCE.with(|cell| cell.set(Some(preference)));
    }

    struct Content;

    impl gpui::Render for Content {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            div()
        }
    }

    /// Checks that a window with a Base root reloads the preference on
    /// activation. This picks up changes made in system settings while the app
    /// was in the background.
    #[gpui::test]
    fn a_root_window_reads_the_preference_when_activated(cx: &mut TestAppContext) {
        let window = cx.open_window(gpui::size(gpui::px(200.), gpui::px(100.)), |window, cx| {
            let content = cx.new(|_| Content);
            crate::Root::new(content, window, cx)
        });
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let reduces = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.reduce_motion());
        let activate = |cx: &mut VisualTestContext| {
            cx.deactivate_window();
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
        };

        set_system_preference(Some(true));
        activate(&mut cx);
        assert!(reduces(&mut cx));
        set_system_preference(Some(false));
        activate(&mut cx);
        assert!(!reduces(&mut cx));

        // The application's own choice stays.
        cx.update(|_, cx| cx.set_reduce_motion(true));
        activate(&mut cx);
        assert!(reduces(&mut cx));
        set_system_preference(None);
    }

    #[gpui::test]
    fn a_system_preference_for_reduced_motion_sets_the_flag(cx: &mut TestAppContext) {
        cx.update(|cx| {
            apply_preference(Some(true), cx);
            assert!(cx.reduce_motion());
        });
    }

    #[gpui::test]
    fn an_unknown_system_preference_leaves_the_flag_alone(cx: &mut TestAppContext) {
        cx.update(|cx| {
            apply_preference(None, cx);
            assert!(!cx.reduce_motion());

            cx.set_reduce_motion(true);
            apply_preference(None, cx);
            assert!(cx.reduce_motion());
        });
    }

    #[gpui::test]
    fn the_system_drives_the_flag_until_the_application_sets_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            apply_preference(Some(true), cx);
            apply_preference(Some(false), cx);
            assert!(!cx.reduce_motion());
            apply_preference(Some(true), cx);
            assert!(cx.reduce_motion());

            cx.set_reduce_motion(false);
            apply_preference(Some(true), cx);
            assert!(!cx.reduce_motion());
        });
    }

    #[gpui::test]
    fn the_test_scheduler_is_never_asked_for_the_platform_preference(cx: &mut TestAppContext) {
        cx.update(|cx| {
            apply_system_reduce_motion(cx);
            assert!(!cx.reduce_motion());
        });
        cx.run_until_parked();
        cx.update(|cx| assert!(!cx.reduce_motion()));
    }

    #[gpui::test]
    fn a_flag_the_application_set_before_the_first_reading_is_kept(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            apply_preference(Some(false), cx);
            assert!(cx.reduce_motion());
        });
    }
}
