//! Running TypeScript and JavaScript plugins at runtime.
//!
//! A plugin is source text that evaluates to a **declaration**: what content
//! exists, what it needs, how it could be fulfilled. korrid evaluates the
//! plugin and then performs any effects itself. The plugin never touches a
//! filesystem, a network, or a process — the sandbox below exposes nothing, so
//! that rule is enforced by construction rather than by trust.
//!
//! This is what lets a plugin be federation-portable: source travels between
//! devices and runs identically on each, where a compiled artifact could not.
//!
//! Nothing is compiled ahead of time. TypeScript arrives as text and is
//! transpiled in-process at load, so adding or editing a plugin never requires
//! rebuilding korrid or the app that embeds it.

#[path = "script/commonjs.rs"]
mod commonjs;
#[path = "script/completion.rs"]
mod completion;
#[path = "script/heap.rs"]
mod heap;
#[path = "script/listening.rs"]
mod listening;
#[path = "script/packages.rs"]
mod packages;
#[path = "script/preparation.rs"]
mod preparation;
#[path = "script/reuse.rs"]
mod reuse;
#[path = "script/source.rs"]
pub mod source;

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use rquickjs::{function::This, Context, Filter, Function, Object, Runtime, Type, Value};

/// The operation that turns a selected runner and target into a launch plan.
/// Native runners may omit this handler for the default program/content launch.
pub const LAUNCH_PREPARE: &str = "launch.prepare";
/// The artwork operation (ADR 0032): a plugin that carries this handler
/// finds images for a game. Admission looks for it and never calls it.
pub const GAME_ASSETS_CANDIDATES: &str = "game-assets.candidates";

/// A system plugin's title cleaning (ADR 0090): a raw captured title in, a
/// clean title or no answer out. Pure: no request turns.
pub const TITLE_CLEAN: &str = "title.clean";

/// Compose a modifier around the preceding plan, before any launch effects.
pub const LAUNCH_COMPOSE: &str = "launch.compose";

/// The runner's own settings schema, valid for the build that answered.
pub const SETTINGS_DESCRIBE: &str = "settings.describe";

/// What this build cannot apply from the authored values.
pub const SETTINGS_VALIDATE: &str = "settings.validate";

/// Render arguments for a runner or launch service without a launch plan.
pub const SETTINGS_RENDER: &str = "settings.render";

/// Whether the runner can start this target now, and what is missing if not.
/// The runner owns its runtime, so only the runner can answer this.
pub const RUNTIME_RESOLVE: &str = "runtime.resolve";

/// Why one operation call produced no result.
///
/// A caller that treats an operation as optional checks `Unimplemented`
/// instead of matching on message text, so an unimplemented operation can
/// never be mistaken for a successful empty answer.
#[derive(Debug)]
pub enum OperationFailure {
    Unimplemented { operation: String },
    Failed(String),
    Plugin(PluginOperationError),
}

/// Existing structured plugin error (OPERATIONS.md §1/§6).
#[derive(Debug)]
pub struct PluginOperationError {
    pub code: String,
    pub message: String,
    pub retryable: Option<bool>,
}

impl From<String> for OperationFailure {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}
impl From<&str> for OperationFailure {
    fn from(message: &str) -> Self {
        Self::Failed(message.into())
    }
}

impl std::fmt::Display for OperationFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unimplemented { operation } => {
                write!(formatter, "plugin does not implement {operation}")
            }
            Self::Failed(message) => formatter.write_str(message),
            Self::Plugin(error) => write!(formatter, "{} ({})", error.message, error.code),
        }
    }
}

impl OperationFailure {
    pub fn is_unimplemented(&self) -> bool {
        matches!(self, Self::Unimplemented { .. })
    }
}

/// Transpile TypeScript to JavaScript, in-process, at load time.
pub fn transpile_ts(source: &str) -> Result<String, String> {
    preparation::transpile(source, "plugin.ts")
}

/// Evaluate plugin JavaScript and return its declaration as JSON text.
///
/// The loader reads only prepared snapshot bytes: no host bindings or I/O.
pub fn eval_plugin(source: &str) -> Result<String, String> {
    let snapshot = source::SourceSnapshot::javascript(source)?;
    evaluate_module(
        preparation::PreparedGraph::new(&snapshot, "plugin.js")?,
        ModuleQuestion::Declaration,
    )
    .map_err(|failure| failure.to_string())
}

/// One operation call: an operation name from the plugin operation contract
/// and its JSON request. The host names the operation; a plugin never picks
/// which of its handlers runs.
#[derive(Clone, Copy)]
pub struct Invocation<'a> {
    pub operation: &'a str,
    pub input: &'a str,
}

/// Call one operation handler with JSON input in a fresh, empty interpreter.
/// Evaluation and invocation share the same resource budget.
pub fn call_plugin_operation_ts(
    source: &str,
    operation: &str,
    input_json: &str,
) -> Result<String, OperationFailure> {
    let snapshot = source::SourceSnapshot::plugin(source).map_err(OperationFailure::Failed)?;
    call_plugin_operation_snapshot(&snapshot, operation, input_json)
}

