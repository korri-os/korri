//! Save detection against a local fake Chat Completions server: never a
//! real or paid API (ADR 0121, point 7).
use std::{net::IpAddr, path::Path, time::Duration};

use super::{
    review,
    run::{self, Run},
    store::{self, Proposal, ProposedLocation},
};
use crate::{
    acquisition::{
        http_fixture::{HttpFixture, Route},
        turns::ProviderContext,
        DownloadEngine,
    },
    ai,
    config::release_paths::proposable,
    plugin::PluginRegistry,
    plugin_secrets::MemoryCredentials,
    saves::types::SaveKind,
};

const HOST: &str = "gateway.test";
const PATH: &str = "/v1/chat/completions";
const PROVIDER: &str = "@dev:llm";
const DETECTOR: &str = "@dev:save-detection";

/// A provider as `@korri:llm` builds it: messages, tools, tool calls.
fn provider(url: &str) -> String {
    r#"export const name = 'llm'; export const handlers = {'ai.ask': (input) => {
      if (input.responses.length === 0) {
        const messages = [{role: 'user', content: input.question}];
        for (const round of input.rounds || []) {
          messages.push(round.message);
          for (const r of round.results) messages.push({role: 'tool', tool_call_id: r.id, content: r.content});
        }
        const body = {model: 'test-model', messages};
        if (input.tools) body.tools = input.tools.map(t => ({type: 'function', function: t}));
        if (input.schema) body.response_format = {type: 'json_schema', json_schema: {name: 'answer', strict: true, schema: input.schema}};
        return {_tag: 'HttpRequests', requests: [{url: 'URL', method: 'POST', timeoutMs: 60000,
          headers: {'content-type': 'application/json', authorization: 'Bearer {credential:api-key}'}, body: JSON.stringify(body)}]};
      }
      const m = JSON.parse(input.responses[0].text).choices[0].message;
      if (m.tool_calls && m.tool_calls.length) return {_tag: 'ToolCalls', message: m,
        calls: m.tool_calls.map(c => ({id: c.id, name: c.function.name, arguments: JSON.parse(c.function.arguments)}))};
      return m.content;
    }};"#
        .replace("URL", url)
}

/// A detector in the save detection plugin's shape: the question, then the
/// answer's locations in token form.
fn detector(uses_ai: bool) -> String {
    format!(
        r#"export const name = 'save-detection';
        {}
        export const handlers = {{'saves.detect': (input) => {{
          if (input.answer === undefined) return {{_tag: 'AiAsk', game: input.gameId,
            question: 'Find the saves.', schema: {{type: 'object', required: ['saveLocations'],
              properties: {{saveLocations: {{type: 'array'}}}}}}}};
          return {{saveLocations: input.answer.saveLocations.map(l => ({{
            path: l.path.startsWith(input.saves + '/') ? '{{saves}}' + l.path.slice(input.saves.length) : l.path,
            kind: l.kind, why: l.why}}))}};
        }}}};"#,
        if uses_ai {
            "export const usesAi = true;"
        } else {
            ""
        }
    )
}

fn package(dir: &Path, id: &str, source: &str) -> crate::plugin_installation::EnabledPackage {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("plugin.ts"), source).unwrap();
    crate::plugin_installation::EnabledPackage {
        id: id.into(),
        package: dir.to_owned(),
        files: Default::default(),
        entry: "plugin.ts".into(),
        sources: vec!["plugin.ts".into()],
        requires: Vec::new(),
    }
}

fn engine() -> DownloadEngine {
    let loopback: IpAddr = "127.0.0.1".parse().unwrap();
    DownloadEngine::for_test(Duration::from_secs(5))
        .with_name(HOST, loopback)
        .with_ai_turns()
}

fn says(content: &str) -> Route {
    let reply = serde_json::json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": content}}]});
    Route::ok("application/json", reply.to_string())
}

fn lists(path: &str) -> Route {
    let arguments = serde_json::json!({"path": path}).to_string();
    let reply = serde_json::json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": null,
        "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "list_folder", "arguments": arguments}}]}}]});
    Route::ok("application/json", reply.to_string())
}

