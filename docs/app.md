# The LOW app

LOW is a desktop app first: one window with your projects and their sessions, a chat view
made for agents, an optional terminal view, and a manager for local models. The `low`
command works beside it and shares everything with it. This page covers installing the
app, its first run, its two builds, `low app`, and where LOW keeps its files.

## Installing

Each release lists its downloads in `SHA256SUMS`. Check one with
`sha256sum -c SHA256SUMS --ignore-missing` (on macOS
`shasum -a 256 -c SHA256SUMS --ignore-missing`).

| System | Download | What you get |
|---|---|---|
| macOS 14 and later | `LOW-<tag>-macos-universal.dmg` | `LOW.app`, the native SwiftUI app, for Apple silicon and Intel |
| macOS 11 to 13 | `low-<tag>-<arch>-apple-darwin.tar.gz` | `low-app` and `low` |
| Windows 10 and 11 | `LOW-<tag>-windows-x64-setup.exe` | the installer (below) |
| | `low-<tag>-x86_64-pc-windows-msvc.zip` | `low-app.exe` and `low.exe`, nothing installed |
| Debian, Ubuntu | `LOW-<tag>-linux-<arch>.deb` | `low-app` and `low` in `/usr/bin`, a menu entry and icons |
| Other Linux | `LOW-<tag>-linux-<arch>.AppImage` | the app in one file |
| | `low-<tag>-<arch>-unknown-linux-gnu.tar.gz` | `low-app` and `low` |
| Any, terminal only | `low-lite-<tag>-<target>.tar.gz` or `.zip` | `low` alone, smaller; the `x86_64-unknown-linux-musl` build is static and runs on any Linux |

`<arch>` is `x86_64` or `aarch64`. The installers are built with each release when their
tools work; the archives and the disk image always are.

**macOS.** Open the disk image and drag LOW to Applications. Until releases are signed
with a Developer ID and notarized, macOS says it cannot verify LOW: click Done, open
System Settings, Privacy & Security, and click Open Anyway next to the message about LOW.
[mac-app.md](mac-app.md) has the details.

**Windows.** The installer needs no administrator rights: it installs for your user only,
in `%LOCALAPPDATA%\Programs\LOW`, and adds:

- a Start-menu shortcut (you can untick it);
- the install folder on your own `PATH`, so `low` works in new terminals. This one is off
  unless you tick it;
- an uninstaller, listed in Settings, Apps. It removes the program, the shortcut and the
  `PATH` entry, and leaves your settings, sessions and models.

The installer is not signed yet, so SmartScreen may warn about an unknown publisher: click
More info, then Run anyway. The zip needs nothing installed: unpack it anywhere and run
`low-app.exe`.

**Linux.** On Debian and Ubuntu (22.04 or later, or anything with glibc 2.35):
`sudo apt install ./LOW-<tag>-linux-<arch>.deb`. LOW then appears in the menu, and `low`
and `low-app` are on your `PATH`. Elsewhere, make the AppImage executable
(`chmod +x LOW-*.AppImage`) and open it; it carries `low` inside it too, but on your `PATH`
only the `.deb` and the archive put it. Both register LOW for `low://` links. The app
draws with OpenGL on X11 or Wayland: the `.deb` recommends the libraries, and a desktop
has them already.

**Local models** need llama.cpp's `llama-server` on any system: `brew install llama.cpp`,
`winget install llama.cpp`, your distribution's package, or a release from the llama.cpp
repository. LOW never downloads programs on its own. Cloud models need only a key or a
sign-in.

**From source**, with Rust from [rustup.rs](https://rustup.rs) (the repository pins its
toolchain):

```sh
cargo run --release -p low-app          # the egui app, on any system
cargo xtask bundle-mac --release        # dist/LOW.app, the native Mac app (needs Xcode)
cargo build --release -p low            # the low command only
```

On Linux the egui app needs `libxkbcommon-dev libwayland-dev libgl1-mesa-dev libx11-dev`
to build.

## First run

With no `config.toml` yet, or no default model in it, the app opens on onboarding. It
ends in a working session:

1. **Welcome.** What LOW is, and what it sends where: nothing but the requests to the
   providers you set up, and Hugging Face when you download a model.
2. **Models.** Where models run: a local model on this computer, a cloud provider with an
   API key, your ChatGPT plan (Continue with ChatGPT), or a server you already run
   (Ollama, LM Studio, a remote llama-server: anything OpenAI-compatible). For a local
   model LOW reads this machine (memory, GPU) and shows how each suggested model would
   fit, then downloads the file that suits it from Hugging Face, with resume and
   checksums, or uses a GGUF you already have. A key is tested before it is saved.