/// Prepare the retained graph, then invoke one handler in a fresh interpreter.
pub fn call_plugin_operation_snapshot(
    snapshot: &source::SourceSnapshot,
    operation: &str,
    input_json: &str,
) -> Result<String, OperationFailure> {
    call_plugin_operation_bounded(snapshot, operation, input_json, 512 * 1024)
}

/// The same call with a caller-chosen input bound. Acquisition provider turns
/// carry host-read response text (512 KiB per body) and use a 4 MiB total
/// serialized input bound (ADR 0016); the heap, stack, deadline and output
/// budget are unchanged.
pub fn call_plugin_operation_bounded(
    snapshot: &source::SourceSnapshot,
    operation: &str,
    input_json: &str,
    max_input_bytes: usize,
) -> Result<String, OperationFailure> {
    invoke_bounded(
        snapshot,
        operation,
        input_json,
        max_input_bytes,
        ResultBudget::Standard,
    )
}

#[derive(Clone, Copy)]
enum ResultBudget {
    Standard,
    Listening,
    /// ADR 0121: an AI turn's request body carries attached files and tool
    /// results, up to the 1 MiB AI POST limit; its result may hold 2 MiB of
    /// strings so that limit, not this one, is what a caller meets.
    Ai,
}

/// The string budget of an AI turn's result.
const AI_RESULT_STRING_BYTES: usize = 2 * 1024 * 1024;

/// An AI provider's turn (ADR 0121): as `call_plugin_operation_bounded`,
/// with a result large enough for a 1 MiB request body.
pub(crate) fn call_ai_operation(
    snapshot: &source::SourceSnapshot,
    operation: &str,
    input_json: &str,
    max_input_bytes: usize,
) -> Result<String, OperationFailure> {
    invoke_bounded(
        snapshot,
        operation,
        input_json,
        max_input_bytes,
        ResultBudget::Ai,
    )
}

pub(crate) fn call_listening_operation(
    snapshot: &source::SourceSnapshot,
    operation: &str,
    input_json: &str,
    max_input_bytes: usize,
) -> Result<String, OperationFailure> {
    invoke_bounded(
        snapshot,
        operation,
        input_json,
        max_input_bytes,
        ResultBudget::Listening,
    )
}

fn invoke_bounded(
    snapshot: &source::SourceSnapshot,
    operation: &str,
    input_json: &str,
    max_input_bytes: usize,
    result_budget: ResultBudget,
) -> Result<String, OperationFailure> {
    if input_json.len() > max_input_bytes {
        return Err(OperationFailure::Failed(format!(
            "plugin {operation} input exceeds {} KiB",
            max_input_bytes / 1024
        )));
    }
    let question = reuse::Question::Operation {
        name: operation,
        input: input_json,
    };
    let evaluate = || {
        let graph = preparation::PreparedGraph::new(snapshot, "plugin.ts")
            .map_err(OperationFailure::Failed)?;
        evaluate_module(
            graph,
            ModuleQuestion::Invoke(
                Invocation {
                    operation,
                    input: input_json,
                },
                result_budget,
            ),
        )
        .map_err(|failure| match failure {
            OperationFailure::Failed(message) if message == unimplemented_message(operation) => {
                OperationFailure::Unimplemented {
                    operation: operation.into(),
                }
            }
            other => other,
        })
    };
    match result_budget {
        ResultBudget::Standard => reuse::answer(snapshot, "plugin.ts", question, evaluate),
        // Fresh source facts on each request turn.
        ResultBudget::Listening | ResultBudget::Ai => evaluate(),
    }
}

/// Both source evaluation (including plugin-host) and direct JSON admission
/// reject authored IDs before typed decoding can discard or accept them.
/// ADR 0045: a plugin names its own records by key; korrid derives the id.
pub(crate) fn reject_derived_ids(declaration: &serde_json::Value) -> Result<(), String> {
    for (records, kind) in [
        ("runners", "runner"),
        ("systems", "system"),
        ("artifacts", "artifact"),
        ("modifiers", "modifier"),
        ("families", "family"),
        ("transports", "transport"),
        ("controls", "control"),
    ] {
        if let Some(records) = declaration
            .get(records)
            .and_then(serde_json::Value::as_object)
        {
            for (key, record) in records {
                if record
                    .as_object()
                    .is_some_and(|record| record.contains_key("id"))
                {
                    return Err(format!("{kind} {key}: id is derived; remove it"));
                }
            }
        }
    }
    // Discovery is a list; each entry names itself by its `key`.
    for (index, entry) in declaration
        .get("discovery")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        if entry
            .as_object()
            .is_some_and(|entry| entry.contains_key("id"))
        {
            return Err(format!(
                "discovery {index}: id is derived; remove it and name the entry by key"
            ));
        }
    }
    Ok(())
}

