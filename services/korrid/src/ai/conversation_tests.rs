//! Attached files and the tool loop against a local fake Chat Completions
//! server: never a real or paid API (ADR 0121, point 7).
use std::path::PathBuf;

use super::tests::{engine, failed, install, HOST, KEY};
use super::*;
use crate::acquisition::http_fixture::{HttpFixture, Route};

const PATH: &str = "/v1/chat/completions";

/// The provider plugin's shape: messages from the question, its files and
/// every round so far; tools in Chat Completions form; the model's
/// `tool_calls` handed back to korrid.
fn handler(url: &str) -> String {
    r#"{'ai.ask': (input) => {
      if (input.responses.length === 0) {
        const files = (input.files || []).map(f => '\n\n--- ' + f.name + ' ---\n' + f.text).join('');
        const messages = [{role: 'user', content: input.question + files}];
        for (const round of input.rounds || []) {
          messages.push(round.message);
          for (const r of round.results) messages.push({role: 'tool', tool_call_id: r.id, content: r.content});
        }
        const body = {model: 'test-model', messages};
        if (input.tools) body.tools = input.tools.map(t => ({type: 'function', function: t}));
        return {_tag: 'HttpRequests', requests: [{url: 'URL', method: 'POST', timeoutMs: 60000,
          headers: {'content-type': 'application/json'}, body: JSON.stringify(body)}]};
      }
      const m = JSON.parse(input.responses[0].text).choices[0].message;
      if (m.tool_calls && m.tool_calls.length) return {_tag: 'ToolCalls', message: m,
        calls: m.tool_calls.map(c => ({id: c.id, name: c.function.name, arguments: JSON.parse(c.function.arguments)}))};
      return m.content;
    }}"#
    .replace("URL", url)
}

fn says(content: &str) -> Route {
    let reply = serde_json::json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": content}}]});
    Route::ok("application/json", reply.to_string())
}

fn calls(tool: &str, path: &str) -> Route {
    let arguments = serde_json::json!({"path": path}).to_string();
    let reply = serde_json::json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": null,
        "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": tool, "arguments": arguments}}]}}]});
    Route::ok("application/json", reply.to_string())
}

struct Bench {
    server: HttpFixture,
    context: ProviderContext,
    _dir: tempfile::TempDir,
    game: tempfile::TempDir,
    roots: tools::Roots,
}

fn bench(routes: Vec<Route>) -> Bench {
    let server = HttpFixture::start([(PATH, says("unused"))]);
    server.queue(PATH, routes);
    let (dir, registry, secrets) = install(&handler(&server.url(HOST, PATH)));
    secrets.set(super::tests::ID, KEY).unwrap();
    let (context, _) = prepare(&registry, &secrets).unwrap();
    let game = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(game.path().join("saves/memcard")).unwrap();
    std::fs::write(game.path().join("saves/memcard/slot1.txt"), "SLOT ONE").unwrap();
    std::fs::write(game.path().join("secret.txt"), "SECRET").unwrap();
    let roots = tools::Roots::new([game.path().join("saves")]).unwrap();
    Bench {
        server,
        context,
        _dir: dir,
        game,
        roots,
    }
}

impl Bench {
    fn saves(&self) -> PathBuf {
        self.roots.paths()[0].clone()
    }

    async fn ask(&self, schema: Option<&serde_json::Value>, roots: bool) -> AiAskOutcome {
        converse(
            &engine(),
            &self.context,
            Ask {
                question: "Which files are saves?",
                schema,
                files: &[],
                roots: roots.then_some(&self.roots),
            },
        )
        .await
    }

    fn bodies(&self) -> Vec<serde_json::Value> {
        self.server
            .received()
            .iter()
            .map(|received| serde_json::from_slice(&received.body).unwrap())
            .collect()
    }
}

