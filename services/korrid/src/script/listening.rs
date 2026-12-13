use super::{handler, Object};

/// A non-empty `<export>` map of sources.
fn declares(declaration: &serde_json::Value, export: &str) -> bool {
    declaration
        .get(export)
        .and_then(serde_json::Value::as_object)
        .is_some_and(|sources| !sources.is_empty())
}

pub(super) fn validate(
    exports: &Object<'_>,
    declaration: &serde_json::Value,
) -> Result<(), String> {
    let missing = |family: &[&str]| {
        family
            .iter()
            .filter(|name| handler(exports, name).is_err())
            .copied()
            .collect::<Vec<_>>()
            .join(", ")
    };
    // ADR 0114: at least one complete source family, with shared transport and report.
    if declares(declaration, "listening") {
        let podcasts = missing(&["podcasts.list", "episodes.list"]);
        let music = missing(&["albums.list", "tracks.list", "history.list"]);
        if !music.is_empty() && !podcasts.is_empty() {
            return Err(format!("listening source needs callable {podcasts} or {music}").into());
        }
        for name in ["release.resolve-stream", "playback.report"] {
            handler(exports, name)
                .map_err(|_| format!("listening source has no callable {name} handler"))?;
        }
    }
    // ADR 0123: the movie family, the show family or both, and always
    // resume, stream, report, the watched mark and search.
    if declares(declaration, "watching") {
        let movies = missing(&["movies.list"]);
        let shows = missing(&["shows.list", "seasons.list", "episodes.list"]);
        if !movies.is_empty() && !shows.is_empty() {
            return Err(format!(
                "watching source needs callable {movies} or {shows}"
            ));
        }
        for name in [
            "resume.list",
            "release.resolve-stream",
            "playback.report",
            "played.set",
            "search",
        ] {
            handler(exports, name)
                .map_err(|_| format!("watching source has no callable {name} handler"))?;
        }
    }
    Ok(())
}
