//! What a save declaration read says when it fails: redacted, bounded,
//! and naming the game.
use super::*;

pub(super) fn declaration_diagnostic(command: &[String], reason: String) -> SaveDiagnostic {
    use crate::launcher::{
        plugin_launch::{LaunchComposition, PluginLaunchInput, PreparedLaunch},
        redaction::{redact_text, LaunchRedaction},
    };
    // Use the same native append/env redaction as plugin-launch diagnostics.
    // Fail closed if the host's handoff cannot supply that context.
    let context = (|| {
        let input: PluginLaunchInput = serde_json::from_str(command.get(3)?).ok()?;
        let composition: LaunchComposition = serde_json::from_str(command.get(4)?).ok()?;
        let mut redaction = LaunchRedaction::from_composition(&composition).ok()?;
        if command.get(1).map(String::as_str) == Some("plugin-launch") {
            let prepared: PreparedLaunch = serde_json::from_str(command.get(5)?).ok()?;
            redaction.add_env(prepared.plan.env.into_values());
        }
        let mut words = redaction.words();
        words.extend([
            input.program,
            input.account_root,
            input.save_root,
            input.cache_root,
        ]);
        words.extend(input.content_path);
        words.extend(input.provider_ref);
        words.extend(input.core_path);
        words.extend(input.files.into_values());
        words.extend(input.artifacts.into_values());
        words.push(command.get(2)?.clone());
        Some(redact_text(&reason, &words))
    })();
    SaveDiagnostic {
        failure: failure(SaveError::Invalid("save declaration".into())),
        reason: context.unwrap_or_else(|| "invalid plugin preparation handoff".into()),
    }
}

pub(super) fn baseline_deferral(game: &str, error: &SaveDiagnostic) -> String {
    use crate::launcher::redaction::{status_text, MAX_REASON_CHARS, REDACTED};
    // Mask paths not supplied by the launch input too (for example plugin
    // source errors). Match quoted paths before words, then bound the result
    // so clipping cannot expose a private path or append/env value's suffix.
    static PATHS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let paths = PATHS.get_or_init(|| {
        regex::Regex::new(r#""[^"\n]*/[^"\n]*"|'[^'\n]*/[^'\n]*'|[^\s]*/[^\s]*"#)
            .expect("diagnostic path pattern")
    });
    let reason = paths.replace_all(&error.reason, REDACTED);
    format!(
        "korrid save baseline deferred for game {}: {}: {}",
        status_text(game, 128),
        status_text(&error.failure.code, 64),
        status_text(&reason, MAX_REASON_CHARS)
    )
}
