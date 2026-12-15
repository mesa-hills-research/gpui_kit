//! Promises, timers, and task ownership on GPUI's foreground executor (design
//! doc §12). JavaScript supplies `async` functions and native promises. The
//! shell supplies the clock, tracks pending work, and runs the QuickJS job
//! queue.
//!
//! # Using `cx` across `await`
//!
//! GPUI lends the host `&mut Window` and `&mut App` for one call and provides
//! `AsyncApp` for longer tasks. The script's call-scoped `cx` holds a
//! generation token from [`crate::scope`]. After `await` returns control to
//! the host, that token expires. Using it in a continuation raises
//! [`crate::scope::StaleContext`].
//!
//! Use the asynchronous `cx` passed to `spawn` instead:
//!
//! ```js
//! cx.spawn(async (cx) => {
//!   const data = await load();
//!   cx.notify();              // This cx remains valid after await.
//! });
//! ```
//!
//! The scheduler opens a fresh [`ScopePhase::Task`] scope each time it resumes
//! a task. The asynchronous `cx` uses that scope.
//!
//! # The job queue
//!
//! QuickJS runs promise reactions only when the host drains the job queue.
//! This includes `.then` callbacks and continuations after `await`. Event
//! handlers and task resumptions drain jobs after running the script. Tests
//! can use [`drain_jobs`] directly.
//!
//! Drain outside `Context::with` but inside the active call scope.
//! [`JsRuntime::execute_pending_job`] would otherwise take the same runtime
//! lock twice and deadlock. Without `parallel`, the second `RefCell` borrow
//! panics instead. Dropping the scope first would leave continuations without
//! a `cx`.
//!
//! Rendering defers the drain to the event loop so arbitrary promise
//! continuations do not delay the frame. See [`drain_after_render`].
//!
//! # Ownership and cancellation
//!
//! Each task retains the application policy active at creation. Load, reload,
//! and unload use that policy to identify the application even for work
//! started at module scope before a view exists. The weak owner from
//! `opts.owner` or [`scope::current_view`] prevents callbacks from writing to
//! a released view. Scripts can call `cancel()` explicitly. A canceled pending
//! operation leaves its promise unsettled.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    future::Future,
    rc::Rc,
    time::Duration,
};

use async_channel;
use gpui::{
    AnyWindowHandle, AsyncApp, BackgroundExecutor, Entity, EntityId, ForegroundExecutor, WeakEntity,
};
#[cfg(test)]
use rquickjs::Runtime as JsRuntime;
use rquickjs::{
    Ctx, Exception, FromJs, Function, IntoJs, Object, Persistent, Promise, Result as JsResult,
    Value,
    function::{Func, Opt, This},
};

use crate::{
    policy::Policy,
    runtime::ApplicationGeneration,
    scope::{self, ScopePhase},
    view::ScriptView,
};

use super::{ContextBinding, ShellRuntime, context_object, describe};

/// Installs the functions the prelude exposes as `cx.spawn`, `cx.sleep`, and
/// `cx.timer`. Use [`Object::ctx`] from the module to create its values. `Ctx`
/// and `Object` are invariant in their JavaScript lifetime, so the context
/// passed separately cannot supply those values.
pub fn install(_ctx: &Ctx<'_>, module: &Object<'_>) -> JsResult<()> {
    let globals = module.ctx().globals();
    globals.set("__sleep", Func::from(js_sleep))?;
    globals.set("__spawn", Func::from(js_spawn))?;
    globals.set("__timer_after", Func::from(js_timer_after))?;
    globals.set("__timer_every", Func::from(js_timer_every))?;
    let _ = module;
    Ok(())
}

/// Runs one bounded batch of promise reactions for tests. Report exceptions
/// and continue so one broken continuation does not stop the others. If jobs
/// remain, the next entry point can run them. Keep the [`crate::scope`] guard
/// alive until the drain returns. For renders, use [`drain_after_render`].
#[cfg(test)]
pub fn drain_jobs(runtime: &JsRuntime) {
    if drain_job_batch(runtime) {
        return;
    }

    tracing::error!(
        "stopped draining promise jobs after {MAX_JOBS_PER_DRAIN}: a continuation is queueing \
         work faster than it completes. The remaining jobs run at the next entry point."
    );
}

/// Applies pending nested view operations and runs an event loop batch unless
/// a terminal job queue error prevents further execution.
pub(super) fn drain_runtime_jobs(
    runtime: &Rc<ShellRuntime>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    if runtime.job_queue_error().is_none() {
        if let Err(error) = runtime.flush_pending_nested_views(window, cx) {
            tracing::error!("error applying a nested view operation: {error}");
            return;
        }
        if drain_runtime_job_batch(runtime, window, cx) {
            return;
        }
        tracing::error!(
            "stopped draining promise jobs after {MAX_JOBS_PER_DRAIN}: a continuation is queueing \
             work faster than it completes. The remaining jobs run at the next entry point."
        );
    }
}

