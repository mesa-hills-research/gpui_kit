//! Host modules let scripts import Rust functions by name.
//!
//! Scripts cannot load native extensions. Rust has no stable ABI, and code
//! loaded with `dlopen` would have every permission of the host process. The
//! host compiles in the Rust code it wants to expose and registers it before
//! loading the script (design doc §17.6).
//!
//! ```no_run
//! use gpui_shell::{HostModule, HostValue};
//!
//! gpui_shell::export_module(
//!     HostModule::new("workspace")
//!         .function("project_name", |_| Ok(HostValue::from("gpui-component"))),
//! )
//! .expect("`workspace` is not one of the runtime's own module names");
//! ```
//!
//! ```js
//! import { project_name } from "workspace";
//!
//! project_name();
//! ```
//!
//! # Importing functions
//!
//! The engine resolves a host module through the same loader as `sitka-gpui` or
//! `path`. If you misspell an export, linking fails before any application
//! code runs. With a runtime lookup like `native("workspace")`, the script
//! could pass type checking, load, and render before throwing on the first
//! frame that calls the function.
//!
//! Only the host knows which functions it registered. A runtime lookup would
//! return untyped functions. A module name lets the generator list the
//! registered exports in the `.d.ts` file.
//!
//! Register modules before loading the application. Linking fixes the set of
//! export names, but each imported function looks up its implementation on
//! every call. If the host withdraws a module, the next call fails even if the
//! script kept a reference to the function.
//!
//! # Asynchronous functions
//!
//! [`HostModule::async_function`] accepts a closure that runs on the main
//! thread and returns a `Send` future. The closure can read host state in the
//! caller's scope. The future runs on another thread without a `Ctx`, so it
//! cannot re-enter the engine. The script receives a promise and rendering can
//! continue during a network request, database query, or large file read.
//!
//! # Passing data
//!
//! A host function receives [`HostArguments`] and returns a [`HostValue`].
//! Values can be null, booleans, numbers, strings, arrays, or objects. Passing
//! a script handle would let the host keep a script value beyond the call and
//! the frame that makes its context valid. Passing plain data instead also
//! lets different engines share the registry without exposing engine-specific
//! types.
//!
//! # Why a host function must not re-enter the engine
//!
//! The host calls a script and the script calls the host function. Calling
//! back into QuickJS at this point would re-enter the engine with its frame
//! still on the stack. During rendering it would also re-enter the render
//! pass that's building the element tree.
//!
//! The function has no script handle to call directly. The dispatcher rejects
//! indirect attempts too, for example if the host processes GPUI events until
//! a view renders again. This turns undefined behavior into an error the host
//! can diagnose.
//!
//! Use [`crate::scope::with_current_app`] to read or update host state through
//! the current `App`. You can request a render with `cx.notify()`. GPUI
//! delivers the notification after the current call returns.
//!
//! # Granting access
//!
//! The list of registered modules determines what scripts can import from the
//! host. You don't need a separate grant for each module. The registry starts
//! empty, just as [`crate::Capabilities::default`] grants nothing. Until the
//! host registers a module, all attempts to use the registry fail. An import
//! error names the requested module.
//!
//! # Reserved names
//!
//! Host modules share a namespace with built-ins and the Standard Runtime. The
//! engine resolves those first, so registering a host module called `path`
//! would leave it unreachable. Registration rejects the names in
//! [`RESERVED_SPECIFIERS`] so the host learns of the conflict immediately.

use std::{
    cell::Cell, collections::BTreeMap, fmt, fmt::Write as _, future::Future, pin::Pin, rc::Rc,
};

use crate::component::ComponentFactory;

/// A value passed between the host and a script in either direction.
///
/// The six variants cover the types common to JSON and script engines. The
/// registry can work with engines other than QuickJS.
#[derive(Clone, Debug, PartialEq)]
pub enum HostValue {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<HostValue>),
    /// An object in insertion order. Scripts often render fields in the order
    /// the host added them. A map could reorder them.
    Object(Vec<(String, HostValue)>),
}

