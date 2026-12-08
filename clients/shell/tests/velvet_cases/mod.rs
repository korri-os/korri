//! Velvet's package tests run their cases (a scenario at a size, a preview
//! file, a state at a size) on worker threads, a case at a time a thread.
//! Each case is checked exactly as it was one after another: it starts its
//! own engine and window, and only what never changes between cases (the
//! compiled views) is made once a thread. The results come back in the
//! cases' order, so a failure reads the same whatever thread found it.
//!
//! Slint keeps its platform, windows, timers and animations a thread, so a
//! thread's `setup` installs the platform, and a case never leaves its thread. The clock the tests
//! step past every motion is the whole process's: a step on one thread only
//! brings the others' motions to their end sooner, and every check steps it
//! again before it reads anything.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};

/// Worker threads: `VELVET_THREADS`, else one a core.
fn threads() -> usize {
    std::env::var("VELVET_THREADS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
        .max(1)
}

/// `each` over `cases` on worker threads, each with its own `setup` (made
/// once a thread, before its first case); the results in the cases' order.
/// A case that panics fails the whole call once every thread has stopped.
pub(crate) fn in_parallel<C: Sync, S, R: Send>(
    cases: &[C],
    setup: impl Fn() -> S + Sync,
    each: impl Fn(&mut S, &C) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<R>>> = cases.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..threads().min(cases.len()) {
            scope.spawn(|| {
                let mut state = None;
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(case) = cases.get(at) else {
                        break;
                    };
                    let state = state.get_or_insert_with(&setup);
                    let result = each(state, case);
                    *results[at].lock().unwrap() = Some(result);
                }
            });
        }
    });
    results
        .into_iter()
        .map(|result| {
            result
                .into_inner()
                .unwrap()
                .expect("every case ran")
        })
        .collect()
}