3. **Project.** The folder the first session works in.

A folder's own settings and commands (`.low/`) count only once you trust it; LOW asks the
first time ([trust.md](trust.md)).

`low setup` asks the same questions in a terminal. Both write `config.toml`, so either one
is enough.

## Two builds of one app

| | `LOW.app` | `low-app` |
|---|---|---|
| Systems | macOS 14 and later | Windows, Linux, macOS 11 to 13 (and any macOS) |
| Written in | SwiftUI (`apps/macos`) | Rust with egui (`crates/low-app`) |
| Sessions run in | the bundled `low`, started as `low host --stdio` | the app's own process |
| Window | native controls, VoiceOver | egui with AccessKit; OpenGL, or wgpu (Metal on macOS) |

Both follow the same design ([design/ui-spec.md](design/ui-spec.md)) and the same
engine, so projects, sessions, settings, keys and models are shared: you can close one
and open the other, or use the `low` command in between. Only one app runs per user at a
time; starting a second hands its request to the first.

`low-app` takes a few arguments of its own: `low-app [FOLDER] [--resume ID] [-m MODEL]`,
`--version`, and `--self-test` (opens a window with a scripted session, prints
measurements as JSON and exits; see [app-perf.md](app-perf.md)).

## Commands in the message box

`/` at the start of a message lists the commands, as in the terminal
([tui.md](tui.md#the-command-menu)); Enter on a command typed in full runs it. The
command a message starts with is drawn in the accent colour when it exists and in the
warning colour when it does not, with "No command /xyz · Tab to see them" in the status
line. Enter then keeps the message in the box instead of sending it, Tab lists every
command, and a message that starts with `//` goes as text.

## Attached files

Both apps attach files the same way ([attachments.md](attachments.md) has what each kind
becomes and what it costs):

- **Attach files…** in the add menu (`+`) under the message box, ⇧⌘I on a Mac or
  Ctrl+Shift+I on Windows and Linux; or drop files on the chat, or paste them (a pasted
  picture is "Pasted image"). ⌘V or Ctrl+V pastes files copied in the Finder or a file
  manager as attachments, and a screenshot or other image with no text (PNG or TIFF) as a
  picture; text pastes as text.
- The tray above the message box shows each file with what it will cost, and the status
  line the total. A file that cannot go as it is waits with a row of choices under it
  ("Choose another model", "Send as text", some of its pages), and Send waits too.
- A sent message shows its pictures as a gallery and its other files as cards; a card's
  menu has Preview, Copy reference, Quote in reply, Attach again, Save a copy… and
  Remove from LOW….
  Preview is Quick Look in `LOW.app` and LOW's own sheet in `low-app`.
- The inspector's Context tab lists the files in context with their tokens, and folds the
  files an earlier compaction stopped sending under "Earlier files", each with "Attach
  again".
- Settings › General › Attached files: Image detail, PDFs, removing location and camera
  details, and Storage with **Clean up…**.

`low-app` keeps at most 24 thumbnails in memory (`thumb_textures` in its self-test) and
none in low-memory mode, where files show as cards only.

## Sub-agents

When the model hands work to sub-agents, several at once ([agents.md](agents.md)), both
apps show them in the same places and words:

- **The chip.** While the turn has sub-agents, the session header carries a chip after
  "Allow everything": "3 sub-agents", "3 sub-agents · 1 waiting" when one needs you, and
  once they ended "3 sub-agents", "· 1 failed" or "· 1 stopped". Its tooltip says "2
  working · 1 waiting for you · 0:42". It leaves when the turn ends. A click, Enter or
  Space opens the inspector on the Agents tab; when that tab already shows, it closes the
  inspector, as the Review chip does.
- **The status line** says "3 sub-agents working · 0:42", "4 sub-agents working · 2 queued",
  "3 sub-agents working · 1 waiting for you" or, for one, "1 sub-agent working · grep parse
  src · 0:12".
- **The transcript.** One sub-agent is a step "Sub-agent · Find where tokens are made" with
  its newest calls; several from one answer are one step, "3 sub-agents", with a line each.
  Ended, the step folds to "12 steps · 48K tok · 0:32" (or "1 done · 1 failed · 1 stopped ·
  1:12"), and opened it shows each report with "Show in Agents" and "Open log". A
  sub-agent's menu has "Show in Agents", "Stop this sub-agent" (while it is live), "Open
  log" and "Copy report".
- **The sidebar.** A session's second line says "3 sub-agents working", with the `agents`
  mark and the live count at its end; when one needs you it says "Needs approval · bash
  cargo test lexer".
- **Approvals.** "From the sub-agent: Check the lexer tests" above the card is a link to
  that sub-agent in the Agents tab. Only the sub-agent that asks waits; the others run.
  When more requests wait, the card's "2 more waiting" badge is a button, **Next request**,
  that shows the next one without answering this one; with focus on the card `]` shows the
  next and `[` the one before. "Allow … for this session" also answers the other
  sub-agents' matching requests already waiting.

### The Agents tab

The inspector's fifth tab, after Model, in a session that has had a sub-agent. A dot
follows its label while one is live. **Show agents** opens it: ⇧⌘G on a Mac, Ctrl+Shift+G
on Windows and Linux (`view.agents` in `[keys]`), "Show agents" in the palette, or
`/agents`; again, it closes the inspector.

- **The head** names the session and says "2 working · 1 waiting · 1 queued" while live,
  "5 sub-agents in 2 turns" after.
- **The tree** has a row per turn, a row per sub-agent with what it does now ("grep
  Token:: src · 18.2K tok") and its time, and the sub-agent's steps when you open it. The
  newest turn is open; what you open stays open for the session. A sub-agent with more than
  8 steps shows "Show 9 earlier steps" above them.
- **The detail** of the selected sub-agent: when it waits for you, "Needs approval · bash
  cargo test lexer" with **Review in chat**, which brings that request to the card; its
  task; its report once it ended; and "So far" or "In all": Status, Stopped by, Steps ("2
  of 25"), Input tokens ("12.4K of 300K"), Output tokens and Cost.
- **The foot**: **Stop this sub-agent** while it is live (no confirmation; the turn goes
  on), **Show in chat**, which scrolls the transcript to its row, and **Open log**, which
  opens its log file; that button's menu has "Reveal in Finder" (the file manager's name
  elsewhere) and "Copy path".

The tree is one Tab stop: ↑ ↓ move, → opens or goes to the first child, ← closes or goes to
the parent, Home and End, Enter or Space opens and closes. With a sub-agent selected, `S`
stops it, `C` shows it in the chat and `L` opens its log. Tab goes on to the detail and its
buttons.

With no sub-agent yet the tab says "No sub-agents yet". On a local model that is not
offered sub-agents it says "Sub-agents are off for this model" with **Open Settings**, and
with `[agents] enabled` off "Sub-agents are turned off". A finished sub-agent's steps are
read from its log when you open it; a log that was removed leaves "Its steps are not shown:
this sub-agent's log was removed. Its report is in the chat." In a narrow window the tab
opens in the inspector's drawer, and Show in chat closes the drawer first.

Every mark is a still picture: nothing here moves or draws while no sub-agent is live.

## `low app`

`low app` opens the app from a terminal:

```sh
low app                  # the app: to the front, or started on the current folder
low app ~/code/project   # on that folder
low app --resume ID      # a saved session (see `low sessions`)
low app --dry-run        # print what it would do, and do nothing
```

It asks the app that runs to open the folder or session (with neither, to come to the
front); if none runs, it opens the
`LOW.app` that holds this `low`, else starts `low-app` from beside `low`, then from your
`PATH`, and returns at once. `low gui` is the same command.

In the terminal interface, `/app` (or `/gui`) moves the session you are in to the app: the
terminal saves and unlocks it, the app resumes it, and a local model's server the terminal
started is handed over, so the model does not read the conversation again.

With `[ui] frontend = "gui"` in `config.toml`, plain `low` opens the app instead of the
terminal interface ([config.md](config.md)).

## Where a chat works

The new-session view says where the chat works, "Working in ~/code/api-server", and the
project's name in the header shows its folder when you point at it.

A very broad folder (your home folder, `/`, the top-level Desktop, Documents or
Downloads) is never worked in without asking. New session, when the project it would use
is one, starts in a new scratch folder under "No project" instead, with "Choose a
folder…" beside the folder's line to pick one of yours. Naming such a project ("New
session here"), or adding such a folder (Open folder…, a dropped folder, `low app ~`),
asks first: "This is your home folder. LOW can read everything in it.", with **Use a
scratch folder** (the default), **Work here** (remembered, here and in the terminal) and
**Cancel**. See [trust.md](trust.md#very-broad-folders). `low-app` started from such a
folder does not open it as a project.

## Where files live

LOW keeps four folders. `LOW_HOME` moves all four under one folder (`config`, `data`,
`state` and `cache` in it), which is how the tests and smoke scripts stay away from yours.

| Folder | macOS and Linux | Windows |
|---|---|---|
| config | `~/.config/low` (`$XDG_CONFIG_HOME/low`) | `%APPDATA%\low` |
| data | `~/.local/share/low` (`$XDG_DATA_HOME/low`) | `%LOCALAPPDATA%\low\data` |
| state | `~/.local/state/low` (`$XDG_STATE_HOME/low`) | `%LOCALAPPDATA%\low\state` |
| cache | `~/.cache/low` (`$XDG_CACHE_HOME/low`) | `%LOCALAPPDATA%\low\cache` |

macOS uses the same paths as Linux on purpose: one layout to document.

| File | What |
|---|---|
| config `config.toml` | your settings ([config.md](config.md)); the app's Settings edit it in place and keep your comments |
| config `credentials.toml` | API keys and sign-ins when there is no OS keychain, or `LOW_KEYCHAIN=off`; readable only by you |
| config `themes/`, `commands/`, `LOW.md` | your themes, slash commands and instructions for every project |
| data `models/` | downloaded GGUF models |
| state `sessions/<project>/<id>.jsonl` | each session's log, with a folder beside it for file snapshots and long tool output; `sessions/index.json` lists them |
| state `projects.toml`, `trust.toml` | the projects in the sidebar, and which folders you trust |
| state `app.toml` | the egui app's window, sidebar and open sessions |
| state `ui.toml` | theme and reasoning display, shared by the app and the terminal |
| state `jobs.json` | downloads that have not finished, so they resume |
| state `servers/`, `logs/` | the llama-servers LOW started, and logs |
| state `files/` | attached files, one copy each, and what LOW made of them ([attachments.md](attachments.md#where-files-are-kept)) |
| cache `preview/`, `paste/` | links for previews under a file's own name, and pasted pictures before they are attached |
| state `app.sock` | where a running app listens for `low app` (Windows: the named pipe `\\.\pipe\low-app-<user>`) |

Keys are looked up in the provider's environment variable, then in the OS keychain
(service `low`), then in `credentials.toml`. They never go into `config.toml` or a log.

Removing LOW (the app, the `.deb`, or the Windows uninstaller) leaves these folders. Delete
them by hand to remove your settings, sessions and models too.

## Packaging, for maintainers

`cargo xtask help` lists the build tasks. Besides the Mac app (`bundle-mac`, `dmg`,
`notarize`; see [mac-app.md](mac-app.md)):

- `cargo xtask icon` makes every icon: `dist/AppIcon.icns`, `dist/icons/low.ico` (16 to
  256 px) and `dist/icons/hicolor/<n>x<n>/apps/low.png` (16 to 512 px). It draws LOW's
  mark from `docs/design/brand/mark.toml` (`xtask/src/brandicon.rs`): the mark in paper on
  an ink tile, at 1024 px, with 16 and 24 px drawn at their own size from the mark's
  hinted 16-grid geometry. A 1024 x 1024 PNG replaces the drawing: `--png`, else
  `LOW_ICON_PNG`, else `apps/macos/Support/AppIcon.png`. No icon image is committed.
- `cargo xtask linux --bin-dir DIR [--arch ARCH] [--deb PATH] [--appdir PATH]` lays out
  `low`, `low-app`, the desktop entry (`packaging/linux/low.desktop`) and the icons, then
  builds the `.deb` with `dpkg-deb` and the AppDir that `appimagetool` packs.
- `cargo xtask windows --bin-dir DIR [--out PATH]` lays out the Windows files and runs
  NSIS's `makensis` on `packaging/windows/low.nsi`; `--stage-only` stops before it.

The release workflow runs these with pinned tools: `appimagetool` and the AppImage runtime
checked against their SHA-256, and NSIS from Chocolatey when the runner lacks it. A step
that fails to make an installer never stops the release. `scripts/smoke-app.sh` checks
built programs: `low-app --version`, `low app --dry-run`, and `low-app --self-test` (under
`xvfb-run` on Linux without a display).

On Windows with the MSVC toolchain, `crates/low-app/build.rs` gives `low-app.exe` its
version information (the numbers from the package version, ProductName "LOW",
OriginalFilename `low-app.exe`) and its icon, the `.ico` named by `LOW_APP_ICO`. It writes
a resource file itself (`crates/low-app/build/winres.rs`) that the linker takes as an
input, so no resource compiler is needed. Without `LOW_APP_ICO` only the version goes in,
and a problem making the file is a build warning, never a failed build. The release
workflow sets `LOW_APP_ICO` to the `low.ico` that `cargo xtask icon` makes. Elsewhere the
build script does nothing.
