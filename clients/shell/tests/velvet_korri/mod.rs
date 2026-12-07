//! The mini korrid Velvet's package tests drive logic.js against, and the
//! scenarios they play through it (preview/scenarios).

use korri_shell::{catalog, engine};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// A mini korrid: the scenario's model, the cursor window over its games,
/// `systems`, and MoveCatalog and FocusGame answered as korrid would.
pub(crate) struct Korri {
    pub(crate) model: Value,
    pub(crate) games: Option<Vec<Value>>,
    pub(crate) query: Value,
    pub(crate) from: Value,
    pub(crate) count: usize,
    pub(crate) focused: Option<String>,
    pub(crate) actions: Value,
}

impl Korri {
    pub(crate) fn new(mut model: Value) -> Self {
        let games = model["catalog"]["games"].as_array().cloned();
        let actions = model
            .pointer("/focusedGame/actions")
            .cloned()
            .unwrap_or(json!([]));
        model.as_object_mut().unwrap().remove("focusedGame");
        Self {
            model,
            games,
            query: catalog::default_query(),
            from: json!({"_tag": "Start"}),
            count: catalog::DEFAULT_COUNT,
            focused: None,
            actions,
        }
    }
    pub(crate) fn published(&self) -> String {
        let mut model = self.model.clone();
        if let Some(games) = &self.games {
            model["catalog"] = catalog::window(games, &self.query, &self.from, self.count);
            model["systems"] = json!(catalog::systems(games));
        }
        if let Some(id) = &self.focused {
            model["focusedGame"] = json!({"gameId": id, "actions": self.actions});
        }
        model.to_string()
    }
    pub(crate) fn answer(&mut self, requests: &[Value]) -> bool {
        let mut changed = false;
        for request in requests {
            match request["_tag"].as_str() {
                Some("MoveCatalog") => {
                    self.query = request["query"].clone();
                    self.from = request["from"].clone();
                    self.count = request["count"].as_u64().unwrap_or(50) as usize;
                    changed = true;
                }
                Some("FocusGame") => {
                    self.focused = request["gameId"].as_str().map(str::to_owned);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }
}

thread_local! {
    /// The longest `update` since it was last read, in CPU ns of this thread
    /// (each test runs on its own thread).
    static LONGEST_UPDATE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The longest `update` since the last call of this, in CPU ns.
pub(crate) fn longest_update() -> u64 {
    LONGEST_UPDATE.with(|longest| longest.replace(0))
}

pub(crate) fn deliver(engine: &mut engine::Engine, korri: &mut Korri, message: Value) {
    let mut queue = vec![message];
    while let Some(message) = queue.pop() {
        let started = korri_shell::budget_clock::BudgetClock::ThreadCpu.start();
        let requests = engine.update(&message).unwrap();
        let took = started.elapsed().as_nanos() as u64;
        LONGEST_UPDATE.with(|longest| longest.set(longest.get().max(took)));
        if korri.answer(&requests) {
            engine.set_model(&korri.published()).unwrap();
            queue.push(json!({"_tag": "KorriPublished"}));
        }
    }
}

pub(crate) fn limits() -> engine::Limits {
    engine::Limits {
        stuck: std::time::Duration::from_secs(5),
        clock: korri_shell::budget_clock::BudgetClock::ThreadCpu,
        ..engine::Limits::default()
    }
}

pub(crate) fn scenarios(root: &Path) -> Vec<(String, Value)> {
    scenarios_in(&root.join("preview/scenarios"))
}

/// The scenarios frames draw: VELVET_SCENARIOS=DIR, else the package's own.
pub(crate) fn frame_scenarios(root: &Path) -> Vec<(String, Value)> {
    match std::env::var_os("VELVET_SCENARIOS") {
        Some(dir) => scenarios_in(Path::new(&dir)),
        None => scenarios(root),
    }
}

pub(crate) fn scenarios_in(dir: &Path) -> Vec<(String, Value)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    let only: Option<Vec<String>> = std::env::var("VELVET_ONLY")
        .ok()
        .map(|o| o.split(',').map(str::to_owned).collect());
    paths
        .iter()
        .map(|path| {
            (
                path.file_stem().unwrap().to_string_lossy().to_string(),
                path,
            )
        })
        .filter(|(name, _)| only.as_ref().is_none_or(|only| only.contains(name)))
        .map(|(name, path)| {
            (
                name,
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(),
            )
        })
        .collect()
}

pub(crate) fn scenario(root: &Path, name: &str) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(root.join(format!("preview/scenarios/{name}.json"))).unwrap(),
    )
    .unwrap()
}

/// logic.js loaded and started on a scenario's first model, at a size.
pub(crate) fn start(
    root: &Path,
    model: &Value,
    width: u32,
    height: u32,
) -> (engine::Engine, Korri) {
    let source = std::fs::read_to_string(root.join("logic.js")).unwrap();
    let mut korri = Korri::new(model.clone());
    let mut engine = engine::Engine::load(&source, limits()).unwrap();
    engine.set_model(&korri.published()).unwrap();
    engine
        .init(&engine::effective_preferences(
            engine.declaration(),
            &BTreeMap::new(),
        ))
        .unwrap();
    // The shell's Resized comes before the first view. (No KorriPublished here: the shell
    // sends one with each model Korri pushes, not with the one a surface starts on.)
    deliver(
        &mut engine,
        &mut korri,
        json!({"_tag": "Resized", "width": width, "height": height}),
    );
    (engine, korri)
}

pub(crate) fn step(engine: &mut engine::Engine, korri: &mut Korri, scenario: &Value, step: &str) {
    if let Some(index) = step.strip_prefix("model ") {
        let next = Korri::new(scenario["models"][index.parse::<usize>().unwrap()].clone());
        korri.model = next.model;
        korri.games = next.games;
        korri.actions = next.actions;
        engine.set_model(&korri.published()).unwrap();
        deliver(engine, korri, json!({"_tag": "KorriPublished"}));
    } else if let Some(seconds) = step.strip_prefix("wait") {
        let ms = (seconds.trim().parse::<f64>().unwrap_or(1.0) * 1000.0) as u64;
        deliver(engine, korri, json!({"_tag": "Tick", "idleMs": ms}));
    } else {
        deliver(engine, korri, json!({"_tag": "Pressed", "button": step}));
    }
}
