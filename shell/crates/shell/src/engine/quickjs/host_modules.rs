//! QuickJS loader for [`crate::host_modules`]. The registry is independent of
//! the engine. This module resolves imports, converts script arguments to
//! [`HostValue`], and converts [`HostValue`] results back to JavaScript (§6.5,
//! rule 1). For example, a script can import a registered function:
//!
//! ```js
//! import { steps } from "release";
//!
//! steps();
//! ```
//!
//! # Resolving imports
//!
//! [`HostModuleLoader`] runs after the built-ins but before application files.
//! A host therefore cannot shadow `sitka-gpui`, and an application file cannot
//! shadow a host module. The loader generates one `export const` per
//! registered function:
//!
//! ```js
//! export const steps = __host_function("release", "steps");
//! ```
//!
//! An asynchronous export calls a Rust function through an arrow function. The
//! returned `Promise` borrows the context, so the Rust function must name that
//! lifetime explicitly:
//!
//! ```js
//! export const fetch_notes = (...args) => __host_async_call("release", "fetch_notes", ...args);
//! ```
//!
//! An unknown export like `import { setps }` raises a `SyntaxError` naming the
//! module at link time, before the application runs. Generated declarations
//! can catch it earlier.
//!
//! A binding forwards each call to the registry through
//! [`host_modules::dispatch`] or its asynchronous counterpart. The plugin's
//! current frame selects the module. Revoking the module blocks the next call
//! even if the script already imported the name.
//!
//! QuickJS caches linked modules by name until the runtime shuts down. Include
//! the registry generation in each resolved name so two plugins importing
//! `workspace` cannot share the first plugin's binding.
//!
//! # Converting values
//!
//! A closure passed to `Func::from` infers independent lifetimes for `Ctx` and
//! a returned `Value`. Implement `FromJs` and `IntoJs` on `'static` wrappers
//! so each conversion can use one JavaScript lifetime.

use std::fmt::Write as _;

use rquickjs::{
    Array, Ctx, Error as JsError, Exception, FromJs, IntoJs, Module, Object, Promise,
    Result as JsResult, Value,
    function::{Func, Rest},
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
};

use crate::{
    host_modules::{self, HostArguments, HostValue},
    scope,
};

use super::{ShellRuntime, scheduler};

/// The nesting limit for arguments. Recursive conversion rejects deeper data
/// at the call site rather than exhausting the Rust stack.
const MAX_DEPTH: usize = 16;

/// The maximum array length for both host values and JSON conversion. Sparse
/// arrays count every slot because the bridge converts holes to `null`.
pub(super) const MAX_BRIDGE_ARRAY_ITEMS: usize = 10_000;

/// The separator between a module name and the registry generation.
/// Application files use `?v=` so each loader recognizes its own names.
const GENERATION_TAG: &str = "?m=";

pub(super) fn bridge_array_len(ctx: &Ctx<'_>, array: &Array<'_>) -> JsResult<usize> {
    // Read `length` directly. In rquickjs 0.12, `Array::len` asserts that the
    // value is a signed integer. QuickJS represents valid lengths above
    // `i32::MAX` as floats.
    let length: Value = array.as_object().get("length")?;
    let Some(length) = length.as_number() else {
        return Err(Exception::throw_type(ctx, "array length is not a number"));
    };
    if !length.is_finite() || length < 0.0 || length.fract() != 0.0 {
        return Err(Exception::throw_type(
            ctx,
            "array length must be a finite non-negative integer",
        ));
    }
    if length > MAX_BRIDGE_ARRAY_ITEMS as f64 {
        return Err(Exception::throw_range(
            ctx,
            &format!(
                "array has {length:.0} items, over the {MAX_BRIDGE_ARRAY_ITEMS}-item bridge limit"
            ),
        ));
    }
    Ok(length as usize)
}

