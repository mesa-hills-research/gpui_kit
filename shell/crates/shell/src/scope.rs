//! A host context for one call from Rust into a script. GPUI lends the host a
//! `&mut Window` and an `&mut App` only for the duration of the call. Script
//! objects can outlive those borrows.
//!
//! Each entry point pushes a [`Frame`] with a fresh generation. The script's
//! `cx` holds the generation instead of pointers to the stack frame. A frame
//! can [`adopt`] one earlier generation to accept its `cx` while still using
//! the current borrows.
//!
//! # Safety
//!
//! The raw pointers rely on these conditions:
//!
//! - The VM and GPUI's `App` run only on the main thread. Other threads cannot
//!   observe the stack.
//! - [`CallScopeGuard`] enforces last-in, first-out access. Pointers are
//!   reachable only while the frame's guard is alive.
//! - [`with_current_app`], [`with_current`], and [`with_context`] share a
//!   runtime borrow guard. A host callback cannot reenter any of them while a
//!   mutable reference to the `App` or `Window` from the frame is live.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use gpui::{App, Entity, Window};

use crate::{
    engine::ShellRuntime, policy::Policy, runtime::ApplicationGeneration, view::ScriptView,
};

/// The current phase of a host call and the operations it permits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScopePhase {
    /// Element tree construction. Scripts can read state and register
    /// callbacks.
    Render,
    /// Event handling. Scripts can change state, send notifications, and spawn
    /// tasks.
    Event,
    /// An asynchronous task resuming with the same permissions as
    /// [`ScopePhase::Event`].
    Task,
    /// Rendering a virtualized item during GPUI layout or prepaint.
    Layout,
}

impl ScopePhase {
    pub fn as_str(self) -> &'static str {
        match self {
            ScopePhase::Render => "render",
            ScopePhase::Event => "event",
            ScopePhase::Task => "task",
            ScopePhase::Layout => "layout",
        }
    }

    /// Returns whether this phase permits a render request.
    pub fn allows_notify(self) -> bool {
        matches!(self, ScopePhase::Event | ScopePhase::Task)
    }
}

struct Frame {
    window: *mut Window,
    app: *mut App,
    phase: ScopePhase,
    generation: u64,
    /// An earlier generation accepted by this frame. See [`adopt`].
    adopted: Option<u64>,
    view: Option<Entity<ScriptView>>,
    /// The policy for this call. A continuation restores its own policy on a
    /// fresh frame after `await`. Neither the thread nor the runtime alone
    /// identifies the caller. See [`crate::policy`].
    policy: Rc<Policy>,
    /// The application generation that owns this call.
    application: Option<Rc<ApplicationGeneration>>,
    /// The VM this call entered. Async work inherits this exact runtime.
    runtime: Weak<ShellRuntime>,
}

thread_local! {
    static STACK: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    static NEXT_GENERATION: Cell<u64> = const { Cell::new(1) };
    static HOST_CONTEXT_BORROWED: Cell<bool> = const { Cell::new(false) };
}

struct HostContextBorrow;

impl HostContextBorrow {
    fn acquire() -> Option<Self> {
        HOST_CONTEXT_BORROWED.with(|borrowed| {
            if borrowed.replace(true) {
                None
            } else {
                Some(Self)
            }
        })
    }
}

impl Drop for HostContextBorrow {
    fn drop(&mut self) {
        HOST_CONTEXT_BORROWED.with(|borrowed| {
            let was_borrowed = borrowed.replace(false);
            debug_assert!(was_borrowed);
        });
    }
}

/// Pops the frame it owns when dropped.
pub struct CallScopeGuard {
    _private: (),
}

