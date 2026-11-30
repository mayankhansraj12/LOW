# Architecture

For contributors. LOW is a Cargo workspace of small crates with one-way dependencies,
plus the native Mac app, a Swift package that talks to the `low` binary:

```
low-types        (depends on nothing in the workspace)
low-providers    low-types
low-local        low-types, low-providers
low-view         low-types
low-attach       low-types, low-view
low-core         low-types, low-providers, low-local, low-view, low-attach
low-tui          low-types, low-view, low-core
low-bridge       low-types, low-view, low-core, low-providers, low-local, low-tui
low-app          low-types, low-view, low-core, low-providers, low-local, low-tui, low-attach
low (binary)     every crate but low-app: it never links a window toolkit
xtask            nothing in the workspace: build and packaging tasks

apps/macos       Swift only; runs `low host --stdio` (low-bridge) as its helper
```

Three programs come out of it:

| Program | What it is | Sessions run in |
|---|---|---|
| `low` | the command line and the terminal interface; `low host --stdio` serves the Mac app | its own process |
| `low-app` | the egui desktop app, for Windows, Linux and any macOS | its own process, through `low-core`'s host |
| `LOW.app` | the SwiftUI app for macOS 14 and later (`apps/macos`), with `low` inside it | the bundled `low`, as `low host --stdio` |

| Crate | What lives there |
|---|---|
| `low-types` | Plain data shared by everything: messages and content blocks, stream events, usage and timings, and the engine contract (`Op`, `Event`, `Snapshot`). No I/O. |
| `low-providers` | The `Provider` trait and its adapters: OpenAI-compatible chat (with llama-server, Ollama, OpenAI and OpenRouter dialects), the Anthropic Messages API, and a mock for tests. SSE parsing, token estimates, HTTP client setup. |
| `low-local` | Everything about running models on this machine: hardware probe, llama-server discovery and capability probe, GGUF reader, model shape (attention layout, KV per token), the memory-fit planner, the llama-server manager, and Hugging Face downloads. |
| `low-core` | The agent: config (paths, schema, in-place edits), secrets (environment, OS keychain, credentials file), the model catalog, tools, permissions, the context engine, memory files, system prompts, sessions, and the engine that ties them together. Also the host the app runs many sessions in, with its background jobs (downloads, key checks, model lists). |
| `low-attach` | Reading attached files ([attachments.md](attachments.md)): what a file is from its first bytes, pictures, PDFs (text, and pages as pictures with `pdf-render`), Word, Excel and PowerPoint text, how a file would go to a route and what it costs (`plan`, `total`), and the label the model reads before it. Everything that parses a file runs in `worker`, a short-lived child that is `low` or `low-app` started again with `LOW_ATTACH_WORKER` set, so a reader that panics or loops stops that child, never the host. `low-core::attach` is the store (`<state>/files/`) and turns a message's files into request parts. |
| `low-view` | Frontend-neutral UI state: an `AppState` built from a `Snapshot` plus `Event`s, markdown parsing, themes, slash commands and UI preferences. `app` holds the desktop app's model (projects, sessions, statuses, onboarding) and its reducer: actions in, effects out, no I/O. |
| `low-tui` / `low-app` | The terminal (ratatui) frontend, and the desktop app (egui) with its own `low-app` program. Both render the same `AppState`. The app is a shell around the host: a sidebar of projects and sessions, one session view per open session, onboarding on first run. Its drawing code is plain egui and is tested without a window; the window itself is behind the `native` feature. |
| `low-bridge` | The host side of the Mac app's protocol, `low host --stdio`: JSON lines in JSON-RPC 2.0 shapes over the helper's stdin and stdout ([bridge-protocol.md](bridge-protocol.md)). `wire.rs` holds every message type; the other modules turn requests into `Host` calls and turn sessions into views: transcript cells as versioned patches (at most 30 updates a second), markdown as blocks, the terminal view as frames, jobs, settings, local models and changed files. `--mock` scripts a model for tests and demos. |
| `low` | The terminal program: CLI parsing, the subcommands, the TUI, and `low host`. What the apps also need lives in `low-core` and is shared: turning a model request into a provider (`wiring.rs`), the checks and lists behind `low setup` (`setup.rs`), and planning and downloading models (`models.rs`). |
| `apps/macos` | `LOW.app`, Swift only, no package dependencies. `LowProtocol` (the wire types, Codable), `LowClient` (the connection to the helper, and a fake host for tests), `LowModels` (observable models, no UI), `LowUI` (SwiftUI views), `LowApp` (scenes, menus, notifications, `--demo` and `--self-test`). See [mac-app.md](mac-app.md). |
| `xtask` | `cargo xtask`: the Mac bundle, disk image and notarization; icons for every system; the Linux `.deb` and AppDir and the Windows installer. Std only, plus the `icns` crate. |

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