/// Applies nested view operations after each job while the owner's scope is
/// still active and `Context::with` has released the runtime lock.
fn drain_runtime_job_batch(
    runtime: &Rc<ShellRuntime>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> bool {
    for _ in 0..MAX_JOBS_PER_DRAIN {
        let pending_checkpoint = runtime.pending_nested.borrow().len();
        match runtime.js_runtime.execute_pending_job() {
            Ok(true) => {
                if let Err(error) = runtime.flush_pending_nested_views(window, cx) {
                    tracing::error!("error applying a nested view operation: {error}");
                    if runtime.job_queue_error().is_some() {
                        return true;
                    }
                }
            }
            Ok(false) => return true,
            Err(exception) => {
                runtime
                    .pending_nested
                    .borrow_mut()
                    .truncate(pending_checkpoint);
                let message = exception.0.with(|ctx| {
                    let thrown = ctx.catch();
                    describe_value(&ctx, &thrown)
                });
                tracing::error!("error in a promise continuation: {message}");
            }
        }
    }
    !runtime.js_runtime.is_job_pending()
}

/// Executes at most one event-loop-sized batch and reports queue quiescence.
#[cfg(test)]
fn drain_job_batch(runtime: &JsRuntime) -> bool {
    for _ in 0..MAX_JOBS_PER_DRAIN {
        match runtime.execute_pending_job() {
            Ok(true) => {}
            Ok(false) => return true,
            // The exception's public field gives us the context that threw.
            Err(exception) => {
                let message = exception.0.with(|ctx| {
                    let thrown = ctx.catch();
                    describe_value(&ctx, &thrown)
                });
                tracing::error!("error in a promise continuation: {message}");
            }
        }
    }
    !runtime.is_job_pending()
}

/// Drains jobs and their continuations before ownership changes. Ordinary
/// batches can yield to the event loop. Nested view construction cannot leave
/// work queued for the next owner.
///
/// An interrupted job can keep scheduling successors. If work remains at the
/// hard limit, stop using this runtime. QuickJS cannot remove individual
/// pending jobs.
pub(crate) fn drain_jobs_transactionally(
    runtime: &Rc<ShellRuntime>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> anyhow::Result<()> {
    if let Some(error) = runtime.job_queue_error() {
        return Err(error);
    }
    for _ in 0..MAX_TRANSACTIONAL_JOBS {
        let pending_checkpoint = runtime.pending_nested.borrow().len();
        match runtime.js_runtime.execute_pending_job() {
            Ok(true) => {
                if let Err(error) = runtime.flush_pending_nested_views(window, cx) {
                    if let Some(terminal) = runtime.job_queue_error() {
                        return Err(terminal);
                    }
                    tracing::error!("error applying a nested view operation: {error}");
                }
            }
            Ok(false) => return Ok(()),
            Err(exception) => {
                runtime
                    .pending_nested
                    .borrow_mut()
                    .truncate(pending_checkpoint);
                let message = exception.0.with(|ctx| {
                    let thrown = ctx.catch();
                    describe_value(&ctx, &thrown)
                });
                tracing::error!("error in a transactional promise continuation: {message}");
            }
        }
    }
    if runtime.js_runtime.is_job_pending() {
        Err(runtime.fail_job_queue())
    } else {
        Ok(())
    }
}

/// Schedules a drain on the foreground executor after rendering. If
/// `is_job_pending` returns false, no task is needed.
///
/// The deferred drain opens a [`ScopePhase::Task`] scope with the rendering
/// view. A continuation can call `cx.notify()` to request the next frame
/// without invalidating the snapshot just published.
pub fn drain_after_render(
    runtime: &Rc<ShellRuntime>,
    view: Entity<ScriptView>,
    policy: Rc<Policy>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    // A quarantined runtime keeps the unfinished queue until shutdown. Don't
    // schedule work for it even if jobs are pending.
    if runtime.job_queue_error().is_some() || !runtime.js_runtime.is_job_pending() {
        return;
    }

    let mut task = TaskState::new("deferred render drain", Some(view.downgrade()), None);
    task.policy.replace(Some(policy));
    task.runtime = Rc::downgrade(runtime);
    let task = match try_register(task) {
        Ok(task) => task,
        Err(error) => {
            tracing::error!("deferred drain dropped: {error}");
            return;
        }
    };
    let handle = window.window_handle();
    let mut app = cx.to_async();
    cx.foreground_executor()
        .spawn(async move {
            let entered = handle.update(&mut app, |_, window, cx| {
                let Some(runtime) = task.runtime.upgrade() else {
                    tracing::debug!("deferred drain dropped: the shell runtime has shut down");
                    return;
                };
                let Readiness::Ready(Some(view)) = task.readiness() else {
                    tracing::debug!("deferred drain dropped: its owner or policy was cancelled");
                    return;
                };
                let (guard, _) = scope::enter_with_runtime(
                    &runtime,
                    window,
                    cx,
                    ScopePhase::Task,
                    Some(view),
                    task.policy(),
                );
                drain_runtime_jobs(&runtime, window, cx);
                drop(guard);
            });

            if let Err(error) = entered {
                tracing::debug!("deferred drain dropped: {error}");
            }
            finish(&task);
        })
        .detach();
}

/// Cancels this runtime's pending tasks and releases their script functions.
/// `ShellRuntime::drop` must do this before dropping QuickJS. Releasing a
/// `Persistent` after its runtime aborts the process.
#[allow(dead_code)]
pub fn shutdown(runtime: &ShellRuntime) {
    let runtime = runtime as *const ShellRuntime;
    TASKS.with_borrow_mut(|tasks| {
        let owned: Vec<_> = tasks
            .values()
            .filter(|task| task.runtime.as_ptr() == runtime)
            .cloned()
            .collect();
        for task in &owned {
            task.cancelled.set(true);
            task.cancel_work();
            task.callback.replace(None);
            task.rejection.replace(None);
            task.policy.replace(None);
        }
        tasks.retain(|_, task| task.runtime.as_ptr() != runtime);
    });
}

/// Cancels tasks created under one application policy before plugin unload
/// drops the view. This also revokes access for timers and host operations
/// without a view owner.
pub(crate) fn cancel_policy(policy: &Rc<Policy>) {
    TASKS.with_borrow_mut(|tasks| {
        let owned: Vec<_> = tasks
            .values()
            .filter(|task| {
                task.policy
                    .borrow()
                    .as_ref()
                    .is_some_and(|candidate| Rc::ptr_eq(candidate, policy))
            })
            .cloned()
            .collect();
        tasks.retain(|_, task| !owned.iter().any(|owned| owned.id == task.id));
        for task in &owned {
            task.cancelled.set(true);
            task.cancel_work();
            task.callback.replace(None);
            task.rejection.replace(None);
            task.policy.replace(None);
        }
    });
}

/// Cancels work from one application generation.
pub(crate) fn cancel_application_generation(generation: &Rc<ApplicationGeneration>) {
    generation.retire();
    cancel_where(|task| {
        task.application
            .as_ref()
            .is_some_and(|candidate| Rc::ptr_eq(candidate, generation))
    });
}

/// Cancels tasks owned by a single retained view. A weak handle keeps its
/// entity id after the view drops. GPUI ids are local to an app, so the
/// thread-wide registry uses the runtime pointer to distinguish apps.
pub(crate) fn cancel_view(runtime: &Rc<ShellRuntime>, entity_id: EntityId) {
    let runtime = Rc::as_ptr(runtime);
    cancel_where(|task| {
        task.runtime.as_ptr() == runtime
            && task
                .owner
                .as_ref()
                .is_some_and(|owner| owner.entity_id() == entity_id)
    });
}

/// The tasks registered before a transactional host operation. The UI and VM
/// run on the main thread. Unrelated work cannot change the registry during a
/// synchronous operation.
pub(super) struct TaskCheckpoint {
    runtime: *const ShellRuntime,
    ids: HashSet<TaskId>,
}

pub(super) fn checkpoint_runtime_tasks(runtime: &Rc<ShellRuntime>) -> TaskCheckpoint {
    let runtime = Rc::as_ptr(runtime);
    let ids = TASKS.with_borrow(|tasks| {
        tasks
            .values()
            .filter(|task| task.runtime.as_ptr() == runtime)
            .map(|task| task.id)
            .collect()
    });
    TaskCheckpoint { runtime, ids }
}

pub(super) fn rollback_runtime_tasks(checkpoint: TaskCheckpoint) {
    cancel_where(|task| {
        task.runtime.as_ptr() == checkpoint.runtime && !checkpoint.ids.contains(&task.id)
    });
}

fn cancel_where(mut predicate: impl FnMut(&TaskState) -> bool) {
    TASKS.with_borrow_mut(|tasks| {
        let cancelled: Vec<_> = tasks
            .values()
            .filter(|task| predicate(task))
            .cloned()
            .collect();
        tasks.retain(|_, task| !cancelled.iter().any(|cancelled| cancelled.id == task.id));
        for task in &cancelled {
            task.cancelled.set(true);
            task.cancel_work();
            task.callback.replace(None);
            task.rejection.replace(None);
            task.policy.replace(None);
        }
    });
}

#[cfg(test)]
pub(crate) fn task_count() -> usize {
    TASKS.with_borrow(|tasks| tasks.len())
}

/// The batch size that lets the frame loop resume even if promise reactions
/// keep queuing more jobs.
const MAX_JOBS_PER_DRAIN: usize = 100_000;
/// The smaller limit for ownership changes. Pending jobs beyond this limit
/// make the runtime unusable.
const MAX_TRANSACTIONAL_JOBS: usize = 10_000;

// ---------------------------------------------------------------------------
// The JavaScript surface
// ---------------------------------------------------------------------------

/// Returns a promise for `cx.sleep(ms)`. A background timer waits for `ms`.
/// The foreground executor resolves the promise and drains its continuations
/// in the same fresh `Task` scope.
///
/// Use a function so the context and returned `Promise` can share a named
/// lifetime. A closure cannot infer that relationship.
fn js_sleep<'js>(ctx: Ctx<'js>, ms: Opt<f64>) -> JsResult<Promise<'js>> {
    const API: &str = "cx.sleep(ms)";

    let delay = duration(&ctx, API, ms.0.unwrap_or_default())?;
    let host = host(&ctx, API)?;
    let (promise, resolve, _reject) = ctx.promise()?;

    let task = register(
        &ctx,
        TaskState::new(
            API,
            scope::current_view().map(|view| view.downgrade()),
            Some(Persistent::save(&ctx, resolve)),
        ),
    )?;

    let sleeping = task.clone();
    host.foreground
        .clone()
        .spawn(async move {
            host.background.timer(delay).await;

            // Cancellation leaves the promise pending. The continuation won't
            // run and the script gets no rejection.
            if let Readiness::Ready(owner) = sleeping.readiness()
                && let Some(resolve) = sleeping.take_callback()
            {
                resume(
                    &host,
                    &sleeping.policy(),
                    sleeping.application.clone(),
                    owner,
                    move |ctx, _| resolve.restore(ctx)?.call::<_, ()>(()),
                );
            }
            finish(&sleeping);
        })
        .detach();

    Ok(promise)
}