/// Installs the globals used by generated modules to bind synchronous and
/// asynchronous exports. The module being declared cannot import its own
/// binding functions.
pub fn install(ctx: &Ctx<'_>) -> JsResult<()> {
    let globals = ctx.globals();
    globals.set(
        "__host_function",
        Func::from(|module: String, function: String| Binding { module, function }),
    )?;
    // The generated arrow calls a free function so its signature can tie the
    // lifetime of `Promise<'js>` to the context. Rust can't infer that lifetime
    // for a closure here.
    globals.set("__host_async_call", Func::from(host_async_call))
}

/// One asynchronous call, from the arrow the generated module exports.
fn host_async_call<'js>(
    ctx: Ctx<'js>,
    module: String,
    function: String,
    arguments: Rest<Argument>,
) -> JsResult<Promise<'js>> {
    let arguments = HostArguments::new(arguments.0.into_iter().map(|it| it.0));
    // Validate arguments on the main thread in the caller's scope. Invalid
    // arguments throw at the call site instead of rejecting a promise later.
    let work = host_modules::dispatch_async(&module, &function, &arguments).map_err(|error| {
        Exception::throw_message(&ctx, &format!("`{module}.{function}`: {error}"))
    })?;

    scheduler::awaiting(&ctx, ASYNC_API, async move {
        work.await
            .map(Bridged)
            .map_err(|error| format!("`{module}.{function}`: {error}"))
    })
}

/// The shared task label for asynchronous host calls. The scheduler needs a
/// static string and module function names are dynamic. Rejection messages
/// still include `module.function`.
const ASYNC_API: &str = "a HostModule's async function";

/// The resolver and loader for host modules. It reads the registry from the
/// calling frame each time so plugins in the same runtime can see different
/// modules.
///
/// On a miss, return [`JsError::new_resolving`] without throwing. A pending
/// exception would prevent the next resolver from looking for an application
/// file like `./ui.js`.
#[derive(Clone, Copy, Default)]
pub(super) struct HostModuleLoader;

impl HostModuleLoader {
    /// Splits a resolved name back into the module and the generation it was
    /// resolved against.
    fn untag(name: &str) -> Option<(&str, u64)> {
        let (module, generation) = name.rsplit_once(GENERATION_TAG)?;
        Some((module, generation.parse().ok()?))
    }
}

impl Resolver for HostModuleLoader {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> JsResult<String> {
        // Handle only bare names. Relative and rooted paths belong to the
        // application's file resolver.
        if name.starts_with('.') || name.starts_with('/') {
            return Err(JsError::new_resolving(base, name));
        }

        let registry = host_modules::modules();
        if registry.get(name).is_err() {
            return Err(JsError::new_resolving(base, name));
        }

        Ok(format!("{name}{GENERATION_TAG}{}", registry.generation()))
    }
}

impl Loader for HostModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> JsResult<Module<'js, Declared>> {
        let Some((module, generation)) = Self::untag(name) else {
            // Not a name this resolver produced, so it belongs to a loader
            // further along the chain.
            return Err(JsError::new_loading(name));
        };

        let registry = host_modules::modules();
        // If the registry changed between resolution and loading, the cached
        // name no longer identifies the current exports.
        if registry.generation() != generation {
            return Err(Exception::throw_message(
                ctx,
                &format!(
                    "the HostModule registry changed while `{module}` was being imported; \
                     export them before loading an application"
                ),
            ));
        }

        let found = registry
            .get(module)
            .map_err(|error| Exception::throw_message(ctx, error.message()))?;

        let mut source = String::new();
        for function in found.function_names() {
            // Check the host's names before generating a JavaScript export so
            // the diagnostic identifies the invalid name.
            if !is_identifier(function) {
                return Err(Exception::throw_message(
                    ctx,
                    &format!(
                        "HostModule `{module}` registered `{function}`, which is not a \
                         JavaScript identifier and so cannot be exported"
                    ),
                ));
            }
            let _ = if found.is_async(function) {
                writeln!(
                    source,
                    "export const {function} = (...args) => \
                     __host_async_call({module:?}, {function:?}, ...args);"
                )
            } else {
                writeln!(
                    source,
                    "export const {function} = __host_function({module:?}, {function:?});"
                )
            };
        }
        for component in found.component_names() {
            if !is_identifier(component) {
                return Err(Exception::throw_message(
                    ctx,
                    &format!(
                        "HostModule `{module}` component `{component}` is not a JavaScript identifier"
                    ),
                ));
            }
            let _ = writeln!(
                source,
                "export const {component} = globalThis.__gpui.component({module:?}, {component:?});"
            );
        }

        Module::declare(ctx.clone(), name, source)
    }
}

