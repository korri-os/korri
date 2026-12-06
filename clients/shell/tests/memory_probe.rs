//! Memory across switches: compiling, creating and dropping the real
//! package's components 20 times must not grow by a font file per round
//! (a package font is about 100 KiB). `--nocapture` prints each step.

use korri_shell::{
    backend::headless::Headless,
    engine, memory,
    package::{self, Package},
};
use slint::ComponentHandle;
use std::path::Path;

fn rss() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}

fn trim() {
    // SAFETY: glibc's malloc_trim returns freed heap to the system.
    unsafe { libc::malloc_trim(0) };
}

#[test]
fn memory_stays_flat_over_20_rounds_of_the_package() {
    // As korri-shell's main does: without it a freed frame buffer pair can
    // stay in the heap and show as one 2.5 MiB step in a random round.
    memory::fix_mmap_threshold();
    Headless::install();
    let velvet =
        Package::at(&Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/velvet")).unwrap();
    let report = |label: &str, f: &mut dyn FnMut()| {
        for _ in 0..3 {
            f();
        }
        // A loaded machine can leave one step in a measurement (a heap grown while other
        // processes held memory back); a leak grows in every one. Up to three, the lowest.
        let mut lowest = i64::MAX;
        for _ in 0..3 {
            trim();
            let before = rss();
            for _ in 0..20 {
                f();
            }
            trim();
            let after = rss();
            let per_round = (after as i64 - before as i64) / 20;
            eprintln!("{label}: {before} -> {after} KiB ({per_round:+} KiB per round)");
            lowest = lowest.min(per_round);
            if lowest < 48 {
                break;
            }
        }
        assert!(
            lowest < 48,
            "{label} grows {lowest} KiB per round in each of three measurements"
        );
    };
    report("compile", &mut || {
        drop(package::compile(&velvet).unwrap());
    });
    let views = package::compile(&velvet).unwrap();
    report("create+show+drop", &mut || {
        let c = views.surface.create().unwrap();
        c.show().unwrap();
        Headless::render();
        c.hide().unwrap();
        drop(c);
    });
    report("create+drop (no show)", &mut || {
        drop(views.surface.create().unwrap());
    });
    let source = velvet.logic_source().unwrap();
    report("engine load", &mut || {
        drop(
            engine::Engine::load(
                &source,
                engine::Limits {
                    clock: korri_shell::budget_clock::BudgetClock::ThreadCpu,
                    ..engine::Limits::default()
                },
            )
            .unwrap(),
        );
    });
}