/// Calls `asyncFn(cx)` for `cx.spawn(asyncFn, opts?)` and adopts its promise.
/// An unhandled rejection reaches `tracing::error!` with the script stack. The
/// function receives an asynchronous `cx` that remains usable across `await`.
fn js_spawn<'js>(
    ctx: Ctx<'js>,
    body: Function<'js>,
    opts: Opt<Value<'js>>,
) -> JsResult<Object<'js>> {
    let task = register(
        &ctx,
        TaskState::new(
            "cx.spawn(fn)",
            owner_from_options(&ctx, opts.0.as_ref())?,
            None,
        ),
    )?;

    let started = body.call::<_, Value>((context_object(&ctx, ContextBinding::Ambient)?,));

    match started {
        Ok(value) => match value.into_promise() {
            Some(promise) => adopt(&promise, &task)?,
            // A plain value needs no promise handler.
            None => finish(&task),
        },
        Err(error) => {
            tracing::error!("error in gpui.spawn: {}", describe(&ctx, error));
            finish(&task);
        }
    }

    handle_object(&ctx, task.id)
}

/// Schedules one callback for `cx.timer.after(ms, fn, opts?)`.
fn js_timer_after<'js>(
    ctx: Ctx<'js>,
    ms: f64,
    handler: Function<'js>,
    opts: Opt<Value<'js>>,
) -> JsResult<Object<'js>> {
    schedule(
        ctx,
        "cx.timer.after(ms, fn)",
        ms,
        handler,
        opts,
        Repeat::Once,
    )
}

/// Schedules `cx.timer.every(ms, fn, opts?)`. The next wait starts after the
/// callback returns, so a slow callback delays the next tick instead of
/// accumulating ticks. Timers keep running in hidden windows (§12.5).
fn js_timer_every<'js>(
    ctx: Ctx<'js>,
    ms: f64,
    handler: Function<'js>,
    opts: Opt<Value<'js>>,
) -> JsResult<Object<'js>> {
    schedule(
        ctx,
        "cx.timer.every(ms, fn)",
        ms,
        handler,
        opts,
        Repeat::Forever,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Repeat {
    Once,
    Forever,
}

fn schedule<'js>(
    ctx: Ctx<'js>,
    api: &'static str,
    ms: f64,
    handler: Function<'js>,
    opts: Opt<Value<'js>>,
    repeat: Repeat,
) -> JsResult<Object<'js>> {
    let delay = duration(&ctx, api, ms)?;
    let host = host(&ctx, api)?;
    let task = register(
        &ctx,
        TaskState::new(
            api,
            owner_from_options(&ctx, opts.0.as_ref())?,
            Some(Persistent::save(&ctx, handler)),
        ),
    )?;

    let ticking = task.clone();
    host.foreground
        .clone()
        .spawn(async move {
            loop {
                host.background.timer(delay).await;

                let Readiness::Ready(owner) = ticking.readiness() else {
                    break;
                };
                let callback = match repeat {
                    Repeat::Once => ticking.take_callback(),
                    Repeat::Forever => ticking.clone_callback(),
                };
                let Some(callback) = callback else { break };

                resume(
                    &host,
                    &ticking.policy(),
                    ticking.application.clone(),
                    owner,
                    // Use an ambient `cx` so the timer handler can keep using
                    // it after `await`.
                    move |ctx, _generation| {
                        callback
                            .restore(ctx)?
                            .call::<_, ()>((context_object(ctx, ContextBinding::Ambient)?,))
                    },
                );

                if repeat == Repeat::Once {
                    break;
                }
            }
            finish(&ticking);
        })
        .detach();

    handle_object(&ctx, task.id)
}

/// Builds a handle with `cancel()` and `is_done()`. It holds only the id and
/// remains usable after the task leaves the registry.
fn handle_object<'js>(ctx: &Ctx<'js>, id: TaskId) -> JsResult<Object<'js>> {
    let handle = Object::new(ctx.clone())?;
    handle.set("cancel", Func::from(move || cancel(id)))?;
    handle.set("is_done", Func::from(move || is_done(id)))?;
    Ok(handle)
}

/// Attaches the reporting handlers to a spawned task's promise.
fn adopt<'js>(promise: &Promise<'js>, task: &Rc<TaskState>) -> JsResult<()> {
    let settled = task.clone();
    let failed = task.clone();

    // Use `then` to finish the task on success as well as failure. Ignore the
    // resolved value.
    promise.then()?.call::<_, ()>((
        This(promise.clone()),
        Func::from(move || finish(&settled)),
        Func::from(move |failure: ScriptFailure| {
            if !failed.cancelled.get() {
                tracing::error!("unhandled rejection in gpui.spawn: {}", failure.0);
            }
            finish(&failed);
        }),
    ))
}

/// A formatted rejection message. Format it in `FromJs` while `Ctx` and
/// `Value` share one lifetime. A closure would infer independent lifetimes.
struct ScriptFailure(String);

impl<'js> FromJs<'js> for ScriptFailure {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        Ok(Self(describe_value(ctx, &value)))
    }
}

// ---------------------------------------------------------------------------
// Resumption
// ---------------------------------------------------------------------------

/// The window handle and executors a deferred task needs to resume on the main
/// thread. Only an active host call can supply them.
#[derive(Clone)]
pub(super) struct Host {
    window: AnyWindowHandle,
    app: AsyncApp,
    foreground: ForegroundExecutor,
    background: BackgroundExecutor,
    runtime: std::rc::Weak<ShellRuntime>,
}

/// The only part of an actor's promise sent across threads. The foreground
/// task retains all QuickJS values, executor handles, and task state. It
/// checks the receiver under the usual ownership and scope rules.
pub(super) struct ActorCompletion<T = ()>(async_channel::Sender<std::result::Result<T, String>>);

impl<T> ActorCompletion<T> {
    pub(super) fn settle(self, outcome: std::result::Result<T, String>) {
        let _ = self.0.try_send(outcome);
    }
}

/// Captures the executors and window handle from the current scope so work can
/// continue without a `Ctx` after the call returns.
pub(super) fn host_for(ctx: &Ctx<'_>, api: &str) -> JsResult<Host> {
    host(ctx, api)
}

fn host(ctx: &Ctx<'_>, api: &str) -> JsResult<Host> {
    let Some(generation) = scope::current_generation() else {
        return Err(outside_host_call(ctx, api));
    };

    let runtime = scope::current_runtime()
        .ok_or_else(|| Exception::throw_type(ctx, &format!("{api} has no owning shell runtime")))?;
    scope::with_context(generation, |window, app| Host {
        window: window.window_handle(),
        app: app.to_async(),
        foreground: app.foreground_executor().clone(),
        background: app.background_executor().clone(),
        runtime: Rc::downgrade(&runtime),
    })
    .map_err(|error| Exception::throw_type(ctx, &error.to_string()))
}