fn is_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_' || first == '$')
        && characters.all(|it| it.is_ascii_alphanumeric() || it == '_' || it == '$')
}

/// An export in a generated module. Store names rather than the closure so
/// each call checks the registry for revocation.
struct Binding {
    module: String,
    function: String,
}

impl<'js> IntoJs<'js> for Binding {
    fn into_js(self, ctx: &Ctx<'js>) -> JsResult<Value<'js>> {
        let Self { module, function } = self;
        Func::from(
            move |ctx: Ctx<'_>, arguments: Rest<Argument>| -> JsResult<Bridged> {
                let arguments = HostArguments::new(arguments.0.into_iter().map(|it| it.0));
                // Measure host work separately from script rendering. Release
                // the `App` borrow before dispatch because a host function may
                // need the same `App`.
                let runtime = scope::current_runtime()
                    .or_else(|| scope::with_current_app(|cx| ShellRuntime::global(cx)).flatten());
                let dispatched = match &runtime {
                    Some(runtime) => runtime
                        .metrics()
                        .time_native(|| host_modules::dispatch(&module, &function, &arguments)),
                    None => host_modules::dispatch(&module, &function, &arguments),
                };
                match dispatched {
                    Ok(value) => Ok(Bridged(value)),
                    // The registry's messages never name their own function, so
                    // the call site is named exactly once.
                    Err(error) => Err(Exception::throw_message(
                        &ctx,
                        &format!("`{module}.{function}`: {error}"),
                    )),
                }
            },
        )
        .into_js(ctx)
    }
}

/// One argument, converted on the way in.
pub(super) struct Argument(pub(super) HostValue);

impl<'js> FromJs<'js> for Argument {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        Ok(Self(from_js(ctx, value, 0)?))
    }
}

pub(super) fn from_js<'js>(ctx: &Ctx<'js>, value: Value<'js>, depth: usize) -> JsResult<HostValue> {
    if depth > MAX_DEPTH {
        return Err(Exception::throw_type(
            ctx,
            &format!("a host argument may not nest more than {MAX_DEPTH} levels deep"),
        ));
    }

    if value.is_null() || value.is_undefined() {
        return Ok(HostValue::Null);
    }
    if let Some(flag) = value.as_bool() {
        return Ok(HostValue::Bool(flag));
    }
    if let Some(number) = value.as_number() {
        return Ok(HostValue::Number(number));
    }
    if let Some(text) = value.as_string() {
        return Ok(HostValue::Str(text.to_string()?));
    }
    // Check arrays first because they're also objects.
    if let Some(array) = value.as_array() {
        let length = bridge_array_len(ctx, &array)?;
        let mut values = Vec::new();
        values.try_reserve_exact(length).map_err(|_| {
            Exception::throw_range(ctx, "host array could not be reserved within memory limits")
        })?;
        for index in 0..length {
            values.push(from_js(ctx, array.get(index)?, depth + 1)?);
        }
        return Ok(HostValue::Array(values));
    }
    // Reject functions so the host can't keep a script handle beyond the scope
    // that made its context valid.
    if value.as_function().is_some() {
        return Err(Exception::throw_type(
            ctx,
            "a host function cannot be passed a callback; host calls take and return \
             plain data only",
        ));
    }
    if let Some(object) = value.as_object() {
        let mut fields = Vec::new();
        for entry in object.props::<String, Value>() {
            let (key, value) = entry?;
            fields.push((key, from_js(ctx, value, depth + 1)?));
        }
        return Ok(HostValue::Object(fields));
    }

    Err(Exception::throw_type(
        ctx,
        "unsupported host argument; expected null, a boolean, a number, a string, \
         an array or a plain object",
    ))
}