struct Bench {
    server: HttpFixture,
    registry: PluginRegistry,
    _plugins: tempfile::TempDir,
    saves: tempfile::TempDir,
}

fn bench(uses_ai: bool) -> Bench {
    let server = HttpFixture::start([(PATH, says("unused"))]);
    let plugins = tempfile::tempdir().unwrap();
    let registry = PluginRegistry::from_installed(vec![
        package(
            &plugins.path().join("llm"),
            PROVIDER,
            &provider(&server.url(HOST, PATH)),
        ),
        package(&plugins.path().join("detect"), DETECTOR, &detector(uses_ai)),
    ])
    .unwrap();
    let saves = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(saves.path().join("save/game/slots")).unwrap();
    std::fs::write(saves.path().join("save/game/slots/one.sav"), "SLOT").unwrap();
    Bench {
        server,
        registry,
        _plugins: plugins,
        saves,
    }
}

impl Bench {
    fn saves(&self) -> String {
        std::fs::canonicalize(self.saves.path())
            .unwrap()
            .display()
            .to_string()
    }

    fn run(&self) -> Run {
        // The test engine reaches the fake server; the prepared one would not.
        let (provider, _): (ProviderContext, _) = ai::prepare(
            &self.registry,
            MemoryCredentials::with(&[(PROVIDER, "api-key", "sample-key")]),
        )
        .unwrap();
        Run {
            game_id: "ico".into(),
            release_id: Some("sces".into()),
            rejected: Vec::new(),
            saves: self.saves(),
            roots: ai::tools::Roots::new([self.saves.path().to_owned()]).unwrap(),
            detector_id: DETECTOR.into(),
            detector: std::sync::Arc::new(self.registry.plugin_source(DETECTOR).unwrap()),
            provider,
            engine: engine(),
        }
    }
}

#[test]
fn only_a_plugin_that_declares_uses_ai_may_call_the_ai_interface() {
    let with = bench(true);
    assert!(ai::may_call(&with.registry, DETECTOR).is_ok());
    let without = bench(false);
    let refused = ai::may_call(&without.registry, DETECTOR).unwrap_err();
    assert_eq!(refused.code, "AiNotDeclared");
    assert_eq!(
        ai::may_call(&without.registry, "@dev:absent")
            .unwrap_err()
            .code,
        "AiNotDeclared"
    );
}

