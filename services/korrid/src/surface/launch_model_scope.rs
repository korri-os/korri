//! Whether a place's runner scope is in force, and the line that says why
//! not: a stream runner's place applies when this device streams; a source
//! plugin's (ADR 0123) to this device's listening and watching.
use super::*;

pub(super) fn stream_runner(context: &Context, scope: &Value) -> bool {
    tag(scope) == "Runner"
        && array(context.snapshot, "runners").iter().any(|runner| {
            str_of(runner, "id") == str_of(scope, "id")
                && field(runner, "choosable") != &json!(true)
        })
}

pub(super) fn stream_line(context: &Context, scope: &Value) -> &'static str {
    let source = array(context.snapshot, "runners").iter().any(|runner| {
        str_of(runner, "id") == str_of(scope, "id") && field(runner, "source") == &json!(true)
    });
    if source {
        "Applies to listening and watching on this device"
    } else if context.device_page {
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
        return Some(stream_line(context, scope).into());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_plugins_place_applies_to_listening_and_watching() {
        let snapshot = json!({"runners": [
            {"id": "@dev:jellyfin/default", "choosable": false, "source": true},
            {"id": "@korri:viewer/viewer", "choosable": false}]});
        let context = Context::new(&snapshot, None);
        let source = json!({"_tag": "Runner", "id": "@dev:jellyfin/default"});
        let stream = json!({"_tag": "Runner", "id": "@korri:viewer/viewer"});
        assert!(stream_runner(&context, &source) && stream_runner(&context, &stream));
        assert_eq!(
            stream_line(&context, &source),
            "Applies to listening and watching on this device"
        );
        assert!(stream_line(&context, &stream).contains("streams"));
    }
}