/// Opens a fresh [`ScopePhase::Task`] scope, calls the script, and drains any
/// jobs it queued. Keep the guard alive through the drain so continuations can
/// use `cx`.
fn resume(
    host: &Host,
    policy: &Rc<Policy>,
    application: Option<Rc<ApplicationGeneration>>,
    owner: Option<Entity<ScriptView>>,
    body: impl FnOnce(&Ctx<'_>, u64) -> JsResult<()>,
) {
    let policy = policy.clone();
    let mut app = host.app.clone();
    let entered = host.window.update(&mut app, |_, window, cx| {
        let Some(runtime) = host.runtime.upgrade() else {
            tracing::debug!("script task dropped: the shell runtime has already shut down");
            return;
        };

        // Pass the captured policy explicitly. There's no enclosing call frame
        // here, so inheriting a policy could select the default.
        let (guard, generation) = scope::enter_with_application(
            &runtime,
            window,
            cx,
            ScopePhase::Task,
            owner,
            policy,
            application,
        );
        if let Err(error) = runtime.with_js(|ctx| body(ctx, generation)) {
            tracing::error!("error in script task: {error}");
        }
        drain_runtime_jobs(&runtime, window, cx);
        drop(guard);
    });

    if let Err(error) = entered {
        tracing::debug!("script task dropped: {error}");
    }
}

// ---------------------------------------------------------------------------
// The task registry
// ---------------------------------------------------------------------------

type TaskId = u64;

thread_local! {
    /// Live tasks on the main thread. The registry lets `cancel()` reach
    /// scheduled tasks and shutdown release their script functions. GPUI's
    /// `App`, the VM, and the tasks all run on this thread.
    static TASKS: RefCell<HashMap<TaskId, Rc<TaskState>>> = RefCell::new(HashMap::new());
    static NEXT_TASK_ID: Cell<TaskId> = const { Cell::new(1) };
}

struct TaskState {
    id: TaskId,
    /// The script API name for diagnostics.
    api: &'static str,
    /// The owning view, if any. `owner: null` explicitly opts out of view
    /// ownership.
    owner: Option<WeakEntity<ScriptView>>,
    /// The application policy active when the task started. Capture it
    /// separately from the view. A plugin can start a task before its view
    /// exists or omit the owner. Falling back to the default policy on
    /// resumption would give that task the host application's permissions.
    policy: RefCell<Option<Rc<Policy>>>,
    /// The application generation that created the task.
    application: Option<Rc<ApplicationGeneration>>,
    runtime: std::rc::Weak<ShellRuntime>,
    cancelled: Cell<bool>,
    done: Cell<bool>,
    /// The timer handler or promise resolver. Store it here instead of in the
    /// future so [`shutdown`] can release it while QuickJS is still alive.
    callback: RefCell<Option<Persistent<Function<'static>>>>,
    /// The promise rejection handler for fallible work. Release it with the
    /// resolver.
    rejection: RefCell<Option<Persistent<Function<'static>>>>,
    cancellation: RefCell<Option<Rc<dyn Fn()>>>,
}

/// Whether the task can run and which view owns its scope.
enum Readiness {
    Ready(Option<Entity<ScriptView>>),
    Cancelled,
    OwnerGone,
}

impl TaskState {
    fn new(
        api: &'static str,
        owner: Option<WeakEntity<ScriptView>>,
        callback: Option<Persistent<Function<'static>>>,
    ) -> Self {
        Self {
            id: NEXT_TASK_ID.with(|next| {
                let id = next.get();
                next.set(id + 1);
                id
            }),
            api,
            owner,
            policy: RefCell::new(Some(scope::policy())),
            application: scope::current_application_generation(),
            runtime: scope::current_runtime()
                .map_or_else(std::rc::Weak::new, |runtime| Rc::downgrade(&runtime)),
            cancelled: Cell::new(false),
            done: Cell::new(false),
            rejection: RefCell::new(None),
            cancellation: RefCell::new(None),
            callback: RefCell::new(callback),
        }
    }

    fn readiness(&self) -> Readiness {
        if self.cancelled.get()
            || self.done.get()
            || self.policy.borrow().is_none()
            || self
                .application
                .as_ref()
                .is_some_and(|generation| !generation.is_active())
        {
            return Readiness::Cancelled;
        }
        match &self.owner {
            None => Readiness::Ready(None),
            Some(owner) => match owner.upgrade() {
                Some(view) => Readiness::Ready(Some(view)),
                None => Readiness::OwnerGone,
            },
        }
    }

    fn policy(&self) -> Rc<Policy> {
        self.policy
            .borrow()
            .clone()
            .expect("a ready scheduler task must retain its policy")
    }

    fn take_callback(&self) -> Option<Persistent<Function<'static>>> {
        self.callback.borrow_mut().take()
    }

    fn clone_callback(&self) -> Option<Persistent<Function<'static>>> {
        self.callback.borrow().clone()
    }

    fn with_rejection(self, reject: Persistent<Function<'static>>) -> Self {
        self.rejection.replace(Some(reject));
        self
    }

    fn with_cancellation(self, cancel: impl Fn() + 'static) -> Self {
        self.cancellation.replace(Some(Rc::new(cancel)));
        self
    }

    #[cfg(test)]
    fn with_application(mut self, generation: Rc<ApplicationGeneration>) -> Self {
        self.application = Some(generation);
        self
    }

    #[cfg(test)]
    fn with_runtime(mut self, runtime: &Rc<ShellRuntime>) -> Self {
        self.runtime = Rc::downgrade(runtime);
        self
    }

    fn cancel_work(&self) {
        if let Some(cancel) = self.cancellation.borrow_mut().take() {
            cancel();
        }
    }

    fn take_rejection(&self) -> Option<Persistent<Function<'static>>> {
        self.rejection.borrow_mut().take()
    }
}

/// Runs background work without a waiting caller. The storage queue logs write
/// failures. Scripts that need the result can await `flush`.
///
/// The completion handler starts the next write outside a script call, so it
/// needs a captured [`Host`] rather than a `Ctx`.
pub(super) fn detached_on(
    host: &Host,
    work: impl FnOnce() -> Result<(), String> + Send + 'static,
    done: impl FnOnce(Result<(), String>) + 'static,
) -> bool {
    let host = host.clone();
    host.foreground
        .clone()
        .spawn(async move {
            done(host.background.spawn(async move { work() }).await);
        })
        .detach();
    true
}

/// Returns a promise and a closure to settle it once on the main thread.
/// Unlike [`blocking`], this lets another operation determine the result. For
/// example, `flush` can wait on a write started by an earlier call.
pub(super) fn deferred<'js>(
    ctx: &Ctx<'js>,
    api: &'static str,
    resolve: Function<'js>,
    reject: Function<'js>,
) -> JsResult<crate::storage::Settle> {
    let host = host(ctx, api)?;
    let task = register(
        ctx,
        TaskState::new(
            api,
            scope::current_view().map(|view| view.downgrade()),
            Some(Persistent::save(ctx, resolve)),
        )
        .with_rejection(Persistent::save(ctx, reject)),
    )?;
    Ok(Box::new(move |outcome| {
        if let Readiness::Ready(owner) = task.readiness() {
            let resolve = task.take_callback();
            let reject = task.take_rejection();
            let policy = task.policy();
            resume(
                &host,
                &policy,
                task.application.clone(),
                owner,
                move |ctx, _| match outcome {
                    Ok(()) => match resolve {
                        Some(resolve) => resolve.restore(ctx)?.call::<_, ()>(()),
                        None => Ok(()),
                    },
                    Err(message) => match reject {
                        Some(reject) => {
                            let error = Exception::from_message(ctx.clone(), &message)?;
                            reject.restore(ctx)?.call::<_, ()>((error,))
                        }
                        None => Ok(()),
                    },
                },
            );
        }
        finish(&task);
    }))
}