#[tokio::test]
async fn the_plugin_asks_with_the_game_tools_and_proposes_token_paths_outside_the_layer() {
    let bench = bench(true);
    let saves = bench.saves();
    let answer = serde_json::json!({"saveLocations": [
        {"path": format!("{saves}/save/game/slots"), "kind": "save", "why": "Slot files."},
        {"path": format!("{saves}/save/game/slots"), "kind": "save", "why": "Twice."},
        {"path": format!("{saves}/.layer/var/lib/game"), "kind": "save", "why": "Beside the program."},
        {"path": "/etc", "kind": "save", "why": "Outside."},
        {"path": format!("{saves}/save/game/shots"), "kind": "screenshot", "why": "Pictures."}
    ]})
    .to_string();
    bench.server.queue(
        PATH,
        vec![lists(&format!("{saves}/save/game")), says(&answer)],
    );
    let proposal = run::detect(&bench.run()).await.unwrap();
    assert_eq!(
        proposal,
        Proposal {
            release_id: Some("sces".into()),
            plugin_id: DETECTOR.into(),
            locations: vec![
                ProposedLocation {
                    path: "{saves}/save/game/slots".into(),
                    kind: SaveKind::Save,
                    why: "Slot files.".into(),
                },
                ProposedLocation {
                    path: "{saves}/save/game/shots".into(),
                    kind: SaveKind::Screenshot,
                    why: "Pictures.".into(),
                },
            ],
        }
    );
    let received = bench.server.received();
    assert_eq!(received.len(), 2);
    let first: serde_json::Value = serde_json::from_slice(&received[0].body).unwrap();
    let tools: Vec<&str> = first["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(tools, ["list_folder", "read_file"]);
    assert_eq!(first["response_format"]["json_schema"]["strict"], true);
    let second: serde_json::Value = serde_json::from_slice(&received[1].body).unwrap();
    assert!(second["messages"][2]["content"]
        .as_str()
        .unwrap()
        .contains("folder slots/"));
}

#[tokio::test]
async fn an_answer_that_misses_the_schema_proposes_nothing() {
    let bench = bench(true);
    bench.server.queue(PATH, vec![says("{\"nothing\": true}")]);
    let failure = run::detect(&bench.run()).await.unwrap_err();
    assert_eq!(failure.code, "AnswerDoesNotFitSchema");
}

#[test]
fn admissible_paths_name_the_save_folder_and_not_the_layer() {
    for path in [
        "{saves}/save",
        "{saves}/save/a b/memcard",
        "{saves}/layered",
    ] {
        assert!(proposable(path), "{path}");
    }
    for path in [
        "{saves}",
        "{saves}/",
        "{saves}/.layer",
        "{saves}/.layer/var/lib",
        "{saves}/.layer-work/x",
        "{saves}/a/../b",
        "{saves}/a//b",
        "/var/lib/korri/x",
        "{cache}/x",
    ] {
        assert!(!proposable(path), "{path}");
    }
}

const LIBRARY: &str = r#"library:
  ico:
    title: ICO
    releases:
    - id: sces
      identity: {kind: hash, value: 'sha256:3ea2376b15b34bd26b10e6b31d2753bf8b086098dbdb5ee84d9c0f03d66d3d7f'}
      program: /var/lib/korri/programs/ico/ico
  named:
    title: Named
    releases:
    - id: one
      identity: {kind: hash, value: 'sha256:4ea2376b15b34bd26b10e6b31d2753bf8b086098dbdb5ee84d9c0f03d66d3d7f'}
      program: /var/lib/korri/programs/named/run
      paths: {states: '{saves}/states', logs: '{saves}/logs'}
  logs-only:
    title: Logs only
    releases:
    - id: one
      identity: {kind: hash, value: 'sha256:5ea2376b15b34bd26b10e6b31d2753bf8b086098dbdb5ee84d9c0f03d66d3d7f'}
      program: /var/lib/korri/programs/logs/run
      paths: {logs: '{saves}/logs'}
  quiet:
    title: Quiet
    releases:
    - id: one
      identity: {kind: hash, value: 'sha256:7ea2376b15b34bd26b10e6b31d2753bf8b086098dbdb5ee84d9c0f03d66d3d7f'}
      program: /var/lib/korri/programs/quiet/run
      noSaves: true
  emulated:
    title: Emulated
    releases:
    - id: gb
      system: gb
      identity: {kind: hash, value: 'sha256:6ea2376b15b34bd26b10e6b31d2753bf8b086098dbdb5ee84d9c0f03d66d3d7f'}
"#;

#[test]
fn only_a_release_program_without_a_save_location_or_mark_needs_a_run() {
    let library = crate::config::decode_config_documents("{}\n", LIBRARY).unwrap();
    let needed = |game: &str, release: Option<&str>| {
        run::needed(&library, game, release).map(|release| release.id.0.clone())
    };
    assert_eq!(needed("ico", Some("sces")), Ok("sces".into()));
    assert_eq!(needed("ico", None), Ok("sces".into()));
    // A session names its release by its identity value.
    assert_eq!(
        needed(
            "ico",
            Some("sha256:3ea2376b15b34bd26b10e6b31d2753bf8b086098dbdb5ee84d9c0f03d66d3d7f")
        ),
        Ok("sces".into())
    );
    assert_eq!(needed("logs-only", None), Ok("one".into()));
    assert_eq!(
        needed("quiet", None),
        Err("the person marked it \"no saves\"")
    );
    assert!(run::needed(&library, "named", Some("one")).is_err());
    assert!(run::needed(&library, "emulated", Some("gb")).is_err());
    assert!(run::needed(&library, "ico", Some("other")).is_err());
    assert!(run::needed(&library, "absent", None).is_err());
}

/// Super Mario 64: Ghostship and Render96ex read one ROM. A session names
/// its release program by its catalog id; the shared content names neither,
/// and Render96ex's saves stay on this device, so it never needs a run.
#[test]
fn a_session_names_its_release_program_by_catalog_id_not_by_shared_content() {
    const SM64: &str = "sha256:17ce077343c6133f8c9f2d6d6d9a4ab62c8cd2aa57c40aea1f490b4c8bb21d91";
    let library = crate::config::decode_config_documents(
        "{}\n",
        &format!(
            "library:\n  super-mario-64:\n    title: Super Mario 64\n    releases:\n    - id: usa-ghostship-74828c5\n      identity: {{kind: hash, value: '{SM64}'}}\n      program: /var/lib/korri/programs/ghostship/Ghostship\n    - id: usa-render96ex-f6e9e1b\n      identity: {{kind: hash, value: '{SM64}'}}\n      program: /var/lib/korri/programs/render96ex/Render96ex\n"
        ),
    )
    .unwrap();
    let needed = |release: Option<&str>| {
        run::needed(&library, "super-mario-64", release).map(|release| release.id.0.clone())
    };
    assert_eq!(
        needed(Some("usa-ghostship-74828c5")),
        Ok("usa-ghostship-74828c5".into())
    );
    assert_eq!(
        needed(Some("usa-render96ex-f6e9e1b")),
        Err("a later release program's saves stay on this device")
    );
    assert_eq!(
        needed(Some(SM64)),
        Err("the session's release names no program")
    );
    assert!(needed(None).is_err());
}

fn release(yaml: &str) -> serde_yaml::Mapping {
    serde_yaml::from_str(yaml).unwrap()
}

#[test]
fn an_accepted_path_is_added_in_the_list_form_and_keeps_the_write_folder() {
    let mut record = release("id: sces\nprogram: /p\n");
    review::add_path(&mut record, "save", "{saves}/save/a").unwrap();
    assert_eq!(
        record,
        release(
            "id: sces\nprogram: /p\npaths: {save: ['{saves}/save/a']}\nenv: {XDG_DATA_HOME: '{saves}/save', XDG_CONFIG_HOME: '{saves}/save'}\n"
        )
    );
    review::add_path(&mut record, "save", "{saves}/save/a").unwrap();
    review::add_path(&mut record, "save", "{saves}/save/b").unwrap();
    review::add_path(&mut record, "states", "{saves}/save/s").unwrap();
    assert_eq!(
        record["paths"],
        serde_yaml::Value::Mapping(release(
            "{save: ['{saves}/save/a', '{saves}/save/b'], states: ['{saves}/save/s']}"
        ))
    );
    // A release that already names a save location, or sets its own XDG
    // folders, keeps its env.
    let mut named = release("id: one\nprogram: /p\npaths: {save: '{saves}/a'}\n");
    review::add_path(&mut named, "states", "{saves}/s").unwrap();
    assert_eq!(
        named,
        release("id: one\nprogram: /p\npaths: {save: '{saves}/a', states: ['{saves}/s']}\n")
    );
    let mut own =
        release("id: one\nprogram: /p\nenv: {XDG_DATA_HOME: '{saves}/d', XDG_CONFIG_HOME: null}\n");
    review::add_path(&mut own, "save", "{saves}/d/x").unwrap();
    assert_eq!(
        own["env"],
        serde_yaml::Value::Mapping(release(
            "{XDG_DATA_HOME: '{saves}/d', XDG_CONFIG_HOME: null}"
        ))
    );
    assert_eq!(review::key(&SaveKind::Savestate), "states");
    assert_eq!(review::key(&SaveKind::Screenshot), "screenshots");
}

#[test]
fn a_decision_is_written_into_the_release() {
    let mut record = release("id: sces\nprogram: /p\n");
    review::add_rejected(&mut record, "{saves}/save/log").unwrap();
    review::add_rejected(&mut record, "{saves}/save/log").unwrap();
    review::set_no_saves(&mut record, true);
    assert_eq!(
        record,
        release("id: sces\nprogram: /p\nrejectedLocations: ['{saves}/save/log']\nnoSaves: true\n")
    );
    review::set_no_saves(&mut record, false);
    assert!(!record.contains_key("noSaves"));
}

fn proposal(paths: &[&str]) -> Proposal {
    Proposal {
        release_id: Some("sces".into()),
        plugin_id: DETECTOR.into(),
        locations: paths
            .iter()
            .map(|path| ProposedLocation {
                path: (*path).into(),
                kind: SaveKind::Save,
                why: "Saves.".into(),
            })
            .collect(),
    }
}

#[test]
fn proposals_wait_until_each_location_is_decided_and_the_mark_stops_them() {
    let root = tempfile::tempdir().unwrap();
    assert!(store::read(root.path()).unwrap().games.is_empty());
    run::keep(root.path(), "ico", proposal(&["{saves}/a", "{saves}/b"])).unwrap();
    review::decide(root.path(), "ico", "{saves}/a").unwrap();
    assert_eq!(
        review::decide(root.path(), "ico", "{saves}/a")
            .unwrap_err()
            .code,
        "NoSuchProposal"
    );
    let left = store::read(root.path()).unwrap();
    assert_eq!(left.games["ico"].proposal, Some(proposal(&["{saves}/b"])));
    review::decide(root.path(), "ico", "{saves}/b").unwrap();
    assert!(store::read(root.path()).unwrap().games.is_empty());
    assert!(!root.path().join(format!("{}.tmp", store::FILE)).exists());

    // The model's "no saves here yet" is a proposal with no locations; it
    // does not stop the runs. Only the person's mark does.
    run::keep(root.path(), "quiet", proposal(&[])).unwrap();
    let text = std::fs::read_to_string(root.path().join(store::FILE)).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        serde_json::json!({"games": {"quiet": {"proposal":
            {"releaseId": "sces", "pluginId": DETECTOR, "locations": []}}}})
    );
}