enum ModuleQuestion<'a> {
    Declaration,
    HasOperation(&'a str),
    Invoke(Invocation<'a>, ResultBudget),
    /// DEV-ONLY (`dev_plugins`): each program's kinds in declared order.
    ProgramKinds,
}

/// Inspect a callable without invoking it. Launch must reject authored settings
/// before validation can remove values when the default plan applies.
pub fn has_plugin_operation_snapshot(
    snapshot: &source::SourceSnapshot,
    operation: &str,
) -> Result<bool, String> {
    reuse::answer(
        snapshot,
        "plugin.ts",
        reuse::Question::HasOperation(operation),
        || {
            let graph = preparation::PreparedGraph::new(snapshot, "plugin.ts")?;
            evaluate_module(graph, ModuleQuestion::HasOperation(operation))
        },
    )
    .map(|answer| answer == "true")
    .map_err(|failure| failure.to_string())
}

fn evaluate_module(
    graph: preparation::PreparedGraph,
    question: ModuleQuestion<'_>,
) -> Result<String, OperationFailure> {
    // External declarations run before permission approval. Resource limits
    // therefore belong to the empty interpreter, not to the installed payload.
    // The allocator enforces the heap limit, so QuickJS keeps no limit of its own.
    let (budget, heap_exhausted) = heap::Budget::new();
    let runtime = Runtime::new_with_alloc(budget).map_err(|error| error.to_string())?;
    // QuickJS measures this from the native stack pointer at Runtime::new and
    // throws a RangeError before deep recursion, a deep JSON value or regex
    // compilation can overrun the thread. Calls run on Tokio blocking threads,
    // the discovery thread and Rust test threads, which have 2 MiB stacks.
    // 1 MiB is quickjs-ng's own default. A call that reaches it needs about
    // 1056 KiB of thread in total, so 2 MiB leaves about 1 MiB for the Rust
    // frames above and the native frames that run past the limit. Measured on
    // x86_64, it allows 1,000 levels of plain recursion and 294 through `map`
    // callbacks; 512 KiB allowed 495 and 145.
    runtime.set_max_stack_size(1024 * 1024);
    let installed = graph.install(&runtime);
    let rejections = completion::Rejections::install(&runtime);
    // Preparation has finished. One deadline includes context initialization,
    // extraction, queued jobs and timers. It never resets between phases.
    // The combined Effect and URL fixture graph needs 60-160 ms on a desktop
    // and went over 250 ms on CI runners, so the budget has room for slow
    // devices and loaded hosts.
    let started = Instant::now();
    let deadline = started + Duration::from_millis(1000);
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context = Context::full(&runtime).map_err(|error| error.to_string())?;

    let outcome = context.with(|ctx| -> Result<String, OperationFailure> {
        // Own all module roots inside this scope. Loader/native callbacks retain
        // only Weak references and cannot keep the interpreter alive on errors.
        let mut installed = installed;
        let completion = completion::Completion::install(&ctx, started, deadline)?;
        let object_constructor: Object = ctx
            .globals()
            .get("Object")
            .map_err(|error| format!("plugin sandbox not inspectable: {error}"))?;
        let plain_object_prototype: Object = object_constructor
            .get("prototype")
            .map_err(|error| format!("plugin sandbox not inspectable: {error}"))?;
        let object_to_string: Function = plain_object_prototype
            .get("toString")
            .map_err(|error| format!("plugin sandbox not inspectable: {error}"))?;
        let (module, evaluated) = installed.evaluate(&ctx)?;
        completion.initialize(&ctx, &evaluated)?;
        let exports = module.namespace().map_err(|error| error.to_string())?;
        let data = Object::new(ctx.clone()).map_err(|error| error.to_string())?;
        for property in exports.props::<String, Value>() {
            let (name, value) = property.map_err(|error| error.to_string())?;
            match name.as_str() {
                "name" | "title" | "description" | "providers" | "systems" | "families"
                | "runners" | "modifiers" | "transports" | "controls" | "groups" | "games"
                | "services" | "config" | "discovery" | "artifacts" | "account"
                // ADR 0107: a plugin folder's programs (dev_plugins.rs);
                // plugin-host admission refuses it. ADR 0117: a folder's
                // ports, which the plugin host opens.
                | "programs" | "ports"
                // ADR 0113: listening sources, players, and a @dev
                // plugin's hosts (plugin_listening.rs).
                | "listening" | "players" | "watching"
                // ADR 0121, slice E: the plugin calls the AI interface.
                | "usesAi" => {
                    data.set(name, value).map_err(|error| error.to_string())?;
                }
                // Handlers are callable operation code, never declaration data.
                "handlers" => validate_handlers(&value)?,
                _ => return Err(format!("unsupported plugin export: {name}").into()),
            }
        }
        let name: Value = data.get("name").map_err(|error| error.to_string())?;
        if !name.is_string()
            || name
                .get::<String>()
                .map_err(|error| error.to_string())?
                .is_empty()
        {
            return Err("plugin must export a non-empty name string".into());
        }
        let mut budget = OutputBudget {
            nodes: STANDARD_NODES,
            node_limit: STANDARD_NODES,
            string_bytes: 512 * 1024,
            deadline,
        };
        let declaration = json_data_from_js(
            data.as_value(),
            "$",
            0,
            &plain_object_prototype,
            &object_to_string,
            &mut budget,
        )?;
        // Capture declaration bytes before queued mutation, then complete all
        // initialization work before inspecting the callable or invoking it.
        completion.drain(&ctx, &rejections)?;
        reject_derived_ids(&declaration)?;
        // Local runners may use the default launch; settings-only runners still
        // render arguments. Admission never invokes the required callable.
        if let Some(runners) = declaration
            .get("runners")
            .and_then(serde_json::Value::as_object)
        {
            for runner in runners.values().filter(|runner| {
                runner
                    .get("program")
                    .and_then(serde_json::Value::as_str)
                    .is_some()
            }) {
                let local = ["systems", "releases"].iter().any(|kind| {
                    runner
                        .get(kind)
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|values| !values.is_empty())
                });
                if !local {
                    handler(&exports, SETTINGS_RENDER).map_err(|_| {
                        "native runner kind has no callable settings.render handler".to_owned()
                    })?;
                }
            }
        }
        if declaration
            .get("discovery")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|providers| !providers.is_empty())
        {
            handler(&exports, "discovery.discover").map_err(|_| {
                "discovery provider has no callable discovery.discover handler".to_owned()
            })?;
        }
        listening::validate(&exports, &declaration)?;
        // An explicit providers export is an acquisition provider (ADR 0016).
        if let Some(providers) = declaration
            .get("providers")
            .and_then(serde_json::Value::as_object)
            .filter(|providers| !providers.is_empty())
        {
            for operation in [
                "claims.search",
                "claims.details",
                "artifact.resolve-download",
            ] {
                handler(&exports, operation).map_err(|_| {
                    format!("acquisition provider has no callable {operation} handler")
                })?;
            }
            // ADR 0012 artifacts and ADR 0016 provider staging share the cache
            // grammar `cache/<plugin>/<key>/`; one key must not name both.
            let artifacts = declaration
                .get("artifacts")
                .and_then(serde_json::Value::as_object);
            for provider_id in providers.keys() {
                let key = provider_id.rsplit(':').next().unwrap_or(provider_id);
                if artifacts.is_some_and(|artifacts| artifacts.contains_key(key)) {
                    return Err(format!(
                        "artifact {key} has the same name as provider {provider_id}; they would share one cache directory"
                    )
                    .into());
                }
            }
        }
        let result = match question {
            ModuleQuestion::HasOperation(operation) => {
                serde_json::Value::Bool(handler(&exports, operation).is_ok())
            }
            ModuleQuestion::Invoke(invocation, result_budget) => {
                if matches!(result_budget, ResultBudget::Listening) {
                    // Keep the declaration at its ordinary budget, then allow the
                    // result enough nodes for 1,500 episodes with nested releases.
                    budget.nodes += LISTENING_NODES - STANDARD_NODES;
                    budget.node_limit = LISTENING_NODES;
                }
                if matches!(result_budget, ResultBudget::Ai) {
                    budget.string_bytes = AI_RESULT_STRING_BYTES;
                }
                let operation = invocation.operation;
                let handler = handler(&exports, operation)?;
                let argument = ctx
                    .json_parse(invocation.input)
                    .map_err(|error| error.to_string())?;
                let value: Value = handler.call((argument,)).map_err(|error| {
                    // Preserve the producer's code/message/retryable fields. Do not
                    // invoke toJSON/toString hooks while inspecting a thrown value.
                    let exception = error.is_exception().then(|| ctx.catch());
                    let object = exception.as_ref().and_then(Value::as_object);
                    let message = object
                        .and_then(|v| v.get::<_, String>("message").ok())
                        .unwrap_or_else(|| error.to_string());
                    match object.and_then(|v| v.get::<_, String>("code").ok()) {
                        Some(code) => OperationFailure::Plugin(PluginOperationError {
                            code,
                            message,
                            retryable: object.and_then(|v| v.get::<_, bool>("retryable").ok()),
                        }),
                        None => {
                            OperationFailure::Failed(format!("plugin {operation} failed: {message}"))
                        }
                    }
                })?;
                json_data_from_js(
                    &value,
                    "$.result",
                    0,
                    &plain_object_prototype,
                    &object_to_string,
                    &mut budget,
                )?
            }
            ModuleQuestion::Declaration => declaration,
            ModuleQuestion::ProgramKinds => program_kinds(&exports)?,
        };
        completion.drain(&ctx, &rejections)?;
        let output = serde_json::to_string(&result)
            .map_err(|error| format!("plugin result not serialisable: {error}"))?;
        completion.check_deadline()?;
        Ok(output)
    });
    // A refused allocation fails the call even if the plugin caught the error
    // or QuickJS dropped the work that hit it.
    if heap_exhausted.get() {
        return Err(format!("plugin exceeded its {} MiB heap", heap::HEAP_BYTES >> 20).into());
    }
    outcome
}

