use super::{handler, Object};
pub(super) fn validate(
    exports: &Object<'_>,
    declaration: &serde_json::Value,
) -> Result<(), String> {
    // ADR 0114: at least one complete source family, with shared transport and report.
    if declaration
        .get("listening")
        .and_then(serde_json::Value::as_object)
        .is_some_and(|sources| !sources.is_empty())
    {
        let missing = |family: &[&str]| {
            family
                .iter()
                .filter(|name| handler(exports, name).is_err())
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        };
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
    Ok(())
}
