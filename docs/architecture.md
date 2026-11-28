# Architecture

For contributors. LOW is a Cargo workspace of small crates with one-way dependencies:

```
low-types        (depends on nothing in the workspace)
low-providers    low-types
low-local        low-types, low-providers
low-core         low-types, low-providers, low-local
low-view         low-types
low-tui          low-types, low-view, low-core
low-app          low-types, low-view, low-core, low-providers, low-local, low-tui
low (binary)     all of the above; low-app only with the `gui` feature
```

| Crate | What lives there |
|---|---|
| `low-types` | Plain data shared by everything: messages and content blocks, stream events, usage and timings, and the engine contract (`Op`, `Event`, `Snapshot`). No I/O. |
| `low-providers` | The `Provider` trait and its adapters: OpenAI-compatible chat (with llama-server, Ollama, OpenAI and OpenRouter dialects), the Anthropic Messages API, and a mock for tests. SSE parsing, token estimates, HTTP client setup. |
| `low-local` | Everything about running models on this machine: hardware probe, llama-server discovery and capability probe, GGUF reader, model shape (attention layout, KV per token), the memory-fit planner, the llama-server manager, and Hugging Face downloads. |
| `low-core` | The agent: config (paths, schema, in-place edits), secrets (environment, OS keychain, credentials file), the model catalog, tools, permissions, the context engine, memory files, system prompts, sessions, and the engine that ties them together. Also the host the app runs many sessions in, with its background jobs (downloads, key checks, model lists). |
| `low-view` | Frontend-neutral UI state: an `AppState` built from a `Snapshot` plus `Event`s, markdown parsing, themes, slash commands and UI preferences. `app` holds the desktop app's model (projects, sessions, statuses, onboarding) and its reducer: actions in, effects out, no I/O. |
| `low-tui` / `low-app` | The terminal (ratatui) frontend, and the desktop app (egui) with its own `low-app` program. Both render the same `AppState`. The app is a shell around the host: a sidebar of projects and sessions, one session view per open session, onboarding on first run. Its drawing code is plain egui and is tested without a window; the window itself is behind the `native` feature. |
| `low` | The terminal program: CLI parsing, the subcommands, and the TUI. What the app also needs lives in `low-core` and is shared: turning a model request into a provider (`wiring.rs`), the checks and lists behind `low setup` (`setup.rs`), and planning and downloading models (`models.rs`). |

## The engine

Each session is one engine: a single task that owns the conversation, the context engine,
the tools and the session log. Nothing else touches that state.

- Frontends send `Op`s: a user message, an approval, interrupt, a mode or model change,
  a command such as compact or rewind.
- The engine broadcasts `Event`s: streamed text and reasoning, tool calls and results,
  approval requests, context-meter updates, notices.
- `attach()` returns a `Snapshot` of everything so far plus a live event stream. That is
  how the app's terminal view and rich view share one session, and how `low -p` runs the
  same engine headless.
- `low` never draws a window; the desktop app is its own program, `low-app` (or `LOW.app`
  on macOS). `low app [PATH] [--resume ID]` asks the running app over its local socket
  (`low_core::ipc`) to open a folder or a session, or starts it. `/app` in the terminal
  interface shuts the engine down so the session is saved and unlocked, hands the session
  and any llama-server it started to the app, which resumes it and adopts the server
  without reading the prompt again, and then exits.

A turn: the user message enters the context, the engine builds a request (see
[context.md](context.md)) and streams it from the provider. Tool calls are checked against
the permissions, sent to the frontend for approval when needed, and run. Their results are
capped and appended. The loop continues until the model ends its turn, the step limit is
hit, or the user interrupts. Retries, malformed tool-call repair and loop detection live
here too.

## Local models

`low-core::local` ties `low-local` together for a model id:

1. resolve the id to a GGUF path (`[[local.models]]` or a file);
2. read the GGUF header into a `ModelShape`;
3. probe the llama-server binary (version, devices with free memory, supported flags);
4. plan the fit: context, KV cache type, batch size;
5. hash the resulting command into a `ServerSpec`, and adopt a running server with the
   same spec or start a new one detached;
6. watch its log (abort early if its memory projection exceeds the budget) and poll
   `/health` until ready.

Running servers are recorded in `<state>/servers/`, so later runs and other processes
reuse them.

## Sessions

A session is an append-only JSONL file in `<state>/sessions/<project>/`, next to a folder
for spilled tool output and file snapshots. Records cover items, epochs, turns, todos,
pins, file changes, checkpoints and rewinds. A torn last line (from a crash) is ignored on
load. `/rewind` restores files from the snapshots taken before each change.

## Rules worth keeping

- **Append-only context.** Inside an epoch, never change bytes already sent. Caches on the
  server and Anthropic's history checks both depend on it.
- **No telemetry**, and nothing is sent anywhere the user did not configure.
- **Keys stay out of config and logs**: environment variables, the OS keychain, or
  `credentials.toml` (mode 0600). `Secret` never prints itself, and tests use
  `MemoryKeyStore`, never the real keychain.
- **Never spoof another client** or reuse another app's credentials.
- **Small and frugal**: the terminal-only build must stay lean, and work must not wake the
  CPU when nothing changes (the TUI redraws only when dirty).

## Tests

`cargo test --workspace` runs everything offline. The provider adapters and the Hugging
Face downloader are tested against small hand-written HTTP servers. The engine is tested
with `MockProvider`, and the TUI renders into ratatui's `TestBackend`. CI also runs clippy
with `-D warnings`, rustfmt, a GUI build on all three platforms, and an MSRV (1.96) check.
