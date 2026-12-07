//! The Home/Return transition's timing record, moved out of
//! `session_state.rs` to keep that file small.
use std::time::Instant;

/// One process-local observation per Home/Return, not another placement model.
#[derive(Default)]
pub(super) struct TransitionTrace {
    pub(super) phases_ms: std::collections::BTreeMap<&'static str, u128>,
    pub(super) lock_holder: Option<&'static str>,
    pub(super) lock_holder_elapsed_ms: Option<u128>,
    pub(super) overlay_output: Option<String>,
    pub(super) focus_target: Option<i64>,
    pub(super) press_to_dim_ms: Option<u128>,
}

impl TransitionTrace {
    pub(super) fn time<T>(&mut self, phase: &'static str, effect: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = effect();
        *self.phases_ms.entry(phase).or_default() += start.elapsed().as_millis();
        result
    }
}