/// ADR 0122 (owner, 2026-12-10): a location the person rejected, as the
/// release's `rejectedLocations` holds it, is never proposed again.
#[tokio::test]
async fn a_rejected_location_is_not_proposed_again() {
    let library = crate::config::decode_config_documents(
        "{}\n",
        &LIBRARY.replace(
            "      program: /var/lib/korri/programs/ico/ico\n",
            "      program: /var/lib/korri/programs/ico/ico\n      rejectedLocations: ['{saves}/save/game/logs']\n",
        ),
    )
    .unwrap();
    let release = run::needed(&library, "ico", None).unwrap();
    let bench = bench(true);
    let saves = bench.saves();
    let answer = serde_json::json!({"saveLocations": [
        {"path": format!("{saves}/save/game/logs"), "kind": "save", "why": "Logs."},
        {"path": format!("{saves}/save/game/slots"), "kind": "save", "why": "Slots."}
    ]})
    .to_string();
    bench.server.queue(PATH, vec![says(&answer)]);
    let run = Run {
        rejected: release.rejected_locations.clone().unwrap(),
        ..bench.run()
    };
    let proposal = run::detect(&run).await.unwrap();
    let paths: Vec<&str> = proposal.locations.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(paths, ["{saves}/save/game/slots"]);
}

#[test]
fn the_library_checks_the_marks() {
    let refused = |lines: &str| {
        let text = LIBRARY.replace(
            "      program: /var/lib/korri/programs/ico/ico\n",
            &format!("      program: /var/lib/korri/programs/ico/ico\n{lines}"),
        );
        crate::config::decode_config_documents("{}\n", &text)
            .unwrap_err()
            .to_string()
    };
    for (lines, why) in [
        (
            "      rejectedLocations: []\n",
            "rejectedLocations names no location",
        ),
        (
            "      rejectedLocations: ['/etc']\n",
            "rejectedLocations `/etc`",
        ),
        (
            "      rejectedLocations: ['{saves}/.layer/x']\n",
            "rejectedLocations `{saves}/.layer/x`",
        ),
    ] {
        assert!(refused(lines).contains(why), "{lines}: {}", refused(lines));
    }
    let emulated = LIBRARY.replace(
        "      system: gb\n",
        "      system: gb\n      noSaves: true\n",
    );
    let error = crate::config::decode_config_documents("{}\n", &emulated).unwrap_err();
    assert!(
        error.to_string().contains("noSaves needs a program"),
        "{error}"
    );
}
