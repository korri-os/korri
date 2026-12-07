//! One surface's logic in its own QuickJS runtime (rquickjs 0.14, korrid's
//! engine), contract 3.1 and 3.9.
//!
//! The state never leaves the engine: a closure created after `logic.js`
//! holds `state` and the current `model`. Only strings cross: the model and
//! messages as JSON in, requests and views as JSON out.
//!
//! Limits (contract amendment A5): the runtime's heap is capped at
//! [`HEAP_LIMIT`], and a call still running after [`STUCK_LIMIT`] is
//! interrupted. Breaking either, throwing, or returning the wrong shape is a
//! [`Violation`]; the shell then unloads the surface and asks the person what
//! to do. A call over [`CALL_BUDGET`] is no violation: the engine records it
//! (`take_slowest`) and the shell logs it as a performance defect.

use crate::budget_clock::{BudgetClock, Timer};
use anyhow::{anyhow, Result};
use rquickjs::{Context, Function, Object, Persistent, Runtime};
use serde_json::Value;
use std::{cell::Cell, collections::BTreeMap, fmt, rc::Rc, time::Duration};

/// Contract 3.9: QuickJS heap per surface.
pub const HEAP_LIMIT: usize = 64 * 1024 * 1024;
/// Contract 3.9 and A5: the performance budget per `update`, `view` and
/// `overlay` call (and per `setModel` after the surface loaded). A call over it
/// is a performance defect, logged by the shell; the surface keeps running.
pub const CALL_BUDGET: Duration = Duration::from_millis(50);
/// Time for one surface load: evaluating `logic.js`, reading its
/// declarations, the first model and `init`, together. Once per load or switch.
/// Only the time inside those calls counts: the shell's waits between them (for
/// korrid's declare, preferences and first model, for the surface's window) are
/// not the logic's.
pub const LOAD_BUDGET: Duration = Duration::from_millis(2_000);
/// A5: a call after the load still running after this long is stuck. The
/// engine interrupts it, and the shell unloads the surface. The load budget's
/// value.
pub const STUCK_LIMIT: Duration = LOAD_BUDGET;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Wall time on devices; explicitly ThreadCpu in verification and tests.
    pub clock: BudgetClock,
    pub heap: usize,
    /// Per `update`, `view` and `overlay` call: the performance budget. Not
    /// enforced by the engine.
    pub call: Duration,
    /// Per call after the load: a call still running after this is interrupted.
    pub stuck: Duration,
    /// Bundle evaluation through `init`, once.
    pub load: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            clock: BudgetClock::Wall,
            heap: HEAP_LIMIT,
            call: CALL_BUDGET,
            stuck: STUCK_LIMIT,
            load: LOAD_BUDGET,
        }
    }
}