impl Drop for CallScopeGuard {
    fn drop(&mut self) {
        STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

/// Opens a scope and returns its guard and the generation for the script's
/// `cx`.
pub fn enter(
    window: &mut Window,
    app: &mut App,
    phase: ScopePhase,
    view: Option<Entity<ScriptView>>,
) -> (CallScopeGuard, u64) {
    // Use the view's policy when available. Otherwise inherit the enclosing
    // frame's policy or, at the outermost call, the host's default.
    let policy = view
        .as_ref()
        .and_then(|view| with_current_app(|cx| view.read(cx).policy()))
        .or_else(current_policy)
        .unwrap_or_else(crate::policy::default);

    let runtime = view
        .as_ref()
        .and_then(|view| with_current_app(|cx| view.read(cx).runtime()))
        .or_else(current_runtime)
        .or_else(|| ShellRuntime::global(app));

    let application = view
        .as_ref()
        .and_then(|view| with_current_app(|cx| view.read(cx).application_generation()))
        .flatten()
        .or_else(current_application_generation);
    enter_with_runtime_opt(
        window,
        app,
        phase,
        view,
        policy,
        runtime.as_ref(),
        application,
    )
}

/// Opens a scope for a runtime that the caller already knows.
#[allow(dead_code)] // Used by the optional overlay engine and its tests.
pub fn enter_runtime(
    runtime: &Rc<ShellRuntime>,
    window: &mut Window,
    app: &mut App,
    phase: ScopePhase,
    view: Option<Entity<ScriptView>>,
) -> (CallScopeGuard, u64) {
    let policy = view
        .as_ref()
        .map(|view| view.read(app).policy())
        .or_else(current_policy)
        .unwrap_or_else(crate::policy::default);
    enter_with_runtime(runtime, window, app, phase, view, policy)
}

/// Opens a scope with the caller's chosen policy. Entry points that run before
/// a view exists must select the policy for the code they load.
pub fn enter_with_runtime(
    runtime: &Rc<ShellRuntime>,
    window: &mut Window,
    app: &mut App,
    phase: ScopePhase,
    view: Option<Entity<ScriptView>>,
    policy: Rc<Policy>,
) -> (CallScopeGuard, u64) {
    let application = view
        .as_ref()
        .and_then(|view| view.read(app).application_generation())
        .or_else(current_application_generation);
    enter_with_runtime_opt(window, app, phase, view, policy, Some(runtime), application)
}

/// Opens a scope with the specified application generation.
pub(crate) fn enter_with_application(
    runtime: &Rc<ShellRuntime>,
    window: &mut Window,
    app: &mut App,
    phase: ScopePhase,
    view: Option<Entity<ScriptView>>,
    policy: Rc<Policy>,
    application: Option<Rc<ApplicationGeneration>>,
) -> (CallScopeGuard, u64) {
    enter_with_runtime_opt(window, app, phase, view, policy, Some(runtime), application)
}

/// Binds the current call to a newly evaluated application. Module evaluation
/// runs inside an existing host scope before the new view exists. Copy the
/// frame without its view so top-level work cannot inherit the old view during
/// reload.
pub(crate) fn enter_application(
    application: Rc<ApplicationGeneration>,
) -> Option<(CallScopeGuard, u64)> {
    let frame = STACK.with(|stack| {
        let stack = stack.borrow();
        let frame = stack.last()?;
        Some((
            frame.window,
            frame.app,
            frame.phase,
            frame.policy.clone(),
            frame.runtime.clone(),
        ))
    })?;
    let generation = NEXT_GENERATION.with(|next| {
        let value = next.get();
        next.set(value + 1);
        value
    });
    STACK.with(|stack| {
        stack.borrow_mut().push(Frame {
            window: frame.0,
            app: frame.1,
            phase: frame.2,
            generation,
            adopted: None,
            view: None,
            policy: frame.3,
            application: Some(application),
            runtime: frame.4,
        });
    });
    Some((CallScopeGuard { _private: () }, generation))
}

fn enter_with_runtime_opt(
    window: &mut Window,
    app: &mut App,
    phase: ScopePhase,
    view: Option<Entity<ScriptView>>,
    policy: Rc<Policy>,
    runtime: Option<&Rc<ShellRuntime>>,
    application: Option<Rc<ApplicationGeneration>>,
) -> (CallScopeGuard, u64) {
    let generation = NEXT_GENERATION.with(|next| {
        let value = next.get();
        next.set(value + 1);
        value
    });

    STACK.with(|stack| {
        stack.borrow_mut().push(Frame {
            window: window as *mut Window,
            app: app as *mut App,
            phase,
            generation,
            adopted: None,
            view,
            policy,
            application,
            runtime: runtime.map_or_else(Weak::new, Rc::downgrade),
        })
    });

    (CallScopeGuard { _private: () }, generation)
}

/// Lets the innermost frame accept a `cx` from one earlier call. For example,
/// an item renderer captures `cx` in `render(cx)` but GPUI calls it during
/// layout after the render frame has gone. Adopt that generation so row
/// helpers can still use the captured `cx`.
///
/// The pointers always come from the live frame. Other expired generations
/// remain invalid. `None` leaves the frame unchanged for callbacks registered
/// outside a host call.
pub(crate) fn adopt(generation: Option<u64>) {
    let Some(generation) = generation else {
        return;
    };
    STACK.with(|stack| {
        if let Some(frame) = stack.borrow_mut().last_mut() {
            frame.adopted = Some(generation);
        }
    });
}

pub fn current_runtime() -> Option<Rc<ShellRuntime>> {
    STACK.with(|stack| {
        stack
            .borrow()
            .last()
            .and_then(|frame| frame.runtime.upgrade())
    })
}

/// Returns the generation of the innermost scope, if any.
pub fn current_generation() -> Option<u64> {
    STACK.with(|stack| stack.borrow().last().map(|frame| frame.generation))
}

/// Returns the phase of the innermost scope, if any.
pub fn current_phase() -> Option<ScopePhase> {
    STACK.with(|stack| stack.borrow().last().map(|frame| frame.phase))
}

/// Runs `f` with the innermost `App` regardless of generation. Conversions use
/// this to read globals like theme tokens during a script call. Returns `None`
/// outside a scope or while the context is borrowed.
pub fn with_current_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let app = STACK.with(|stack| stack.borrow().last().map(|frame| frame.app))?;
    let _borrow = HostContextBorrow::acquire()?;
    // SAFETY: see the module header.
    Some(f(unsafe { &mut *app }))
}

/// Runs `f` with the innermost `Window` and `App`. Use this to create a
/// retained entity that needs both. Returns `None` outside a scope or while
/// the context is borrowed.
pub fn with_current<R>(f: impl FnOnce(&mut Window, &mut App) -> R) -> Option<R> {
    let pointers =
        STACK.with(|stack| stack.borrow().last().map(|frame| (frame.window, frame.app)))?;
    let _borrow = HostContextBorrow::acquire()?;
    // SAFETY: see the module header.
    Some(f(unsafe { &mut *pointers.0 }, unsafe { &mut *pointers.1 }))
}

/// Returns the policy of the innermost scope, if any. Reading grants from the
/// call frame lets plugins in one runtime use different grants.
pub fn current_policy() -> Option<Rc<Policy>> {
    STACK.with(|stack| stack.borrow().last().map(|frame| frame.policy.clone()))
}

/// Returns the current policy or the host's default outside a call.
pub fn policy() -> Rc<Policy> {
    current_policy().unwrap_or_else(crate::policy::default)
}

/// Returns the view in the innermost scope, if any.
pub fn current_view() -> Option<Entity<ScriptView>> {
    STACK.with(|stack| stack.borrow().last().and_then(|frame| frame.view.clone()))
}

/// Returns the application generation of the innermost call, if any.
pub(crate) fn current_application_generation() -> Option<Rc<ApplicationGeneration>> {
    STACK.with(|stack| {
        stack
            .borrow()
            .last()
            .and_then(|frame| frame.application.clone())
    })
}

/// Runs `f` with the innermost context if `generation` belongs to the frame or
/// was accepted through [`adopt`]. A stale generation produces a script error
/// rather than a panic.
pub fn with_context<R>(
    generation: u64,
    f: impl FnOnce(&mut Window, &mut App) -> R,
) -> Result<R, StaleContext> {
    let pointers = STACK.with(|stack| {
        stack
            .borrow()
            .last()
            .filter(|frame| frame.generation == generation || frame.adopted == Some(generation))
            .map(|frame| (frame.window, frame.app))
    });

    match (pointers, HostContextBorrow::acquire()) {
        // SAFETY: See the module header. The innermost frame's guard is still
        // live. Nothing else on this thread can hold these borrows while the
        // script runs.
        (Some((window, app)), Some(_borrow)) => {
            Ok(f(unsafe { &mut *window }, unsafe { &mut *app }))
        }
        _ => Err(StaleContext),
    }
}

/// The script's `cx` is invalid for the current call or the host context is
/// already borrowed.
#[derive(Debug)]
pub struct StaleContext;

impl std::fmt::Display for StaleContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "cx is no longer valid: it was captured during an earlier call and used later. \
             Use cx.spawn or take cx from the callback arguments instead.",
        )
    }
}

impl std::error::Error for StaleContext {}

#[cfg(test)]
mod tests {
    use gpui::{Render, TestAppContext, VisualTestContext};

    use super::*;

    struct Empty;

    impl Render for Empty {
        fn render(
            &mut self,
            _: &mut Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    #[gpui::test]
    fn host_context_access_cannot_reenter(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window, cx);

        context.update(|window, cx| {
            let (_scope, generation) = enter(window, cx, ScopePhase::Task, None);
            let nested = with_current(|_, _| {
                (
                    with_current_app(|_| ()),
                    with_current(|_, _| ()),
                    with_context(generation, |_, _| ()),
                )
            });
            let Some((app, window_and_app, context)) = nested else {
                panic!("the outer host-context borrow should succeed");
            };
            assert!(app.is_none());
            assert!(window_and_app.is_none());
            assert!(context.is_err());
            assert!(
                with_current_app(|_| ()).is_some(),
                "dropping the outer borrow must allow the next access"
            );
        });
    }
}
