# Changelog

All notable changes to LOW are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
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
- GUI (egui, optional `gui` feature) sharing the engine, view-model and themes with the TUI;
  live switching between the two without losing the session.
- Terminal UI with four built-in themes, markdown rendering, approval dialogs, live reading
  progress, context meter and slash commands; UI preferences persist in `<state>/ui.toml`.