/// DEV-ONLY: `[[program, [kind, ...]], ...]` in the `programs` export's own
/// order. A declaration is a JSON object, whose key order a build of serde_json
/// without `preserve_order` (the plugin host's) does not keep; a device uses a
/// program's first kind it can run, so the order is part of the export.
/// Runs after admission, so `programs` is JSON data.
fn program_kinds(exports: &Object<'_>) -> Result<serde_json::Value, String> {
    let programs: Value = exports.get("programs").map_err(|error| error.to_string())?;
    let mut ordered = Vec::new();
    if let Some(programs) = programs.as_object() {
        for program in programs.props::<String, Value>() {
            let (name, kinds) = program.map_err(|error| error.to_string())?;
            let kinds = match kinds.as_object() {
                // `paths` is the program's paths (ADR 0107), not a kind.
                Some(kinds) => kinds
                    .keys::<String>()
                    .filter(|kind| !matches!(kind.as_deref(), Ok("paths")))
                    .map(|kind| kind.map(serde_json::Value::String))
                    .collect::<rquickjs::Result<Vec<_>>>()
                    .map_err(|error| error.to_string())?,
                None => Vec::new(),
            };
            ordered.push(serde_json::json!([name, kinds]));
        }
    }
    Ok(serde_json::Value::Array(ordered))
}

