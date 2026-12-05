//! Measure the Ludusavi manifest index on a real device and print what it
//! resolves for real library games. Read-only: it opens the manifest and
//! the library documents and writes nothing. It confirms installs as the
//! daemon does: from discovery's journal in the private state root and the
//! installed plugins' discovery rules.
//!
//! ```text
//! ludusavi_probe <manifest.yaml> <storage root> <private state root> <person key> <game id>...
//! ludusavi_probe --full-parse <manifest.yaml>
//! ludusavi_probe --fetch <folder>
//! ```
//!
//! `--fetch` runs korrid's own check against the real manifest URL into a
//! scratch folder, twice: the second check is made a day later and sends
//! the stored `ETag`.
//!
//! `--full-parse` measures what parsing the whole manifest into YAML values
//! would cost, the design the index avoids.
use std::{fs::File, path::Path, process, time::Instant};

fn main() {
    if let Err(error) = run() {
        eprintln!("LUDUSAVI PROBE FAILED: {error}");
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().map(String::as_str) == Some("--fetch") {
        let folder = arguments.get(1).ok_or("usage: --fetch <folder>")?;
        let store = korrid::ludusavi::ManifestStore::at(
            folder.into(),
            Some(korrid::ludusavi::MANIFEST_URL.into()),
        );
        let now = std::time::SystemTime::now();
        for when in [now, now + korrid::ludusavi::CHECK_AFTER] {
            let started = Instant::now();
            let checked = store.refresh_if_due(when).map_err(|e| e.to_string())?;
            println!(
                "check: {checked:?} in {:.0} ms; memory {}",
                started.elapsed().as_secs_f64() * 1000.0,
                memory()
            );
        }
        return Ok(());
    }
    if arguments.first().map(String::as_str) == Some("--full-parse") {
        let path = arguments
            .get(1)
            .ok_or("usage: --full-parse <manifest.yaml>")?;
        let before = memory();
        let started = Instant::now();
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let value: std::collections::BTreeMap<String, serde_yaml::Value> =
            serde_yaml::from_slice(&bytes).map_err(|e| e.to_string())?;
        let elapsed = started.elapsed();
        println!(
            "full parse: {} entries in {:.0} ms; memory before {before}; after {}",
            value.len(),
            elapsed.as_secs_f64() * 1000.0,
            memory()
        );
        return Ok(());
    }
    let [manifest, storage_root, private_root, person, games @ ..] = arguments.as_slice() else {
        return Err(
            "usage: <manifest.yaml> <storage root> <private state root> <person key> <game id>..."
                .into(),
        );
    };
    let before = memory();
    let started = Instant::now();
    let file = File::open(manifest).map_err(|e| e.to_string())?;
    let index = korrid::ludusavi::Index::build(file).map_err(|e| e.to_string())?;
    let elapsed = started.elapsed();
    println!(
        "index: {} entries in {:.0} ms; memory before {before}; after {}",
        index.entry_count(),
        elapsed.as_secs_f64() * 1000.0,
        memory()
    );
    let root = Path::new(storage_root);
    let state = korrid::config::snapshot::ConfigSnapshotCoordinator::new(root).reload();
    if let Some(diagnostic) = state.diagnostic {
        return Err(format!("library: {}", diagnostic.message));
    }
    let account_root = korrid::saves::account_root(root, person)?;
    let registry = korrid::plugin_policy::installed_registry().map_err(|e| e.to_string())?;
    for game in games {
        let started = Instant::now();
        let found = korrid::ludusavi::locations(
            &index,
            &state.snapshot,
            &registry,
            Path::new(private_root),
            &account_root,
            game,
        )
        .map_err(|failure| failure.message)?;
        let elapsed = started.elapsed();
        println!(
            "lookup {game}: {:.1} ms\n{}",
            elapsed.as_secs_f64() * 1000.0,
            serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?
        );
    }
    println!("memory at end {}", memory());
    Ok(())
}

/// Resident and peak resident memory, from `/proc/self/status`.
fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find(|line| line.starts_with(name))
            .map(|line| line[name.len()..].trim().to_owned())
            .unwrap_or_else(|| "?".into())
    };
    format!("VmRSS {} (peak VmHWM {})", field("VmRSS:"), field("VmHWM:"))
}