/// Creates a promise settled by an actor thread without moving any QuickJS or
/// foreground-executor state off the main thread.
pub(super) fn actor_deferred<'js>(
    ctx: &Ctx<'js>,
    api: &'static str,
) -> JsResult<(Promise<'js>, ActorCompletion)> {
    let host = host(ctx, api)?;
    let (promise, resolve, reject) = ctx.promise()?;
    let task = register(
        ctx,
        TaskState::new(
            api,
            scope::current_view().map(|view| view.downgrade()),
            Some(Persistent::save(ctx, resolve)),
        )
        .with_rejection(Persistent::save(ctx, reject)),
    )?;
    let (completion, receiver) = async_channel::bounded(1);
    let running = task.clone();
    let foreground = host.foreground.scheduler_executor();
    host.foreground
        .clone()
        .spawn(async move {
            let outcome = loop {
                match receiver.try_recv() {
                    Ok(outcome) => break outcome,
                    Err(async_channel::TryRecvError::Closed) => {
                        break Err("actor stopped before completing the operation".to_owned());
                    }
                    Err(async_channel::TryRecvError::Empty) => {
                        foreground.timer(Duration::from_millis(10)).await;
                    }
                }
            };
            settle_actor_task(&running, &host, outcome);
        })
        .detach();
    Ok((promise, ActorCompletion(completion)))
}

fn settle_actor_task(task: &Rc<TaskState>, host: &Host, outcome: std::result::Result<(), String>) {
    if let Readiness::Ready(owner) = task.readiness() {
        let resolve = task.take_callback();
        let reject = task.take_rejection();
        resume(
            &host,
            &task.policy(),
            task.application.clone(),
            owner,
            move |ctx, _| match outcome {
                Ok(()) => match resolve {
                    Some(resolve) => resolve.restore(ctx)?.call::<_, ()>(()),
                    None => Ok(()),
                },
                Err(message) => match reject {
                    Some(reject) => {
                        let error = Exception::from_message(ctx.clone(), &message)?;
                        reject.restore(ctx)?.call::<_, ()>((error,))
                    }
                    None => Ok(()),
                },
            },
        );
    }
    finish(&task);
}

/// Creates a promise for one `Send` result from a socket or another actor. The
/// foreground task polls the channel on a short timer. A pending read
/// therefore cannot occupy a shared background worker needed to submit a write
/// or close request.
pub(super) fn actor_blocking<'js, T>(
    ctx: &Ctx<'js>,
    api: &'static str,
) -> JsResult<(Promise<'js>, ActorCompletion<T>)>
where
    T: for<'a> IntoJs<'a> + Send + 'static,
{
    let host = host(ctx, api)?;
    let (promise, resolve, reject) = ctx.promise()?;
    let task = register(
        ctx,
        TaskState::new(
            api,
            scope::current_view().map(|view| view.downgrade()),
            Some(Persistent::save(ctx, resolve)),
        )
        .with_rejection(Persistent::save(ctx, reject)),
    )?;
    let (completion, receiver) = async_channel::bounded(1);
    let running = task.clone();
    let foreground = host.foreground.scheduler_executor();
    host.foreground
        .clone()
        .spawn(async move {
            let outcome = loop {
                match receiver.try_recv() {
                    Ok(outcome) => break outcome,
                    Err(async_channel::TryRecvError::Closed) => {
                        break Err("actor stopped before completing the operation".to_owned());
                    }
                    Err(async_channel::TryRecvError::Empty) => {
                        foreground.timer(Duration::from_millis(10)).await;
                    }
                }
            };
            if let Readiness::Ready(owner) = running.readiness() {
                let resolve = running.take_callback();
                let reject = running.take_rejection();
                resume(
                    &host,
                    &running.policy(),
                    running.application.clone(),
                    owner,
                    move |ctx, _| match outcome {
                        Ok(value) => match resolve {
                            Some(resolve) => resolve.restore(ctx)?.call::<_, ()>((value,)),
                            None => Ok(()),
                        },
                        Err(message) => match reject {
                            Some(reject) => {
                                let error = Exception::from_message(ctx.clone(), &message)?;
                                reject.restore(ctx)?.call::<_, ()>((error,))
                            }
                            None => Ok(()),
                        },
                    },
                );
            }
            finish(&running);
        })
        .detach();
    Ok((promise, ActorCompletion(completion)))
}

/// Runs an asynchronous `HostModule` future on the background executor. Like
/// [`blocking`], this restores the owner and scope before settling the
/// promise. Cancellation or loss of the owning view leaves it pending.
pub(super) fn awaiting<'js, T>(
    ctx: &Ctx<'js>,
    api: &'static str,
    work: impl Future<Output = Result<T, String>> + Send + 'static,
) -> JsResult<Promise<'js>>
where
    T: for<'a> IntoJs<'a> + Send + 'static,
{
    let host = host(ctx, api)?;
    let (promise, resolve, reject) = ctx.promise()?;

    let task = register(
        ctx,
        TaskState::new(
            api,
            scope::current_view().map(|view| view.downgrade()),
            Some(Persistent::save(ctx, resolve)),
        )
        .with_rejection(Persistent::save(ctx, reject)),
    )?;

    let running = task.clone();
    host.foreground
        .clone()
        .spawn(async move {
            let outcome = host.background.spawn(work).await;

            if let Readiness::Ready(owner) = running.readiness() {
                let resolve = running.take_callback();
                let reject = running.take_rejection();
                resume(
                    &host,
                    &running.policy(),
                    running.application.clone(),
                    owner,
                    move |ctx, _| match outcome {
                        Ok(value) => match resolve {
                            Some(resolve) => resolve.restore(ctx)?.call::<_, ()>((value,)),
                            None => Ok(()),
                        },
                        Err(message) => match reject {
                            Some(reject) => {
                                let error = Exception::from_message(ctx.clone(), &message)?;
                                reject.restore(ctx)?.call::<_, ()>((error,))
                            }
                            None => Ok(()),
                        },
                    },
                );
            }
            finish(&running);
        })
        .detach();

    Ok(promise)
}

/// Runs `work` on the background executor and settles the promise on the main
/// thread in a fresh scope. Canceling leaves the promise pending.
///
/// For filesystem calls, check capabilities on the calling thread so a denial
/// throws at the call site. Run the system call in the background. A network
/// volume, cold disk, or large file can stall the frame and the VM. The script
/// interrupt budget cannot interrupt a blocking system call.
pub(super) fn blocking<'js, T>(
    ctx: &Ctx<'js>,
    api: &'static str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> JsResult<Promise<'js>>
