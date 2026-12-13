//! Whether a place's runner scope is in force, and the line that says why
//! not: a stream runner's place applies when this device streams.
use super::*;

pub(super) fn stream_runner(context: &Context, scope: &Value) -> bool {
    tag(scope) == "Runner"
        && array(context.snapshot, "runners").iter().any(|runner| {
            str_of(runner, "id") == str_of(scope, "id")
                && field(runner, "choosable") != &json!(true)
        })
}

pub(super) fn stream_line(context: &Context) -> &'static str {
    if context.device_page {
        "Applies when this device streams a game"
    } else {
        "Applies when this device streams the game"
    }
}

pub(super) fn applies(context: &Context, scope: &Value) -> bool {
    match tag(scope) {
        "Any" => true,
        "Family" => {
            context.selected.and_then(|runner| str_of(runner, "family")) == str_of(scope, "id")
        }
        _ => context.selected_id() == str_of(scope, "id"),
    }
}

pub(super) fn not_in_force_scope(context: &Context, scope: &Value) -> Option<String> {
    if stream_runner(context, scope) {
        return Some(stream_line(context).into());
    }
    if applies(context, scope) {
        return None;
    }
    Some(match context.selected {
        None => "Applies once a runner is chosen".into(),
        Some(runner) => format!(
            "Not in force: {} runs this game",
            context.runner_title(runner)
        ),
    })
}