/// Why a surface's logic stopped being trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Violation {
    /// A call was still running at its limit (the load budget while loading,
    /// the stuck limit after), and was interrupted.
    Time { call: &'static str, millis: u128 },
    /// The heap limit was reached.
    Memory { call: &'static str },
    /// The logic threw.
    Exception { call: &'static str, message: String },
    /// The logic returned something the contract does not allow.
    Contract { call: &'static str, message: String },
}

impl Violation {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Time { .. } => "time",
            Self::Memory { .. } => "memory",
            Self::Exception { .. } => "exception",
            Self::Contract { .. } => "contract",
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Time { call, millis } => {
                write!(
                    f,
                    "{call} was still running after {millis} ms and was stopped"
                )
            }
            Self::Memory { call } => write!(f, "{call} reached the QuickJS heap limit"),
            Self::Exception { call, message } => write!(f, "{call} threw: {message}"),
            Self::Contract { call, message } => write!(f, "{call}: {message}"),
        }
    }
}

impl std::error::Error for Violation {}

// Contract 3.6: the treaty's preference types, limits and checks.
pub use korri_surface_treaty::{
    valid_preference_key, SurfacePreferenceDeclaration as Preference,
    SurfacePreferenceMark as Mark, PREFERENCE_MAX_KEYS as MAX_PREFERENCES,
    PREFERENCE_MAX_VALUE_BYTES as MAX_PREFERENCE_BYTES,
};

/// A package's declaration, in key order.
pub type Declaration = BTreeMap<String, Preference>;

/// Check a `preferences` declaration against contract 3.6, through the
/// treaty's own parse and `check_preference_declarations`.
pub fn check_declaration(value: &Value) -> Result<Declaration, String> {
    let declarations: korri_surface_treaty::SurfacePreferenceDeclarations =
        serde_json::from_value(value.clone()).map_err(|error| {
            format!("preferences must map keys to {{ mark: \"shared\" | \"device\", initial: string }}: {error}")
        })?;
    korri_surface_treaty::check_preference_declarations(&declarations)
        .map_err(|refusal| refusal.to_string())?;
    Ok(declarations.into_iter().collect())
}

/// Stored values where korrid has them, the declared initial otherwise.
/// Stored keys the package no longer declares, and oversized values, are dropped.
pub fn effective_preferences(
    declaration: &Declaration,
    stored: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    declaration
        .iter()
        .map(|(key, preference)| {
            let value = stored
                .get(key)
                .filter(|v| v.len() <= MAX_PREFERENCE_BYTES)
                .unwrap_or(&preference.initial);
            (key.clone(), value.clone())
        })
        .collect()
}

const BOOTSTRAP: &str = r#"(() => {
  const CONTRACT = "contract: ";
  const s = globalThis.surface;
  if (s === null || typeof s !== "object") throw new TypeError(CONTRACT + "logic.js must define globalThis.surface");
  for (const name of ["init", "update", "view"]) if (typeof s[name] !== "function") throw new TypeError(CONTRACT + `surface.${name} must be a function`);
  if (s.overlay !== undefined && typeof s.overlay !== "function") throw new TypeError(CONTRACT + "surface.overlay must be a function");
  let state;
  let model;
  const text = (value, what) => {
    const out = JSON.stringify(value);
    if (typeof out !== "string") throw new TypeError(CONTRACT + `${what} must return JSON`);
    return out;
  };
  return {
    preferences: () => text(s.preferences ?? {}, "preferences"),
    panes: () => (s.panes === undefined && s.arrangement === undefined ? "null" : text({ panes: s.panes, arrangement: s.arrangement }, "panes")),
    hasOverlay: () => typeof s.overlay === "function",
    setModel: (json) => { model = JSON.parse(json); },
    init: (preferences) => { state = s.init(model, JSON.parse(preferences)); },
    update: (message) => {
      const step = s.update(state, JSON.parse(message), model);
      if (step === null || typeof step !== "object" || !("state" in step) || !Array.isArray(step.requests))
        throw new TypeError(CONTRACT + "update must return { state, requests }");
      // "1": update returned a new state object, so view() may differ.
      const changed = step.state !== state;
      state = step.state;
      return (changed ? "1" : "0") + text(step.requests, "update requests");
    },
    view: (window) => text(s.view(state, model, Number(window)), "view"),
    overlay: () => text(s.overlay(state, model), "overlay"),
  };
})()"#;

/// Purity, as the spike's verifier enforced it: the clock and the random
/// generator throw, so a replay of the same messages gives the same views.
/// Explicit `new Date(ms)` stays available for formatting model timestamps.
const SANDBOX: &str = "Date.now = () => { throw new Error('Date.now is not available to surfaces'); };\nMath.random = () => { throw new Error('Math.random is not available to surfaces'); };";

/// A package's panes (ADR 0086): the treaty's `SurfacePackagePanes`.
pub use korri_surface_treaty::SurfacePackagePanes as Panes;

/// Check a `panes` and `arrangement` declaration: both absent (`None`), or
/// what korrid places (`SurfacePackagePanes::check`).
pub fn check_panes(value: &Value) -> Result<Option<Panes>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let panes: Panes = serde_json::from_value(value.clone()).map_err(|error| {
        format!("panes must be a list of pane ids, with an arrangement: {error}")
    })?;
    panes.check()?;
    Ok(Some(panes))
}

pub struct Engine {
    // Field order: the persistent handle and context drop before the runtime.
    dispatch: Persistent<Object<'static>>,
    context: Context,
    runtime: Runtime,
    deadline: Rc<Cell<(Timer, Duration)>>,
    limits: Limits,
    declaration: Declaration,
    panes: Option<Panes>,
    has_overlay: bool,
    /// See `view_stale`.
    stale: bool,
    max_call: Duration,
    /// The slowest call since the last `take_slowest`, after the load.
    slowest: Option<(&'static str, Duration)>,
    /// While loading (until `init` returns): the time spent inside the load's
    /// calls so far. Every call in that phase shares `limits.load`; the time
    /// between them (the shell waiting for korrid, creating windows) is not
    /// the logic's and does not count.
    loading: Option<Duration>,
    load_time: Duration,
}

impl Engine {
    /// Evaluate `logic.js` and read its preference declaration.
    pub fn load(source: &str, limits: Limits) -> Result<Self, Violation> {
        Self::load_stoppable(source, limits, Default::default())
    }

