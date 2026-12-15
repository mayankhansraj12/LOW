# Architecture

For contributors. LOW is a Cargo workspace of small crates with one-way dependencies,
plus the native Mac app, a Swift package that talks to the `low` binary:

```
low-types        (depends on nothing in the workspace)
low-providers    low-types
low-local        low-types, low-providers
low-view         low-types
low-jail         low-types
low-attach       low-types, low-view, low-jail
low-core         low-types, low-providers, low-local, low-view, low-attach, low-jail
low-fx           low-types, low-view, low-core, low-local
low-tui          low-types, low-view, low-core, low-fx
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
| `low-app` | the egui desktop app, for Windows, Linux and macOS 11 and later | its own process, through `low-core`'s host |
| `LOW.app` | the SwiftUI app for macOS 14 and later (`apps/macos`), with `low` inside it | the bundled `low`, as `low host --stdio` |

## The crates

| Crate | What lives there |
|---|---|
| `low-types` | Plain data shared by everything: messages and content blocks, stream events, usage and timings, attached-file types, the app events, and the engine contract (`Op`, `Event`, `Snapshot`). No I/O. |
| `low-providers` | The `Provider` trait and its adapters: OpenAI-compatible chat (with llama-server, Ollama, OpenAI, OpenRouter and Venice dialects), the Anthropic Messages API, the Responses API for the ChatGPT plan, and a mock for tests. SSE parsing, token estimates, bearer-token sources (`auth`), HTTP client setup. |
| `low-local` | Everything about running models on this machine: hardware probe, llama-server discovery and capability probe, GGUF reader, model shape (attention layout, KV per token), the memory-fit planner, the llama-server manager, and Hugging Face downloads. |
| `low-view` | Frontend-neutral UI state: an `AppState` built from a `Snapshot` plus `Event`s, markdown parsing, syntax highlighting, themes and design tokens, slash commands, the keyboard map (`keymap`), the command palette's entries, words and number formats shared by every interface, and the self-test report both apps print (`selftest`). `app` holds the desktop app's model (projects, sessions, statuses, onboarding, Settings with every row as data, the model manager, Usage) and its reducer: actions in, effects out, no I/O. |
| `low-jail` | The OS mechanisms that hold a process LOW starts, shared by `low-core`'s sandbox for commands and `low-attach`'s jail for the readers: bubblewrap's arguments, Landlock and the seccomp filters on Linux; on Windows the Job object every command and hook runs in, and the readers' AppContainer with its file grants. It only says a `Policy` to the OS and starts nothing on its own. It links `libc` on Linux and `windows-sys` (declarations only) on Windows, nothing on macOS, where Seatbelt's profile is `low-core`'s. |
| `low-attach` | Reading attached files ([attachments.md](attachments.md)): what a file is from its first bytes, pictures, PDFs (text, and pages as pictures with `pdf-render`), Word, Excel and PowerPoint text, how a file would go to a route and what it costs (`plan`, `total`), and the label the model reads before it. Everything that parses a file runs in `worker`, a short-lived child that is `low` or `low-app` started again with `LOW_ATTACH_WORKER` set, in the OS sandbox (Seatbelt on macOS, bubblewrap and Landlock with seccomp on Linux, an AppContainer on Windows; [sandbox.md](sandbox.md#the-reader-child)), so a reader that panics or loops stops that child, never the host. |
| `low-core` | The agent: config (paths, schema, in-place edits), secrets (environment, OS keychain, credentials file), the model catalog and prices, tools, permissions (with a reader for each shell's commands: POSIX, cmd and PowerShell), the shell a session's commands run in (`shell`), process trees (`proc`) and background commands (`procs`), the OS sandbox (Seatbelt on macOS; bubblewrap and Landlock through `low-jail` on Linux) and the allowlist's proxy (`netproxy`), the scans that let rewind cover commands (`checkpoint`), the context engine, memory files, skills, profiles, hooks, the MCP client, sub-agents, system prompts, sessions, the usage ledger, and the engine that ties them together. Also the host the apps run many sessions in, with its background jobs (downloads, key checks, model lists), the apps' IPC, trust and confirmations, scratch folders, the attached-file store (`attach`, `<state>/files/`), and the update check. |
| `low-fx` | Runs the effects of `low-view`'s app model against a host, with no interface around it. The terminal's Settings area and `low settings` use it; its arms are those of `low-app`'s `effects.rs` with the window taken out, so both reach the same host calls. |
| `low-tui` | The terminal (ratatui) frontend: the transcript, the composer, the command menu, approvals, the Agents screen, the Settings area, the model manager and Usage. |
| `low-app` | The desktop app (egui), its own `low-app` program. A shell around the host: a sidebar of projects and sessions, one session view per open session, the inspector, the terminal view (`low-tui` drawn into the window), onboarding, Settings, the model manager and Usage. Its drawing code is plain egui and is tested without a window; the window itself is behind the `native` feature. |
| `low-bridge` | The host side of the Mac app's protocol, `low host --stdio`: JSON lines in JSON-RPC 2.0 shapes over the helper's stdin and stdout ([bridge-protocol.md](bridge-protocol.md)). `wire.rs` holds every message type; the other modules turn requests into `Host` calls and turn sessions into views: transcript cells as versioned patches (at most 30 updates a second), markdown as blocks, the terminal view as frames, jobs, settings, local models, changed files, attached files, MCP servers, the sandbox and usage. `--mock` scripts a model for tests and demos. |
| `low` | The terminal program: CLI parsing, the subcommands ([cli.md](cli.md)), the TUI, and `low host`. What the apps also need lives in `low-core` and is shared: turning a model request into a provider (`wiring.rs`), the checks and lists behind `low setup` (`setup.rs`), and planning and downloading models (`models.rs`). |
| `xtask` | `cargo xtask`: the Mac bundle, disk image and notarization; icons for every system; the Linux `.deb` and AppDir and the Windows installer; a check of the price table's age. Std only, plus the `icns` crate. |

## The Mac app's Swift package

`apps/macos/Package.swift` (Swift tools 6.0, macOS 14) has no package dependencies and no
resources: icons are SF Symbols, colours come from the host's theme. Its targets:

| Target | Depends on | What lives there |
|---|---|---|
| `LowProtocol` | nothing | The wire types, Codable and Sendable, the envelope and JSON coding. Foundation only. |
| `LowClient` | `LowProtocol` | The connection to the helper (`HostConnection`), finding it (`HostLocator`), restarting it when it stops (`Supervisor`), and a fake host that replays fixtures (`FakeHost`, `FixturePlayer`). |
| `LowModels` | `LowProtocol`, `LowClient` | Observable models of every screen, with no SwiftUI: the sidebar, sessions, the transcript, the composer, approvals, the inspector, Settings, the model manager, Usage, notifications. |
| `LowUI` | `LowModels`, `LowClient`, `LowProtocol` | SwiftUI views and AppKit wrappers, and the menu bar's table (`AppMenu`). |
| `LowApp` | all four | The executable: scenes, menus, the notifier, `--demo`, `--self-test` and `--screens`. |
| `LowFakeHost` | `LowClient`, `LowProtocol` | An executable that replays a fixture on stdin and stdout, for the transport tests. |

The test targets are `LowProtocolTests`, `LowClientTests`, `LowModelsTests` and
`LowUITests`. [mac-app.md](mac-app.md) says how to build, test and bundle it.

## The engine

Each session is one engine: a single task that owns the conversation, the context engine,
the tools and the session log. Nothing else touches that state.

- Frontends send `Op`s: a user message, an approval, interrupt, a mode or model change,
  a command such as compact or rewind, stopping a sub-agent or a background command.
- The engine broadcasts `Event`s: streamed text and reasoning, tool calls and results,
  approval requests, sub-agents and their steps, background commands (`process`),
  context-meter updates, notices.
- `attach()` returns a `Snapshot` of everything so far plus a live event stream. That is
  how the app's terminal view and rich view share one session, and how `low -p` runs the
  same engine headless.

A turn: the user message enters the context, the engine builds a request (see
[context.md](context.md)) and streams it from the provider. Tool calls are checked against
the permissions ([permissions.md](permissions.md)), sent to the frontend for approval when
needed, and run; `bash` runs in the session's shell (`shell.rs`), in the OS sandbox when
it is on, and around it the checkpoint scan records what the command changed
(`checkpoint.rs`). A `bash` call with `background` joins the session's table of background
commands (`procs`), which outlives the call. Their results are capped and
appended. The loop continues until the model ends its turn, the step limit is hit, or the
user interrupts. Retries, malformed tool-call repair and loop detection live here too. A
`task` call starts a sub-agent: a second engine of its own, read-only, whose report is the
call's result ([agents.md](agents.md)).

`low` never draws a window; the desktop app is its own program, `low-app` (or `LOW.app`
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
- **Hibernation.** A session nobody views that stays idle long enough (10 minutes, 3 in
  low-memory mode) has its engine shut down. A session with a background command running
  is not idle. Its handle stays valid; the next op, attach or view resumes it from its
  log.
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
JSON line each way: `Hello { v }`, `Open { project, session, owned_server }` or `Focus`,
and a reply. `low app`, `/app` in the terminal and a second `low-app` are its clients. In
`LOW.app` the helper listens and passes each request to Swift as a `host.external`
notification. A `low://` link starts `low-app` with the link as its argument, and that
`low-app` passes it on in the same way when an app already runs; `LOW.app` gets its links
from macOS.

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
reuse them. [local-models.md](local-models.md) is the user's side of this.

