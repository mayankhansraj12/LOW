# Changelog

All notable changes to LOW are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- **Sign in with ChatGPT**, so eligible requests use your ChatGPT plan (Plus or Pro):
  `low auth login chatgpt`, **Continue with ChatGPT** in both apps, and the provider
  type `chatgpt` (more accounts or workspaces as `[providers.<id>] type = "chatgpt"`).
  It follows OpenAI's documented flow for open-source apps: a one-time page on
  127.0.0.1, PKCE, checked ID tokens, LOW's own registration per account, rotating
  refresh tokens kept in the keychain (or `credentials.toml`), and revocation on
  `low auth logout`. Requests go to OpenAI's Responses API with `store: false`; the
  model list is your account's own. Usage is reviewed at
  https://chatgpt.com/settings/usage. Host protocol: the `sign_in` and `sign_out` job
  kinds, `Job.open_url` and `KeyStatus.account`.
- **The LOW app**, built to one UI design (`docs/design/ui-spec.md`) in two builds: a
  native SwiftUI app for macOS 14+ (`LOW.app`, with `low host --stdio` as its helper)
  and `low-app` (egui) for Windows, Linux and macOS 11–13.
  - A window of many sessions: projects and sessions in a sidebar with their state
    (working, needs approval, asked, finished, failed), search, rename, archive, pins,
    and notifications for sessions in the background.
  - The chat view: messages, reasoning, grouped tool steps, code blocks, diffs with
    line numbers, file chips, and approval, plan and question cards in the conversation.
  - The composer: `/` commands and `@` file completion, mode, model and effort pickers,
    queued messages that can be taken back, and a plan strip; a status line with a live
    context meter.
  - The inspector: changed files with diffs, review marks and revert; the plan; the
    context window by category; the model and its server; rewind with a preview of the
    files it restores.
  - The local model manager: installed models, a catalog with a memory-fit bar for this
    machine, downloads that pause and resume, and the servers running now.
  - Onboarding (local model, API key, or a server you run), every setting of the app,
    the command palette, the session switcher and an editable keymap.
  - The terminal view: a session's chat area can show LOW's terminal interface instead.
- The host protocol (`docs/bridge-protocol.md`) between the Mac app and its helper, with
  shared fixtures that both sides test against.
- Release archives ship `low-app` beside `low`; a universal, notarisable disk image for
  the Mac app.
- Cargo workspace with `low-types`, `low-providers`, `low-local`, `low-core` and the `low` binary.
- OpenAI-compatible streaming adapter with llama-server support (reasoning text, timings,
  prompt-reading progress, exact token counting via `/apply-template` + `/tokenize`).
- `low doctor`: system, GPU budget from `llama-server --list-devices`, binary capabilities,
  configured providers.
- `low -p`: one-shot prompts with `text`, `json` and `stream-json` output.
- Local model manager: GGUF metadata reader (tolerates custom quantisation types), model
  shape analysis (full / sliding-window / recurrent / looped layers), memory-fit calculator
  matched to llama-server's own projection, and a detached llama-server manager with early
  abort, adoption across processes and clean stop (`low local inspect|plan|run|stop|ps`).
- Chat-template sniffing: tool support and thinking controls (`reasoning_effort`,
  `enable_thinking`) are detected automatically.
- Agent engine: streaming tool loop with approvals, interrupts, retries, loop detection,
  tool-call repair and compaction; tools `read`, `write`, `edit`, `glob`, `grep`, `bash`,
  `todo`, `fetch`, `ask`, `exit_plan`.
- Permission system: plan / ask / accept-edits / auto modes, allow-ask-deny rules, a path
  guard for credential folders, and a shell classifier for risky commands.
- Context engine: append-only epochs (prefix-cache friendly), tool-result caps sized to the
  model's reading speed with spill files, usage reconciliation, `/context` report, memory
  files (`LOW.md`, `AGENTS.md`, imports).
- Sessions: append-only JSONL logs, `low -c` / `--resume`, `low sessions`, `low export`, and
  `/rewind` that restores files changed since a checkpoint.
- Context extras: pins re-injected after compaction, `@file` / `@file:a-b` mentions,
  `/memory reload`, and `# note` to append to `LOW.md`.
- Claude through the Anthropic API (version 2026-10-21): adaptive thinking with effort,
  prompt caching, eager tool-input streaming, server-side refusal fallbacks, cost tracking;
  keys from env or `low auth set` (private `credentials.toml`).
- A first single-window GUI (egui, the `gui` feature of `low`) sharing the engine,
  view-model and themes with the TUI, switching live between the two.
- Terminal UI with four built-in themes, markdown rendering, approval dialogs, live reading
  progress, context meter and slash commands; UI preferences persist in `<state>/ui.toml`.
- `low local pull`: Hugging Face downloads that read the remote GGUF header first, show how
  each file would run on this machine and recommend one; resume interrupted downloads,
  verify SHA-256, skip draft models, and register the model in `config.toml` (comments
  kept). `HF_TOKEN` (huggingface.co only) and `HF_ENDPOINT` mirrors are supported.
- `low local catalog` and `low local ls`: suggested models (official, ungated, with tool
  calls) and the models already on disk.
- `low setup`: a guided first run for local models, Claude, OpenAI, OpenRouter, Ollama and
  other OpenAI-compatible servers; offered automatically the first time `low` starts.
- Release workflow: macOS, Linux (glibc and static musl) and Windows archives, with the
  app (`low-…`) and terminal-only (`low-lite-…`), plus `SHA256SUMS`, as a draft release
  on each tag.
- Documentation: local models, the context system, configuration, themes, architecture.
- API keys are saved in the OS keychain (macOS Keychain, Windows Credential Manager, the
  Secret Service on Linux), with `credentials.toml` as the fallback; `low auth status`
  shows where each key comes from, and `LOW_KEYCHAIN=off` keeps keys in the file.
- Background jobs in the session host for the app: model downloads with progress that
  pause (cancel) and resume, and survive a restart (`<state>/jobs.json`); API key checks
  and provider model lists. Setup and pull logic now live in `low-core`, shared by the CLI.

### Fixed
- Saved keys (`low auth set openai|openrouter`) are used for the built-in OpenAI and
  OpenRouter providers, not just environment variables.
- `headers` and per-model `context_window` in `[providers.<id>]` now take effect.
- gpt-oss, Gemma 2/3 and other models whose sliding-window layout llama.cpp hard-codes
  are sized correctly (half of gpt-oss's layers use full attention, not none).
