<div align="center">

<img src="docs/assets/low-icon.png" width="112" height="112" alt="The LOW icon: two rounded bars, the lower one with a small light">

<h1>LOW</h1>

<p><strong>A local-first AI agent harness for the terminal and the desktop,<br>
built to run well on slow, low-end machines.</strong></p>

<p>
<a href="https://github.com/mayankhansraj12/LOW/actions/workflows/ci.yml"><img src="https://github.com/mayankhansraj12/LOW/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
<a href="https://github.com/mayankhansraj12/LOW/releases"><img src="https://img.shields.io/github/v/release/mayankhansraj12/LOW?include_prereleases&sort=semver&label=release" alt="Latest release"></a>
<a href="#licence"><img src="https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue" alt="Licence: MIT OR Apache-2.0"></a>
<a href="docs/app.md#installing"><img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-555" alt="Platforms: macOS, Linux, Windows"></a>
<a href="Cargo.toml"><img src="https://img.shields.io/badge/MSRV-1.96-dea584?logo=rust&logoColor=white" alt="Rust MSRV 1.96"></a>
<a href="#privacy-and-safety"><img src="https://img.shields.io/badge/telemetry-none-2ea44f" alt="No telemetry"></a>
</p>

<p>
<a href="#install"><b>Install</b></a> ·
<a href="#documentation"><b>Docs</b></a> ·
<a href="CHANGELOG.md"><b>Changelog</b></a> ·
<a href="CONTRIBUTING.md"><b>Contributing</b></a>
</p>

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-mac-dark.gif">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-mac-light.gif">
  <img src="docs/assets/hero-mac-dark.gif" alt="The LOW Mac app, animated: the launch, where the mark's dots spiral in from the corners, lock into the logo with a ring pulse and dock into the sidebar as the window fades in; then a message about a flaky parser test is typed and sent, the answer streams in, four sub-agents start and update their steps, and one stops to ask for approval to run cargo test while the Agents tab shows their live tree" width="100%">
</picture>