where
    T: for<'a> IntoJs<'a> + Send + 'static,
{
    let host = host(ctx, api)?;
    let (promise, resolve, reject) = ctx.promise()?;

    let task = register(
        ctx,
        TaskState::new(
            api,
            scope::current_view().map(|view| view.downgrade()),
            Some(Persistent::save(ctx, resolve)),
        )
        .with_rejection(Persistent::save(ctx, reject)),
    )?;

    let running = task.clone();
    host.foreground
        .clone()
        .spawn(async move {
            let outcome = host.background.spawn(async move { work() }).await;

            if let Readiness::Ready(owner) = running.readiness() {
                let resolve = running.take_callback();
                let reject = running.take_rejection();
                resume(
                    &host,
                    &running.policy(),
                    running.application.clone(),
                    owner,
                    move |ctx, _| match outcome {
                        Ok(value) => match resolve {
                            Some(resolve) => resolve.restore(ctx)?.call::<_, ()>((value,)),
                            None => Ok(()),
                        },
                        Err(message) => match reject {
                            Some(reject) => {
                                let error = Exception::from_message(ctx.clone(), &message)?;
                                reject.restore(ctx)?.call::<_, ()>((error,))
                            }
                            None => Ok(()),
                        },
                    },
                );
            }
            finish(&running);
        })
        .detach();

    Ok(promise)
}

/// [`blocking`] with a hook that interrupts the underlying host operation.
pub(super) fn blocking_cancellable<'js, T>(
    ctx: &Ctx<'js>,
    api: &'static str,
    cancel: impl Fn() + 'static,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> JsResult<Promise<'js>>
where
    T: for<'a> IntoJs<'a> + Send + 'static,
{
    let host = host(ctx, api)?;
    let (promise, resolve, reject) = ctx.promise()?;
    let task = register(
        ctx,
        TaskState::new(
            api,
            scope::current_view().map(|view| view.downgrade()),
            Some(Persistent::save(ctx, resolve)),
        )
        .with_rejection(Persistent::save(ctx, reject))
        .with_cancellation(cancel),
    )?;

    let running = task.clone();
    let watching = task.clone();
    let monitor_background = host.background.clone();
    host.foreground
        .clone()
        .spawn(async move {
            loop {
                monitor_background.timer(Duration::from_millis(25)).await;
                match watching.readiness() {
                    Readiness::Ready(_) => {}
                    Readiness::OwnerGone => {
                        watching.cancelled.set(true);
                        watching.cancel_work();
                        watching.callback.replace(None);
                        watching.rejection.replace(None);
                        break;
                    }
                    Readiness::Cancelled => break,
                }
            }
        })
        .detach();
    host.foreground
        .clone()
        .spawn(async move {
            let outcome = host.background.spawn(async move { work() }).await;
            if let Readiness::Ready(owner) = running.readiness() {
                let resolve = running.take_callback();
                let reject = running.take_rejection();
                resume(
                    &host,
                    &running.policy(),
                    running.application.clone(),
                    owner,
                    move |ctx, _| match outcome {
                        Ok(value) => match resolve {
                            Some(resolve) => resolve.restore(ctx)?.call::<_, ()>((value,)),
                            None => Ok(()),
                        },
                        Err(message) => match reject {
                            Some(reject) => {
                                let error = Exception::from_message(ctx.clone(), &message)?;
                                reject.restore(ctx)?.call::<_, ()>((error,))
                            }
                            None => Ok(()),
                        },
                    },
                );
            }
            finish(&running);
        })
        .detach();

    Ok(promise)
}

const MAX_OUTSTANDING_TASKS_PER_RUNTIME: usize = 1024;

fn register<'js>(ctx: &Ctx<'js>, task: TaskState) -> JsResult<Rc<TaskState>> {
    try_register(task).map_err(|message| Exception::throw_range(ctx, &message))
}

fn try_register(task: TaskState) -> std::result::Result<Rc<TaskState>, String> {
    let runtime = task.runtime.as_ptr();
    let outstanding = TASKS.with_borrow(|tasks| {
        tasks
            .values()
            .filter(|running| running.runtime.as_ptr() == runtime)
            .count()
    });
    if outstanding >= MAX_OUTSTANDING_TASKS_PER_RUNTIME {
        return Err(format!(
            "{} exceeded the per-runtime outstanding host task limit of {MAX_OUTSTANDING_TASKS_PER_RUNTIME}",
            task.api
        ));
    }
    Ok(register_unchecked(task))
}

fn register_unchecked(task: TaskState) -> Rc<TaskState> {
    let task = Rc::new(task);
    TASKS.with_borrow_mut(|tasks| tasks.insert(task.id, task.clone()));
    task
}

/// Marks the task finished and removes it immediately so the registry does not
/// accumulate expired timers.
fn finish(task: &Rc<TaskState>) {
    task.done.set(true);
    task.callback.replace(None);
    task.cancellation.replace(None);
    task.policy.replace(None);
    TASKS.with_borrow_mut(|tasks| tasks.remove(&task.id));
}

/// Cancels a task before the next timer tick or sleep resolution. A canceled
/// sleep leaves its promise pending.
///
/// JavaScript cannot interrupt a running promise chain. Canceling `cx.spawn`
/// stops the runtime from adopting its outcome. The chain can still run until
/// its next host-managed await point checks ownership and cancellation.
fn cancel(id: TaskId) {
    let Some(task) = TASKS.with_borrow_mut(|tasks| tasks.remove(&id)) else {
        return;
    };
    tracing::trace!("cancelled {} (task {id})", task.api);
    task.cancelled.set(true);
    task.done.set(true);
    task.cancel_work();
    task.callback.replace(None);
    task.rejection.replace(None);
    task.policy.replace(None);
}

/// Returns true once the task finishes or is canceled and leaves the registry.
fn is_done(id: TaskId) -> bool {
    TASKS.with_borrow(|tasks| tasks.get(&id).is_none_or(|task| task.done.get()))
}

// ---------------------------------------------------------------------------
// Arguments and diagnostics
// ---------------------------------------------------------------------------

/// Reads `opts.owner`. The current view is the default. Pass `null` for work
/// that must outlive the view. Reject other views because the engine can
/// resolve only the current script instance to an entity. Choosing the wrong
/// owner could leave tasks running after a panel closed.
fn owner_from_options<'js>(
    ctx: &Ctx<'js>,
    opts: Option<&Value<'js>>,
) -> JsResult<Option<WeakEntity<ScriptView>>> {
    let current = scope::current_view();
    let default = || Ok(current.as_ref().map(Entity::downgrade));

    let Some(options) = opts.and_then(Value::as_object) else {
        return default();
    };
    let owner: Value = options.get("owner")?;
    if owner.is_undefined() {
        return default();
    }
    if owner.is_null() {
        return Ok(None);
    }

    let Some(owner) = owner.as_object() else {
        return Err(Exception::throw_type(
            ctx,
            "opts.owner must be a view instance, or null for a task that outlives every view",
        ));
    };

    let is_current = current
        .as_ref()
        .and_then(|view| scope::with_current_app(|app| view.read(app).object().clone()))
        .and_then(|object| object.restore(ctx).ok())
        .is_some_and(|object| &object == owner);

    if is_current {
        default()
    } else {
        Err(Exception::throw_type(
            ctx,
            "opts.owner must be the view that is running, or null; a task cannot yet be owned \
             by another view",
        ))
    }
}

fn duration(ctx: &Ctx<'_>, api: &str, ms: f64) -> JsResult<Duration> {
    if !ms.is_finite() || ms < 0.0 {
        return Err(Exception::throw_type(
            ctx,
            &format!("{api} expects a non-negative number of milliseconds, got {ms}"),
        ));
    }
    Duration::try_from_secs_f64(ms / 1000.0).map_err(|_| {
        Exception::throw_range(
            ctx,
            &format!("{api} milliseconds are outside the supported duration range"),
        )
    })
}