#[tokio::test]
async fn a_large_attached_file_goes_with_the_question() {
    let bench = bench(vec![says("It is all z.")]);
    // Past the 512 KiB a plugin result held before, inside the 1 MiB AI POST.
    let text = "z".repeat(900_000);
    let files = [AiFile {
        name: "big.cfg".into(),
        text: text.clone(),
    }];
    let outcome = converse(
        &engine(),
        &bench.context,
        Ask {
            question: "What is in the file?",
            schema: None,
            files: &files,
            roots: None,
        },
    )
    .await;
    let AiAskOutcome::Ok(answer) = outcome else {
        panic!("no answer: {outcome:?}");
    };
    assert_eq!(answer.answer, "It is all z.");
    let body = &bench.bodies()[0];
    let content = body["messages"][0]["content"].as_str().unwrap();
    assert!(content.starts_with("What is in the file?\n\n--- big.cfg ---\n"));
    assert!(content.ends_with(&text));
    assert!(body.get("tools").is_none());
}

#[tokio::test]
async fn one_tool_round_trip_reads_a_save_and_the_answer_fits_the_schema() {
    let bench = bench(vec![]);
    let slot = bench.saves().join("memcard/slot1.txt");
    bench.server.queue(
        PATH,
        vec![
            calls(tools::READ_FILE, &slot.display().to_string()),
            says(&serde_json::json!({"paths": [slot.display().to_string()]}).to_string()),
        ],
    );
    let schema = serde_json::json!({"type": "object", "properties": {"paths": {"type": "array", "items": {"type": "string"}}},
        "required": ["paths"], "additionalProperties": false});
    let outcome = bench.ask(Some(&schema), true).await;
    let AiAskOutcome::Ok(answer) = outcome else {
        panic!("no answer: {outcome:?}");
    };
    assert_eq!(
        answer.json,
        Some(serde_json::json!({"paths": [slot.display().to_string()]}))
    );
    assert_eq!(
        answer.tool_calls,
        vec![AiToolCall {
            name: "read_file".into(),
            path: slot.display().to_string(),
            outcome: "read 8 bytes".into(),
        }]
    );
    let bodies = bench.bodies();
    assert_eq!(bodies.len(), 2);
    let names: Vec<_> = bodies[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["list_folder", "read_file"]);
    let messages = bodies[1]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["tool_calls"][0]["id"], "call_1");
    assert_eq!(
        messages[2],
        serde_json::json!({"role": "tool", "tool_call_id": "call_1", "content": "SLOT ONE"})
    );
}

#[tokio::test]
async fn a_read_outside_the_roots_is_refused_and_the_model_is_told() {
    let bench = bench(vec![]);
    let secret = bench.game.path().join("secret.txt");
    bench.server.queue(
        PATH,
        vec![
            calls(tools::READ_FILE, &secret.display().to_string()),
            says("I may not read it."),
        ],
    );
    let AiAskOutcome::Ok(answer) = bench.ask(None, true).await else {
        panic!("no answer");
    };
    assert!(answer.tool_calls[0].outcome.starts_with("refused: "));
    let tool = &bench.bodies()[1]["messages"][2];
    let content = tool["content"].as_str().unwrap();
    assert!(
        content.starts_with("Refused: ") && content.contains("outside the game's folders"),
        "{content}"
    );
    assert!(!bench.bodies()[1].to_string().contains("SECRET"));
}

#[tokio::test]
async fn the_round_cap_ends_a_model_that_never_answers() {
    let bench = bench(vec![]);
    let saves = bench.saves().display().to_string();
    bench
        .server
        .queue(PATH, vec![calls(tools::LIST_FOLDER, &saves)]);
    let refused = failed(bench.ask(None, true).await);
    assert_eq!(refused.code, "AiToolRoundsExceeded", "{}", refused.message);
    assert_eq!(bench.server.received().len(), MAX_TOOL_ROUNDS + 1);
}

#[tokio::test]
async fn tool_calls_without_tools_fail() {
    let bench = bench(vec![calls(tools::READ_FILE, "/etc/passwd")]);
    let refused = failed(bench.ask(None, false).await);
    assert_eq!(refused.code, "ProviderFailed");
    assert_eq!(bench.server.received().len(), 1);
}