LOW is an AI agent that works in your project folder: it reads, edits, runs commands and
searches, and asks before it does anything you have not allowed. It runs local GGUF
models through [llama.cpp](https://github.com/ggml-org/llama.cpp), and Claude, OpenAI,
your ChatGPT plan and any OpenAI-compatible server. It comes as a terminal interface
(`low`), a native SwiftUI app for macOS, and a desktop app for Windows, Linux and macOS,
all on one engine.

> [!NOTE]
> **Status: early release (0.3).** LOW is usable every day, and it is young: expect
> breaking changes before 1.0. The [changelog](CHANGELOG.md) says what changed in each
> release.

## Why LOW

- **Fast on slow hardware.** On a modest machine the slow part of an agent is reading,
  not writing. Within a context epoch LOW only appends to a request, so llama-server's KV
  cache and the providers' prompt caches keep hitting. It caps tool output by how long
  *your* model takes to read it, and says what a compaction will cost before it runs
  ([context](docs/context.md), [caching](docs/caching.md)).
- **Local and cloud models in one picker.** LOW reads your machine, picks the context
  size and KV cache type that fit your RAM and VRAM, downloads the right GGUF, and starts
  and stops llama-server for you. Switch any session to a cloud model, and back, in place.
- **Three interfaces, one engine.** The terminal interface, the Mac app and the desktop
  app share sessions, settings, keys and models. `/app` hands a terminal session to the
  app; the apps can show any session as the terminal interface.
- **Safe by default.** Edits, and commands that are not read-only, ask first. An optional
  OS sandbox, permission rules, workspace trust and a guard against working in your home
  folder are built in ([privacy and safety](#privacy-and-safety)).
- **Yours.** No telemetry and no account. Keys stay on your computer, and a usage history
  you keep forever shows the tokens and cost of every request.

## Install

**macOS and Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh
```

**Windows (PowerShell)**

```powershell
irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1 | iex
```

Both install the terminal command `low` for your user, with no administrator rights, check it against the release's `SHA256SUMS`, and stop on any
mismatch. Then run `low`. Later, `low update` installs a newer release in place, and the
apps update themselves when you click Update in Settings › About.

<details>
<summary><b>What the installers do, options and uninstalling</b></summary>

<br>

- `low` goes to `~/.local/bin` (on Windows `%LOCALAPPDATA%\Programs\low`, added to your
  user PATH). Your shell's startup files are left alone unless you set
  `LOW_MODIFY_PATH=1`.
- The download is the release's terminal-only `low-lite-…` archive for your system,
  including a static build for Alpine and older Linux.
- `low` is replaced atomically, so there is never a half-written one.
- Options: `--version v0.1.0`, `--dir DIR`, `--app` (adds the `low-app` desktop app on
  macOS and Linux), `--uninstall`. Pass them after `sh -s --`:

  ```sh
  curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh -s -- --dir ~/bin
  ```

- Uninstalling removes only the programs; your settings, keys, sessions and models stay.

Proxies, mirrors and every option: [docs/install.md](docs/install.md).

</details>

**The apps.** Download them from the [latest
release](https://github.com/mayankhansraj12/LOW/releases/latest): `LOW-<tag>-macos-universal.dmg`
for macOS 14 and later (open it and drag LOW to Applications), the Windows installer, a
`.deb` or an AppImage. The table below lists every download.

<details>
<summary><b>Homebrew (the tap is not published yet)</b></summary>

<br>

The formula and cask are ready in [`packaging/homebrew`](packaging/homebrew), and a
release fills them in; the tap repository is not published yet. Once it is:

```sh
brew install mayankhansraj12/low/low                 # the terminal command
brew install --cask mayankhansraj12/low/low-app      # LOW.app
```

</details>

<details>
<summary><b>The Mac app (.dmg) and the other downloads</b></summary>

<br>

Each [release](https://github.com/mayankhansraj12/LOW/releases) carries:

| System | Download |
|---|---|
| macOS 14 and later | `LOW-<tag>-macos-universal.dmg`: the native app, for Apple silicon and Intel |
| macOS 11 to 13 | `low-<tag>-<arch>-apple-darwin.tar.gz`: `low-app` and `low` |
| Windows 10 and 11 | `LOW-<tag>-windows-x64-setup.exe` (per-user installer), or a `.zip` |
| Debian, Ubuntu | `LOW-<tag>-linux-<arch>.deb` |
| Other Linux | `LOW-<tag>-linux-<arch>.AppImage`, or a `.tar.gz` |
| Terminal only | `low-lite-<tag>-<target>.tar.gz` or `.zip` |

> [!IMPORTANT]
> The Mac app is **not yet signed with a Developer ID or notarized**. The first time you
> open it, macOS says it cannot verify LOW: click Done, open System Settings › Privacy &
> Security, and click **Open Anyway** next to the line about LOW. The Windows installer
> is not signed either, so SmartScreen may warn about an unknown publisher. Details:
> [docs/mac-app.md](docs/mac-app.md#signed-unsigned-and-what-users-see),
> [docs/app.md](docs/app.md#installing).

Every program in a release is built by the public [release
workflow](.github/workflows/release.yml) from the tagged commit. Check a download before
you open it:

```sh
sha256sum -c SHA256SUMS --ignore-missing        # macOS: shasum -a 256 -c SHA256SUMS --ignore-missing
```

</details>

### System requirements

| | Supported |
|---|---|
| LOW.app (native Mac app) | macOS 14 Sonoma or later, Apple silicon or Intel |
| `low-app` (desktop app) | Windows 10 and 11 (x64); Linux x64 and arm64 with glibc 2.35 or later (Ubuntu 22.04, Debian 12, Fedora 36 and newer); macOS 11 or later |
| `low` (terminal) | the systems above, plus any x64 Linux through the static musl build |
| Local models | llama.cpp's `llama-server`, installed separately; LOW sizes the model to your RAM and VRAM |
| Cloud models | an API key, or a ChatGPT sign-in for the ChatGPT plan ([providers](docs/providers.md)) |

### Build from source

With Rust from [rustup.rs](https://rustup.rs) (the repository pins its toolchain):

```sh
git clone https://github.com/mayankhansraj12/LOW low && cd low

cargo build --release -p low            # the low command and terminal interface
cargo run --release -p low-app          # the desktop app (Windows, Linux, any macOS)
cargo xtask bundle-mac --release        # dist/LOW.app, the native Mac app (needs Xcode)
```

On Linux the desktop app needs `libxkbcommon-dev libwayland-dev libgl1-mesa-dev
libx11-dev`.

**Local models** also need llama.cpp's `llama-server`: `brew install llama.cpp`,
`winget install llama.cpp`, or a release from the llama.cpp repository. LOW never
downloads programs on its own. Cloud models need only a key or a sign-in.

## Quick start

```sh
cd ~/code/my-project
low                       # the terminal interface; on the first run it offers to set up a model
```

On the first run, `low` asks for a model (or run `low setup` any time): a local model
sized for this machine, an API key, your ChatGPT plan, or a server you already run. Then
type your first message, for example *"How is this project laid out, and how do I run
its tests?"*. Edits and commands wait for your approval.

```sh
low local catalog                      # suggested local models, and which fit this machine
low local pull granite-4.2-8b          # download one, sized for your memory
low app .                              # open this folder in the desktop app
low -p "fix the failing test" --mode accept-edits     # one-shot, headless
low settings                           # every setting, in the terminal
```

In a session, `/model` switches the model, `/settings`, `/models` and `/usage` open those
screens, Shift+Tab cycles plan, ask and accept-edits, and `/app` moves the session to the
desktop app. Project instructions go in `LOW.md` (or `AGENTS.md`) at the project's root.

## Features

| Feature | What it does |
|---|---|
| **Parallel sub-agents** | The model hands self-contained jobs to read-only sub-agents, up to 8 at once by default and 24 at most on a cloud model (on a local model, as many as the computer has memory and cores for), each with its own context. A live tree in the apps' Agents tab and the terminal's Ctrl+G screen; Stop one without stopping the turn. [agents.md](docs/agents.md) |
| **Attachments** | Pictures, PDFs, Word, Excel, PowerPoint and text, sent in the form each model reads best, with the cost shown before you send. Readers run in a short-lived child process, in the OS sandbox on macOS, Linux and Windows. [attachments.md](docs/attachments.md) |
| **Live web search** | The provider's own search on Claude, and on your ChatGPT plan when you turn it on. Each search is a step in the transcript, with the cited pages under the answer. [config.md](docs/config.md#tools) |
| **Review and rewind** | Every file the agent changed, by an edit or by a command, hunk by hunk: Keep, Revert one hunk alone, or comment on a line and send the comments back. Rewind to a message puts the files back. [ui-spec.md](docs/design/ui-spec.md#69-reviewing-and-reverting-changes), [files.md](docs/files.md#what-commands-change) |
| **Background commands** | A dev server or a watcher keeps running while the agent works: the model starts it in the background, reads its output and stops it. Listed in the Agents tab with Stop and Show output; stopped when the session closes. [agents.md](docs/agents.md#background-commands) |
| **Shells on Windows** | Commands run in Git Bash when Git for Windows is installed, else PowerShell 7 or Windows PowerShell 5.1, or cmd if you choose it; permission rules and risks read each shell's own syntax. [permissions.md](docs/permissions.md#how-a-command-runs) |
| **Plans and to-dos** | Plan mode reads but never edits. The Plan tab shows the agent's to-do list, which you can edit, reorder or skip. [permissions.md](docs/permissions.md) |
| **Local model manager** | Hardware probe, memory-fit planner, Hugging Face downloads with resume and checksums, llama-server started on first message and stopped for you. [local-models.md](docs/local-models.md) |
| **Context management** | Append-only context epochs, tool output budgets sized to your model, priced compaction, and a context meter. [context.md](docs/context.md) |
| **Permissions and modes** | Plan, Ask, Accept edits, Auto and Allow everything, with `allow`, `ask` and `deny` rules per tool and per command. [permissions.md](docs/permissions.md) |
| **OS sandbox** | Off until you turn it on. Then commands run in Seatbelt on macOS, or bubblewrap or Landlock on Linux; LOW checks it with probes before trusting it, and each session says beside its mode whether its commands run inside it. The network can be off, on, or an allowlist of domains (package registries, your own) through a proxy inside LOW. [sandbox.md](docs/sandbox.md) |
| **MCP, hooks and skills** | Tools from MCP servers, started only when needed; your own commands before and after tool calls; folders of instructions the model loads when a task matches. [mcp.md](docs/mcp.md), [hooks.md](docs/hooks.md), [skills.md](docs/skills.md) |
| **Usage history** | Every request's tokens and cost, kept on this computer until you delete it. ChatGPT plan rows show what they would have cost at API prices. [usage.md](docs/usage.md) |
| **Settings in the terminal** | The apps' Settings, model manager and Usage, as `/settings`, `/models`, `/usage` and `low settings`. [tui.md](docs/tui.md#settings) |
| **Themes and keys** | Dark, light, high-contrast and mono, or your own TOML theme; every shortcut rebindable in one `[keys]` table; your own slash commands as Markdown. [themes.md](docs/themes.md), [keys.md](docs/keys.md) |

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/review-dark.png">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/review-light.png">
        <img src="docs/assets/review-dark.png" alt="The Review tab: a diff of lexer.rs with Keep and Revert for each hunk, and a line comment">
      </picture>
      <p align="center"><sub>Review: keep or revert each hunk, comment on a line</sub></p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/attach-dark.png">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/attach-light.png">
        <img src="docs/assets/attach-dark.png" alt="The desktop app's composer with a picture, a PDF and a Markdown file attached, each with its size and token cost">
      </picture>
      <p align="center"><sub>Attachments, with each file's cost before you send</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/usage-dark.png" alt="The Usage page: spend, tokens, cache, speed and work tiles, cost by day, where it went, and cache health">
      <p align="center"><sub>Usage: spend, cache health, and plan usage at API prices</sub></p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/egui-dark.png">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/egui-light.png">
        <img src="docs/assets/egui-dark.png" alt="The desktop app for Windows and Linux, written with egui, showing the same session and Agents tab">
      </picture>
      <p align="center"><sub>The same app on Windows and Linux (egui)</sub></p>
    </td>
  </tr>
</table>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/tui-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/tui-light.png">
  <img src="docs/assets/tui-dark.png" alt="The terminal interface's header: the LOW mark, the model, the project folder and the ask mode" width="100%">
</picture>
<p align="center"><sub>The terminal interface, <code>low</code></sub></p>

## Providers and models

| Provider | How you authenticate | Model id, for example |
|---|---|---|
| **Local models** (llama.cpp) | Nothing: LOW starts `llama-server` on `127.0.0.1` with a random key | `local/bonsai-2.5-27b` |
| **Claude** (Anthropic) | API key: `ANTHROPIC_API_KEY` or `low auth set anthropic` | `anthropic/claude-opus-5-5` |
| **OpenAI** | API key: `OPENAI_API_KEY` or `low auth set openai` | `openai/<model>` |
| **Your ChatGPT plan** | Sign in with ChatGPT: `low auth login chatgpt`, or **Continue with ChatGPT** in the app | `chatgpt/<model>` |
| **OpenRouter** | API key: `OPENROUTER_API_KEY` or `low auth set openrouter` | `openrouter/<vendor>/<model>` |
| **Venice** | API key: `VENICE_API_KEY` or `low auth set venice` | `venice/<model>` |
| **Ollama** | Nothing, when it runs on `127.0.0.1:11434` | `ollama/qwen3:8b` |
| **Any OpenAI-compatible server** (LM Studio, vLLM, a remote llama-server) | A `[providers.<id>]` table, with an optional key | `lab/my-model` |

- **Claude is by API key only.** Anthropic does not allow third-party apps to offer
  claude.ai (Pro or Max) sign-in, so LOW does not.
- **The ChatGPT plan** uses OpenAI's documented sign-in for open-source apps. Eligible
  requests use the usage included in your plan; LOW is free and adds no charge. See
  [ChatGPT plan](docs/config.md#chatgpt-plan).
- LOW never reuses another app's credentials or presents itself as another client.

## Privacy and safety

- **No telemetry.** Requests go only to the providers you set up, plus Hugging Face when
  you download a model. Update checks and updates happen only when you click
  ([updates.md](docs/updates.md)).
- **Keys stay on your computer**, in an environment variable, the system keychain, or a
  `credentials.toml` only you can read (`[secrets] store = "file"`). Never in
  `config.toml`, never in logs, and removed from the environment of the agent's commands.
- **Ask first.** The default mode asks before every edit and every command that is not
  read-only. Credential stores such as `~/.ssh` and `~/.aws` are never touched, in any
  mode ([permissions.md](docs/permissions.md)).
- **OS sandbox.** With `[sandbox] enabled = true`, commands can write only to the
  project, the session's folder and the temporary folders, with no network unless you
  allow it, or only to the domains you allow. If the sandbox fails its checks, commands
  are refused rather than run unsandboxed. Windows has no OS sandbox for commands yet; run
  LOW inside WSL 2 for one ([sandbox.md](docs/sandbox.md#windows)). The readers of
  attached files are sandboxed on every OS.
- **Workspace trust.** A cloned project's own settings, commands, MCP servers and hooks
  apply only once you trust the folder ([trust.md](docs/trust.md)).
- **Broad-folder guard.** LOW asks before it works in your home folder, `/` or a
  top-level Desktop, Documents or Downloads, and offers a scratch folder instead
  ([trust.md](docs/trust.md#very-broad-folders)).

Found a security issue? Please report it privately: [SECURITY.md](SECURITY.md).

## Configuration

LOW reads one file, `config.toml` (`~/.config/low/` on macOS and Linux, `%APPDATA%\low\`
on Windows). Every setting has a default, so no file is needed.

```toml
default_model = "local/bonsai-2.5-27b"   # provider/model
default_effort = "medium"

[permissions]
default_mode = "ask"                      # plan, ask or accept-edits
allow = ["bash(cargo test*)", "edit(src/*)"]
deny = ["bash(git push*)"]

[sandbox]
enabled = true

[agents]
parallel = 8                              # sub-agents at once on a cloud model, 1 to 24

[secrets]
store = "file"                            # keys in credentials.toml, never the keychain
```

You rarely edit it by hand: Settings in the apps, `/settings` in the terminal, or
`low settings set context.warn_pct 60` change it in place and keep your comments. Every
setting is in [docs/config.md](docs/config.md).

## Documentation

Start at the [documentation index](docs/README.md), which lists every page.

**Using LOW**

- [Installing and updating](docs/install.md): the install scripts, `low update`, mirrors
  and proxies
- [Command-line reference](docs/cli.md): every `low` and `low-app` command and option
- [Providers](docs/providers.md): local models, Claude, OpenAI, the ChatGPT plan and
  OpenAI-compatible servers
- [Web search](docs/web-search.md)
- [The LOW app](docs/app.md) and [the Mac app](docs/mac-app.md)
- [The terminal interface](docs/tui.md)
- [Local models](docs/local-models.md): downloading, sizing, running
- [Configuration](docs/config.md): every setting, providers and the ChatGPT plan
- [Sub-agents](docs/agents.md)
- [Attached files](docs/attachments.md)
- [Usage history](docs/usage.md)
- [Profiles](docs/profiles.md) and [skills](docs/skills.md)
- [MCP servers](docs/mcp.md) and [hooks](docs/hooks.md)
- [Key bindings and your own commands](docs/keys.md)
- [Themes](docs/themes.md)
- [Checking for updates and updating](docs/updates.md)
- [Where LOW keeps its files](docs/files.md)
- [Troubleshooting](docs/troubleshooting.md)

**Safety and privacy**

- [Privacy](docs/privacy.md): every connection LOW makes, and when

- [Permissions](docs/permissions.md)
- [The OS sandbox](docs/sandbox.md)
- [Project settings and workspace trust](docs/trust.md)

**How it works**

- [The context system](docs/context.md) and [prompt caching](docs/caching.md)
- [Architecture](docs/architecture.md)
- [The host protocol](docs/bridge-protocol.md) between the Mac app and `low host`
- [App performance](docs/app-perf.md)
- [The UI design](docs/design/ui-spec.md)
- [Making a release](RELEASING.md)

## Architecture

LOW is a Cargo workspace of small crates with one-way dependencies. `low` is the
terminal program and never links a window toolkit; `low-app` is the egui desktop app; the
SwiftUI app runs the bundled `low` as `low host --stdio` and draws what it sends.

```mermaid
flowchart TB
    mac["LOW.app<br/>SwiftUI, macOS 14+"]
    low["low<br/>CLI and terminal program"]
    app["low-app<br/>egui desktop app"]
    bridge["low-bridge<br/>host protocol"]
    tui["low-tui<br/>terminal UI, ratatui"]
    fx["low-fx<br/>app effects, no UI"]
    core["low-core<br/>engine, context, tools,<br/>permissions, sessions, host"]
    attach["low-attach<br/>file readers"]
    jail["low-jail<br/>OS sandbox mechanisms"]
    view["low-view<br/>view model, markdown, themes"]
    local["low-local<br/>hardware, GGUF, llama-server"]
    providers["low-providers<br/>Anthropic, OpenAI, ChatGPT,<br/>OpenAI-compatible"]
    types["low-types<br/>shared types, no I/O"]

    mac -- "JSON lines over stdio<br/>(low host --stdio)" --> bridge
    low --> bridge
    low --> tui
    app --> tui
    app --> core
    bridge --> core
    tui --> fx
    fx --> core
    core --> attach
    core --> jail
    attach --> jail
    core --> local
    core --> view
    attach --> view
    local --> providers
    providers --> types
    view --> types
    jail --> types
```

[docs/architecture.md](docs/architecture.md) describes each crate, the engine, the host
and the tests.

## Roadmap

- The Homebrew tap.
- A signed and notarized Mac app, and a signed Windows installer.
- An OS sandbox for commands on Windows.

The [changelog](CHANGELOG.md) lists what has landed so far.

## Getting help

- A question, or an idea to talk through: [Discussions](https://github.com/mayankhansraj12/LOW/discussions).
- Something does not work: [troubleshooting](docs/troubleshooting.md), then
  [open an issue](https://github.com/mayankhansraj12/LOW/issues/new/choose) with the
  bug report form.
- A security problem: please do not open a public issue; [SECURITY.md](SECURITY.md) says
  how to report it privately.

## Contributing

Contributions are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers building, the tests,
and what a pull request needs; please read the [code of conduct](CODE_OF_CONDUCT.md)
first. Bugs and ideas go in [issues](https://github.com/mayankhansraj12/LOW/issues).

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.

## Acknowledgements

LOW stands on the work of many open-source projects, among them:

- [llama.cpp](https://github.com/ggml-org/llama.cpp), which runs the local models;
- [ratatui](https://github.com/ratatui/ratatui), for the terminal interface;
- [egui](https://github.com/emilk/egui), for the desktop app;
- [Inter](https://github.com/rsms/inter), the desktop app's typeface, under the SIL Open
  Font License 1.1;
- the crates that read attached files, among them `image`, `pdf-extract`, `lopdf`, `zip`,
  `quick-xml`, `calamine` and `hayro`, and every other crate LOW builds on.

[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists what LOW's binaries carry under
other terms.