fn outside_host_call(ctx: &Ctx<'_>, api: &str) -> rquickjs::Error {
    Exception::throw_type(
        ctx,
        &format!(
            "{api} was called with no host call in progress. It needs the window and app of \
             a live call, so call it from render, from an event handler, or from a task the \
             scheduler resumed — not from a bare promise callback."
        ),
    )
}

/// Formats a thrown value with the message first and the script stack after
/// it.
fn describe_value<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> String {
    if let Some(exception) = value.as_exception() {
        let message = exception.message().unwrap_or_else(|| "error".to_owned());
        return match exception.stack() {
            Some(stack) => format!("{message}\n{stack}"),
            None => message,
        };
    }

    if let Some(text) = value.as_string().and_then(|text| text.to_string().ok()) {
        return text;
    }

    match ctx.json_stringify(value.clone()) {
        Ok(Some(text)) => text.to_string().unwrap_or_else(|_| format!("{value:?}")),
        _ => format!("{value:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ViewObject;
    use gpui::{AppContext as _, TestAppContext, VisualTestContext};
    use rquickjs::{Context as JsContext, Object};
    use std::ops::Deref as _;

    fn context() -> (JsRuntime, JsContext) {
        let runtime = JsRuntime::new().expect("runtime");
        let context = rquickjs::Context::full(&runtime).expect("context");
        (runtime, context)
    }

    /// Installs the scheduler's global functions without loading the full
    /// prelude.
    fn install_module(ctx: &Ctx<'_>) {
        let module = Object::new(ctx.clone()).expect("module");
        install(ctx, &module).expect("install");
        ctx.globals().set("gpui", module).expect("globals");

        // Supply the `__context_members` factory that `context_object`
        // normally gets from the prelude.
        ctx.eval::<Value, _>(
            "globalThis.__gpui = { __context_members: (check) => ({ theme: () => (check(), null) }) };",
        )
        .expect("context members");
    }

    /// Resolving a promise queues the `then` callback. The host must drain the
    /// queue to run it.
    #[test]
    fn drain_jobs_runs_pending_promise_callbacks() {
        let (runtime, context) = context();

        context.with(|ctx| {
            ctx.eval::<Value, _>(
                r#"
                globalThis.resumed = false;
                globalThis.settle = null;
                globalThis.promise = new Promise((resolve) => { globalThis.settle = resolve; })
                    .then(() => { globalThis.resumed = true; });
                "#,
            )
            .expect("eval");
            ctx.eval::<Value, _>("settle()").expect("settle");

            assert!(
                !ctx.globals().get::<_, bool>("resumed").expect("resumed"),
                "a reaction must not run before the host drains the queue"
            );
        });

        drain_jobs(&runtime);

        context.with(|ctx| {
            assert!(
                ctx.globals().get::<_, bool>("resumed").expect("resumed"),
                "draining must run the queued reaction"
            );
        });
    }

    #[test]
    fn drain_jobs_returns_when_the_queue_is_empty() {
        let (runtime, context) = context();
        context.with(|ctx| {
            ctx.eval::<Value, _>("globalThis.x = 1").expect("eval");
        });
        drain_jobs(&runtime);
    }

    #[test]
    fn actor_completion_can_cross_an_actor_thread() {
        fn assert_send<T: Send>() {}
        assert_send::<ActorCompletion>();
    }

    /// `cx.sleep` needs a host call to obtain the window handle and executors.
    #[test]
    fn sleep_outside_a_host_call_reports_clearly() {
        let (_runtime, context) = context();

        let message = context.with(|ctx| {
            install_module(&ctx);

            let error = ctx
                .eval::<Value, _>("__sleep(10)")
                .expect_err("sleep must refuse to schedule");
            describe(&ctx, error)
        });

        assert!(message.contains("cx.sleep(ms)"), "{message}");
    }

    #[test]
    fn a_negative_delay_is_refused() {
        let (_runtime, context) = context();

        let message = context.with(|ctx| {
            install_module(&ctx);

            let error = ctx
                .eval::<Value, _>("__sleep(-1)")
                .expect_err("a negative delay must be refused");
            describe(&ctx, error)
        });

        assert!(message.contains("non-negative"), "{message}");
    }

    /// The `__spawn` binding can start work without a view or window. A
    /// rejected promise must still mark the task as done.
    #[test]
    fn spawn_adopts_a_rejected_promise() {
        let (runtime, context) = context();

        context.with(|ctx| {
            install_module(&ctx);
            ctx.eval::<Value, _>(
                "globalThis.handle = __spawn(async () => { throw new Error(\"boom\"); });",
            )
            .expect("spawn");

            assert!(
                !ctx.eval::<bool, _>("handle.is_done()").expect("is_done"),
                "an adopted promise is still pending until the queue is drained"
            );
        });

        drain_jobs(&runtime);

        context.with(|ctx| {
            assert!(
                ctx.eval::<bool, _>("handle.is_done()").expect("is_done"),
                "the rejection handler must settle the task"
            );
        });
    }

    #[test]
    fn spawn_settles_on_a_resolved_promise() {
        let (runtime, context) = context();

        context.with(|ctx| {
            install_module(&ctx);
            ctx.eval::<Value, _>(
                r#"
                globalThis.ran = false;
                globalThis.handle = __spawn(async () => { globalThis.ran = true; });
                "#,
            )
            .expect("spawn");

            assert!(
                ctx.globals().get::<_, bool>("ran").expect("ran"),
                "the body runs synchronously up to its first await"
            );
            assert!(!ctx.eval::<bool, _>("handle.is_done()").expect("is_done"));
        });

        drain_jobs(&runtime);

        context.with(|ctx| {
            assert!(ctx.eval::<bool, _>("handle.is_done()").expect("is_done"));
        });
    }

    /// A synchronous exception in the task body is reported like a promise
    /// rejection instead of propagating to the caller.
    #[test]
    fn spawn_survives_a_body_that_throws_at_once() {
        let (_runtime, context) = context();

        context.with(|ctx| {
            install_module(&ctx);
            ctx.eval::<Value, _>(
                "globalThis.handle = __spawn(() => { throw new Error(\"boom\"); });",
            )
            .expect("spawn must absorb the throw");

            assert!(ctx.eval::<bool, _>("handle.is_done()").expect("is_done"));
        });
    }

    #[test]
    fn a_cancelled_spawn_reports_itself_done() {
        let (_runtime, context) = context();

        context.with(|ctx| {
            install_module(&ctx);
            ctx.eval::<Value, _>(
                "globalThis.handle = __spawn(async () => { await Promise.resolve(); });",
            )
            .expect("spawn");

            assert!(!ctx.eval::<bool, _>("handle.is_done()").expect("is_done"));
            ctx.eval::<Value, _>("handle.cancel()").expect("cancel");
            assert!(ctx.eval::<bool, _>("handle.is_done()").expect("is_done"));
        });
    }

    /// Reject a different view as the owner. Ignoring it could let the task
    /// outlive that view.
    #[test]
    fn an_unknown_owner_is_refused() {
        let (_runtime, context) = context();

        let message = context.with(|ctx| {
            install_module(&ctx);
            let error = ctx
                .eval::<Value, _>("__spawn(async () => {}, { owner: {} })")
                .expect_err("an unrelated owner must be refused");
            describe(&ctx, error)
        });

        assert!(message.contains("opts.owner"), "{message}");
    }

    #[test]
    fn a_cancelled_task_never_becomes_ready() {
        let task = register_unchecked(TaskState::new("test", None, None));
        assert!(matches!(task.readiness(), Readiness::Ready(None)));
        assert!(!is_done(task.id));

        cancel(task.id);

        assert!(
            matches!(task.readiness(), Readiness::Cancelled),
            "a cancelled timer must not fire on its next tick"
        );
        assert!(is_done(task.id), "a cancelled task reports itself done");
        assert!(
            TASKS.with_borrow(|tasks| !tasks.contains_key(&task.id)),
            "cancelling reaps the registry entry"
        );
    }

    #[test]
    fn a_finished_task_is_reaped() {
        let task = register_unchecked(TaskState::new("test", None, None));
        finish(&task);

        assert!(is_done(task.id));
        assert!(TASKS.with_borrow(|tasks| !tasks.contains_key(&task.id)));
        // `is_done` also returns true for an unknown ID.
        assert!(is_done(task.id + 10_000));
    }

    #[test]
    fn shutting_down_one_runtime_keeps_another_runtimes_tasks() {
        let first = ShellRuntime::new_isolated().expect("first runtime");
        let second = ShellRuntime::new_isolated().expect("second runtime");
        let first_task =
            register_unchecked(TaskState::new("first", None, None).with_runtime(&first));
        let second_task =
            register_unchecked(TaskState::new("second", None, None).with_runtime(&second));

        shutdown(&first);

        assert!(is_done(first_task.id));
        assert!(
            !is_done(second_task.id),
            "dropping one runtime cancelled another runtime's task"
        );
        finish(&second_task);
    }

    #[test]
    fn cancelling_one_policy_keeps_other_applications_tasks() {
        let first_policy = Rc::new(Policy::default());
        let second_policy = Rc::new(Policy::default());
        let first = TaskState::new("first", None, None);
        first.policy.replace(Some(first_policy.clone()));
        let first = register_unchecked(first);
        let second = TaskState::new("second", None, None);
        second.policy.replace(Some(second_policy.clone()));
        let second = register_unchecked(second);

        cancel_policy(&first_policy);

        assert!(matches!(first.readiness(), Readiness::Cancelled));
        assert!(matches!(second.readiness(), Readiness::Ready(None)));
        finish(&second);
    }

    #[test]
    fn reload_ownership_follows_generation_not_task_creation_order() {
        let reloaded_policy = Rc::new(Policy::default());
        let other_policy = Rc::new(Policy::default());
        let old_generation = ApplicationGeneration::new(1);
        let replacement_generation = ApplicationGeneration::new(2);

        // An event from the old generation can create a task after the
        // replacement starts work. Task IDs alone can't distinguish the
        // generations.
        let replacement = TaskState::new("replacement", None, None)
            .with_application(replacement_generation.clone());
        replacement.policy.replace(Some(reloaded_policy.clone()));
        let replacement = register_unchecked(replacement);

        let old =
            TaskState::new("reentrant old", None, None).with_application(old_generation.clone());
        old.policy.replace(Some(reloaded_policy.clone()));
        let old = register_unchecked(old);
        let unrelated_generation = ApplicationGeneration::new(3);
        let unrelated =
            TaskState::new("unrelated", None, None).with_application(unrelated_generation);
        unrelated.policy.replace(Some(other_policy));
        let unrelated = register_unchecked(unrelated);

        cancel_application_generation(&old_generation);
        assert!(matches!(old.readiness(), Readiness::Cancelled));
        assert!(matches!(replacement.readiness(), Readiness::Ready(None)));
        assert!(matches!(unrelated.readiness(), Readiness::Ready(None)));

        cancel_application_generation(&replacement_generation);
        assert!(matches!(replacement.readiness(), Readiness::Cancelled));
        assert!(matches!(unrelated.readiness(), Readiness::Ready(None)));
        finish(&unrelated);
    }

    #[gpui::test]
    fn cancelling_a_policy_drops_its_queued_render_drain(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let runtime = ShellRuntime::new_isolated().expect("runtime");
        cx.update(|cx| runtime.set_global(cx));
        runtime
            .with_js(|ctx| {
                ctx.globals().set("deferred_drain_ran", false)?;
                ctx.eval::<(), _>(
                    "Promise.resolve().then(() => { globalThis.deferred_drain_ran = true; });",
                )
            })
            .expect("queue promise job");
        assert!(runtime.js_runtime.is_job_pending());

        let object = runtime.context.with(|ctx| {
            ViewObject::unscoped(Persistent::save(
                &ctx,
                Object::new(ctx.clone()).expect("object"),
            ))
        });
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);
        let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime.clone(), object)));
        let weak_view = view.downgrade();
        let policy = Rc::new(Policy::default());

        context.update(|window, cx| {
            drain_after_render(&runtime, view.clone(), policy.clone(), window, cx)
        });
        cancel_policy(&policy);
        drop(view);
        context.update(|_, _| {});

        assert_eq!(
            Rc::strong_count(&policy),
            1,
            "a cancelled render drain retained the unloaded plugin policy"
        );
        assert!(
            weak_view.upgrade().is_none(),
            "a queued render drain retained the unloaded plugin view"
        );
        context.run_until_parked();
        let ran = runtime
            .with_js(|ctx| ctx.globals().get::<_, bool>("deferred_drain_ran"))
            .expect("read marker");
        assert!(!ran, "a cancelled policy resumed its queued promise job");

        std::mem::forget(runtime);
    }

    /// Skip work after the panel closes (§12.3). Losing the owner is distinct
    /// from calling `cancel`.
    #[gpui::test]
    async fn a_task_whose_owner_is_gone_is_skipped(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;

        let runtime = ShellRuntime::new_isolated().expect("runtime");
        let object = runtime.context.with(|ctx| {
            ViewObject::unscoped(Persistent::save(
                &ctx,
                Object::new(ctx.clone()).expect("object"),
            ))
        });

        let view = cx.update(|cx| cx.new(|_| ScriptView::new(runtime.clone(), object)));
        let task = register_unchecked(TaskState::new("test", Some(view.downgrade()), None));
        assert!(matches!(task.readiness(), Readiness::Ready(Some(_))));

        drop(view);
        cx.update(|_| {});

        assert!(matches!(task.readiness(), Readiness::OwnerGone));
        finish(&task);

        // Keep the runtime alive through test teardown. GPUI controls when it
        // drops the view. If the runtime drops before the view's `Persistent`
        // value, releasing that value aborts the process.
        std::mem::forget(runtime);
    }
}