## The host

The apps run many sessions at once through `low_core::host::Host`. It owns the project
list (`projects.toml`), the session index (`sessions/index.json`), one engine per open
session, and background jobs (`jobs.rs`: model downloads with resume, key checks, model
lists, ChatGPT sign-in). It does not sit between a frontend and an engine: frontends talk
to an open session through its `EngineHandle`, and the host watches each engine's events
to report `AppEvent`s: status dots (working, needs approval, asked a question, finished,
failed, queued), a few words for the sidebar, finished turns for notifications, jobs,
and `ModelsChanged`.

- **Locks.** A session has one owner at a time (`session/lock.rs`); a second app or a
  terminal on the same session is refused and told which process holds it.
- **Hibernation.** A session nobody views that stays idle long enough has its engine shut
  down. Its handle stays valid; the next op, attach or view resumes it from its log.
- **Models.** `Host::model_rows()` (`host_models.rs`) is the one list every model picker
  shows: local models from `config.toml`, the plan models of each signed-in ChatGPT
  account, the models of cloud providers with a key, and configured servers.
- **Two frontends, one host.** `low-app` holds a `Host` in its own process. `LOW.app`
  starts `low host --stdio`, where `low-bridge` holds the `Host` and serves it to Swift.

## The local models hub and the gate

`low_core::local_hub::LocalHub`, one per host, is the only place that starts, stops and
tracks llama-servers. A server starts only when a turn or a compaction needs it, or on an
explicit Run; opening, resuming and listing never start one. Every caller of a load joins
the same task, so an engine that re-creates its request cannot restart it. The hub stops
a server it started on Stop, after the last session using it closes (with a grace
period), after `[local] idle_minutes` without a turn, or when another model would not fit
beside it. A server another process started is used as it is.

llama-server keeps one conversation's prompt in its cache, so two sessions that took turns
request by request would each read their whole prompt again every time. The gate
(`local_gate.rs`) prevents that: each model has one lease, a session's turn takes it before
its first request and keeps it for the whole turn, and other sessions wait in line,
first come first served, shown as Queued. When the holder waits on its user (an approval,
a question) and someone is queued, the lease moves on after a short delay.

## The apps' IPC

One app runs per user. `low_core::ipc` listens on `<state>/app.sock` (mode 0600; a stale
socket is removed) or the named pipe `\\.\pipe\low-app-<user>` on Windows, and speaks one
JSON line each way: `Hello { v }`, `Open { project, session, owned_server }` or `Focus`, and a reply.
`low app`, `/app` in the terminal and a second `low-app` are its clients. In `LOW.app`
the helper listens and passes each request to Swift as a `host.external` notification.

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

## Sign-in

Providers get their bearer token through `low_providers::auth`: key-based providers hold a
static token; a sign-in provider asks its account store before each request, which renews
the token when it is about to expire. Sign in with ChatGPT (`low_core::auth`) uses
OpenAI's documented PKCE flow for open-source apps: the browser comes back to a one-shot
listener on `127.0.0.1`, the ID token is checked against OpenAI's published keys, and the
account is saved per slot through the same key store as API keys (keychain or
`credentials.toml`). Requests then go to the ChatGPT plan route through the Responses API
adapter (`low-providers/src/responses.rs`), which sends only an allow-listed request body.
LOW never switches account or billing path by itself: a slot is used only when the user
picks a model under it. Tokens never appear in URLs, logs, `config.toml`, the bridge or
job specs. Anthropic does not allow third-party apps to offer claude.ai sign-in, so Claude
takes an API key only.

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
Face downloader are tested against small hand-written HTTP servers, and ChatGPT sign-in
against a fake OpenAI on `127.0.0.1`. The engine and the host are tested with
`MockProvider`, the TUI renders into ratatui's `TestBackend`, and the egui app's UI is
driven with `egui_kittest` without a window (`cargo test -p low-app
--no-default-features`). The bridge's message types are checked against recorded
conversations (`tests/fixtures/bridge`) that the Swift tests replay too.
`crates/low/tests/cli.rs` runs the built `low` against a temporary `LOW_HOME`.

CI also runs clippy with `-D warnings`, rustfmt, the app build on all three systems, the
Swift build, tests and lint, an MSRV (1.96) check, `cargo deny check` (licences,
advisories, sources), the release binary sizes, and the Linux package from a debug build.
The release workflow builds the archives, the Mac disk image and the installers;
[app.md](app.md) lists them.