/// Every entry of the `handlers` export must be callable. Admission inspects
/// the shape only: it never invokes a handler and never judges its name, so a
/// plugin written for a newer host still loads and fails only when the host
/// asks for an operation this plugin does not implement.
fn validate_handlers(value: &Value<'_>) -> Result<(), String> {
    // A function or an array is an object to the interpreter. The handlers
    // export is a map of operation name to handler, and nothing else.
    let handlers = match value.as_object() {
        Some(handlers) if !value.is_function() && !handlers.is_array() => handlers,
        _ => return Err("plugin export handlers must be an object".to_owned()),
    };
    for property in handlers.props::<String, Value>() {
        let (name, handler) = property.map_err(|error| error.to_string())?;
        if !handler.is_function() {
            return Err(format!("plugin handler {name} must be a function"));
        }
    }
    Ok(())
}

fn unimplemented_message(operation: &str) -> String {
    format!("plugin has no handler for {operation}")
}

/// Resolve one operation handler. An operation the plugin does not implement
/// is an explicit failure, never a successful empty result.
fn handler<'js>(exports: &Object<'js>, operation: &str) -> Result<Function<'js>, String> {
    exports
        .get::<_, Object>("handlers")
        .map_err(|_| unimplemented_message(operation))?
        .get::<_, Function>(operation)
        .map_err(|_| unimplemented_message(operation))
}

// QuickJS accounts for shared strings once. Rust's JSON tree copies them, so
// its output needs a separate budget to prevent amplification outside the VM.
const STANDARD_NODES: usize = 8_192;
const LISTENING_NODES: usize = 65_536;

struct OutputBudget {
    node_limit: usize,
    nodes: usize,
    string_bytes: usize,
    deadline: Instant,
}

impl OutputBudget {
    fn too_many_nodes(&self) -> String {
        format!("plugin result exceeds its {} node budget", self.node_limit)
    }
    fn string(&mut self, value: &str) -> Result<(), String> {
        self.string_bytes = self
            .string_bytes
            .checked_sub(value.len())
            .ok_or_else(|| "plugin result exceeds its 512 KiB string budget".to_owned())?;
        Ok(())
    }
}

