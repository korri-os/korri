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

## Consequences

- AI proposals inside Korri come back (ADR 0101). They are still only
  proposals: a person accepts each settings-map row and each save location,
  and AI never decides what syncs (ADR 0118).
- The vendor's API key is the provider plugin's credential (ADR 0117,
  `{credential:<name>}`).
- Providers enforce answer schemas differently, so Korri checks every
  answer. A settings-map row still passes the four checks of ADR 0118.
- Tools mean an agent loop: the model asks for a file, something reads it
  and sends it back, until the model answers. Which side runs that loop and
  sends the network calls is not decided yet.
- A plugin that calls the interface needs a permission for it, because a
  call costs money and sends data to a third party.
- Game config files and file lists go to the vendor of the chosen provider.