    /// `load`, with a flag another thread sets to interrupt whatever call runs (a surface
    /// unloaded while its logic runs on its own thread, `crate::logic`).
    pub fn load_stoppable(
        source: &str,
        limits: Limits,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self, Violation> {
        let runtime = Runtime::new().map_err(|e| Violation::Exception {
            call: "load",
            message: e.to_string(),
        })?;
        runtime.set_memory_limit(limits.heap);
        runtime.set_max_stack_size(1024 * 1024);
        let deadline = Rc::new(Cell::new((limits.clock.start(), limits.load)));
        let interrupt_deadline = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let (started, budget) = interrupt_deadline.get();
            stop.load(std::sync::atomic::Ordering::Relaxed) || started.elapsed() >= budget
        })));
        let context = Context::full(&runtime).map_err(|e| Violation::Exception {
            call: "load",
            message: e.to_string(),
        })?;
        let started = limits.clock.start();
        deadline.set((started, limits.load));
        let dispatch = context.with(|ctx| -> Result<Persistent<Object<'static>>, Violation> {
            let run = || -> rquickjs::Result<Persistent<Object<'static>>> {
                ctx.eval::<(), _>(SANDBOX)?;
                ctx.eval::<(), _>(source)?;
                let object: Object = ctx.eval(BOOTSTRAP)?;
                Ok(Persistent::save(&ctx, object))
            };
            run().map_err(|error| classify("load", error, &ctx))
        })?;
        let mut engine = Self {
            dispatch,
            context,
            runtime,
            deadline,
            limits,
            declaration: Declaration::new(),
            panes: None,
            has_overlay: false,
            stale: true,
            max_call: Duration::ZERO,
            slowest: None,
            loading: Some(started.elapsed()),
            load_time: Duration::ZERO,
        };
        engine.over_budget("load", Duration::ZERO)?;
        let declaration = engine.call_string("preferences", &[])?;
        let declaration: Value =
            serde_json::from_str(&declaration).map_err(|e| Violation::Contract {
                call: "preferences",
                message: e.to_string(),
            })?;
        engine.declaration =
            check_declaration(&declaration).map_err(|message| Violation::Contract {
                call: "preferences",
                message,
            })?;
        let panes = engine.call_string("panes", &[])?;
        let panes: Value = serde_json::from_str(&panes).map_err(|e| Violation::Contract {
            call: "panes",
            message: e.to_string(),
        })?;
        engine.panes = check_panes(&panes).map_err(|message| Violation::Contract {
            call: "panes",
            message,
        })?;
        engine.has_overlay = engine.call_bool("hasOverlay")?;
        Ok(engine)
    }

    pub fn declaration(&self) -> &Declaration {
        &self.declaration
    }

    /// The package's panes, exactly as declared (`None` when absent).
    pub fn panes(&self) -> Option<&Panes> {
        self.panes.as_ref()
    }

    pub fn has_overlay(&self) -> bool {
        self.has_overlay
    }

    /// Load time: the time inside bundle evaluation and the calls through
    /// `init`, together. Zero until `init` returned.
    pub fn load_time(&self) -> Duration {
        self.load_time
    }

    /// The slowest `update`, `view`, `overlay` or later `setModel` call so far.
    pub fn max_call(&self) -> Duration {
        self.max_call
    }

    /// The slowest call (its name and selected-clock time) since the last time this was
    /// asked, after the load. The shell compares it with `limits().call`.
    pub fn take_slowest(&mut self) -> Option<(&'static str, Duration)> {
        self.slowest.take()
    }

    /// Current QuickJS heap use, in bytes.
    pub fn heap_bytes(&self) -> usize {
        self.runtime.memory_usage().memory_used_size.max(0) as usize
    }

    /// Run QuickJS's cycle collector now, between calls, and set its next
    /// threshold as QuickJS does after a collection it starts itself: half as
    /// much again as the heap left (quickjs.c, `js_trigger_gc`).
    pub fn collect_garbage(&self) {
        self.runtime.run_gc();
        let left = self.runtime.memory_usage().malloc_size.max(0) as usize;
        self.runtime.set_gc_threshold(left + left / 2);
    }

    /// The heap size, in bytes, at which QuickJS next collects garbage. QuickJS
    /// moves it only when it collects, so a call that changes it collected.
    pub fn gc_threshold(&self) -> usize {
        self.context.with(|ctx| {
            // SAFETY: the context is alive for this closure, and so is the
            // runtime it belongs to; JS_GetGCThreshold only reads a field.
            unsafe {
                rquickjs::qjs::JS_GetGCThreshold(rquickjs::qjs::JS_GetRuntime(
                    ctx.as_raw().as_ptr(),
                )) as usize
            }
        })
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Replace the model the logic sees. Parsed once per publish.
    pub fn set_model(&mut self, model_json: &str) -> Result<(), Violation> {
        self.stale = true;
        self.call_unit("setModel", model_json)
    }

    pub fn init(&mut self, preferences: &BTreeMap<String, String>) -> Result<(), Violation> {
        let text = serde_json::to_string(preferences).expect("string map serialises");
        self.call_unit("init", &text)?;
        if let Some(spent) = self.loading.take() {
            self.load_time = spent;
        }
        Ok(())
    }

    /// Run `update`; returns the requests it asked for.
    pub fn update(&mut self, message: &Value) -> Result<Vec<Value>, Violation> {
        let reply = self.call_string("update", &[&message.to_string()])?;
        let (changed, requests) = reply.split_at(1.min(reply.len()));
        if changed != "0" {
            self.stale = true;
        }
        let requests: Vec<Value> =
            serde_json::from_str(requests).map_err(|e| Violation::Contract {
                call: "update",
                message: e.to_string(),
            })?;
        Ok(requests)
    }

    /// `view(state, model, 0)`: the view of window 0, the shell's `Surface`.
    pub fn view(&mut self) -> Result<Value, Violation> {
        self.view_window(0)
    }

    /// `view(state, model, window)`: the view of one window of a package with
    /// panes (ADR 0086), by its index in `SurfaceModel.windows`.
    pub fn view_window(&mut self, window: u32) -> Result<Value, Violation> {
        self.call_json_with("view", &window.to_string())
    }

    /// Whether `view()` and `overlay()` may differ from their last results:
    /// the model was replaced, or an `update` returned a new state object
    /// (both are pure functions of state and model, contract 3.1).
    pub fn view_stale(&self) -> bool {
        self.stale
    }

    /// The views were drawn from the current state and model.
    pub fn views_drawn(&mut self) {
        self.stale = false;
    }

    /// `None` when the package has no `overlay`.
    pub fn overlay(&mut self) -> Result<Option<Value>, Violation> {
        if !self.has_overlay {
            return Ok(None);
        }
        self.call_json("overlay").map(Some)
    }

    fn call_json(&mut self, name: &'static str) -> Result<Value, Violation> {
        let text = self.call_string(name, &[])?;
        Self::json_object(name, &text)
    }

    fn call_json_with(&mut self, name: &'static str, argument: &str) -> Result<Value, Violation> {
        let text = self.call_string(name, &[argument])?;
        Self::json_object(name, &text)
    }

    fn json_object(name: &'static str, text: &str) -> Result<Value, Violation> {
        let value: Value = serde_json::from_str(text).map_err(|e| Violation::Contract {
            call: name,
            message: e.to_string(),
        })?;
        if !value.is_object() {
            return Err(Violation::Contract {
                call: name,
                message: format!("{name} must return an object"),
            });
        }
        Ok(value)
    }

    fn call_unit(&mut self, name: &'static str, argument: &str) -> Result<(), Violation> {
        self.invoke(name, |function| function.call::<_, ()>((argument,)))
    }

    fn call_bool(&mut self, name: &'static str) -> Result<bool, Violation> {
        self.invoke(name, |function| function.call::<_, bool>(()))
    }

    fn call_string(&mut self, name: &'static str, arguments: &[&str]) -> Result<String, Violation> {
        match arguments {
            [] => self.invoke(name, |function| function.call::<_, String>(())),
            [one] => {
                let one = one.to_string();
                self.invoke(name, move |function| {
                    function.call::<_, String>((one.as_str(),))
                })
            }
            _ => unreachable!("dispatch functions take at most one argument"),
        }
    }

    fn invoke<T>(
        &mut self,
        name: &'static str,
        call: impl for<'js> FnOnce(Function<'js>) -> rquickjs::Result<T>,
    ) -> Result<T, Violation> {
        let started = self.limits.clock.start();
        self.deadline.set((started, self.budget()));
        let dispatch = self.dispatch.clone();
        let result = self.context.with(|ctx| {
            let object = dispatch
                .restore(&ctx)
                .map_err(|e| classify(name, e, &ctx))?;
            let function: Function = object.get(name).map_err(|e| classify(name, e, &ctx))?;
            call(function).map_err(|e| classify(name, e, &ctx))
        });
        let took = started.elapsed();
        if let Some(spent) = &mut self.loading {
            *spent += took;
        } else {
            if crate::profile::enabled() {
                eprintln!(
                    "SHELL_PROFILE phase=engine call={name} ms={:.3}",
                    took.as_secs_f64() * 1000.0
                );
            }
            self.max_call = self.max_call.max(took);
            if self.slowest.is_none_or(|(_, slowest)| took > slowest) {
                self.slowest = Some((name, took));
            }
        }
        self.over_budget(name, took)?;
        result
    }

    /// What the next call may take: while loading, what the load's calls left
    /// of the load budget; after, the stuck limit.
    fn budget(&self) -> Duration {
        match self.loading {
            Some(spent) => self.limits.load.saturating_sub(spent),
            None => self.limits.stuck,
        }
    }

    /// While loading, the load's calls so far (`took` already counted) against
    /// the load budget; after, `took` against the stuck limit.
    fn over_budget(&self, call: &'static str, took: Duration) -> Result<(), Violation> {
        let (elapsed, budget) = match self.loading {
            Some(spent) => (spent, self.limits.load),
            None => (took, self.limits.stuck),
        };
        if elapsed > budget {
            return Err(Violation::Time {
                call,
                millis: elapsed.as_millis(),
            });
        }
        Ok(())
    }
}