fn json_data_from_js<'js>(
    value: &Value<'js>,
    path: &str,
    depth: usize,
    plain_object_prototype: &Object<'js>,
    object_to_string: &Function<'js>,
    budget: &mut OutputBudget,
) -> Result<serde_json::Value, String> {
    if Instant::now() >= budget.deadline {
        return Err("plugin execution deadline exceeded".into());
    }
    budget.nodes = budget
        .nodes
        .checked_sub(1)
        .ok_or_else(|| budget.too_many_nodes())?;
    if depth > 64 {
        return Err(format!(
            "plugin result is not JSON data at {path}: nesting exceeds 64 levels"
        ));
    }

    match value.type_of() {
        Type::Null => Ok(serde_json::Value::Null),
        Type::Bool => value
            .get::<bool>()
            .map(serde_json::Value::Bool)
            .map_err(|error| format!("plugin result not inspectable at {path}: {error}")),
        Type::Int => value
            .get::<i32>()
            .map(serde_json::Number::from)
            .map(serde_json::Value::Number)
            .map_err(|error| format!("plugin result not inspectable at {path}: {error}")),
        Type::Float => {
            let number: f64 = value
                .get()
                .map_err(|error| format!("plugin result not inspectable at {path}: {error}"))?;
            // JS Number has no integer wire subtype. QuickJS may store even
            // Number(4207) as Float; preserve exact integers for typed consumers
            // such as ArtifactFile.sizeBytes, without rounding unsafe numbers.
            let number = if number.abs() <= 9_007_199_254_740_991.0 && number.fract() == 0.0 {
                serde_json::Number::from(number as i64)
            } else {
                serde_json::Number::from_f64(number).ok_or_else(|| {
                    format!("plugin result is not JSON data at {path}: non-finite number")
                })?
            };
            Ok(serde_json::Value::Number(number))
        }
        Type::String => {
            let string = value
                .get::<String>()
                .map_err(|error| format!("plugin result not inspectable at {path}: {error}"))?;
            budget.string(&string)?;
            Ok(serde_json::Value::String(string))
        }
        Type::Array => {
            let array = value
                .clone()
                .into_array()
                .expect("value type was checked as an array");
            if array.len() > budget.nodes {
                return Err(budget.too_many_nodes());
            }
            reject_symbol_properties(array.as_object(), path)?;
            let keys: BTreeSet<String> = array
                .as_object()
                .keys::<String>()
                .take(array.len() + 1)
                .collect::<rquickjs::Result<_>>()
                .map_err(|error| format!("plugin result not inspectable at {path}: {error}"))?;
            let expected_keys: BTreeSet<String> =
                (0..array.len()).map(|index| index.to_string()).collect();
            if keys != expected_keys {
                return Err(format!(
                    "plugin result is not JSON data at {path}: arrays must be dense and have no named properties"
                ));
            }
            let mut items = Vec::with_capacity(array.len());
            for index in 0..array.len() {
                let item: Value = array.get(index).map_err(|error| {
                    format!("plugin result not inspectable at {path}[{index}]: {error}")
                })?;
                items.push(json_data_from_js(
                    &item,
                    &format!("{path}[{index}]"),
                    depth + 1,
                    plain_object_prototype,
                    object_to_string,
                    budget,
                )?);
            }
            Ok(serde_json::Value::Array(items))
        }
        Type::Object => {
            let object = value
                .clone()
                .into_object()
                .expect("value type was checked as an object");
            let object_tag: String = object_to_string
                .call((This(value.clone()),))
                .map_err(|error| format!("plugin result not inspectable at {path}: {error}"))?;
            if object_tag != "[object Object]" {
                return Err(format!(
                    "plugin result is not JSON data at {path}: {object_tag}"
                ));
            }
            if let Some(prototype) = object.get_prototype() {
                if &prototype != plain_object_prototype {
                    return Err(format!(
                        "plugin result is not JSON data at {path}: non-plain object"
                    ));
                }
            }
            reject_symbol_properties(&object, path)?;
            let mut properties = serde_json::Map::new();
            for property in object.props::<String, Value>() {
                let (key, property_value) = property
                    .map_err(|error| format!("plugin result not inspectable at {path}: {error}"))?;
                budget.string(&key)?;
                let property_path = format!("{path}.{key}");
                properties.insert(
                    key,
                    json_data_from_js(
                        &property_value,
                        &property_path,
                        depth + 1,
                        plain_object_prototype,
                        object_to_string,
                        budget,
                    )?,
                );
            }
            Ok(serde_json::Value::Object(properties))
        }
        unsupported => Err(format!(
            "plugin result is not JSON data at {path}: found {unsupported}"
        )),
    }
}

fn reject_symbol_properties(object: &rquickjs::Object<'_>, path: &str) -> Result<(), String> {
    let symbol = object
        .own_keys::<rquickjs::Atom>(Filter::new().symbol().enum_only())
        .next()
        .transpose()
        .map_err(|error| format!("plugin result not inspectable at {path}: {error}"))?;
    if symbol.is_some() {
        Err(format!(
            "plugin result is not JSON data at {path}: symbol property"
        ))
    } else {
        Ok(())
    }
}

/// Load a TypeScript plugin end to end: transpile, then evaluate.
pub fn eval_plugin_ts(source: &str) -> Result<String, String> {
    eval_plugin_snapshot(&source::SourceSnapshot::plugin(source)?)
}

/// DEV-ONLY (`korri-publish dev-programs`): each program's kinds in declared
/// order, as JSON text. See `program_kinds`.
pub fn eval_dev_program_kinds(snapshot: &source::SourceSnapshot) -> Result<String, String> {
    evaluate_module(
        preparation::PreparedGraph::new(snapshot, "plugin.ts")?,
        ModuleQuestion::ProgramKinds,
    )
    .map_err(|failure| failure.to_string())
}

/// The files a plugin folder ships (ADR 0107): `plugin.ts`, every module it
/// imports or requires, transitively, and the `package.json` files above
/// them. Type-only imports are erased before the graph is read, so a type
/// file never ships. Sorted; nothing else in the folder reaches a device.
pub fn plugin_files(snapshot: &source::SourceSnapshot) -> Result<Vec<String>, String> {
    let graph = preparation::PreparedGraph::new(snapshot, "plugin.ts")?;
    let mut files = std::collections::BTreeSet::new();
    for module in graph.module_names() {
        files.insert(module.to_owned());
        files.extend(packages::metadata_names(snapshot, module));
    }
    Ok(files.into_iter().collect())
}