impl HostValue {
    pub fn is_null(&self) -> bool {
        matches!(self, HostValue::Null)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            HostValue::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            HostValue::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            HostValue::Str(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[HostValue]> {
        match self {
            HostValue::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, HostValue)]> {
        match self {
            HostValue::Object(fields) => Some(fields),
            _ => None,
        }
    }

    /// Returns the field value, or `None` if the field is missing or the value
    /// is not an object.
    pub fn get(&self, key: &str) -> Option<&HostValue> {
        self.as_object()?
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    /// Returns the type name used in error messages.
    pub fn describe(&self) -> &'static str {
        match self {
            HostValue::Null => "null",
            HostValue::Bool(_) => "a boolean",
            HostValue::Number(_) => "a number",
            HostValue::Str(_) => "a string",
            HostValue::Array(_) => "an array",
            HostValue::Object(_) => "an object",
        }
    }
}

impl From<bool> for HostValue {
    fn from(value: bool) -> Self {
        HostValue::Bool(value)
    }
}

macro_rules! from_number {
    ($($type:ty),* $(,)?) => {
        $(
            impl From<$type> for HostValue {
                fn from(value: $type) -> Self {
                    HostValue::Number(value as f64)
                }
            }
        )*
    };
}

from_number!(f32, f64, i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl From<String> for HostValue {
    fn from(value: String) -> Self {
        HostValue::Str(value)
    }
}

impl From<&str> for HostValue {
    fn from(value: &str) -> Self {
        HostValue::Str(value.to_owned())
    }
}

impl<T: Into<HostValue>> From<Vec<T>> for HostValue {
    fn from(values: Vec<T>) -> Self {
        HostValue::Array(values.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<HostValue>> From<Option<T>> for HostValue {
    fn from(value: Option<T>) -> Self {
        value.map(Into::into).unwrap_or(HostValue::Null)
    }
}

/// A builder for [`HostValue::Object`] that preserves field order.
///
/// Use it to return a record one field at a time, such as a row, settings
/// snapshot, or progress report.
#[derive(Clone, Debug, Default)]
pub struct HostObject {
    fields: Vec<(String, HostValue)>,
}

impl HostObject {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a field. A repeated name replaces the earlier value in place, so a
    /// caller cannot accidentally emit the same key twice.
    pub fn field(mut self, name: impl Into<String>, value: impl Into<HostValue>) -> Self {
        let name = name.into();
        let value = value.into();
        match self.fields.iter_mut().find(|(key, _)| *key == name) {
            Some(existing) => existing.1 = value,
            None => self.fields.push((name, value)),
        }
        self
    }
}

impl From<HostObject> for HostValue {
    fn from(object: HostObject) -> Self {
        HostValue::Object(object.fields)
    }
}

/// The positional arguments to a host function.
///
/// The typed accessors report the position and actual type of an invalid
/// argument so each host function can reuse the same diagnostics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostArguments {
    values: Vec<HostValue>,
}

impl HostArguments {
    pub fn new(values: impl IntoIterator<Item = HostValue>) -> Self {
        Self {
            values: values.into_iter().collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&HostValue> {
        self.values.get(index)
    }

    /// Returns the argument at `index` or an error naming the position.
    pub fn value(&self, index: usize) -> Result<&HostValue, HostError> {
        self.values.get(index).ok_or_else(|| {
            HostError::new(format!(
                "argument {} is missing; {} were passed",
                index + 1,
                self.values.len()
            ))
        })
    }

    pub fn string(&self, index: usize) -> Result<&str, HostError> {
        let value = self.value(index)?;
        value
            .as_str()
            .ok_or_else(|| mistyped(index, "a string", value))
    }

    pub fn number(&self, index: usize) -> Result<f64, HostError> {
        let value = self.value(index)?;
        value
            .as_number()
            .ok_or_else(|| mistyped(index, "a number", value))
    }

    /// Reads a whole number for an identifier, count, or index.
    pub fn integer(&self, index: usize) -> Result<i64, HostError> {
        let number = self.number(index)?;
        if number.fract() != 0. {
            return Err(HostError::new(format!(
                "argument {} must be a whole number, got {number}",
                index + 1
            )));
        }
        Ok(number as i64)
    }

    pub fn boolean(&self, index: usize) -> Result<bool, HostError> {
        let value = self.value(index)?;
        value
            .as_bool()
            .ok_or_else(|| mistyped(index, "a boolean", value))
    }
}

fn mistyped(index: usize, expected: &str, got: &HostValue) -> HostError {
    HostError::new(format!(
        "argument {} must be {expected}, got {}",
        index + 1,
        got.describe()
    ))
}

/// An error message from a host function.
///
/// The engine adds the module and function names when it converts the error to
/// a script exception. Omit those names from the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostError {
    message: String,
}

impl HostError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HostError {}

impl From<String> for HostError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for HostError {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}

/// The result of a host function call.
pub type HostResult = Result<HostValue, HostError>;

/// A closure shared by all clones of the registry. See [`modules`].
type HostFunction = Rc<dyn Fn(&HostArguments) -> HostResult>;

/// The future returned by an asynchronous host function.
///
/// It must be `Send` to run on the background executor and `'static` to
/// outlive the call. Copy any data you need from `App` before building the
/// future. See [`HostModule::async_function`].
pub type HostFuture = Pin<Box<dyn Future<Output = HostResult> + Send>>;

/// A host function that can reject invalid arguments before scheduling
/// asynchronous work.
type HostAsyncFunction = Rc<dyn Fn(&HostArguments) -> Result<HostFuture, HostError>>;

/// A named module of host functions and component constructors.
#[derive(Clone)]
pub struct HostModule {
    name: String,
    /// Sort names in diagnostic messages regardless of registration order.
    functions: BTreeMap<String, HostFunction>,
    /// Sorted like `functions`. A name can belong to only one of the two maps.
    async_functions: BTreeMap<String, HostAsyncFunction>,
    components: BTreeMap<String, ComponentFactory>,
    /// Optional TypeScript declarations from the host. See
    /// [`HostModule::declarations`].
    declarations: Option<String>,
}

impl HostModule {
    /// Creates a module with the given import specifier.
    ///
    /// For example, register `HostModule::new("workspace")` to support `import
    /// { … } from "workspace"`. During registration, [`crate::export_module`]
    /// calls [`Self::validate`] to reject names in [`RESERVED_SPECIFIERS`].
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            functions: BTreeMap::new(),
            async_functions: BTreeMap::new(),
            components: BTreeMap::new(),
            declarations: None,
        }
    }

    /// Exports one Rust-built element constructor from this module.
    pub fn component(
        mut self,
        name: impl Into<String>,
        build: impl for<'a> Fn(
            crate::ComponentArgs<'a>,
            &mut gpui::Window,
            &mut gpui::App,
        ) -> gpui::AnyElement
        + 'static,
    ) -> Self {
        let name = name.into();
        self.functions.remove(&name);
        self.async_functions.remove(&name);
        self.components.insert(name, ComponentFactory::new(build));
        self
    }

    pub(crate) fn component_names(&self) -> impl Iterator<Item = &str> {
        self.components.keys().map(String::as_str)
    }

    pub(crate) fn resolve_component(&self, name: &str) -> Result<ComponentFactory, HostError> {
        self.components.get(name).cloned().ok_or_else(|| {
            HostError::new(format!(
                "HostModule `{}` has no component `{name}`",
                self.name
            ))
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Registers a synchronous function.
    ///
    /// The function can read and update host state, but it must not call back
    /// into the script engine (see the module documentation). If it requests a
    /// render, GPUI delivers the notification after the call returns.
    pub fn function(
        mut self,
        name: impl Into<String>,
        body: impl Fn(&HostArguments) -> HostResult + 'static,
    ) -> Self {
        let name = name.into();
        self.components.remove(&name);
        self.async_functions.remove(&name);
        self.functions.insert(name, Rc::new(body));
        self
    }

    /// Registers an asynchronous function.
    ///
    /// The script receives a promise. GPUI runs the future on its background
    /// executor so rendering can continue during a network request, database
    /// query, or large file read.
    ///
    /// ```no_run
    /// # use gpui_shell::{HostModule, HostValue};
    /// HostModule::new("db")
    ///     .declarations("export function query(sql: string): Promise<unknown[]>;")
    ///     .async_function("query", |arguments| {
    ///         // Check arguments on the main thread. You can still read
    ///         // host state here and reject the call before scheduling work.
    ///         let sql = arguments.string(0)?.to_owned();
    ///
    ///         // The future runs on the background executor.
    ///         Ok(Box::pin(async move {
    ///             let _ = sql;
    ///             Ok(HostValue::Null)
    ///         }))
    ///     });
    /// ```
    ///
    /// # Preparing and running the future
    ///
    /// The closure runs on the main thread in the calling script's scope. Use
    /// [`crate::with_current_app`] to check arguments against host state and
    /// copy the data you need before returning the future.
    ///
    /// Host functions must not re-enter the engine. A runtime guard enforces
    /// this rule for synchronous code. The `Send + 'static` future runs on
    /// another thread without access to `App` or `Ctx`, so it cannot re-enter
    /// the engine.
    ///
    /// # Cancellation
    ///
    /// If the calling view goes away or its application reloads, the promise
    /// stays pending indefinitely. The script receives no error and its
    /// continuation never runs. `cx.sleep` behaves the same way.
    ///
    /// # Return type
    ///
    /// Specify `Promise` as the return type in [`Self::declarations`]. The
    /// registry checks names but not signatures, so omitting `Promise` goes
    /// undetected.
    pub fn async_function<F>(
        mut self,
        name: impl Into<String>,
        body: impl Fn(&HostArguments) -> Result<F, HostError> + 'static,
    ) -> Self
    where
        F: Future<Output = HostResult> + Send + 'static,
    {
        let name = name.into();
        self.components.remove(&name);
        // Each name must identify one export. Otherwise `function_names` could
        // list duplicates and dispatch would be ambiguous.
        self.functions.remove(&name);
        self.async_functions.insert(
            name,
            Rc::new(move |arguments| {
                let future = body(arguments)?;
                Ok(Box::pin(future) as HostFuture)
            }),
        );
        self
    }

    /// Sets the TypeScript declarations for this module.
    ///
    /// Pass the body of a `declare module` block. You can include helper types
    /// alongside the exports:
    ///
    /// ```no_run
    /// # use gpui_shell::{HostModule, HostValue};
    /// HostModule::new("market")
    ///     .function("quotes", |_| Ok(HostValue::Null))
    ///     .declarations(
    ///         r#"
    ///         export interface Quote { symbol: string; last: string }
    ///         export function quotes(): Quote[];
    ///         "#,
    ///     );
    /// ```
    ///
    /// [`Self::validate`] checks the names of declared exports against the
    /// registered functions and components. A mismatch fails registration
    /// before the script runs.
    ///
    /// Without declarations, functions take `HostValue` arguments and return
    /// `HostValue` or `Promise<HostValue>`. Component constructors take a
    /// string ID and `HostValue` props and return `NativeElement`. Supply
    /// declarations for more specific argument and return types.
    pub fn declarations(mut self, typescript: impl Into<String>) -> Self {
        self.declarations = Some(typescript.into());
        self
    }

    /// Returns the TypeScript passed to [`Self::declarations`].
    pub fn declared(&self) -> Option<&str> {
        self.declarations.as_deref()
    }

    /// Returns the sorted names of all synchronous and asynchronous functions
    /// in the module.
    ///
    /// The generated module uses `export const` for both. The return type
    /// distinguishes them. Scripts import them the same way.
    pub fn function_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .functions
            .keys()
            .chain(self.async_functions.keys())
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        names
    }

    pub fn has(&self, function: &str) -> bool {
        self.functions.contains_key(function) || self.async_functions.contains_key(function)
    }

    fn has_export(&self, name: &str) -> bool {
        self.has(name) || self.components.contains_key(name)
    }

    /// Returns whether the named function returns a promise.
    ///
    /// A promise borrows the context for its lifetime, so the engine must
    /// choose the return type when it builds the binding rather than at call
    /// time.
    pub fn is_async(&self, function: &str) -> bool {
        self.async_functions.contains_key(function)
    }

    /// Rejects reserved module names and mismatches between declared and
    /// registered exports.
    ///
    /// The builder methods are infallible so you can chain them. Both
    /// [`crate::export_module`] and
    /// [`crate::policy::Policy::with_host_module`] validate at registration so
    /// the host can handle errors there.
    pub fn validate(&self) -> Result<(), HostError> {
        if RESERVED_SPECIFIERS.contains(&self.name.as_str()) {
            return Err(HostError::new(format!(
                "`{}` is one of the runtime's own module names and cannot be \
                 registered: a script importing it reaches the runtime, never this \
                 module. The reserved names are: {}",
                self.name,
                list(RESERVED_SPECIFIERS)
            )));
        }
        self.check_declarations()
    }

    /// Compares registered functions and components with declared exports.
    /// Only lines starting with `export function`, `export declare function`,
    /// or `export const` after indentation count. Other TypeScript
    /// declarations, such as helper types, are ignored.
    fn check_declarations(&self) -> Result<(), HostError> {
        let Some(declarations) = self.declared() else {
            return Ok(());
        };

        let declared: Vec<&str> = declarations
            .lines()
            .filter_map(|line| {
                let line = line.trim_start();
                let rest = line
                    .strip_prefix("export function ")
                    .or_else(|| line.strip_prefix("export declare function "))
                    .or_else(|| line.strip_prefix("export const "))?;
                let end =
                    rest.find(|it: char| !it.is_ascii_alphanumeric() && it != '_' && it != '$');
                Some(&rest[..end.unwrap_or(rest.len())])
            })
            .collect();

        let missing: Vec<&str> = self
            .function_names()
            .into_iter()
            .chain(self.component_names())
            .filter(|name| !declared.contains(name))
            .collect();
        let extra: Vec<&str> = declared
            .iter()
            .copied()
            .filter(|name| !self.has_export(name))
            .collect();

        if missing.is_empty() && extra.is_empty() {
            return Ok(());
        }

        let mut message = format!(
            "HostModule `{}` declares a different set of exports than it registers",
            self.name
        );
        if !missing.is_empty() {
            let _ = write!(message, "; registered but not declared: {}", list(&missing));
        }
        if !extra.is_empty() {
            let _ = write!(message, "; declared but not registered: {}", list(&extra));
        }
        Err(HostError::new(message))
    }

    /// Calls a synchronous function. If the name is unknown, the error lists
    /// the available functions.
    pub fn call(&self, function: &str, arguments: &HostArguments) -> HostResult {
        let Some(body) = self.functions.get(function) else {
            return Err(self.no_such_function(function));
        };
        body(arguments)
    }

    /// Starts an asynchronous call and returns its future.
    ///
    /// The function checks arguments on the main thread in the caller's scope.
    /// An argument error can prevent the call from starting. The future can
    /// also fail later.
    pub fn begin(
        &self,
        function: &str,
        arguments: &HostArguments,
    ) -> Result<HostFuture, HostError> {
        let Some(body) = self.async_functions.get(function) else {
            return Err(self.no_such_function(function));
        };
        body(arguments)
    }

    fn no_such_function(&self, function: &str) -> HostError {
        HostError::new(format!(
            "HostModule `{}` has no function `{function}`; it provides: {}",
            self.name,
            list(&self.function_names())
        ))
    }
}

/// Module names reserved for built-ins and the Standard Runtime.
///
/// The engine resolves both groups before checking the registry. A host module
/// with one of these names would be unreachable. An engine test checks the
/// list against the resolvers so adding a module without reserving its name
/// fails the test.
pub const RESERVED_SPECIFIERS: &[&str] = &[
    // The runtime's own modules.
    "sitka-gpui",
    "gpui",
    "gpui-base",
    "gpui-component",
    "gpui-shell",
    "gpui-fps",
    // The Standard Runtime.
    "buffer",
    "console",
    "crypto",
    "fs/promises",
    "net",
    "os",
    "path",
    "process",
    "url",
    "websocket",
    "zlib",
];

/// Allocates the identity of one registry. See [`HostModules::generation`].
fn next_generation() -> u64 {
    thread_local! {
        static NEXT: Cell<u64> = const { Cell::new(1) };
    }
    NEXT.with(|next| {
        let generation = next.get();
        next.set(generation.wrapping_add(1));
        generation
    })
}

/// The host grants access to one [`HostModule`] at a time through
/// [`crate::export_module`] or [`crate::Policy::with_host_module`]. The
/// registry starts empty.
#[derive(Clone)]
pub(crate) struct HostModules {
    modules: BTreeMap<String, HostModule>,
    generation: u64,
}

impl Default for HostModules {
    fn default() -> Self {
        Self {
            modules: BTreeMap::new(),
            generation: next_generation(),
        }
    }
}

impl HostModules {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Identifies this version of the registry on the current thread.
    ///
    /// The engine caches linked modules by resolved name for the lifetime of
    /// the runtime. Include this generation in the name so two plugins
    /// importing `workspace` can have different exports. A host that changes
    /// the registry also gets a fresh cache entry.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Adds a module and advances the generation so the engine won't reuse
    /// modules linked against the old registry. Registering the same name
    /// again replaces the previous module rather than merging the exports.
    pub(crate) fn insert(&mut self, module: HostModule) {
        self.modules.insert(module.name.clone(), module);
        self.generation = next_generation();
    }

    /// Tests use this to check that a failed registration left the registry
    /// empty.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    pub(crate) fn module_names(&self) -> Vec<&str> {
        self.modules.keys().map(String::as_str).collect()
    }

    /// Distinguishes an unknown name from a host that hasn't granted any
    /// modules.
    pub(crate) fn get(&self, name: &str) -> Result<&HostModule, HostError> {
        if let Some(module) = self.modules.get(name) {
            return Ok(module);
        }

        Err(HostError::new(if self.modules.is_empty() {
            format!(
                "HostModule `{name}` is not available: this Host registered none. \
                 HostModule access is granted by the embedding application, with \
                 gpui_shell::export_module(...)."
            )
        } else {
            format!(
                "unknown HostModule `{name}`; this Host registered: {}",
                list(&self.module_names())
            )
        }))
    }

    /// Looks up and calls the function. [`dispatch`] guards against reentry.
    pub(crate) fn call(
        &self,
        module: &str,
        function: &str,
        arguments: &HostArguments,
    ) -> HostResult {
        self.get(module)?.call(function, arguments)
    }
}

fn list(names: &[&str]) -> String {
    if names.is_empty() {
        "nothing".to_owned()
    } else {
        names.join(", ")
    }
}

thread_local! {
    /// Prevents nested calls through [`dispatch`] and `dispatch_async` on this
    /// thread.
    static IN_CALL: Cell<bool> = const { Cell::new(false) };
}

/// Register the module before loading the application. Linking fixes the set
/// of names the script can import, but synchronous exports still go through
/// [`dispatch`] on every call. Revoking a module takes effect on the next
/// call. A new module with the same name replaces the old one.
pub(crate) fn add_module(module: HostModule) -> Result<(), HostError> {
    module.validate()?;
    crate::policy::update_default(move |policy| policy.with_module_unchecked(module));
    Ok(())
}

/// Removes the host's modules from the default policy.
///
/// A host closure can keep GPUI entity handles alive. Clear the registry when
/// the host unloads so those handles can drop. Otherwise GPUI may report
/// leaked handles on shutdown.
pub(crate) fn clear_modules() {
    crate::policy::update_default(|policy| policy.without_host_modules());
}

/// Looks up the registry on the current call frame so each plugin sees only
/// its own modules.
pub(crate) fn modules() -> Rc<HostModules> {
    crate::scope::policy().modules()
}

/// Rejects nested calls. A host function that runs a script to call another
/// host function would reenter the engine.
pub(crate) fn dispatch(module: &str, function: &str, arguments: &HostArguments) -> HostResult {
    if IN_CALL.with(Cell::get) {
        return Err(HostError::new(format!(
            "`{module}.{function}` was reached from inside another host call: \
             a host function may not call back into the script engine"
        )));
    }

    let registry = modules();
    let _guard = CallGuard::enter();
    registry.call(module, function, arguments)
}

/// Guards the synchronous part of an asynchronous call against reentry.
/// Argument checks and construction of the future run under the guard. The
/// future runs on another thread without access to the engine.
pub(crate) fn dispatch_async(
    module: &str,
    function: &str,
    arguments: &HostArguments,
) -> Result<HostFuture, HostError> {
    if IN_CALL.with(Cell::get) {
        return Err(HostError::new(format!(
            "`{module}.{function}` was reached from inside another host call: \
             a host function may not call back into the script engine"
        )));
    }

    let registry = modules();
    let _guard = CallGuard::enter();
    registry.get(module)?.begin(function, arguments)
}

/// Clears the flag on return or unwind so later calls can proceed.
struct CallGuard;

impl CallGuard {
    fn enter() -> Self {
        IN_CALL.with(|flag| flag.set(true));
        Self
    }
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        IN_CALL.with(|flag| flag.set(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> HostModules {
        let mut modules = HostModules::new();
        modules.insert(
            HostModule::new("workspace")
                .function("project_name", |_| Ok(HostValue::from("gpui-component")))
                .function("open_count", |arguments| {
                    Ok(HostValue::from(arguments.len()))
                })
                .function("echo", |arguments| Ok(arguments.value(0)?.clone()))
                .function("close", |arguments| {
                    let id = arguments.integer(0)?;
                    Err(HostError::new(format!("tab {id} is already closed")))
                }),
        );
        modules
            .insert(HostModule::new("editor").function("line_count", |_| Ok(HostValue::from(12))));
        modules
    }

    #[test]
    fn a_registered_function_is_callable_and_returns_its_value() {
        let modules = registry();
        assert_eq!(
            modules
                .call("workspace", "project_name", &HostArguments::default())
                .unwrap(),
            HostValue::Str("gpui-component".into())
        );
        assert_eq!(
            modules
                .call(
                    "workspace",
                    "open_count",
                    &HostArguments::new([HostValue::from(1), HostValue::from(2)])
                )
                .unwrap(),
            HostValue::Number(2.)
        );
    }

    #[test]
    fn an_unregistered_module_reports_the_registered_ones() {
        let error = registry()
            .call("workspce", "project_name", &HostArguments::default())
            .unwrap_err();
        assert_eq!(
            error.message(),
            "unknown HostModule `workspce`; this Host registered: editor, workspace"
        );
    }

    #[test]
    fn an_empty_registry_says_the_host_granted_nothing() {
        let error = HostModules::new()
            .call("workspace", "project_name", &HostArguments::default())
            .unwrap_err();
        // An empty registry calls for `export_module`, not a spelling
        // correction. The error should explain both the cause and the fix.
        assert!(
            error.message().contains("this Host registered none"),
            "an empty registry must not read like an unknown name: {}",
            error.message()
        );
        assert!(
            error.message().contains("export_module"),
            "the refusal must name the entry point that fixes it: {}",
            error.message()
        );
    }

    #[test]
    fn an_unknown_function_reports_what_the_module_provides() {
        let error = registry()
            .call("editor", "line_cont", &HostArguments::default())
            .unwrap_err();
        assert_eq!(
            error.message(),
            "HostModule `editor` has no function `line_cont`; it provides: line_count"
        );
    }

    #[test]
    fn a_failing_function_surfaces_its_message() {
        let error = registry()
            .call(
                "workspace",
                "close",
                &HostArguments::new([HostValue::from(7)]),
            )
            .unwrap_err();
        assert_eq!(error.message(), "tab 7 is already closed");
    }

    #[test]
    fn a_mistyped_argument_names_its_position_and_what_arrived() {
        let error = registry()
            .call(
                "workspace",
                "close",
                &HostArguments::new([HostValue::from("seven")]),
            )
            .unwrap_err();
        assert_eq!(error.message(), "argument 1 must be a number, got a string");
    }

    #[test]
    fn a_nested_value_round_trips_through_the_boundary_type() {
        let value: HostValue = HostObject::new()
            .field("name", "release")
            .field("done", true)
            .field("progress", 0.5)
            .field("owner", None::<String>)
            .field(
                "steps",
                vec![
                    HostValue::from(HostObject::new().field("id", 1).field("title", "Tag")),
                    HostValue::from(HostObject::new().field("id", 2).field("title", "Ship")),
                ],
            )
            .into();

        let returned = registry()
            .call("workspace", "echo", &HostArguments::new([value.clone()]))
            .unwrap();

        assert_eq!(returned, value);
        assert_eq!(
            returned.get("name").and_then(HostValue::as_str),
            Some("release")
        );
        assert!(returned.get("owner").is_some_and(HostValue::is_null));
        assert_eq!(
            returned
                .get("steps")
                .and_then(HostValue::as_array)
                .and_then(|steps| steps[1].get("title"))
                .and_then(HostValue::as_str),
            Some("Ship")
        );
    }

    #[test]
    fn a_repeated_field_replaces_the_earlier_value_in_place() {
        let value: HostValue = HostObject::new()
            .field("id", 1)
            .field("title", "Tag")
            .field("id", 2)
            .into();

        assert_eq!(
            value,
            HostValue::Object(vec![
                ("id".into(), HostValue::Number(2.)),
                ("title".into(), HostValue::Str("Tag".into())),
            ])
        );
    }

    #[test]
    fn a_reserved_name_is_refused_and_says_who_owns_it() {
        assert!(
            HostModule::new("market")
                .function("quotes", |_| Ok(HostValue::Null))
                .validate()
                .is_ok()
        );

        let error = HostModule::new("path")
            .function("join", |_| Ok(HostValue::Null))
            .validate()
            .unwrap_err();
        assert!(
            error.message().contains("the runtime's own module names"),
            "{}",
            error.message()
        );
        assert!(error.message().contains("websocket"), "{}", error.message());
    }

    /// The module cache must distinguish two plugins' registries even if both
    /// export `workspace`.
    #[test]
    fn every_registry_has_its_own_generation() {
        let first = HostModules::new();
        let second = HostModules::new();
        assert_ne!(first.generation(), second.generation());
    }

    #[test]
    fn exporting_a_reserved_name_fails_rather_than_silently_dropping_it() {
        assert!(
            add_module(HostModule::new("console").function("log", |_| Ok(HostValue::Null)))
                .is_err()
        );
        assert!(
            modules().is_empty(),
            "the refused module must not be installed"
        );
    }

    #[test]
    fn a_declared_face_that_matches_the_registry_passes() {
        let module = HostModule::new("market")
            .function("quotes", |_| Ok(HostValue::Null))
            .function("watch", |_| Ok(HostValue::Null))
            .declarations(
                "export interface Quote { symbol: string }\n\
                 export function quotes(): Quote[];\n\
                 export function watch(symbol: string): boolean;\n",
            );
        module
            .validate()
            .expect("a face that names exactly the registered functions is valid");
    }

    /// The host renamed `prices` to `quotes` but hasn't updated the
    /// declarations.
    #[test]
    fn a_declared_face_that_drifts_names_both_sides() {
        let error = HostModule::new("market")
            .function("quotes", |_| Ok(HostValue::Null))
            .declarations("export function prices(): unknown[];\n")
            .validate()
            .unwrap_err();
        assert!(
            error
                .message()
                .contains("registered but not declared: quotes"),
            "{}",
            error.message()
        );
        assert!(
            error
                .message()
                .contains("declared but not registered: prices"),
            "{}",
            error.message()
        );
    }

    /// Ignore helper types and commented-out function declarations when
    /// checking for missing exports.
    #[test]
    fn only_exported_functions_are_read_as_exports() {
        let module = HostModule::new("market")
            .function("quotes", |_| Ok(HostValue::Null))
            .declarations(
                "// export function commented(): void;\n\
                 export interface Quote { symbol: string }\n\
                 type Row = Quote;\n\
                 export function quotes(): Quote[];\n",
            );
        assert!(module.validate().is_ok(), "{:?}", module.validate());
    }

    #[test]
    fn registering_a_name_twice_replaces_the_module() {
        let mut modules = HostModules::new();
        modules.insert(HostModule::new("workspace").function("first", |_| Ok(HostValue::Null)));
        modules.insert(HostModule::new("workspace").function("second", |_| Ok(HostValue::Null)));

        assert_eq!(
            modules.get("workspace").unwrap().function_names(),
            vec!["second"]
        );
    }

    /// Adding a module changes the available imports, so the module cache
    /// needs a new key.
    #[test]
    fn adding_a_module_takes_a_new_generation() {
        let mut modules = HostModules::new();
        let before = modules.generation();
        modules.insert(HostModule::new("workspace"));
        assert_ne!(modules.generation(), before);
    }

    #[test]
    fn the_installed_registry_is_what_dispatch_calls() {
        add_module(HostModule::new("editor").function("line_count", |_| Ok(HostValue::from(12))))
            .unwrap();

        assert_eq!(
            dispatch("editor", "line_count", &HostArguments::default()).unwrap(),
            HostValue::Number(12.)
        );

        clear_modules();
        assert!(
            modules().is_empty(),
            "clearing must actually revoke: a module left registered keeps its \
             closure's GPUI handles alive past the host that installed them"
        );
    }

    #[test]
    fn a_host_function_cannot_reach_a_second_one() {
        add_module(
            HostModule::new("loop")
                .function("outer", |_| {
                    dispatch("loop", "inner", &HostArguments::default())
                })
                .function("inner", |_| Ok(HostValue::Null)),
        )
        .unwrap();

        let error = dispatch("loop", "outer", &HostArguments::default()).unwrap_err();
        assert!(
            error
                .message()
                .contains("may not call back into the script engine"),
            "{}",
            error.message()
        );

        // The guard is released even after a refusal, so the next call works.
        assert_eq!(
            dispatch("loop", "inner", &HostArguments::default()).unwrap(),
            HostValue::Null
        );

        clear_modules();
    }
}