#[cfg(test)]
struct Empty;

#[cfg(test)]
impl gpui::Render for Empty {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

#[cfg(test)]
mod policy_capture_tests {
    use super::*;
    use crate::capability::Capabilities;

    /// A plugin can start work before it has a view. Its tasks must capture
    /// the current policy at creation even without a view owner. Looking up
    /// the default when they resume could give them the host application's
    /// permissions.
    #[test]
    fn a_task_records_the_policy_it_was_created_under() {
        let plugin = crate::policy::Policy::new().with_capabilities(
            Capabilities::new().read_roots([std::path::PathBuf::from("/tmp/p")]),
        );
        crate::policy::set_default(plugin);
        let expected = crate::policy::default();

        let task = TaskState::new("test", None, None);
        assert!(Rc::ptr_eq(&task.policy(), &expected));

        // Changing the host's default must not change the task's policy.
        crate::policy::set_default(crate::policy::Policy::new());
        assert!(task.policy().capabilities().has_read_access());
        assert!(!crate::policy::default().capabilities().has_read_access());
    }

    #[test]
    fn an_unrepresentable_duration_is_a_js_error_not_a_host_panic() {
        let runtime = JsRuntime::new().expect("runtime");
        let context = rquickjs::Context::full(&runtime).expect("context");

        context.with(|ctx| {
            duration(&ctx, "timer", 1e308).expect_err("duration must be bounded");
        });
    }
}