## Sessions

A session is an append-only JSONL file in `<state>/sessions/<project>/`, next to a folder
for spilled tool output, file snapshots and its sub-agents' logs. Records cover items,
epochs, turns, todos, pins, file changes, checkpoints, rewinds and usage. A torn last line
(from a crash) is ignored on load. `/rewind` restores files from the snapshots taken
before each change. A fork copies the log, whole or up to an item. Each request's usage is
also appended to the month's ledger in `<state>/usage/` ([usage.md](usage.md)).
[files.md](files.md) lists every file LOW keeps.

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
takes an API key only ([providers.md](providers.md)).

## Rules worth keeping

- **Append-only context.** Inside an epoch, never change bytes already sent. Caches on the
  server and Anthropic's history checks both depend on it ([caching.md](caching.md)).
- **No telemetry**, and nothing is sent anywhere the user did not configure
  ([privacy.md](privacy.md)).
- **Keys stay out of config and logs**: environment variables, the OS keychain, or
  `credentials.toml` (mode 0600). `Secret` never prints itself, and tests use
  `MemoryKeyStore`, never the real keychain.
- **Never spoof another client** or reuse another app's credentials.
- **Small and frugal**: the terminal-only build must stay lean, `low` never links egui,
  and work must not wake the CPU when nothing changes (the TUI redraws only when dirty;
  the apps draw nothing while idle, [app-perf.md](app-perf.md)).

