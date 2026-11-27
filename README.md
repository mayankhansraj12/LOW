# LOW

**A lean AI agent harness that runs well on low-end machines.**

LOW is a terminal-first coding and chat assistant, in the same family as Claude Code,
OpenCode and Codex CLI, built for computers that are not workstations: old laptops,
8–16 GB of RAM, weak or integrated GPUs. It runs local GGUF models through
[llama.cpp](https://github.com/ggml-org/llama.cpp) and cloud models through
OpenAI-compatible, Anthropic and OpenAI APIs, with a terminal UI and a GUI you can
switch between.

> **Status: early development (v0.1 in progress).** The pieces marked ✅ below work today;
> the rest is being built in the open. Expect breaking changes until v0.1.0.

## Why LOW

On a low-end machine the slow part of an AI agent is not writing; it is **reading**.
A local 27B model may write at 12 tokens/s but read only ~120 tokens/s, so every file
the agent opens costs seconds, and rewriting the conversation can cost minutes.
LOW is designed around that:

- **Append-only context.** Requests only ever grow at the end, so the local KV cache is
  reused and old tokens are never read twice. (The same rule keeps Anthropic's
  newest models happy, since they reject edited history.)
- **Budgets sized to your hardware.** Tool output is capped by how long it takes *your*
  model to read it; the rest is spilled to a file the model can page through.
- **Priced rewrites.** Compaction tells you what it will cost ("about 40 s to re-read")
  before it happens.
- **Automatic memory fit.** LOW reads a GGUF's metadata and picks context size, KV cache
  type and batch settings that fit your RAM/VRAM, then double-checks against the
  server's own projection before loading.

## Features

| Area | Status |
|---|---|
| OpenAI-compatible streaming (llama-server, Ollama, LM Studio, OpenRouter, Groq, OpenAI) | ✅ |
| llama-server extras: reasoning text, timings, live prompt-reading progress, exact token counts | ✅ |
| `low doctor`: hardware, GPU budget, llama-server capabilities, providers | ✅ |
| `low -p`: one-shot prompts with `text`, `json` and `stream-json` output | ✅ |
| `low setup`: guided first run for local models, Claude, OpenAI, OpenRouter, Ollama or any OpenAI-compatible server | ✅ |
| Local model manager: GGUF reader, memory-fit calculator, llama-server lifecycle (`low local inspect/plan/run/stop/ps/ls`) | ✅ |
| Hugging Face downloads that pick the right file for your machine, resume, and verify checksums (`low local pull`, `low local catalog`) | ✅ |
| Agent loop with tools (read, write, edit, glob, grep, bash, todo, fetch, ask) and permissions | ✅ |
| Context system: append-only epochs, reading-speed budgets, spill files, ranged reads, memory files, compaction, `/context` | ✅ |
| Context extras: pins kept across compaction, `@file` mentions, `# note` to remember in `LOW.md` | ✅ |
| Terminal UI (ratatui) with themes, approvals, slash commands, live context meter | ✅ |
| GUI (egui) with the same themes; `/gui` and **Terminal ↩** switch live, keeping the session | ✅ (build with `--features gui`) |
| Claude via the Anthropic API: adaptive thinking, effort, prompt caching, refusal fallbacks, cost | ✅ |
| Sessions: `low -c`, `--resume`, `/rewind` with file restore, `low export` | ✅ |
| Release builds for macOS, Linux and Windows (GUI and terminal-only) with checksums | 🚧 (workflow ready, first release pending) |
| MCP client, hooks, sub-agents, OS sandboxes, OpenAI Responses API, prompt pre-warming | planned (v0.2) |

## Using it

```sh
low setup                # first run: choose a local model or a cloud provider
low                      # interactive terminal UI in the current project
low -p "fix the failing test" --mode accept-edits     # one-shot, with tools
low -p "summarise README.md" --mode plan --output-format json
```

Permission modes: `plan` (read-only), `ask` (default: edits and commands ask first),
`accept-edits`, and `auto` (needs `--dangerously-auto`). Allow specific commands with
`--allow 'bash(cargo test*)'` or in `[permissions]` in the config.

In the TUI: **Enter** sends, **Alt+Enter** adds a line, **Esc** stops, **Shift+Tab** cycles
the mode, **Ctrl+T** shows reasoning, **Ctrl+O** expands tool output, **/** opens commands
(`/context`, `/compact`, `/effort`, `/theme`, `/stats`, `/help`, …).

Project instructions go in `LOW.md` (or `AGENTS.md`) at the repository root; a global one
lives in `~/.config/low/LOW.md`.

## Accounts and providers

- **Local models:** any GGUF that your llama.cpp build can run (upstream or a fork).
- **Claude:** with an Anthropic API key (`ANTHROPIC_API_KEY`, or `low auth set anthropic`),
  then `low --model claude` (Claude Opus 5.5) or `--model anthropic/claude-sonnet-5-5`.
  Anthropic does not allow third-party apps to offer claude.ai (Pro/Max) login, so LOW
  does not.
- **OpenAI and OpenRouter:** with an API key (`OPENAI_API_KEY` / `OPENROUTER_API_KEY`, or
  `low auth set`). Sign-in with a ChatGPT plan is planned only through OpenAI's
  documented flow for open-source apps.
- **Ollama, LM Studio, vLLM, a remote llama-server:** anything OpenAI-compatible, through
  `low setup` or a `[providers.<name>]` section.
- LOW never reuses another app's credentials or pretends to be another client.

## Install

From the first tagged version on, each release has archives for macOS (Apple Silicon and
Intel), Linux (x86_64, arm64, and a static x86_64 build) and Windows: `low-…` includes the
graphical interface, `low-lite-…` is terminal-only. Check them against `SHA256SUMS`. On
macOS, clear the download quarantine first: `xattr -d com.apple.quarantine ./low`.

Until then, build from source:

```sh
# Rust via rustup (https://rustup.rs); the repo pins the toolchain it needs.
git clone <this repository> low && cd low
cargo build --release                  # terminal interface
cargo build --release --features gui   # terminal + graphical interface
./target/release/low setup
```

On Linux the GUI build needs `libxkbcommon-dev libwayland-dev libgl1-mesa-dev libx11-dev`.
Local models also need llama.cpp's `llama-server` (`brew install llama.cpp`,
`winget install llama.cpp`, or a release from the llama.cpp repository).

## Quick start

```sh
low setup
```

It looks at your machine, suggests models that fit, downloads the one you pick (or saves
your API key) and writes the config. Then just run `low`.

Getting local models by hand:

```sh
low local catalog                  # suggested models: official, ungated, tool calling
low local pull bonsai-2.5-27b      # picks the file that suits this machine
low local pull owner/Model-GGUF    # or any GGUF repo on Hugging Face
low -m local/<id>                  # pull prints the id
```

Or point LOW at a server you already run (llama-server, or anything OpenAI-compatible):

```sh
llama-server -m model.gguf --jinja -c 32768 -np 1 &
low -p "Explain what a hash map is in two sentences." --base-url http://127.0.0.1:8080/v1
low -p "Summarise this" --base-url http://127.0.0.1:8080/v1 < notes.txt
low -p "hi" --base-url http://127.0.0.1:8080/v1 --output-format json
```

For a GGUF you already have, LOW reads it, fits context and KV cache to your GPU, starts
llama-server in the background and reuses it on later runs:

```sh
low local inspect ./model.gguf      # what it needs in memory
low local plan ./model.gguf         # what LOW would run on this machine
low local run ./model.gguf          # start it (stop with: low local stop --all)
```

## Documentation

- [Local models](docs/local-models.md): downloading, sizing, running
- [The context system](docs/context.md): why LOW stays fast on slow hardware
- [Configuration](docs/config.md): every setting
- [Themes](docs/themes.md): built-in themes and writing your own
- [Architecture](docs/architecture.md): for contributors

## Privacy

No telemetry, ever. Requests go only to the providers you configure, plus Hugging Face
when you download a model. API keys come from environment variables, the system keychain
(macOS Keychain, Windows Credential Manager, or the Secret Service on Linux) or a
credentials file readable only by you, never from `config.toml`, and they are never
logged. `HF_TOKEN` is sent to huggingface.co only.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security reports: [SECURITY.md](SECURITY.md).

## License

Dual-licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
