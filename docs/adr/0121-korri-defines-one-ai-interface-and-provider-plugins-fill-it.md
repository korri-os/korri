---
status: accepted
---

# Korri defines one AI interface, and provider plugins fill it

**Owner decisions, 2026-12-10.** "I want a plugin that provides a common
interface for AI i/o."

This corrects ADR 0118. The owner's earlier answer "AI work happens in
development" was about where maps come from. It did not mean that Korri never
talks to an AI.

1. **Korri defines one AI interface. One plugin per vendor fills it.** This
   is the same pattern as players and sources (ADRs 0112, 0113). One plugin
   can speak the OpenAI request shape, which reaches OpenAI, Gemini,
   OpenRouter and later a local llama.cpp server. Another can speak
   Anthropic's own shape, which Anthropic needs for strict JSON answers.
2. **Callers:** korrid features (for example, proposing a settings-map row
   or labelling a game's files as saves), other plugins, and the `korri`
   CLI, for the owner and his agents. Surfaces do not call it yet.
3. **A request in the first version carries** text, attached files (for
   example a game's config file), an answer schema that the answer must
   fit, and tools the model can call (for example "read this file"). There
   is no streaming and no images in the first version.
4. **There is no cost gate in the first version.** Owner: "At first, I just
   want it to work. I don't care about costs. We will come back and add ...
   barriers or observability on cost later." Calls through this interface
   do not ask before each paid run. This replaces, for these calls, the
   earlier rule that each paid run needs the owner's approval.

5. **korrid runs the conversation.** A provider plugin only describes its
   vendor's request and answer format. korrid sends every request, runs
   every tool the model asks for under its own checks, and sends the result
   back, until the model answers. AGENTS.md already decides this: logic
   that could run anywhere performs no effects, and korrid performs them.
6. **A provider is a request dialect, an address and a key.** The owner
   reaches Claude and Codex through his own AI gateway, which uses his
   subscriptions. The gateway serves the vendors' own dialects
   (`/v1/chat/completions`, `/v1/responses`, `/v1/messages`) behind one
   bearer key, and it does not translate between them. A regular API
   account is the same dialect at the vendor's address. Both must work
   (owner, 2026-12-10).
7. **No test calls a pay-per-token API.** Owner: "I refuse to run any tests
   that cost pure API calls ... I would prefer to use those [the gateway
   and CLI proxy] for testing." Tests go through the gateway or the CLI
   proxy, and automated tests use a local fake server.

8. **The first provider plugin speaks Chat Completions**
   (`/v1/chat/completions`). It reaches the owner's gateway, OpenAI, Gemini,
   OpenRouter, and later a local llama.cpp server. Anthropic's own API
   ignores strict schemas in this format, so Korri's checks carry the
   weight there.
9. **The first tools are reading a file and listing a folder**, both only
   inside the game's own folders, run and checked by korrid. Fetching web
   pages is not in the first version.
10. **The first caller is a `korri` CLI command** that asks a question and
    prints the answer. It proves the path end to end through the gateway.
    Settings-map proposals and save labelling follow the settings redesign
    (ADR 0119).

## Consequences

- AI proposals inside Korri come back (ADR 0101). They are still only
  proposals: a person accepts each settings-map row and each save location,
  and AI never decides what syncs (ADR 0118).
- The vendor's API key is the provider plugin's credential (ADR 0117,
  `{credential:<name>}`).
- Providers enforce answer schemas differently, so Korri checks every
  answer. A settings-map row still passes the four checks of ADR 0118.
- korrid's request path needs work before the first call: its 8,192-character
  body limit, longer timeouts for slow answers, and the tool loop.
- A plugin that calls the interface declares that it uses AI, and the
  person approves that at install with the plugin's other permissions
  (owner, 2026-12-10). A call costs quota or money and sends data to a third
  party.
- Each device has one default provider and model, set by the person. Every
  caller gets that one (owner, 2026-12-10). Choosing a model per caller or
  per kind of job waits until a second job needs a different model.
- Game config files and file lists go to the vendor of the chosen provider.

## First slice (owner, 2026-12-10)

The smallest version that proves the path:

- **Text in, text out.** A CLI command sends a typed question and prints the
  answer. The slice has no files, no answer schema and no tools, so
  korrid's request limit and timeouts stay as they are.
- **The provider plugin holds the Chat Completions code.** It builds the
  request and reads the answer. korrid only sends the request, with the
  plugin's credential. This needs one small new plugin operation.
- **Setup reuses what exists.** The gateway address and the model are the
  provider plugin's settings. The key is the plugin's credential, set with
  the existing credential command (ADR 0117).
- **Done means:** on the AYN Thor, the CLI command returns an answer through
  the owner's gateway.
- No plugin caller, no "uses AI" approval and no korrid feature in this
  slice. The command's name, the operation's name and the setting names are
  not chosen yet: they come from the slice's code (AGENTS.md, schema guard).

## As built, 2026-12-10 (#702)

- korrid's request is `app.ai.ask` (`services/korrid/src/ai/`). It is local
  only, and surfaces cannot call it. korrid finds the one enabled plugin with
  an `ai.ask` handler and runs that handler's turns. It sends the plugin's
  request with the plugin's credential in place of `{credential:api-key}`
  in its own `authorization` header, over HTTPS to the request's own host
  only (ADR 0117 replaced `credentialHost` the same day). With two such plugins enabled, it answers
  `AiProviderAmbiguous`: a default provider per device is not built yet.
- The CLI command is `korri ai ask QUESTION…`.
- The provider plugin is `@korri:llm` (korri-os/plugins `plugins/llm`), a
  plugin folder in the pyxis shape. It was renamed from
  `@korri:chat-completions` by owner decision, 2026-12-10.
- **Address and model are constants in the plugin folder's `address.ts`,
  not settings rows** (agent's choice, logged as a guess). Main has no
  value store for a non-runner plugin's settings, and a credential goes only
  to the host of the request that names it. The repository copy holds
  placeholders. A device's copy names its own gateway.
- AI turns may post JSON and keep the 8,192-character POST limit.
- Proven on the AYN Thor: `korri ai ask "What is the capital of France?
  Answer in one word."` answered "Paris" in 0.98 s. The answer came through
  the owner's gateway (`https://ai.hummingbird-lake.ts.net`, key
  `korri@thor`, model `claude-haiku-5-5`, Claude subscription).

## As built, slice 2: answer schema, 2026-12-10

- `app.ai.ask` takes an optional `schema` (a JSON Schema); the CLI reads it
  with `korri ai ask --schema FILE QUESTION…` and prints the checked JSON.
- korrid hands the schema to the provider's `ai.ask` handler as
  `input.schema`. `@korri:llm` sends it as
  `response_format: {type: "json_schema", json_schema: {name: "answer",
  strict: true, schema}}`. The schema counts toward the 8,192-character
  POST limit.
- korrid checks every answer itself with the `boon` crate (draft 2020-12, no
  loader: a `$ref` outside the schema fails). Codes: `InvalidSchema` before
  anything is sent, `AnswerNotJson`, `AnswerDoesNotFitSchema`.
- Proven on the AYN Thor through the owner's gateway (`claude-haiku-5-5`).
  The gateway honoured strict mode: asked for "one plain English sentence,
  not JSON", the model still returned `{"city":"Paris","country":"France"}`.
  Strict mode does not carry every keyword: with `city` limited to
  `maxLength: 3`, the model answered "Paris" and korrid refused it
  (`AnswerDoesNotFitSchema`). Korri's check is the guard.

## As built, slices A and B: attached files and tools, 2026-12-10

- **Files.** `korri ai ask --file PATH` (repeatable). The CLI reads each file
  as the person running it and sends `files: [{name, text}]`; korrid never
  opens a path the CLI names, and the plugin never reads a file.
  `@korri:llm` puts each file after the question in the user
  message (`--- File: <name> ---`).
- **AI POST limit.** An AI turn's POST may reach 1 MiB, as listening's does
  (`DownloadEngine::with_ai_turns`, `turns::LARGE_POST_BYTES`). Every other
  plugin POST keeps 8,192 characters. The plugin's result string budget was
  512 KiB for every handler, so it, not the POST limit, stopped a large
  request; an AI turn's result now gets 2 MiB (`script::call_ai_operation`).
- **Tools.** `korri ai ask --game GAME_ID` turns on `list_folder` and
  `read_file`. Their roots are the game's save folder
  (`<account>/saves/<game>`) and each release program's folder, where they
  exist (`ai/tools.rs`, from `release_paths::Layout`). A path must be
  absolute, hold no `..`, sit under a root as written and again after its
  symlinks resolve. A read returns at most 64 KiB; a listing at most 500
  entries. A refused call is a tool result the model reads (`Refused: …`),
  not a failure of the question.
- **The loop.** korrid declares the tools vendor-neutrally (`name`,
  `description`, `parameters`); the plugin sends them as Chat Completions
  `tools`. When the model answers with `tool_calls`, the plugin returns
  `{_tag: "ToolCalls", message, calls: [{id, name, arguments}]}`. korrid runs
  each call and calls the plugin again with `rounds: [{message, results:
  [{id, content}]}]`; the plugin replays each round as the model's message
  and one `tool` message per result. At most 8 rounds of at most 16 calls:
  then `AiToolRoundsExceeded`. `--schema` checks the final answer. The answer
  lists every call (`toolCalls`); the CLI prints them as `tool:` lines.
- Proven on the AYN Thor through the owner's gateway (`claude-haiku-5-5`):
  a 54,915-byte ICO input recording attached and summarised correctly in
  2.2 s; `--game ico` with a `saveFiles` schema made 20 tool calls in 21 s
  and named `states/pal/slot1.ics` and `achievements.toml`; asked to read
  `/etc/passwd` and a `..` path, both calls were refused. korrid runs as its
  own user, so some folders inside the roots (`pulse`,
  `mesa_shader_cache`) answer "Permission denied".