/// Eagerly prepare the closed source graph from retained bytes only.
/// Preparation has no hard host-memory or time guarantee; VM limits start after it.
pub fn eval_plugin_snapshot(snapshot: &source::SourceSnapshot) -> Result<String, String> {
    reuse::answer(snapshot, "plugin.ts", reuse::Question::Declaration, || {
        evaluate_module(
            preparation::PreparedGraph::new(snapshot, "plugin.ts")?,
            ModuleQuestion::Declaration,
        )
    })
    .map_err(|failure| failure.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_program_kinds_keep_their_declared_order() {
        let source = source::SourceSnapshot::plugin(
            "export const name = 'game'\n\
             export const programs = { b: { nix: { flake: 'x' }, paths: { run: 'x' }, appimage: { release: 'github:o/r' } },\n\
               a: { paths: { run: 'x' }, appimage: { release: 'github:o/r' }, nix: { flake: 'x' } } }",
        )
        .unwrap();
        let kinds: serde_json::Value =
            serde_json::from_str(&eval_dev_program_kinds(&source).unwrap()).unwrap();
        assert_eq!(
            kinds,
            serde_json::json!([["b", ["nix", "appimage"]], ["a", ["appimage", "nix"]]])
        );
        let none = source::SourceSnapshot::plugin("export const name = 'game'").unwrap();
        assert_eq!(eval_dev_program_kinds(&none).unwrap(), "[]");
    }

    #[test]
    fn named_module_exports_are_the_only_declaration_source() {
        let json = eval_plugin_ts("export const name: string = 'clock'; export const transports = {}; export const controls = {};").expect("named module");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&json).unwrap()["name"],
            "clock"
        );
        for source in [
            "({name: 'clock'})",
            "export default {name: 'clock'}",
            "export const namespace = '@impostor'; export const name = 'clock';",
            "export const name = 'clock'; export const contributes = {};",
            "export const name = 'clock'; export const unknown = {};",
            "export const name = 'clock'; export const handlers = () => {};",
            "export const name = 'clock'; export const handlers = {'launch.prepare': 42};",
            "export const name = 'clock'; export const discovery = () => ({});",
            "export const name = 'clock'; export const systems = {x: undefined};",
        ] {
            assert!(eval_plugin_ts(source).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn operation_presence_inspects_without_invoking_and_does_not_hide_invalid_source() {
        let snapshot = source::SourceSnapshot::plugin("export const name='presence'; export const handlers={'launch.prepare':()=>{throw Error('must not call')}};").unwrap();
        assert!(has_plugin_operation_snapshot(&snapshot, LAUNCH_PREPARE).unwrap());
        assert!(!has_plugin_operation_snapshot(&snapshot, SETTINGS_RENDER).unwrap());
        assert!(call_plugin_operation_snapshot(&snapshot, LAUNCH_PREPARE, "{}").is_err());
        for source in [
            "export const name='presence'; export const handlers={'launch.prepare':42};",
            "export const name='presence'; throw Error('module failed');",
        ] {
            let snapshot = source::SourceSnapshot::plugin(source).unwrap();
            assert!(has_plugin_operation_snapshot(&snapshot, LAUNCH_PREPARE).is_err());
        }
    }

    #[test]
    fn typescript_example_runs_and_types_are_erased() {
        let source = include_str!("../examples/catalog.plugin.ts");
        let json = eval_plugin_ts(source).expect("example plugin should run");
        assert!(json.contains("\"name\":\"catalog\""), "got: {json}");
        assert!(
            json.contains("\"gba\":{\"title\":\"Game Boy Advance\"}"),
            "got: {json}"
        );
        let javascript = transpile_ts(source).unwrap();
        assert!(!javascript.contains("interface"));
        assert!(!javascript.contains(": string"));
    }

    #[test]
    fn shared_strings_cannot_expand_into_unbounded_rust_output() {
        let error = eval_plugin("export const name = 'clock'; const value = 'x'.repeat(10000); export const systems = Array(1000).fill(value)").unwrap_err();
        assert!(error.contains("string budget"), "{error}");
    }

    #[test]
    fn plugin_computes_rather_than_merely_parses() {
        let json = eval_plugin_ts("const items: number[] = [1, 2, 3]; export const name = 'clock'; export const systems = {total: items.reduce((sum, n) => sum + n, 0)}").unwrap();
        assert_eq!(json, "{\"name\":\"clock\",\"systems\":{\"total\":6}}");
    }

    #[test]
    fn numeric_output_preserves_safe_integer_limits_and_fractions() {
        let source = "export const name = 'catalog'; export const handlers = {'claims.search': () => ({positive: Number.MAX_SAFE_INTEGER, negative: -Number.MAX_SAFE_INTEGER, zero: -0.0, fraction: 0.25, unsafe: Number.MAX_SAFE_INTEGER + 1})};";
        let output = call_plugin_operation_ts(source, "claims.search", "{}").unwrap();
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["positive"].as_u64(), Some(9_007_199_254_740_991));
        assert_eq!(value["negative"].as_i64(), Some(-9_007_199_254_740_991));
        assert_eq!(value["zero"].as_u64(), Some(0));
        assert_eq!(value["fraction"].as_f64(), Some(0.25));
        assert!(value["fraction"].is_f64());
        assert!(value["unsafe"].is_f64());
    }

    #[test]
    fn syntax_and_missing_names_are_errors_not_panics() {
        assert!(eval_plugin("this is not javascript {{{")
            .unwrap_err()
            .contains("failed to parse"));
        assert!(eval_plugin_ts("const x: = 3")
            .unwrap_err()
            .contains("failed to parse"));
        assert!(eval_plugin_ts("const unused = 1")
            .unwrap_err()
            .contains("name"));
    }

    #[test]
    fn sandbox_exposes_no_host_capabilities_or_imports() {
        for probe in [
            "typeof require",
            "typeof process",
            "typeof fetch",
            "typeof globalThis.XMLHttpRequest",
        ] {
            let json = eval_plugin(&format!(
                "export const name = 'clock'; export const description = {probe}"
            ))
            .unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&json).unwrap()["description"],
                "undefined"
            );
        }
        for source in [
            "import x from 'fs'; export const name = 'clock';",
            "export const name = 'clock'; await import('fs');",
            "export const name = 'clock'; await new Promise(() => {});",
        ] {
            assert!(eval_plugin_ts(source).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn an_operation_is_deferred_callable_and_does_not_keep_state_between_calls() {
        let source = "export const name = 'clock'; let calls = 0; export const handlers = {'launch.prepare': function (input) { calls++; return {args: [input.path], calls}; }}";
        assert_eq!(eval_plugin_ts(source).unwrap(), "{\"name\":\"clock\"}");
        let input = r#"{"path":"/games/a.gba"}"#;
        let first = call_plugin_operation_ts(source, LAUNCH_PREPARE, input).unwrap();
        assert_eq!(first, "{\"args\":[\"/games/a.gba\"],\"calls\":1}");
        assert_eq!(
            call_plugin_operation_ts(source, LAUNCH_PREPARE, input).unwrap(),
            first
        );
        assert!(
            call_plugin_operation_ts("export const name = 'clock'", LAUNCH_PREPARE, input).is_err()
        );
        assert!(call_plugin_operation_ts(source, LAUNCH_PREPARE, "invalid JSON").is_err());
        assert!(
            call_plugin_operation_ts(source, LAUNCH_PREPARE, &" ".repeat(512 * 1024 + 1)).is_err()
        );
    }

    #[test]
    fn the_host_names_the_operation_and_an_unimplemented_one_fails_explicitly() {
        let source = "export const name = 'clock'; export const handlers = {'launch.prepare': () => ({picked: 'launch.prepare'}), 'settings.describe': () => ({picked: 'settings.describe'})}";
        assert_eq!(
            call_plugin_operation_ts(source, "settings.describe", "null").unwrap(),
            "{\"picked\":\"settings.describe\"}"
        );
        assert_eq!(
            call_plugin_operation_ts(source, LAUNCH_PREPARE, "null").unwrap(),
            "{\"picked\":\"launch.prepare\"}"
        );
        // An operation this plugin does not implement is reported as its own
        // case, never answered with an empty success and never confused with a
        // handler that ran and failed.
        let failure = call_plugin_operation_ts(source, "session.control", "null").unwrap_err();
        assert!(failure.is_unimplemented(), "{failure}");
        assert!(failure.to_string().contains("session.control"), "{failure}");
        let failure = call_plugin_operation_ts("export const name = 'clock'", "job.status", "null")
            .unwrap_err();
        assert!(failure.is_unimplemented(), "{failure}");
        let failure = call_plugin_operation_ts(
            "export const name = 'clock'; export const handlers = {'job.status': () => { throw new Error('boom'); }}",
            "job.status",
            "null",
        )
        .unwrap_err();
        assert!(!failure.is_unimplemented(), "{failure}");
    }

    #[test]
    fn both_module_and_callback_share_bounded_execution_and_json_output() {
        for body in [
            "while (true) {}",
            "const a=[]; while(true) a.push(new Array(100000).fill(1))",
            "throw new Error('bad launch')",
            "return undefined",
            "return Promise.resolve({})",
            "return {nested: () => {}}",
            "return Array(10000).fill(0)",
            "return Array(1000).fill('x'.repeat(10000))",
        ] {
            let source =
                format!("export const name = 'clock'; export const handlers = {{'launch.prepare': function (input) {{ {body} }}}}");
            assert!(eval_plugin_ts(&source).is_ok());
            assert!(
                call_plugin_operation_ts(&source, "launch.prepare", "null").is_err(),
                "accepted {body}"
            );
        }
        assert!(eval_plugin_ts("export const name = 'clock'; while (true) {}").is_err());
        assert!(eval_plugin_ts(&" ".repeat(128 * 1024 + 1)).is_err());
    }
}

#[cfg(test)]
mod operation_error_tests {
    use super::*;
    #[test]
    fn structured_plugin_errors_keep_the_producers_code_message_and_retryability() {
        let source = "export const name='errors'; export const handlers={'launch.compose': () => { throw Object.assign(new Error('setting sharpness must be an integer 0..20'), {code:'setting-range',retryable:false}); }};";
        let failure = call_plugin_operation_ts(source, LAUNCH_COMPOSE, "{}").unwrap_err();
        assert_eq!(
            failure.to_string(),
            "setting sharpness must be an integer 0..20 (setting-range)"
        );
        match failure {
            OperationFailure::Plugin(error) => {
                assert_eq!(error.code, "setting-range");
                assert_eq!(error.retryable, Some(false));
            }
            other => panic!("lost the structured error: {other:?}"),
        }
        let failure = call_plugin_operation_ts("export const name='errors'; export const handlers={'launch.compose': () => { throw new Error('ordinary error'); }};", LAUNCH_COMPOSE, "{}").unwrap_err();
        assert!(matches!(failure, OperationFailure::Failed(_)));
        assert!(failure.to_string().contains("ordinary error"));
    }
}
