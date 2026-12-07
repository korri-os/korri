//! Velvet's first model, from the Thor (2026-12-06, the largest of a trace of
//! korrid's velvet model: 190 games, 218 pooled media), through the same
//! engine calls the shell makes when it loads a surface (`Shell::load`):
//! evaluate logic.js, `setModel`, `init`, `update(Resized)`, the first
//! `view`. Each phase is timed on the logic thread's CPU clock, best of
//! several fresh engines.
//!
//! The model is a saved copy with the Wi-Fi names and the account name
//! replaced (`tests/models/thor-first-model.json`). `VELVET_FIRST_MODEL=FILE`
//! times another model (a file of `{model}` or a bare model).

use korri_shell::{budget_clock::BudgetClock, engine, messages};
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf, time::Duration};

/// How much slower the Thor's big cores run QuickJS than the workstation
/// these tests run on: 2 to 3 times per thread. The bound takes the slow end.
const THOR_FACTOR: f64 = 3.0;
/// The whole load on the Thor, estimated, must stay under this: a tenth of
/// the shell's load budget (`engine::LOAD_BUDGET`).
const THOR_LOAD_MS: f64 = 200.0;
const ENGINES: usize = 7;

fn package() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packages/velvet")
}

fn model() -> String {
    let path = std::env::var_os("VELVET_FIRST_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/models/thor-first-model.json")
        });
    let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    match value.get("model") {
        Some(model) => model.to_string(),
        None => value.to_string(),
    }
}

fn limits() -> engine::Limits {
    engine::Limits {
        clock: BudgetClock::ThreadCpu,
        ..engine::Limits::default()
    }
}

#[derive(Default, Clone, Copy)]
struct Phases {
    evaluate: Duration,
    set_model: Duration,
    init: Duration,
    resized: Duration,
    view: Duration,
    view_bytes: usize,
}

impl Phases {
    fn total(&self) -> Duration {
        self.evaluate + self.set_model + self.init + self.resized + self.view
    }
}

fn once(source: &str, model: &str, width: u32, height: u32) -> Phases {
    let mut phases = Phases::default();
    let clock = BudgetClock::ThreadCpu;
    let started = clock.start();
    let mut engine = engine::Engine::load(source, limits()).unwrap();
    phases.evaluate = started.elapsed();
    let started = clock.start();
    engine.set_model(model).unwrap();
    phases.set_model = started.elapsed();
    let started = clock.start();
    engine
        .init(&engine::effective_preferences(
            engine.declaration(),
            &BTreeMap::new(),
        ))
        .unwrap();
    phases.init = started.elapsed();
    let started = clock.start();
    engine
        .update(&messages::resized(width as f32, height as f32))
        .unwrap();
    phases.resized = started.elapsed();
    let started = clock.start();
    let view = engine.view().unwrap();
    phases.view = started.elapsed();
    phases.view_bytes = view.to_string().len();
    phases
}

/// The Thor's first model loads, through the first view, in well under the
/// shell's load budget on the Thor's clock (estimated from this machine's
/// CPU time times THOR_FACTOR).
#[test]
fn the_thors_first_model_loads_well_inside_the_budget() {
    let source = std::fs::read_to_string(package().join("logic.js")).unwrap();
    let model = model();
    // The Thor draws at 1920x1080; the other sizes for the record.
    for (width, height) in [(1920, 1080), (1240, 1080), (640, 480)] {
        let runs: Vec<Phases> = (0..ENGINES)
            .map(|_| once(&source, &model, width, height))
            .collect();
        let best = *runs.iter().min_by_key(|p| p.total()).unwrap();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        eprintln!(
            "{width}x{height}, model {} bytes: evaluate {:.1} ms, setModel {:.1} ms, init {:.1} ms, Resized {:.1} ms, view {:.1} ms ({} bytes); total {:.1} ms here, about {:.0} ms on the Thor (x{THOR_FACTOR})",
            model.len(),
            ms(best.evaluate),
            ms(best.set_model),
            ms(best.init),
            ms(best.resized),
            ms(best.view),
            best.view_bytes,
            ms(best.total()),
            ms(best.total()) * THOR_FACTOR,
        );
        assert!(
            ms(best.total()) * THOR_FACTOR < THOR_LOAD_MS,
            "{width}x{height}: the first model's load takes about {:.0} ms on the Thor, over {THOR_LOAD_MS} ms",
            ms(best.total()) * THOR_FACTOR
        );
    }
}
