//! Sandbox policy for JavaScript features, process access, and resource limits
//! (design doc §19).
//!
//! # Installation order
//!
//! Call [`install`] after installing the prelude, `host`, and `scheduler`
//! globals but before evaluating any application module. Later setup could
//! otherwise restore a withheld global. Running application code first would
//! expose `eval` and mutable built-in prototypes.
//!
//! This module restricts dynamic code, freezes shared prototypes, and supplies
//! stubs for unavailable globals. It also checks capabilities for `process`
//! operations. `fs/promises` uses [`super::host`] and the same
//! [`crate::capability::Capabilities`] resolver.
//!
//! `AppModules` confines static and dynamic imports to the application and its
//! declared dependency roots. Dynamic `import()` remains available for lazy
//! loading (§18.2).
//!
//! # Resource limits
//!
//! The engine applies these limits when it creates the runtime:
//!
//! ```ignore
//! js_runtime.set_memory_limit(sandbox::memory_limit_bytes());
//! js_runtime.set_max_stack_size(sandbox::max_stack_size_bytes());
//! js_runtime.set_interrupt_handler(Some(Box::new(sandbox::interrupt_handler())));
//! ```
//!
//! The runtime still needs the QuickJS `Eval` intrinsic for `Ctx::eval` to run
//! the prelude and sandbox setup. [`WITHHOLD_DYNAMIC_CODE`] restricts the
//! JavaScript API rather than removing the intrinsic. Omitting it would
//! require loading this code as modules or precompiled bytecode.

use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use rquickjs::{
    Ctx, Exception, Function, IntoJs, Object, Promise, Result as JsResult, Value,
    function::{Args, Func, Opt, Rest},
};

use crate::{
    capability::CapabilityError,
    scope::{self, ScopePhase},
};

use super::{host, scheduler};