fn classify(call: &'static str, error: rquickjs::Error, ctx: &rquickjs::Ctx<'_>) -> Violation {
    let message = match error {
        rquickjs::Error::Exception => {
            let caught = ctx.catch();
            if let Some(exception) = caught.as_exception() {
                exception.message().unwrap_or_default().to_string()
            } else {
                format!("{caught:?}")
            }
        }
        rquickjs::Error::Allocation => return Violation::Memory { call },
        other => other.to_string(),
    };
    if let Some(rest) = message.strip_prefix("contract: ") {
        return Violation::Contract {
            call,
            message: trim(rest),
        };
    }
    if message.contains("out of memory") {
        Violation::Memory { call }
    } else if message.contains("interrupted") {
        Violation::Time {
            call,
            millis: STUCK_LIMIT.as_millis(),
        }
    } else {
        Violation::Exception {
            call,
            message: trim(&message),
        }
    }
}

fn trim(message: &str) -> String {
    message.chars().take(300).collect()
}

/// Read a package's `logic.js`.
pub fn read_source(path: &std::path::Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|e| anyhow!("read {}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| anyhow!("{} is not UTF-8", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    mod support {
        use crate as korri_shell;
        include!("../tests/support/mod.rs");
    }

    fn cpu_limits() -> Limits {
        Limits {
            clock: BudgetClock::ThreadCpu,
            ..Limits::default()
        }
    }
    use serde_json::json;

    const COUNTER: &str = r#"
      globalThis.surface = {
        preferences: { "velvet.motion": { mark: "device", initial: "full" } },
        init: (model, prefs) => ({ n: new Map([["n", 0]]), look: prefs["velvet.motion"], total: model.total }),
        update: (state, message, model) => {
          if (message._tag === "Pressed" && message.button === "right") {
            const n = new Map(state.n); n.set("n", n.get("n") + 1);
            return { state: { ...state, n }, requests: [{ _tag: "FocusGame", gameId: String(n.get("n")) }] };
          }
          return { state, requests: [] };
        },
        view: (state, model) => ({ position: state.n.get("n"), look: state.look, total: model.total }),
      };"#;

    fn prefs(look: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("velvet.motion".to_owned(), look.to_owned())])
    }

    #[test]
    fn keeps_non_json_state_inside_and_returns_requests() -> Result<(), Violation> {
        let mut engine = Engine::load(COUNTER, cpu_limits())?;
        assert_eq!(engine.declaration()["velvet.motion"].initial, "full");
        engine.set_model(r#"{"total": 3}"#)?;
        engine.init(&prefs("reduced"))?;
        assert_eq!(
            engine.view()?,
            json!({"position": 0, "look": "reduced", "total": 3})
        );
        let requests = engine.update(&json!({"_tag": "Pressed", "button": "right"}))?;
        assert_eq!(requests, vec![json!({"_tag": "FocusGame", "gameId": "1"})]);
        engine.set_model(r#"{"total": 9}"#)?;
        assert_eq!(engine.view()?["total"], 9);
        assert_eq!(engine.view()?["position"], 1);
        assert_eq!(engine.overlay()?, None);
        Ok(())
    }

    fn spin(ms: u64) -> String {
        support::cpu_spin(ms)
    }

    #[test]
    fn a_slow_bundle_and_init_share_the_load_budget_not_the_call_budget() {
        // 60 ms of evaluation and 60 ms of init: over the 50 ms call budget,
        // inside the 2 s load budget.
        let source = format!(
            "{}\nglobalThis.surface = {{ init: () => {{ {} return 0; }}, update: (s) => ({{ state: s, requests: [] }}), view: () => ({{}}) }};",
            spin(60),
            spin(60)
        );
        let mut engine = Engine::load(&source, cpu_limits()).expect("a 60 ms load succeeds");
        engine.set_model("{}").expect("model");
        engine
            .init(&BTreeMap::new())
            .expect("init inside the load budget");
        assert!(
            engine.load_time() >= Duration::from_millis(110),
            "{:?}",
            engine.load_time()
        );
        assert!(
            engine.max_call() < CALL_BUDGET,
            "load calls are not per-call calls"
        );
        // After init, every call is measured against the 50 ms budget.
        engine
            .update(&json!({"_tag": "KorriPublished"}))
            .expect("update");
        assert!(engine
            .take_slowest()
            .is_some_and(|(call, _)| call == "update"));
    }

    #[test]
    fn a_slow_call_is_recorded_not_refused() {
        // A5: 80 ms is over the 50 ms budget and far from the stuck limit.
        let source = format!(
            "globalThis.surface = {{ init: () => 0, update: (s) => {{ {} return {{ state: s + 1, requests: [] }}; }}, view: (s) => ({{ n: s }}) }};",
            spin(80)
        );
        let mut engine = Engine::load(&source, cpu_limits()).expect("load");
        engine.set_model("{}").expect("model");
        engine.init(&BTreeMap::new()).expect("init");
        assert_eq!(engine.take_slowest(), None, "load calls are not recorded");
        engine
            .update(&json!({"_tag": "KorriPublished"}))
            .expect("a slow update returns");
        assert_eq!(engine.view().expect("view")["n"], 1);
        let (call, took) = engine.take_slowest().expect("recorded");
        assert_eq!(call, "update");
        assert!(took > CALL_BUDGET, "{took:?}");
        assert_eq!(engine.take_slowest(), None, "taken once");
    }

    #[test]
    fn a_load_over_two_seconds_is_refused() {
        let started = BudgetClock::ThreadCpu.start();
        let error = Engine::load("while (true) {}", cpu_limits())
            .err()
            .expect("refused");
        assert_eq!(error.kind(), "time", "{error}");
        let elapsed = started.elapsed();
        assert!(
            elapsed >= LOAD_BUDGET && elapsed < LOAD_BUDGET + Duration::from_millis(500),
            "{elapsed:?}"
        );
        // The budget covers evaluation and init together.
        let source = format!(
            "{}\nglobalThis.surface = {{ init: () => {{ while (true) {{}} }}, update: (s) => ({{ state: s, requests: [] }}), view: () => ({{}}) }};",
            spin(1500)
        );
        let mut engine = Engine::load(&source, cpu_limits()).expect("1.5 s evaluation fits");
        engine.set_model("{}").expect("model");
        let started = BudgetClock::ThreadCpu.start();
        let error = engine.init(&BTreeMap::new()).unwrap_err();
        assert_eq!(error.kind(), "time", "{error}");
        assert!(
            started.elapsed() < Duration::from_millis(1_000),
            "init gets only what evaluation left"
        );
    }

    /// The Thor, 2026-12-07: the shell started the logic, then waited for a korrid that had
    /// just restarted (declare, preferences, the first model) and created the surface's
    /// window; on the device's wall clock that wait was charged to the load, and the first
    /// call after it, `setModel`, was refused at 2306 ms. The load budget counts the time
    /// inside the logic's calls, not the shell's waits between them.
    #[test]
    fn a_wait_between_load_calls_is_not_charged_to_the_load() {
        let limits = Limits {
            clock: BudgetClock::Wall,
            load: Duration::from_millis(300),
            ..Limits::default()
        };
        let mut engine = Engine::load(COUNTER, limits).expect("load");
        std::thread::sleep(Duration::from_millis(400));
        engine
            .set_model(r#"{"total": 3}"#)
            .expect("the wait for korrid is not the logic's time");
        std::thread::sleep(Duration::from_millis(400));
        engine.init(&prefs("full")).expect("init");
        assert!(
            engine.load_time() < Duration::from_millis(300),
            "{:?}",
            engine.load_time()
        );
    }

    #[test]
    fn a_runaway_call_is_stopped_at_the_stuck_limit() {
        let source = "globalThis.surface = { init: () => 0, update: (s) => { while (true) {} }, view: () => ({}) };";
        let limits = Limits {
            stuck: Duration::from_millis(200),
            ..cpu_limits()
        };
        let mut engine = Engine::load(source, limits).expect("load");
        engine.set_model("{}").expect("model");
        engine.init(&BTreeMap::new()).expect("init");
        let started = BudgetClock::ThreadCpu.start();
        let error = engine
            .update(&json!({"_tag": "KorriPublished"}))
            .unwrap_err();
        assert_eq!(error.kind(), "time", "{error}");
        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(200) && elapsed < Duration::from_millis(700),
            "{elapsed:?}"
        );
    }

    #[test]
    fn a_collection_between_calls_moves_the_threshold_as_quickjs_does() {
        // Each update keeps 64 objects that refer to themselves: only the
        // cycle collector frees them once the next update drops them.
        let source = "globalThis.surface = { init: () => [], update: (s) => { const kept = []; for (let i = 0; i < 64; i++) { const o = {}; o.self = o; kept.push(o); } return { state: kept, requests: [] }; }, view: () => ({}) };";
        let mut engine = Engine::load(source, cpu_limits()).expect("load");
        engine.set_model("{}").expect("model");
        engine.init(&BTreeMap::new()).expect("init");
        let before = engine.gc_threshold();
        engine.collect_garbage();
        let left = engine.runtime.memory_usage().malloc_size as usize;
        assert_eq!(engine.gc_threshold(), left + left / 2);
        assert_ne!(engine.gc_threshold(), before);
        // A call that crosses no threshold leaves it where it was.
        let threshold = engine.gc_threshold();
        engine
            .update(&json!({"_tag": "KorriPublished"}))
            .expect("update");
        assert_eq!(engine.gc_threshold(), threshold);
    }

    #[test]
    fn a_heap_blow_up_breaks_the_memory_limit() {
        let source = "globalThis.surface = { init: () => 0, update: (s) => { const a = []; while (true) a.push(new Uint8Array(1 << 20)); }, view: () => ({}) };";
        let limits = Limits {
            heap: 16 * 1024 * 1024,
            stuck: Duration::from_secs(5),
            ..cpu_limits()
        };
        let mut engine = Engine::load(source, limits).expect("load");
        engine.set_model("{}").expect("model");
        engine.init(&BTreeMap::new()).expect("init");
        let error = engine
            .update(&json!({"_tag": "KorriPublished"}))
            .unwrap_err();
        assert_eq!(error.kind(), "memory", "{error}");
    }

    #[test]
    fn wrong_shapes_and_throws_are_violations() {
        let old_style =
            "globalThis.surface = { init: () => 0, update: (s) => s, view: () => ({}) };";
        let mut engine = Engine::load(old_style, cpu_limits()).expect("load");
        engine.set_model("{}").expect("model");
        engine.init(&BTreeMap::new()).expect("init");
        assert_eq!(
            engine
                .update(&json!({"_tag": "KorriPublished"}))
                .unwrap_err()
                .kind(),
            "contract"
        );
        let throws = "globalThis.surface = { init: () => 0, update: (s) => ({state: s, requests: []}), view: () => { throw new Error('planted') } };";
        let mut engine = Engine::load(throws, cpu_limits()).expect("load");
        engine.set_model("{}").expect("model");
        engine.init(&BTreeMap::new()).expect("init");
        let error = engine.view().unwrap_err();
        assert!(
            matches!(&error, Violation::Exception { message, .. } if message.contains("planted")),
            "{error}"
        );
        assert!(Engine::load("globalThis.surface = {}", cpu_limits()).is_err());
        let clock = "globalThis.surface = { init: () => Date.now(), update: (s) => ({state: s, requests: []}), view: () => ({}) };";
        let mut engine = Engine::load(clock, cpu_limits()).expect("load");
        engine.set_model("{}").expect("model");
        assert_eq!(
            engine.init(&BTreeMap::new()).unwrap_err().kind(),
            "exception"
        );
    }

    #[test]
    fn panes_are_two_upper_above_lower_or_absent() {
        let load = |line: &str| {
            Engine::load(
                &format!("globalThis.surface = {{ {line} init: () => 0, update: (s) => ({{ state: s, requests: [] }}), view: (s, m, w) => ({{ window: w }}) }};"),
                cpu_limits(),
            )
        };
        assert_eq!(load("").unwrap().panes(), None);
        let panes = load(r#"panes: ["stage", "floor"], arrangement: "upper-above-lower","#)
            .unwrap()
            .panes()
            .cloned();
        assert_eq!(
            panes.map(|p| p.panes),
            Some(vec!["stage".to_owned(), "floor".to_owned()])
        );
        for wrong in [
            r#"panes: ["stage"], arrangement: "upper-above-lower","#,
            r#"panes: ["stage", "floor"],"#,
            r#"panes: ["stage", "floor"], arrangement: "side-by-side","#,
            r#"arrangement: "upper-above-lower","#,
            r#"panes: "stage", arrangement: "upper-above-lower","#,
        ] {
            let error = load(wrong)
                .err()
                .unwrap_or_else(|| panic!("{wrong} accepted"));
            assert!(
                matches!(error, Violation::Contract { call: "panes", .. }),
                "{wrong}: {error}"
            );
        }
    }

    /// ADR 0086: `view` gets the window's index as its third argument.
    #[test]
    fn view_gets_the_window_index() {
        let source = "globalThis.surface = { init: () => 0, update: (s) => ({ state: s, requests: [] }), view: (s, m, w) => ({ window: w }) };";
        let mut engine = Engine::load(source, cpu_limits()).unwrap();
        engine.set_model("{}").unwrap();
        engine.init(&BTreeMap::new()).unwrap();
        assert_eq!(engine.view().unwrap(), serde_json::json!({ "window": 0 }));
        assert_eq!(
            engine.view_window(1).unwrap(),
            serde_json::json!({ "window": 1 })
        );
    }

    #[test]
    fn declarations_follow_contract_3_6() {
        assert!(
            check_declaration(&json!({"velvet.motion": {"mark": "device", "initial": "full"}}))
                .is_ok()
        );
        assert!(check_declaration(&json!({"Velvet": {"mark": "shared", "initial": ""}})).is_err());
        assert!(check_declaration(&json!({"a": {"mark": "cloud", "initial": ""}})).is_err());
        assert!(
            check_declaration(&json!({"a": {"mark": "device", "initial": "x".repeat(257)}}))
                .is_err()
        );
        let many: serde_json::Map<String, Value> = (0..17)
            .map(|i| (format!("k{i}"), json!({"mark": "device", "initial": ""})))
            .collect();
        assert!(check_declaration(&Value::Object(many)).is_err());
        assert!(!valid_preference_key(&"a".repeat(33)));
        let declaration = check_declaration(&json!({"a": {"mark": "device", "initial": "one"}, "b": {"mark": "shared", "initial": "two"}})).unwrap();
        let stored = BTreeMap::from([
            ("a".to_owned(), "stored".to_owned()),
            ("gone".to_owned(), "x".to_owned()),
        ]);
        let effective = effective_preferences(&declaration, &stored);
        assert_eq!(
            effective,
            BTreeMap::from([
                ("a".to_owned(), "stored".to_owned()),
                ("b".to_owned(), "two".to_owned())
            ])
        );
    }
}