## Tests

`cargo test --workspace` runs everything offline. Each crate keeps its integration tests
in its own `tests/` folder:

- The provider adapters and the Hugging Face downloader are tested against small
  hand-written HTTP servers, and ChatGPT sign-in against a fake OpenAI on `127.0.0.1`.
- The engine and the host are tested with `MockProvider` (`crates/low-core/tests`).
- The attached-file readers are tested against ordinary and hostile files, in their
  sandboxed child (`crates/low-attach/tests`).
- The TUI renders into ratatui's `TestBackend` (`crates/low-tui/tests`).
- The egui app's UI is driven with `egui_kittest` without a window
  (`cargo test -p low-app --no-default-features`); `crates/low-app/tests/perf.rs` times a
  10,000-cell session.
- The bridge's message types are checked against recorded conversations
  (`tests/fixtures/bridge`, [bridge-protocol.md](bridge-protocol.md#14-fixtures)), which
  the Swift tests replay too; a golden test runs a scripted session through the real host
  and must reproduce them.
- `tests/fixtures/ui` holds what every interface must agree on: the Settings rows, slash
  commands, the keyboard chords, words, number formats, the self-test report. `low-view`
  writes some of them (`LOW_BLESS=1` rewrites them), and the apps' tests read them.
- `crates/low/tests/cli.rs` runs the built `low` against a temporary `LOW_HOME`.
- The Swift package's own tests: `scripts/swift.sh test` ([mac-app.md](mac-app.md)).
- `tests/install/run.sh` runs `install.sh` against a fake release on `127.0.0.1`, under
  several shells (`run.ps1` does the same for `install.ps1`).

Nothing in the tests reads your own config, sessions or keychain: they run with a
temporary `LOW_HOME` and `MemoryKeyStore`.

## CI

`.github/workflows/ci.yml` runs on every push and pull request:

| Job | Runs |
|---|---|
| `fmt` | `cargo fmt --all --check` |
| `test` (Linux, macOS, Windows) | clippy with `-D warnings` and `cargo test` for the workspace, then for `low-app` without its window (`--no-default-features`) |
| `app` (Linux, macOS, Windows) | `low-app` with its window under clippy; a check that `low` does not link egui; on Linux the desktop entry and the `.deb` and AppDir from a debug build; on Windows the installer's files |
| `swift` (macOS) | the Swift build, tests and `swift format lint`; the Swift integration tests against a built `low`; `cargo xtask bundle-mac --sign -` and the bundle's demo self-test |
| `sandbox-bwrap`, `sandbox-landlock` (Linux) | the OS sandbox's checks on each Linux mechanism, the allowlist's, and the readers' jail |
| `sandbox-windows` | the same tests on Windows, where no command sandbox is available, and the readers' AppContainer |
| `install-scripts` (Linux, macOS) | `tests/install/run.sh` |
| `msrv` | `cargo check` with Rust 1.96 |
| `deny` | `cargo deny check`: licences, advisories, sources |
| `size` | the release sizes of `low` and `low-app` |

`.github/workflows/release.yml` runs on a `v*` tag (or by hand): the archives for every
target, the installers, the Mac disk image, and a draft release with `SHA256SUMS`.
[app.md](app.md#installing) lists the downloads, and [mac-app.md](mac-app.md#ci-and-releases)
how the Mac app is signed and notarized.