/// Applies the sandbox policy to one context at the end of `install_globals`.
pub fn install(ctx: &Ctx<'_>) -> JsResult<()> {
    install_absent_globals(ctx)?;

    if !is_development_mode() {
        ctx.eval::<(), _>(WITHHOLD_DYNAMIC_CODE)?;

        // After the constructor swap above, so the replacement is the thing that
        // gets frozen in place.
        if STRICT_BUILTINS.load(Ordering::Relaxed) {
            ctx.eval::<(), _>(FREEZE_BUILTINS)?;
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Policy switches
// ---------------------------------------------------------------------------

static STRICT_BUILTINS: AtomicBool = AtomicBool::new(true);
static DEVELOPMENT_MODE: AtomicBool = AtomicBool::new(false);

// These switches affect contexts created after the setting changes.

/// Sets whether to freeze shared built-in prototypes. Freezing is on by
/// default. Call this before creating [`crate::ShellRuntime`].
///
/// Plugins share a VM (§27). Adding an enumerable property to
/// `Object.prototype` would change `for...in` for every plugin and the shell
/// prelude. Freezing prevents this, but libraries that patch `Array.prototype`
/// can fail at import time with a `TypeError`. Turning off freezing leaves the
/// rest of the sandbox in place.
#[allow(dead_code)]
pub fn set_strict_builtins(enabled: bool) {
    STRICT_BUILTINS.store(enabled, Ordering::Relaxed);
}

/// Configures development mode for `--dev`. It allows `eval` and the
/// `Function` constructor and leaves built-in prototypes writable for
/// debugging. Filesystem and process operations still require the same
/// capability grants.
///
/// The host must display a development mode indicator as long as this setting
/// is on (§19.4).
#[allow(dead_code)]
pub fn set_development_mode(enabled: bool) {
    DEVELOPMENT_MODE.store(enabled, Ordering::Relaxed);
}

pub fn is_development_mode() -> bool {
    DEVELOPMENT_MODE.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// Language trimming
// ---------------------------------------------------------------------------

/// Restricts dynamic code compilation in JavaScript. Delete `globalThis.eval`
/// rather than installing a throwing stub so feature detection sees it as
/// absent.
///
/// Replace `Function` but preserve its prototype for `instanceof`, `call`,
/// `apply`, and `bind`. The replacement throws on construction. Update the
/// constructors on ordinary, async, generator, and async generator function
/// prototypes as well. These are separate references to compiler entry points.
/// The engine still uses QuickJS's `Eval` intrinsic internally.
const WITHHOLD_DYNAMIC_CODE: &str = r#"
(() => {
  const hint = "the shell sandbox withholds dynamic code; run the host with --dev to allow it";
  const deny = (label) => function () {
    throw new TypeError(`${label} is disabled: ${hint}`);
  };

  const replaceConstructor = (holder, value) => {
    // `GeneratorFunction.prototype.constructor` is non-writable but
    // configurable, so plain assignment is not enough.
    Object.defineProperty(Object.getPrototypeOf(holder), "constructor", {
      value,
      writable: true,
      enumerable: false,
      configurable: true,
    });
  };

  const blocked = deny("the Function constructor");
  blocked.prototype = Function.prototype;

  replaceConstructor(function () {}, blocked);
  replaceConstructor(async function () {}, deny("the AsyncFunction constructor"));
  replaceConstructor(function* () {}, deny("the GeneratorFunction constructor"));
  replaceConstructor(async function* () {}, deny("the AsyncGeneratorFunction constructor"));

  globalThis.Function = blocked;
  delete globalThis.eval;
})();
"#;

/// Freezes shared prototypes after [`WITHHOLD_DYNAMIC_CODE`] replaces the
/// constructors. Freezing them first would prevent replacement.
const FREEZE_BUILTINS: &str = r#"
(() => {
  for (const proto of [
    Object.prototype,
    Array.prototype,
    Function.prototype,
    String.prototype,
    Number.prototype,
  ]) {
    Object.freeze(proto);
  }
})();
"#;

/// Unavailable globals with errors that suggest a replacement (§2.1 and
/// §19.1). Leave browser names like `window`, `document`, and `localStorage`
/// out of the stub list. Bundles use checks like `typeof window ===
/// "undefined"` to select non-browser code. A throwing getter would break that
/// check.
const ABSENT_GLOBALS: &[(&str, &str)] = &[
    ("setTimeout", "use cx.timer.after(ms, callback)"),
    ("setInterval", "use cx.timer.every(ms, callback)"),
    (
        "clearTimeout",
        "cancel the handle returned by cx.timer.after",
    ),
    (
        "clearInterval",
        "cancel the handle returned by cx.timer.every",
    ),
    ("require", "this runtime uses ES modules; use `import`"),
];

/// Installs throwing stubs for names not already provided by another
/// subsystem.
fn install_absent_globals(ctx: &Ctx<'_>) -> JsResult<()> {
    let globals = ctx.globals();
    for (name, hint) in ABSENT_GLOBALS {
        if globals.contains_key(*name)? {
            continue;
        }

        let message = format!("`{name}` is not available in the shell: {hint}");
        globals.set(
            *name,
            Func::from(move |ctx: Ctx<'_>| -> JsResult<()> {
                Err(Exception::throw_type(&ctx, &message))
            }),
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Capability-gated process access
// ---------------------------------------------------------------------------

/// Runs a command for `process.run` and returns a promise for its status,
/// standard output, and standard error. `process` is available as both a
/// global and a module. Both use the same capability checks. As with
/// filesystem APIs, operations remain visible without a grant so the error can
/// identify the missing manifest setting.
///
/// Check permission on the calling thread so a denial throws at the call site.
/// Run the bounded command on the background executor and settle the promise
/// on the main thread. Waiting for a child process here would block both the
/// frame and the VM beyond the reach of the script interrupt handler. Capture
/// output rather than writing to the host's console.
fn run<'js>(ctx: Ctx<'js>, command: String, args: Opt<Vec<String>>) -> JsResult<Promise<'js>> {
    if !host::capabilities().may_run(&command) {
        return Err(Exception::throw_type(
            &ctx,
            &CapabilityError::ExecuteDenied(command).to_string(),
        ));
    }

    let args = args.0.unwrap_or_default();
    let cancellation = crate::process::Cancellation::new();
    let worker_cancellation = cancellation.clone();
    scheduler::blocking_cancellable(
        &ctx,
        "process.run(command, args)",
        move || cancellation.cancel(),
        move || {
            crate::process::run_bounded(
                &command,
                &args,
                crate::process::Limits::default(),
                worker_cancellation,
            )
        },
    )
}

fn next_tick<'js>(ctx: Ctx<'js>, callback: Function<'js>, args: Rest<Value<'js>>) -> JsResult<()> {
    let mut deferred = Args::new(ctx, args.len());
    for argument in args.0 {
        deferred.push_arg(argument)?;
    }
    callback.defer_arg(deferred)
}

/// Converts the command status and captured streams to a JavaScript object on
/// the main thread. Only the Rust result crosses threads.
impl<'js> IntoJs<'js> for crate::process::Output {
    fn into_js(self, ctx: &Ctx<'js>) -> JsResult<Value<'js>> {
        let object = Object::new(ctx.clone())?;
        object.set("code", self.code)?;
        object.set("stdout", self.stdout)?;
        object.set("stderr", self.stderr)?;
        Ok(object.into_value())
    }
}

pub(super) fn install_process(ctx: &Ctx<'_>) -> JsResult<()> {
    let process = Object::new(ctx.clone())?;

    process.set("run", Func::from(run))?;
    process.set("nextTick", Func::from(next_tick))?;

    process.set(
        "exit",
        Func::from(|ctx: Ctx<'_>, code: Opt<i32>| -> JsResult<()> {
            let capabilities = host::capabilities();
            if !capabilities.may_exit() {
                return Err(Exception::throw_type(
                    &ctx,
                    "process.exit() is not granted; set capabilities.process.exit to true in the manifest",
                ));
            }

            // Only the host can decide whether to exit. A plugin mustn't
            // terminate the process while the host may have unsaved work. If
            // the host granted exit but installed no handler, report the
            // missing handler.
            let Some(handler) = crate::runtime::exit_handler() else {
                return Err(Exception::throw_message(
                    &ctx,
                    "process.exit() is granted but this host installed no handler for it; \
                     a host that grants exit has to say what exit means \
                     (gpui_shell::on_exit_request)",
                ));
            };

            let request =
                crate::runtime::ExitRequest::new(code.0.unwrap_or(0), crate::scope::current_view());
            crate::scope::with_current(|window, cx| handler(request, window, cx)).ok_or_else(|| {
                Exception::throw_type(
                    &ctx,
                    "process.exit() needs a live host call; call it from init(), an event \
                     handler or a task",
                )
            })
        }),
    )?;

    process.set("platform", std::env::consts::OS)?;
    process.set("arch", std::env::consts::ARCH)?;
    ctx.globals().set("process", process)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Resource limits
// ---------------------------------------------------------------------------

/// Returns the heap limit per runtime (§19.3). The limit lets a script catch
/// an allocation failure before a leak exhausts host memory.
#[allow(dead_code)]
pub fn memory_limit_bytes() -> usize {
    256 * 1024 * 1024
}

/// Returns the 1 MiB interpreter stack limit. Deep recursion should raise
/// a `RangeError` rather than exhaust the native stack and abort the host
/// process.
#[allow(dead_code)]
pub fn max_stack_size_bytes() -> usize {
    1024 * 1024
}

/// Execution time limits per host call. Tests can use shorter deadlines
/// without making the production values part of the API.
#[derive(Clone, Copy)]
struct Budgets {
    /// The shorter deadline for render and layout. Both run during a frame.
    render: Duration,
    /// An event handler may legitimately do real work before it returns.
    event: Duration,
    /// The deadline for module evaluation outside a call scope at startup.
    detached: Duration,
}

impl Default for Budgets {
    fn default() -> Self {
        Self {
            render: Duration::from_millis(50),
            event: Duration::from_millis(500),
            detached: Duration::from_secs(5),
        }
    }
}

/// Builds the deadline handler for `Runtime::set_interrupt_handler`. QuickJS
/// polls it during execution and unwinds when it returns `true`.
///
/// Each host call has its own budget. [`scope::enter`] identifies render,
/// layout, event, and task calls. [`begin_host_execution`] identifies unscoped
/// prelude and module evaluations. A new call restarts the clock so the same
/// handler can enforce different budgets.
#[allow(dead_code)]
pub fn interrupt_handler() -> impl FnMut() -> bool + 'static {
    deadline(Budgets::default())
}

thread_local! {
    /// Monotonic identity for host-initiated evaluations that have no GPUI call
    /// scope. Scoped calls already carry their own generation in `scope`.
    static DETACHED_EXECUTION: Cell<u64> = const { Cell::new(0) };
}

/// Starts a host call into JavaScript. Prelude and module evaluations have no
/// GPUI scope, so [`scope::current_generation`] cannot distinguish them.
/// Advance the epoch to give each its own budget. Scoped calls use their scope
/// generation so nested helpers cannot reset the tighter deadline.
pub(super) fn begin_host_execution() {
    DETACHED_EXECUTION.with(|epoch| {
        epoch.set(
            epoch
                .get()
                .checked_add(1)
                .expect("gpui-shell exhausted detached execution epochs"),
        );
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExecutionWindow {
    Scoped(u64),
    Detached(u64),
}

fn deadline(budgets: Budgets) -> impl FnMut() -> bool + 'static {
    let mut window = None;
    let mut started = Instant::now();

    move || {
        let current = match scope::current_generation() {
            Some(generation) => ExecutionWindow::Scoped(generation),
            None => DETACHED_EXECUTION.with(|epoch| ExecutionWindow::Detached(epoch.get())),
        };
        if window != Some(current) {
            window = Some(current);
            started = Instant::now();
        }

        let budget = match scope::current_phase() {
            Some(ScopePhase::Render | ScopePhase::Layout) => budgets.render,
            Some(ScopePhase::Event | ScopePhase::Task) => budgets.event,
            None => budgets.detached,
        };

        started.elapsed() > budget
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard};

    use rquickjs::{Context as JsContext, Runtime as JsRuntime, Value};

    use super::*;

    /// Serializes tests that change the process-wide policy flags. Reset the
    /// defaults after acquiring the lock so the previous test's settings don't
    /// affect this one.
    fn policy() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        set_development_mode(false);
        set_strict_builtins(true);
        guard
    }

    /// Creates a full context and then applies the sandbox policy in the same
    /// order as the engine.
    fn sandboxed() -> (JsRuntime, JsContext) {
        let runtime = JsRuntime::new().unwrap();
        let context = JsContext::full(&runtime).unwrap();
        context.with(|ctx| {
            install_process(&ctx).unwrap();
            install(&ctx).unwrap();
        });
        (runtime, context)
    }

    /// Returns the exception message or `None` if the script completes
    /// normally.
    fn rejection(context: &JsContext, source: &str) -> Option<String> {
        context.with(|ctx| {
            let result = ctx.eval::<Value, _>(source);
            result.err()?;
            let caught = ctx.catch();
            Some(
                caught
                    .as_exception()
                    .and_then(|exception| exception.message())
                    .unwrap_or_else(|| format!("{caught:?}")),
            )
        })
    }

    #[test]
    fn eval_is_withheld_and_returns_under_development_mode() {
        let _policy = policy();

        let (_runtime, context) = sandboxed();
        assert!(rejection(&context, "eval('1 + 1')").is_some());
        // The host calls `JS_Eval` directly. It doesn't need the global
        // `eval`.
        let still_works: i32 = context.with(|ctx| ctx.eval("1 + 1").unwrap());
        assert_eq!(still_works, 2);

        set_development_mode(true);
        let (_runtime, dev) = sandboxed();
        let evaluated: i32 = dev.with(|ctx| ctx.eval("eval('1 + 1')").unwrap());
        assert_eq!(evaluated, 2);
    }

    #[test]
    fn every_function_constructor_is_closed_as_an_eval_path() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();

        for source in [
            "new Function('return 1')()",
            "Function('return 1')()",
            "(function () {}).constructor('return 1')()",
            "(() => {}).constructor('return 1')()",
            "(async function () {}).constructor('return 1')",
            "(function* () {}).constructor('return 1')",
            "(async function* () {}).constructor('return 1')",
        ] {
            assert!(
                rejection(&context, source).is_some(),
                "`{source}` is a way back to a compiler"
            );
        }
    }

    #[test]
    fn the_function_stub_keeps_the_ordinary_uses_of_function_working() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();

        let intact: bool = context
            .with(|ctx| {
                ctx.eval(
                    "((f) => f instanceof Function && f.call(null, 1) === 1 && \
                      typeof f.bind(null) === 'function')((x) => x)",
                )
            })
            .unwrap();
        assert!(intact);
    }

    #[test]
    fn strict_builtins_defeat_prototype_pollution() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();

        // Modules run in strict mode. Assigning to a frozen prototype throws a
        // `TypeError`.
        assert!(rejection(&context, "Object.prototype.polluted = 1;").is_some());
        assert!(rejection(&context, "Array.prototype.first = () => 1;").is_some());

        // Outside strict mode the same assignment fails silently. Check that
        // it didn't add the property.
        let leaked: bool = context
            .with(|ctx| {
                let mut options = rquickjs::context::EvalOptions::default();
                options.strict = false;
                ctx.eval_with_options(
                    "Object.prototype.polluted = 1; ({}).polluted !== undefined",
                    options,
                )
            })
            .unwrap();
        assert!(!leaked);
    }

    #[test]
    fn the_freeze_is_switchable_for_hosts_that_need_it() {
        let _policy = policy();
        set_strict_builtins(false);
        let (_runtime, context) = sandboxed();

        let patched: bool = context
            .with(|ctx| {
                ctx.eval(
                    "Array.prototype.first = function () { return this[0]; }; \
                                  [7].first() === 7",
                )
            })
            .unwrap();
        assert!(patched);

        // Allowing prototype changes must not enable dynamic compilation.
        assert!(rejection(&context, "new Function('return 1')").is_some());
    }

    #[test]
    fn process_run_refuses_without_a_grant_and_names_the_manifest_key() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();

        let message = rejection(&context, "process.run('git', ['status'])")
            .expect("process.run must refuse an undeclared command");
        assert!(
            message.contains("capabilities.fs.execute"),
            "the refusal must name the key to declare, got: {message}"
        );
        assert!(message.contains("git"), "and the command, got: {message}");
    }

    #[test]
    fn filesystem_access_does_not_grant_process_exit() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();
        crate::capability::install(
            crate::capability::Capabilities::new().read_roots([std::env::temp_dir()]),
        );
        crate::runtime::clear_exit_handler();

        let message = rejection(&context, "process.exit(0)")
            .expect("filesystem access must not grant process.exit");
        assert!(
            message.contains("capabilities.process.exit"),
            "the refusal must name the key to declare, got: {message}"
        );
    }

    /// An exit grant lets a script request an exit. Without a host handler to
    /// receive the request, `process.exit` must report an error.
    #[test]
    fn a_granted_exit_without_a_handler_says_so_rather_than_succeeding() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();
        crate::capability::install(crate::capability::Capabilities::new().exit(true));
        crate::runtime::clear_exit_handler();

        let message = rejection(&context, "process.exit(3)")
            .expect("a granted exit with no handler must not report success");
        assert!(
            message.contains("no handler"),
            "the failure must name the host's omission, got: {message}"
        );
    }

    #[test]
    fn withheld_globals_report_what_to_use_instead() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();

        let message = rejection(&context, "setTimeout(() => {}, 0)").unwrap();
        assert!(message.contains("cx.timer.after"), "got: {message}");
        let message = rejection(&context, "setInterval(() => {}, 0)").unwrap();
        assert!(message.contains("cx.timer.every"), "got: {message}");
        let message = rejection(&context, "clearTimeout(1)").unwrap();
        assert!(message.contains("cx.timer.after"), "got: {message}");
        let message = rejection(&context, "clearInterval(1)").unwrap();
        assert!(message.contains("cx.timer.every"), "got: {message}");

        // The sandbox leaves DOM globals undefined so feature detection works.
        // The shell prelude isn't installed in this context.
        let detected: bool = context
            .with(|ctx| {
                ctx.eval("typeof window === 'undefined' && typeof document === 'undefined'")
            })
            .unwrap();
        assert!(detected);
    }

    #[test]
    fn quickjs_libc_is_not_reachable() {
        let _policy = policy();
        let (_runtime, context) = sandboxed();

        // The build omits `quickjs-libc`. The sandbox itself doesn't remove
        // the `std` and `os` globals.
        let absent: bool = context
            .with(|ctx| ctx.eval("typeof std === 'undefined' && typeof os === 'undefined'"))
            .unwrap();
        assert!(absent);

        // Dynamic `import()` supports lazy loading (§18.2). The resolver
        // checks specifiers. An invalid import rejects the promise instead of
        // throwing synchronously.
        let deferred: bool = context
            .with(|ctx| ctx.eval("import('std') instanceof Promise"))
            .unwrap();
        assert!(deferred);
    }

    fn interrupting_runtime(budget: Duration) -> JsRuntime {
        let runtime = JsRuntime::new().unwrap();
        runtime.set_interrupt_handler(Some(Box::new(deadline(Budgets {
            render: budget,
            event: budget,
            detached: budget,
        }))));
        runtime
    }

    #[test]
    fn the_interrupt_handler_stops_an_infinite_loop() {
        let runtime = interrupting_runtime(Duration::from_millis(20));
        let context = JsContext::full(&runtime).unwrap();

        let started = Instant::now();
        let interrupted = context.with(|ctx| ctx.eval::<Value, _>("while (true) {}").is_err());

        assert!(interrupted, "a bare infinite loop must be cut off");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "and it must be cut off promptly"
        );
    }

    #[test]
    fn detached_host_executions_receive_independent_budgets() {
        let budget = Duration::from_millis(200);
        let runtime = interrupting_runtime(budget);
        let context = JsContext::full(&runtime).unwrap();

        for _ in 0..2 {
            begin_host_execution();
            context
                .with(|ctx| {
                    ctx.eval::<(), _>(
                        "{ const until = Date.now() + 120; while (Date.now() < until) {} }",
                    )
                })
                .expect("each detached evaluation should receive a fresh budget");
        }
    }

    /// The time limit in §19.3 depends on interrupts being uncatchable.
    /// Otherwise a script could resume an infinite loop in its `catch` block
    /// and the host would have to discard the context.
    #[test]
    fn an_interrupt_cannot_be_swallowed_by_a_catch_block() {
        let runtime = interrupting_runtime(Duration::from_millis(20));
        let context = JsContext::full(&runtime).unwrap();

        let started = Instant::now();
        let escaped = context.with(|ctx| {
            ctx.eval::<Value, _>("try { while (true) {} } catch (error) { 'swallowed' }")
                .is_ok()
        });

        assert!(!escaped, "an interrupt must not be catchable from script");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_render_budget_is_tighter_than_the_event_budget() {
        let budgets = Budgets::default();
        assert!(budgets.render < budgets.event);
        assert!(budgets.event < budgets.detached);
    }
}