/// One result, converted on the way out.
struct Bridged(HostValue);

impl<'js> IntoJs<'js> for Bridged {
    fn into_js(self, ctx: &Ctx<'js>) -> JsResult<Value<'js>> {
        into_js(ctx, self.0)
    }
}

pub(super) fn into_js<'js>(ctx: &Ctx<'js>, value: HostValue) -> JsResult<Value<'js>> {
    Ok(match value {
        HostValue::Null => Value::new_null(ctx.clone()),
        HostValue::Bool(flag) => Value::new_bool(ctx.clone(), flag),
        HostValue::Number(number) => Value::new_number(ctx.clone(), number),
        HostValue::Str(text) => rquickjs::String::from_str(ctx.clone(), &text)?.into_value(),
        HostValue::Array(values) => {
            let array = Array::new(ctx.clone())?;
            for (index, value) in values.into_iter().enumerate() {
                array.set(index, into_js(ctx, value)?)?;
            }
            array.into_value()
        }
        HostValue::Object(fields) => {
            let object = Object::new(ctx.clone())?;
            for (key, value) in fields {
                object.set(key, into_js(ctx, value)?)?;
            }
            object.into_value()
        }
    })
}

#[cfg(test)]
mod tests {
    use rquickjs::{Context as JsContext, Error as JsError, Runtime as JsRuntime};

    use super::*;

    #[test]
    fn a_sparse_huge_host_array_is_a_catchable_error() {
        let runtime = JsRuntime::new().expect("runtime");
        let context = JsContext::full(&runtime).expect("context");
        context.with(|ctx| {
            let value: Value = ctx
                .eval("const values = []; values.length = 0xffffffff; values")
                .expect("sparse array");
            let error = match Argument::from_js(&ctx, value) {
                Ok(_) => panic!("the bridge must refuse a huge sparse array"),
                Err(error) => error,
            };
            assert!(matches!(error, JsError::Exception), "{error}");
            let thrown = ctx.catch();
            let message = thrown
                .as_exception()
                .and_then(|exception| exception.message())
                .unwrap_or_else(|| format!("{thrown:?}"));
            assert!(
                message.contains("array") && message.contains("limit"),
                "{message}"
            );
        });
    }

    #[test]
    fn only_a_javascript_identifier_can_be_exported() {
        assert!(is_identifier("quotes"));
        assert!(is_identifier("_watch"));
        assert!(is_identifier("$0"));
        assert!(!is_identifier(""));
        assert!(!is_identifier("2fast"));
        assert!(!is_identifier("watch all"));
        assert!(!is_identifier("watch-all"));
    }

    /// The engine resolves built-ins, the default component module, and
    /// Standard Runtime modules before host modules. Include their names in
    /// [`host_modules::RESERVED_SPECIFIERS`] so the host can't register a
    /// module that scripts could never import.
    #[test]
    fn the_reserved_names_are_every_specifier_that_resolves_first() {
        let mut resolving_first: Vec<&str> = super::super::builtin_specifier_list();
        resolving_first.extend_from_slice(super::super::standard::NAMES);
        resolving_first.sort_unstable();

        let mut reserved = host_modules::RESERVED_SPECIFIERS.to_vec();
        reserved.sort_unstable();

        assert_eq!(
            reserved, resolving_first,
            "a specifier that resolves before this loader must be in \
             RESERVED_SPECIFIERS, or a host can register that name and then \
             never be able to import it. Add it to the list rather than \
             loosening this assertion."
        );
    }

    #[test]
    fn a_resolved_name_round_trips_through_its_generation_tag() {
        assert_eq!(
            HostModuleLoader::untag(&format!("market{GENERATION_TAG}7")),
            Some(("market", 7))
        );
        assert_eq!(HostModuleLoader::untag("market"), None);
    }
}
