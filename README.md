# LOW

**An AI coding-agent app that runs well on low-end machines.**

LOW is a desktop app for working with AI coding agents, in the same family as Claude Code,
Codex and OpenCode, built for computers that are not workstations: old laptops, 8–16 GB
of RAM, weak or integrated GPUs. It runs local GGUF models through
[llama.cpp](https://github.com/ggml-org/llama.cpp), and cloud models through the
Anthropic, OpenAI and OpenAI-compatible APIs. Several sessions run side by side, each in
its own project, and any of them can be shown as LOW's terminal interface instead of the
chat view.

> **Status: early development, no release yet.** Everything below builds from source
> today. Expect breaking changes until v0.1.0.

## The app

- **One window, many sessions.** A sidebar of projects and their sessions, each with its
  state at a glance: working, needs your approval, asked a question, finished, failed.
  LOW tells you when a session in the background needs you.
- **A chat view made for agents.** Messages, reasoning, tool steps grouped and folded,
  code with syntax colours and diffs with line numbers, file chips, and approvals as cards
  in the conversation, answered with a click or a key.
- **Any model, switched mid-session.** One model picker lists this computer's models,
  your ChatGPT plan's, your API providers' and your servers', and switches the session's
  model in place (`/model` does the same).
- **One way of working, skills and forks.** LOW works the same for every task, code,
  documents, data or research with cited sources, and a new session is ready to type in;
  your own profiles are an advanced option ([docs/profiles.md](docs/profiles.md)).
  Skills are folders of instructions the model
  loads when a task matches ([docs/skills.md](docs/skills.md)). Every message and tool
  result has a handle (`#6.3`) you can cite, copy or quote, and "Fork from here" carries a
  conversation on in a new session that reuses its cache.
- **Steer and show.** Send a message while a turn runs and it joins the running step
  ("Send now"); attach pictures, PDFs, documents and spreadsheets, each sent in the
  form the model reads best, with its cost shown first
  ([docs/attachments.md](docs/attachments.md)).
- **An optional terminal view.** Switch a session to Terminal (F2) and its chat area
  becomes LOW's own terminal interface, live, mid-turn. The sidebar, header and inspector
  stay where they are.
- **An inspector beside the chat.** Every file the agent changed with its diff, review
  marks and one-click revert; the plan; the context window and what fills it; the model
  and its server. Rewind a conversation to any of your messages, files included.
- **A local model manager.** LOW reads your machine, shows how each model would fit in
  its memory (weights, KV cache, compute), downloads the file that suits it from Hugging
  Face with resume and checksums, and starts and stops llama-server for you. A model loads
  on a session's first message, not when the session opens; sessions that share it take
  turns ("Queued for …"); Stop frees its memory at once.
- **Clear about what went wrong.** A model that does not fit, a server that stopped, no
  connection, a rejected key, a folder that moved, a config.toml with an error: each gets
  a banner that says so and the buttons that fix it ("Use 32K", "Locate…", Reload).
- **Command palette and keys.** Cmd+K (Ctrl+K on Windows and Linux) for everything;
  every shortcut can be changed, in one `[keys]` table the terminal interface reads too,
  and your own slash commands are Markdown files ([docs/keys.md](docs/keys.md)).
- **Safe in a folder you just cloned.** A project's own settings and commands apply only
  once you have said you trust the folder ([docs/trust.md](docs/trust.md)).
- **Onboarding that ends in a working session.** Pick a local model, an API key or a
  server you already run; LOW tests it before you start.
- **Themes.** Dark, light, high-contrast and mono built in, and your own as a small TOML
  file, shared with the terminal interface.

There are two builds of the same design:

| | |
|---|---|
| **macOS 14 and later** | A native SwiftUI app, `LOW.app` ([docs/mac-app.md](docs/mac-app.md)) |
| **Windows, Linux, macOS 11–13** | `low-app`, written in Rust with egui |

Both talk to the same engine, so sessions, settings and models are shared, and the
`low` command works alongside them.

## Why it is fast on slow hardware

On a low-end machine the slow part of an agent is not writing; it is **reading**. A local
27B model may write at 12 tokens/s but read only about 120 tokens/s, so every file the
agent opens costs seconds, and re-reading the conversation can cost minutes. LOW is built
around that:

- **Append-only context.** Requests only ever grow at the end, so the model's KV cache is
  reused and old tokens are never read twice.
- **Budgets sized to your hardware.** Tool output is capped by how long it takes *your*
  model to read it; the rest is saved to a file the model can page through.
- **Priced compaction.** LOW tells you what a summary will cost ("about 40 s to re-read")
  before it happens.
- **Automatic memory fit.** LOW reads a GGUF's metadata and picks the context size, KV
  cache type and batch settings that fit your RAM and VRAM.
- **A light app.** The window draws nothing while nothing changes, and streams at most 30
  frames a second; measurements are in [docs/app-perf.md](docs/app-perf.md).

## Accounts and providers

- **Local models:** any GGUF your llama.cpp build can run, upstream or a fork.
- **Claude:** with an Anthropic API key. Anthropic does not allow third-party apps to
  offer claude.ai (Pro/Max) sign-in, so LOW does not.
- **Your ChatGPT plan:** `low auth login chatgpt` (or **Continue with ChatGPT** in the
  app) signs in through OpenAI's documented flow for open-source apps. Eligible requests
  then use the usage included in your ChatGPT plan or credits balance; LOW is free and
  adds no charge. Review usage at [ChatGPT settings](https://chatgpt.com/settings/usage).
  Your sign-in, email and account id stay on this computer, in the keychain or a file
  only you can read; see [ChatGPT plan](docs/config.md#chatgpt-plan).
- **OpenAI and OpenRouter:** with an API key.
- **Ollama, LM Studio, vLLM, a remote llama-server:** anything OpenAI-compatible.
- LOW never reuses another app's credentials or pretends to be another client.

## Install

**macOS and Linux:**

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh
```

**Windows (PowerShell):**

```powershell
irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1 | iex
```

Both install the terminal command `low` for your user, with no administrator rights:
in `~/.local/bin` (on Windows `%LOCALAPPDATA%\Programs\low`, added to your user PATH).
They download the latest release for your computer, check its SHA-256 against the
release's `SHA256SUMS` and stop on any mismatch. Then run `low`. `low update` installs a
newer release later; `install.sh --uninstall` (or `install.ps1 -Uninstall`) removes it,
and your settings and sessions stay. Options, mirrors and proxies:
[docs/install.md](docs/install.md).

**Homebrew (soon):** `brew install mayankhansraj12/low/low`, and
`brew install --cask mayankhansraj12/low/low-app` for the Mac app.

**Download by hand:** each [release](https://github.com/mayankhansraj12/LOW/releases) has
a disk image for macOS 14+ (`LOW-…-macos-universal.dmg`), archives with `low-app` and
`low` for Windows, Linux and older macOS, terminal-only `low-lite-…` archives, installers
(`.deb`, AppImage, `setup.exe`), and `SHA256SUMS`. Check a download before you open it:

```sh
sha256sum -c SHA256SUMS --ignore-missing        # macOS: shasum -a 256 -c SHA256SUMS --ignore-missing
```

[The LOW app](docs/app.md) says how to install and start the desktop app on each system.

**Build from source** with Rust from [rustup.rs](https://rustup.rs) (the repository pins
its toolchain):

```sh
git clone https://github.com/mayankhansraj12/LOW low && cd low

cargo run --release -p low-app          # the desktop app (Windows, Linux, any macOS)
cargo xtask bundle-mac --release        # dist/LOW.app, the native Mac app (needs Xcode)
cargo build --release -p low            # the low command and terminal interface only
```

On Linux the desktop app needs `libxkbcommon-dev libwayland-dev libgl1-mesa-dev
libx11-dev`. Local models need llama.cpp's `llama-server` (`brew install llama.cpp`,
`winget install llama.cpp`, or a release from the llama.cpp repository); LOW never
downloads programs on its own.

## The `low` command

Everything the app does is also available in a terminal:

```sh
low setup                # first run: choose a local model or a cloud provider
low                      # the terminal interface in the current project
low app .                # open this folder in the app (the running one, or start it)
low --profile writer     # advanced: run as a profile of your own (docs/profiles.md)
low -p "fix the failing test" --mode accept-edits       # one-shot, with tools
low local catalog        # suggested models that fit this machine
low local pull granite-4.2-8b                            # download the right file
low local bench <id>     # measure a model's speeds (its id as `low local ls` shows it)
low settings             # every setting, the model manager and usage, in the terminal
low settings set context.warn_pct 60                     # or one setting, from a script
low update               # install the latest release (--check only says if there is one)
```

In the terminal interface, `/model provider/model` switches the session's model, `/fork`
copies the session so far into a new one, and `/app` hands the session over to the app.
`/settings`, `/models` and `/usage` open Settings, the model manager and Usage in the
terminal, with the apps' rows and words ([docs/tui.md](docs/tui.md#settings)).

Permission modes: `plan` (read-only), `ask` (the default: edits and commands ask first),
`accept-edits`, and `auto`. Allow commands with `--allow 'bash(cargo test*)'` or in
`[permissions]`. Project instructions go in `LOW.md` (or `AGENTS.md`) at the root of the
repository.

## Documentation

- [Installing and updating](docs/install.md): the install scripts, `low update`,
  checksums, mirrors and proxies
- [Local models](docs/local-models.md): downloading, sizing, running
- [The context system](docs/context.md): why LOW stays fast on slow hardware
- [Attached files](docs/attachments.md): pictures, PDFs, documents and sheets in a message
- [Configuration](docs/config.md): every setting
- [Profiles](docs/profiles.md) and [skills](docs/skills.md)
- [Key bindings and your own commands](docs/keys.md)
- [Project settings and workspace trust](docs/trust.md)
- [Themes](docs/themes.md): built-in themes and writing your own
- [The desktop app](docs/app.md), [the Mac app](docs/mac-app.md) and
  [app performance](docs/app-perf.md)
- [Architecture](docs/architecture.md), the [host protocol](docs/bridge-protocol.md) and
  the [UI design](docs/design/ui-spec.md): for contributors

## Privacy

No telemetry, ever. Requests go only to the providers you set up, plus Hugging Face when
you download a model. API keys live in environment variables, the system keychain or a
credentials file readable only by you, never in `config.toml`, and are never logged.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security reports: [SECURITY.md](SECURITY.md).

## License

Dual-licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your
option. [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists what LOW's binaries carry
under other terms.
