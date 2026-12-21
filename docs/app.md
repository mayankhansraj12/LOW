# The LOW app

LOW is a desktop app first: one window with your projects and their sessions, a chat view
made for agents, an optional terminal view, and a manager for local models. The `low`
command works beside it and shares everything with it.

This page is the guide to `low-app`, the desktop app for Windows, Linux and macOS, built
with egui (`crates/low-app`). On macOS 14 and later there is also `LOW.app`, a native
SwiftUI build of the same design; [mac-app.md](mac-app.md) is its guide. Both run the same
engine and read the same files, so projects, sessions, settings, keys and models are
shared: you can close one, open the other, and use the `low` command in between.

## System requirements

| System | What you need |
|---|---|
| Windows | Windows 10 or 11, 64-bit (x64) |
| Linux | x86_64 or aarch64, glibc 2.35 or later (Ubuntu 22.04, Debian 12 and their peers), X11 or Wayland, OpenGL 2.0 or OpenGL ES 2.0 |
| macOS | macOS 11 or later, Apple silicon or Intel. On macOS 14 and later you can use `LOW.app` instead |

Local models also need llama.cpp's `llama-server` ([local-models.md](local-models.md)).
On a computer with 8 GB of memory or less, LOW turns on low-memory mode
([Low-memory mode](#low-memory-mode)).

## Installing

Each release lists its downloads in `SHA256SUMS`. Check one with
`sha256sum -c SHA256SUMS --ignore-missing` (on macOS
`shasum -a 256 -c SHA256SUMS --ignore-missing`).

| System | Download | What you get |
|---|---|---|
| macOS 14 and later | `LOW-<tag>-macos-universal.dmg` | `LOW.app`, the native SwiftUI app, for Apple silicon and Intel |
| macOS 11 and later | `low-<tag>-<arch>-apple-darwin.tar.gz` | `low-app` and `low` |
| Windows 10 and 11 | `LOW-<tag>-windows-x64-setup.exe` | the installer (below) |
| | `low-<tag>-x86_64-pc-windows-msvc.zip` | `low-app.exe` and `low.exe`, nothing installed |
| Debian, Ubuntu | `LOW-<tag>-linux-<arch>.deb` | `low-app` and `low` in `/usr/bin`, a menu entry and icons |
| Other Linux | `LOW-<tag>-linux-<arch>.AppImage` | the app in one file |
| | `low-<tag>-<arch>-unknown-linux-gnu.tar.gz` | `low-app` and `low` |
| Any, terminal only | `low-lite-<tag>-<target>.tar.gz` or `.zip` | `low` alone, smaller; the `x86_64-unknown-linux-musl` build is static and runs on any Linux |

`<arch>` is `x86_64` or `aarch64`. The installers are built with each release when their
tools work; the archives and the disk image always are. [install.md](install.md) has the
one-line install scripts, which install `low` alone.

**macOS.** Open the disk image and drag LOW to Applications ([mac-app.md](mac-app.md#installing)).
A build that is not notarized makes macOS say it cannot verify LOW: click Done, open
System Settings › Privacy & Security, and click Open Anyway next to the message about LOW.
`low-app` unpacked from the archive is asked about the same way
([troubleshooting.md](troubleshooting.md)).

**Windows.** The installer needs no administrator rights: it installs for your user only,
in `%LOCALAPPDATA%\Programs\LOW`, and adds:

- a Start-menu shortcut (you can untick it);
- the install folder on your own `PATH`, so `low` works in new terminals. This one is off
  unless you tick it;
- an uninstaller, listed in Settings › Apps.

The installer is not signed yet, so SmartScreen may warn about an unknown publisher: click
More info, then Run anyway. The zip needs nothing installed: unpack it anywhere and run
`low-app.exe`.

**Linux.** On Debian and Ubuntu: `sudo apt install ./LOW-<tag>-linux-<arch>.deb`. LOW then
appears in the menu, and `low` and `low-app` are on your `PATH`. Elsewhere, make the
AppImage executable (`chmod +x LOW-*.AppImage`) and open it; it carries `low` inside it
too, but on your `PATH` only the `.deb` and the archive put it. Both register LOW for
`low://` links. The app draws with OpenGL on X11 or Wayland: the `.deb` recommends the
libraries, and a desktop has them already.

**Local models** need llama.cpp's `llama-server` on any system: `brew install llama.cpp`,
`winget install llama.cpp`, your distribution's package, or a release from the llama.cpp
repository. LOW never downloads programs on its own. Cloud models need only a key or a
sign-in ([providers.md](providers.md)).

**From source**, with Rust from [rustup.rs](https://rustup.rs) (the repository pins its
toolchain):

```sh
cargo run --release -p low-app          # the egui app, on any system
cargo xtask bundle-mac --release        # dist/LOW.app, the native Mac app (needs Xcode)
cargo build --release -p low            # the low command only
```

On Linux the egui app needs `libxkbcommon-dev libwayland-dev libgl1-mesa-dev libx11-dev`
to build.

## Uninstalling

| You installed | Remove it with |
|---|---|
| The Windows installer | Settings › Apps › LOW › Uninstall. It removes the program, the shortcut and the `PATH` entry |
| The `.deb` | `sudo apt remove low` |
| The AppImage, an archive or the zip | delete the files |
| `LOW.app` | drag it to the Bin ([mac-app.md](mac-app.md#uninstalling)) |

None of these touches your settings, sessions, keys or models. To remove them too, follow
[files.md](files.md#removing-everything).

## First run

With no `config.toml` yet, or no default model in it, the app opens on onboarding. Its
top band shows the steps and **Skip for now**; Enter presses the main button and Esc goes
back. It ends in a working session:

1. **Welcome.** What LOW is, and what it sends where: nothing but the requests to the
   providers you set up, and Hugging Face when you download a model. **Get started**.
2. **Model.** Where models run: **On this computer**, **Cloud API key** (with **Continue
   with ChatGPT** for your ChatGPT plan), or **A server I already run** (Ollama, LM
   Studio, a remote llama-server: anything OpenAI-compatible). For a local model LOW reads
   this machine (memory, GPU) and shows how each suggested model would fit, then downloads
   the file that suits it from Hugging Face, with resume and checksums, or uses a GGUF you
   already have. A key is tested before it is saved.
3. **Project.** The folder the first session works in: **Choose a folder…**, or drop one
   on the page. "How much should LOW ask before acting?" sets the default permission
   mode: **Ask first** (recommended), **Accept edits** or **Plan only**. **Start**.

Skipping opens the workspace with the banner "No model is set up." and **Set up a model**.
A folder's own settings and commands (`.low/`) count only once you trust it; LOW asks the
first time ([trust.md](trust.md)). `low setup` asks the same questions in a terminal.
Both write `config.toml`, so either one is enough. Settings › Advanced › **Run setup
again** opens onboarding later.

## The window

```text
┌───────────┬──────────────────────────────────────┬──────────────┐
│ sidebar   │ header                               │ inspector    │
│           ├──────────────────────────────────────┤ Review Plan  │
│ projects  │ transcript                           │ Context      │
│ and their │                                      │ Model Agents │
│ sessions  │                    [Jump to latest]  │              │
│           ├──────────────────────────────────────┤              │
│ footer    │ message box · status line            │              │
└───────────┴──────────────────────────────────────┴──────────────┘
```

The window's title is "LOW", or "(2) LOW" while two sessions need you. Drag a pane's edge
to resize it; a double click puts it back. At 1180 points or wider both side panes dock;
narrower, one at a time; below 760 points the open pane slides over the chat as a drawer,
which Esc closes. F6 and Shift+F6 move between the panes.

`low-app` has no menu bar of its own: every command is in the
[command palette](#the-command-palette-and-the-switcher), most have a
[shortcut](#keyboard-shortcuts), and rows, messages and files have a right-click menu (or
Shift+F10, or the menu key, with focus on them).

### The sidebar

From the top:

- **The mark.** Its hole is a status light: filled while a session works, in the warning
  colour when one needs you, in the error colour after a failure you have not seen.
- **New session** (Ctrl+N; ⌘N on a Mac).
- **Search sessions** (Ctrl+Shift+F). It matches the letters of a title in order, ignoring
  case, opens every project, and shows every match. **Filter sessions** beside it has
  **Group by project** or **Most recent first** (one list without project headings), and
  **Show archived**.
- **Projects**, pinned first, then the most recently used. Each has a chevron, its name,
  and while closed a count: of the sessions that need you, in the warning colour, else of
  all its sessions. Pointing at a project shows **+** (a new session in it). A project
  whose folder is gone shows an alert mark. Each scratch folder is listed as "No project"
  ([Very broad folders](#very-broad-folders-and-scratch-folders)).
- **Sessions**, newest first: a status mark, the title ("New session" until it has one),
  the time ("now", "2m", "3h", "12 Nov"), and a second line: "4 turns", "Starting",
  what it does now ("Reading 4.1K of 8.1K", else "Working"), "Needs approval · bash cargo
  test", "Asked a question", "Failed · …", "Finished · …", "Queued" (waiting for a local
  model another session uses) or "Disconnected". A ring around the mark means the session
  is in Allow everything; the `agents` mark with a count means sub-agents are working.
  Each project shows 5 sessions, and always the one on screen; "Show 7 more" under them
  shows up to 10 more at a time.
  In compact density the second line moves into the tooltip.
- **The footer**: the local model's row ("Ready", "Loading · about 9 s left", "Stopped ·
  starts when a session needs it", "llama.cpp not found", "2 models running"), with a stop
  button; while models download, "2 downloads · 62 %", which opens a tray with Pause,
  Cancel and **Show in Activity**; then **Local models**, **Usage** and **Settings**.

The list is one Tab stop: ↑ ↓ Home End move, Enter or Space opens a session or folds a
project, → and ← open and close a project, Delete (Backspace on a Mac) archives the
session, and Shift+F10 or the menu key opens the row's menu. A right click opens it too:

| Row | Menu |
|---|---|
| A project | New session here · Show in the file manager · Copy path · Pin or Unpin · Remove from LOW… |
| A session | Open · Rename · Copy resume command · Fork · Archive |
| An archived session | Open · Copy resume command · Unarchive |

Remove from LOW asks first: "The folder and its files are not touched." Its sessions stay
on disk.

### The header

From the left: **Sidebar** (Ctrl+B), the project's name (pointing at it shows its folder;
a click opens New session here, Show in the file manager and Copy path), and the
session's title. A double click on the title, or Enter on it, renames the session in
place: Enter saves, Esc cancels. With no session on screen the header says "LOW".

On the right:

| Control | Shows | Does |
|---|---|---|
| **Allow everything** | only while the session is in that mode | goes back to Ask |
| The sub-agents chip | "3 sub-agents", "3 sub-agents · 1 waiting" | opens the Agents tab ([Sub-agents](#sub-agents)) |
| **Rich** · **Terminal** | always | switches the view (F2) |
| **Review 4** | once the session changed files; "4 files, 50 added, 8 removed" in its tooltip | opens the Review tab (Ctrl+Shift+D) |
| **Inspector** | always | shows or hides the inspector (Ctrl+Shift+B; ⌥⌘B on a Mac) |
| **More actions** | always | Rename · Fork · Copy resume command · Archive |

Below 640 points the project's name hides and the chips get shorter.

### The new-session view

A new session shows "What should we do in api-server?" ("What should we do?" in a scratch
folder), the model ("bonsai-2.5-27b on this computer · 64K context · reads about 118
tok/s", or "claude-opus-5-5 · Anthropic"), where the chat works ("Working in
~/code/api-server"), and three suggestions: "Explain how this project is organised",
"Find and fix a failing test" and "Plan a change without touching files" (which also
switches to Plan mode). A suggestion fills the message box; it does not send. The last
line is a reminder: "@ mentions a file · / lists commands · # remembers a note".

**A new session is a draft.** Nothing is saved until you send its first message (or run a
command or a `!` command in it). Leave it before that, for another session, another
project or by quitting, and it is gone, with no row left behind. New session again in the
same project shows the same draft.

### The transcript

Your messages, the model's answers, its reasoning, its tool calls and LOW's notices, in
order. The whole session is one scroll, however long: scroll up as far back as you like,
and every message is there. What you are reading stays in place while the rows above it
are laid out.

- **Your messages.** Pointing at one shows Copy and Rewind. Its menu: Copy, Copy reference,
  Quote in reply, Fork from here, Copy link, Rewind to here…. A long message folds after
  a few lines, with "Show all 84 lines".
- **Answers.** The menu: Copy reply, Copy reference, Quote in reply, Fork from here, Copy
  link. The end of a turn has a Copy reply button and, on the latest turn, its totals.
- **Links in answers.** A web address opens in the browser. A link to a file (a path
  relative to the session's folder, an absolute path, `~/…` or a `file:` URL) and a
  `path:line` chip open the file with the system's default application for it, never the
  browser; a text file the session changed opens in Review instead (a binary one, such as
  a video it made, has no lines to review and opens as the file). A folder opens in the file
  manager, and a file no application opens is shown there. A file that is gone says so:
  "Could not open out/clip.mp4: it is not there any more".
- **Reasoning** reads "Thinking · 96 words" while it streams and "Thought 14 s" after.
  **Show reasoning** (Ctrl+T, or `/thinking`) decides whether it starts open.
- **Tool steps.** A tool call is a row: what it did, its argument, and details such as
  "1.4K tok · 3.2 s · capped · allowed by mode". It shows a turning spinner and its time
  while it runs, then a check, a cross, "denied" or "stopped". Reads and searches in a row
  fold into one "Explored 4 files, 2 searches" step. A running command shows its last 6
  lines. Ctrl+O opens or closes the last tool. Settings › Appearance › Tool steps chooses
  between steps, a row each, or every call open.
- **Web searches** ([web-search.md](web-search.md)) show live: "Searching the web ·
  rust async traits…", "Opening docs.rs…", "Finding "fn main" on docs.rs…", and the
  status line says "Searching the web". Afterwards: "Searched the web · rust async traits
  · 5 results", "Opened docs.rs", "Looked for "fn main" on docs.rs", or "Web search failed
  · …". Opened, a search lists its results as links. An answer that cites pages ends with
  a **Sources** row, one link per site.
- **Errors** have **Copy details**.

Inside the transcript (F6 to reach it), ↑ and ↓ move between entries, Enter or Space does
an entry's main action, and Home, Page Up and Page Down scroll. Alt+↑ and Alt+↓ jump to
your previous and next message from anywhere in the session. There is no search inside a
transcript yet.

**Following.** While the model writes, the transcript follows the end. Scroll up and it
stops following, so you can read; it follows again when you scroll back to the end, press
End (or Ctrl+End; ⌘↓ on a Mac), click the pill, or send a message.

**Jump to latest.** A pill at the bottom of the transcript appears while you are far from
the end (more than 240 points or 40 % of the view), while new content arrives below you,
or while a request waits below. It reads **Jump to latest** (with a dot when there is new
content), **Approval needed** or **Question waiting**. A click, or Enter on it, glides to
the end and follows again.

**Approvals.** When a tool call needs your permission ([permissions.md](permissions.md)),
a card asks: "Allow edit to src/lib.rs?", "Allow this command?", "Allow fetching from
docs.rs?". Its buttons:

- **Allow once** (Ctrl+Enter; ⌘↩ on a Mac).
- **Allow … for this session** (Ctrl+Shift+Enter; ⇧⌘↩): the pattern shown, "Allow edits in
  src/ for this session" or "Allow every bash command this session". Its menu has the other
  scopes: "For this session", "This pattern: …", "Every bash command, this session" and
  "This pattern, for this project · saved to .low/settings.toml".
- **Deny…** (Ctrl+Shift+Backspace; ⇧⌘⌫): "What should LOW do instead? Optional.", then Deny.
- **Stop turn** (Esc).

With focus on the card, Y allows once, A allows for the session, T allows every call of
the tool for the session, N opens the deny note (N again denies without one), and `]` and
`[` show the next and previous waiting request. "2 more waiting" is a button that does the
same. The Ctrl keys work from anywhere in the session unless the message box holds text.

**Plans and questions.** In Plan mode, "Plan ready" offers **Approve and allow edits**,
**Approve, ask before each edit** and **Keep planning…** (with "What should change?").
"LOW asks" numbers its options: click one, type its digit in an empty message box, or type
your own answer below.

### The message box

The text, and a row of controls under it:

- **+** ("Add files, mentions and commands"): **Attach files…** (Ctrl+Shift+I), **Mention
  a file** (`@`), **Command** (`/`) and **Remember a note in LOW.md** (`#`). In a narrow
  window it also holds the effort levels.
- **The mode** (a shield): Plan ("Read-only. LOW proposes, you decide."), Ask ("Edits and
  commands ask first."), Accept edits ("Edits inside the project run. Commands still
  ask."), Auto ("Everything runs except high-risk actions.", offered when the OS sandbox is
  on and its check passed), and, under a line, Allow everything ("Runs without asking,
  except what still stops or asks."), which asks first in a dialog
  ([permissions.md](permissions.md#allow-everything)). Shift+Tab moves to the next mode,
  Allow everything excepted. In Allow everything a warning-coloured line runs along the
  top of the box.
- **The model.** Recent models first, then models grouped by where they run: "Local
  models", "ChatGPT plan · you@example.com", each provider, each server. Each says its
  state ("Ready", "Stopped", or how it fits), and a local model what switching costs in a
  session that has turns ("Re-reads 18K tokens · about 2.5 min"). A long list has a filter
  field. The last item is **Manage models**. [providers.md](providers.md#choosing-and-switching-models)
  says what a switch keeps.
- **Effort**, "Effort: medium", when the model has a reasoning control: Default and the
  levels it takes (Off, Low, Medium, High, Extra high, Max), with what a change costs ("The
  model re-reads the conversation: about 1 min").
- "Using ChatGPT plan · Manage usage", on the ChatGPT plan.
- **Send**, or **Stop** while a turn runs (Esc). A message sent during a turn waits:
  queued rows above the box ("Queued", at most 3, then "2 more queued") each have **Send
  now**, which adds it to the running turn, and **Take back**.

A message that starts with `# ` is a note: Send becomes **Remember** and saves the line to
`LOW.md`. A step list from the model shows above the box as "Step 4 of 5 · Write the
tests"; a click opens the Plan tab.

Keys in the box:

| Key | Does |
|---|---|
| Enter | sends (with Settings › General › Send with: Enter, the default) |
| Ctrl+Enter (⌘↩) | sends, when Send with is Mod+Enter |
| Shift+Enter, Alt+Enter, Ctrl+J | a new line |
| ↑ in an empty box | your last message; ↑ and ↓ then walk the last 50 you sent in this project |
| Tab | accepts a completion; else goes to the attached files; else to the next control |
| Shift+Tab | the next permission mode |
| Esc | closes a completion; with an empty box, stops the turn. It never clears your text |
| 1 to 9 in an empty box | answers the question on screen |
| Ctrl+L (⌘L) | comes back to the box from anywhere |

**Mentions and handles.** `@` at the start or after a space completes a file or folder of
the project ("No files match" when none does) and inserts `@path`
([context.md](context.md#keeping-things-in-view)). `#6` refers to turn 6 and `#6.3` to its
third tool call; `#` completes them. `!cargo test` runs the command and shows the model its
output; `!!cargo test` runs it just for you.

**The status line** under the box says what the session does: "Enter to send · Shift+Enter
for a new line · / for commands · @ for files" in a new session, "Last turn …" after one,
then "Loading bonsai-2.5-27b · needs 2.9 of 4.4 GB", "Reading 4.1K of 8.1K tok · about 30
s left", "Waiting for the model", "Thinking", "Writing · 42 tok/s", "Running cargo test",
"Searching the web", "Waiting for your approval · 2 min", "Waiting for your answer",
"Queued for bonsai-2.5-27b · behind "Fix the parser"", "Compacting", or the sub-agents'
line. While a turn runs it starts with the working indicator: LOW's mark, its light
gliding along the lower bar and back with a short trail. With Settings › Appearance ›
Reduce motion on, or Motion set to Reduced, it and every running mark are still. While a
turn can be stopped it ends with Esc. On its right are the local model's speeds or the
cost ("$0.042", "ChatGPT plan"), and the context meter, "18.2K / 64K". A click on the meter
shows what fills the context, with **Compact…** and **Open the Context tab**
([context.md](context.md)).

### The slash menu

`/` at the start of a message, or typed anywhere outside a text field, lists the commands,
as in the terminal ([tui.md](tui.md#the-command-menu)): your own commands
([keys.md](keys.md#your-own-slash-commands)), skills and LOW's. Typing filters the list; ↑
and ↓ move (the list wraps); Enter or Tab inserts the command; Enter on a command typed in
full runs it; Esc closes the list and keeps the text.

The command a message starts with is drawn in the accent colour when it exists and in the
warning colour when it does not, with "No command /xyz · Tab to see them" in the status
line. Enter then keeps the message in the box ("…, or start with // to send it as text"),
and Tab lists every command. A message that starts with `//` is sent as text, as you typed
it.

In the app some commands open a screen instead of printing: `/help` opens Settings ›
Keybindings, `/settings` Settings, `/skills` Settings at the skills, `/models` the model
manager (`/models discover`, `/models activity`), `/usage` the Usage page (`/usage week`),
`/agents` the Agents tab, `/files` the Context tab, `/rewind` the rewind dialog, `/theme`
switches the theme, `/tui` the terminal view, and `/quit` quits the app. `/attach PATH…`
attaches files (with no path it opens the chooser), and `/detach 2` or `/detach all`
takes files back out of the message box.

### Attached files

[attachments.md](attachments.md) has what each kind of file becomes, what it costs and
which models read it. In the app:

- **Attach files…** in the **+** menu or Ctrl+Shift+I (⇧⌘I) opens the file chooser, with
  filters for supported files, images, PDFs and documents.
- **Drop** files on the chat. Pictures, PDFs and Office files are attached; folders, and
  text files inside the project, are inserted as `@path` mentions instead. While you drag,
  the box says what will happen: "Drop to attach 2 files", "Drop to attach 1 file and
  mention 1".
- **Paste** with Ctrl+V (⌘V; also Shift+Insert on Windows). Files copied in the file
  manager are attached as a drop would be; a picture with no text, such as a screenshot,
  becomes "Pasted image"; text of more than 60 lines or 6,000 characters becomes a "Pasted
  text" file, whose menu has **Insert as text instead**; other text pastes as text.
- A message takes at most 10 files ("A message takes at most 10 files; 2 were left out."),
  each up to 30 MB (`[attachments] max_file_mb`).
- The files wait in a tray inside the box, each with what it will cost, and the status
  line gives the total. In the tray ← and → move, Space or Enter previews, Delete removes,
  and Esc goes back to the text. A file's menu: Preview, Send as (Automatic, The original,
  Text only, Pages as images…), Choose pages…, Image size (Automatic, Standard (1568 px),
  Small (1024 px)), Insert as text instead, Show in the file manager, Remove.
- A file that cannot go as it is waits with a row of choices under it ("Choose another
  model", "Send as text (96K tok)", "Send pages 1–58", "Send the first 2,000 lines",
  "Send it smaller (1024 px)", "Remove"), and Send waits too.
- A sent message shows its pictures as a gallery and its other files as cards. A card's
  menu has Preview, Copy reference, Quote in reply, Attach again, Save a copy… and Remove
  from LOW…, which deletes LOW's copy; your own file is not touched. Preview opens LOW's
  own viewer: ← and → go through the message's files, Esc or Space closes it.
- The Context tab lists the files in context with their tokens, and folds the files an
  earlier compaction stopped sending under "Earlier files", each with **Attach again**.
- Settings › General › Attached files: Image detail, PDFs, removing location and camera
  details, the largest file, how long unused files are kept, and Storage with **Clean
  up…**.

`low-app` keeps at most 24 thumbnails in memory, and none in low-memory mode, where files
show as cards only.

### The inspector

The pane on the right (Ctrl+Shift+B; ⌥⌘B on a Mac) has five tabs. It opens by itself the
first time a session changes a file or makes a plan. Below 340 points its tabs show
icons only.

**Review** (Ctrl+Shift+D) shows every file the session changed, with its hunks, and the
count in its tab. Until then: "No changes yet. Files this session edits appear here."

- **Keep** marks a hunk as reviewed and **Revert** puts it back; **Keep file**, **Keep
  all** and **Revert all…** do it wholesale. **Comment** adds a note to a hunk or lines;
  **Send comments to LOW** sends them as one message.
- The options menu: Keep all, Revert all…, Wrap long lines, Trim shared indentation, Fold
  kept hunks, Expand all, Go to the file list, Review mode, Keyboard shortcuts. A file's
  menu: Open in the editor (Settings › Advanced › Review › Open files with), Copy path,
  Mention in the message, Keep file, and All lines, Only added lines or Only removed
  lines. A hunk's: Copy, Comment on this hunk, Mention in the message.
- **Review mode** (E) gives the review the whole chat area; **Chat** goes back.
- **What commands changed** is listed too ([files.md](files.md#what-commands-change)): a
  file's row adds "by a command", "by 3 commands" or "2 edits · 1 command". A file a
  command changed while it was too large to keep says "Changed by a command; too large to
  keep (14 MB), so it cannot be reverted."

Keys, with focus in the tab:

| Key | Does |
|---|---|
| N, P | next, previous hunk |
| Shift+N, Shift+P, or `]`, `[` | next, previous file |
| ↓, ↑; Shift+↓, Shift+↑ | move by line; extend the selection |
| A; Shift+A | keep the hunk; keep the file |
| X | revert the hunk |
| C | comment |
| O | open in the editor |
| W | wrap long lines |
| F | go to the file list |
| E | review mode |
| ? | the list of these keys |
| Ctrl+Enter (⌘↩) | send the comments |
| Esc | closes the comment, then clears the selection, then leaves review mode |

**Plan** shows the session's step list ("3/5" in its tab), each step with its time; a
click shows the step in the transcript. A step's menu: Edit, Skip ("Mark it done without
doing it"), Move up, Move down, Remove. **Add a step…** and **Ask LOW to revise the
plan…** are below the list, and in Plan mode the two Approve buttons. Until then: "No plan
yet. When LOW makes a to-do list for a task, it appears here."

**Context** shows what fills the context: the total and the meter ("Warns at 70 % ·
compacts at 90 %"), each category, how much the provider's cache holds, the files in
context, the pins (each with **Unpin**), **Compact…**, and a menu with Clear…, Reload
memory files and Full report ([context.md](context.md)).

**Model** shows the session's model: for a local one its state, port, context, memory and
speeds, **Open the model manager**, **Stop model** and its server log (**Open the log
file**); for a cloud one where its key comes from and who pays. "This session" has **Copy
session id**, **Copy resume command** and **Open in Usage**.

**Agents** is described under [Sub-agents](#sub-agents).

### The terminal view

The terminal view is LOW's terminal interface ([tui.md](tui.md)), the same program
`low` runs, drawn in the chat area of the window for the session on screen. The sidebar,
header and inspector stay. Switch with F2, the header's **Rich · Terminal**, `/tui` in the
message box, or "Rich or terminal view" in the palette; switch back with F2, **Switch to
the rich view** in its right-click menu, or `/gui` or `/quit` inside it. The session stays
open either way, and an unsent message moves with you. Settings › General › Default view
opens new sessions in it.

The app keeps the keys of its own shortcuts (the global ones in the
[table](#keyboard-shortcuts)), and on a Mac every ⌘ key; every other key goes to the
terminal program, Esc and Ctrl+G (its Agents screen) included. Ctrl+C copies a selection,
else goes to the program. The right-click menu has Copy, Paste, Select all and Switch to
the rich view. Files dropped on it are mentioned as `@path`. Below 20 columns by 5 rows it
says "Make the window larger for the terminal view".

Screen readers get the terminal view as one block of text; the rich view is the
accessible one.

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

### A sub-agent's conversation

A click on a sub-agent's line in the chat, **Open transcript**, `T` or a double-click in the
Agents tab opens that sub-agent's whole conversation in a sheet over the window: its
messages, reasoning, tool calls and their results, drawn as a chat. While it runs, it
streams live and follows its end as the chat does; once it ended it is read from its log.
The sheet's head names the task, its status ("Running", "Done", "Stopped · step limit of
25"…), which of the turn's sub-agents it is ("2 of 4", with `[` and `]` for the others),
its model, time, steps and tokens; its foot has **Stop** while it runs, **Show in chat** and
**Open log**. It is read-only: when the sub-agent asks for approval, a strip says so with
**Review in chat**, where the request is answered. Esc, a click outside it or the close
button closes it, and so does switching to another chat. The line's chevron still opens the
sub-agent's report in place, and its menu has "Show report" and "Open transcript".

### The Agents tab

The inspector's fifth tab, after Model, in a session that has had a sub-agent or a
background command. A dot follows its label while one is live. **Show agents** opens it: Ctrl+Shift+G (⇧⌘G on a
Mac; `view.agents` in `[keys]`), "Show agents" in the palette, or `/agents`; again, it
closes the inspector.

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
- **The foot**: **Open transcript**, which opens the sub-agent's conversation (below; `T`
  or a double-click on its row does too), **Stop this sub-agent** while it is live (no
  confirmation; the turn goes on), **Show in chat**, which scrolls the transcript to its
  row, and **Open log**, which
  opens its log file; that button's menu has "Reveal in Finder" ("Show in File Explorer"
  on Windows, "Show in file manager" on Linux) and "Copy path".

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

Only what runs moves: a running sub-agent's mark turns, and nothing here draws while no
sub-agent is live.

## Background commands

A command the model starts in the background, or one you move there, keeps running after
its call ([agents.md](agents.md#background-commands)). Both apps show them in the same
words:

- **The Agents tab** opens with a section, "Background commands · 2 running", above the
  turns. Each row is the command's label, or the command, with "running · 3:12 · 42 lines",
  "exited 0 · 1:12", "exit code 1 · 0:07", "stopped" or "stopped when the session closed",
  and its id. The selected command's detail shows the whole command, its status and, after
  **Show output**, its last lines. Its foot: **Stop** while it runs (no confirmation),
  **Show output**, **Show in chat** (the `bash` call that started it), **Copy command** and
  **Open log**, whose menu has "Reveal in Finder" ("Show in File Explorer" on Windows,
  "Show in file manager" on Linux) and "Copy path". **Stop all** is on the section when two
  or more run. With a command selected, `S` stops it, `O` shows its output, `C` shows it in
  the chat and `L` opens its log; in the LOW app `Y` copies the command. `S` on the
  section's row stops them all.
- **The transcript.** The `bash` call that started one says "started · b1", and its card
  "Started in the background · b1" with **Show output**, which opens the Agents tab on it.
- **Keep running in the background.** A `bash` call that runs in the foreground offers
  this button: the call returns with what it printed so far, and the command goes on in the
  section. Nothing moves there by itself.
- **The status line** and the session's second line in the sidebar say "1 background
  command running" while one runs (in the LOW app and the Mac app). Closing the window
  while commands run asks first: **Close and stop** stops them.

A rewind to a message stops the commands started after it, and closing the session or
quitting stops them all, with one notice: "Stopped 2 background commands."

## Sessions

- **New session** (Ctrl+N) starts a draft in the project of the session on screen, else
  the most recently used one; Ctrl+Shift+N opens the palette on your projects to choose
  one. A draft is saved only once you send its first message ([above](#the-new-session-view)).
- **Rename**: the sidebar's or header's Rename, the palette's "Rename the session", or a
  double click on the title.
- **Fork** copies the whole session, opens the copy and lists it first in its project.
  **Fork from here**, on a message or an answer, copies it up to that point. `/fork` does
  the first.
- **Archive** stops the session and hides it from the sidebar, with "Session archived"
  and **Undo**. A working session asks first. **Show archived** in the sidebar's filter
  lists archived sessions again, each with **Unarchive**. LOW does not delete sessions;
  [files.md](files.md#what-is-safe-to-delete) says how to remove one by hand.
- **Rewind** (`/rewind`, or Rewind to here… on your message) goes back to a message:
  "Conversation and files", "Conversation only" or "Files only". It also undoes what the
  agent's commands changed, and the dialog says what else it does or cannot do: "Also
  undoes what 2 commands changed (5 files).", "Stops 1 background command started after
  this message.", "Cannot be put back: data.bin (too large to keep, 14 MB).", "Not undone:
  build output and other ignored files.", and when a command made a commit or changed the
  branch, that a rewind does not change git history ([files.md](files.md#what-commands-change)).
- **Copy resume command** copies `low --resume <id>`, which continues the session in a
  terminal.
- A session open in another program says "This session is open elsewhere. It is in use by
  low in a terminal (process 4242)." with **Try again**.

Settings › General › When LOW starts: **Reopen the last sessions** or **Start with a new
session**.

## The model manager

**Local models** in the sidebar's footer, or Ctrl+Shift+M, opens the model manager
([local-models.md](local-models.md)). Its head says what this computer has ("This
computer …", **Check again**); without llama.cpp it says so, with **How to install**,
**Locate…** and **Check again**. Three views:

- **Library**: your models as cards, with Run, Stop, Cancel or Try again, and a menu with
  Benchmark ("Measure how fast it reads and writes on this computer"), Make default,
  Details and Remove…. Also an **Add a model** tile, where the files are kept, and your
  cloud providers. With none: **Browse the catalog** or **Add a .gguf file…**. Details
  shows the memory a model takes, its context size and KV type, its speeds, the sessions
  using it and its server log.
- **Discover**: the catalog, with "Search, or paste a Hugging Face address" and filters
  ("Fits this computer", "Small", "Coding", "Vision"). **Add from Hugging Face…** looks up
  a repository and offers its files with how each would fit; **Download 2.4 GB** starts it.
- **Activity**: downloads and other jobs, with Pause, Resume, Cancel, Retry, Remove and
  **Clear finished**; a finished download offers **Start a session**.

Remove… asks first: "The 2.4 GB file is deleted from this computer." Esc leaves the page.

## Usage

**Usage** in the sidebar's footer, the palette, or `/usage` opens the usage history
([usage.md](usage.md)):

- The head: the range (Today, 7 days, 30 days, Year, All) and **Export…** (the rows or
  every request, as CSV or JSON).
- Tiles: Spend, Tokens, Cache, Speed and Work. The selected tile picks the chart's figure.
  "Not in the total" lists local models, the ChatGPT plan (with **See your limits**) and
  requests with no price (with **Add a price…**).
- The chart: by day, or by hour for Today, with **Stack by** None, Model, Project or Kind.
  The legend filters; a click on a bar or a drag across bars narrows the range.
- "Where it went", "When you work" (for Year and All) and "Cache health" (with **What is
  this?**).
- A table grouped by Model, Project, Provider, Day or Session, sortable. A session's row
  opens its requests, with **Open session** and **Copy resume command**; **‹ Usage** goes
  back.
- The foot: **Prices…** (the price table, and "Check for latest prices") and **Open
  folder**.

With no history yet: "No usage yet. The tokens and cost of every request appear here."
Esc first undoes a narrowing, then leaves the page.

## Settings

Settings (Ctrl+,) opens in the window; **Back to sessions** or Esc returns. **Search
settings** finds a row on any page. Every change is written at once to `config.toml`, in
place, keeping your comments ([config.md](config.md)); a change that cannot be written
says why and the control goes back.

| Page | Rows |
|---|---|
| **General** | **Start**: Default view (Rich, Terminal), When LOW starts, Let cloud models search the web ([web-search.md](web-search.md)), Send with (Enter, Mod+Enter). **Notifications**: when a session finishes, needs approval or asks, fails, or a download finishes; Only when LOW is in the background; Play a sound. **Attached files**: Image detail (Automatic, Standard), PDFs (Automatic, Always the original, Always as text), Remove location and camera details from images, Largest file, Remove unused files after, Storage (**Clean up…**). **Usage history**: Keep the usage history. **The low command**: where `low` is installed, and Check for updates (**Check now**, then **Update**). **Skills**: each skill LOW found, with a switch ([skills.md](skills.md)) |
| **Appearance** | Theme (a card per theme, and **Open the themes folder**; [themes.md](themes.md)), Follow the system's light or dark setting, Light theme, Dark theme, Density (Comfortable, Compact), Text size (85 % to 150 %), Wide transcript, Show reasoning, What reasoning shows (Progress notes, Summaries, Nothing), Tool steps (Steps, Each on its own row, Open), Wrap code, Reduce motion, Motion (Automatic, Full, Balanced, Reduced), Launch animation (Every launch, Once, Never), Low-memory mode (Automatic, On, Off) |
| **Providers** | "Use your ChatGPT plan" with **Continue with ChatGPT** and the signed-in accounts; a card per provider with its state ("Connected · tested today, 420 ms") and Test, Replace key, Models, Usage this month and Remove…; **Add a provider** (ChatGPT plan, Anthropic key, OpenAI key, OpenRouter, Venice, A server I run); **Defaults**: Default model, Default effort; **Where keys are kept**: Keep keys and sign-ins in (the keychain or a file; [providers.md](providers.md#how-keys-are-stored)); **Open config.toml** |
| **Local models** | llama-server program (**Locate…**), Keep models loaded (Until LOW quits, Always), Port (Automatic, Fixed), Memory kept free for the system, Models folder, Hugging Face token, Stop an idle model after |
| **Permissions** | Default mode (Plan, Ask, Accept edits, Allow everything; Auto when the sandbox allows it); **Sandbox**: Run commands in the OS sandbox, Network for sandboxed commands (Off, On, Allowlist; Allowlist only where the sandbox can hold commands to LOW's proxy), Sites commands may reach (a switch per set: Rust, npm, Python, Go, Maven, RubyGems, NuGet, GitHub), Other domains, Sandbox status with the allowlist and the Attached-file readers (**Check again**, **Details**; [sandbox.md](sandbox.md)); **Rules**: Allow, Ask first, Deny ([permissions.md](permissions.md#rules)); Folders LOW may also write to (**Add a folder…**); Always protected; **Allow everything**: where you confirmed it, with **Forget confirmations** |
| **MCP servers** | A card per server: where it comes from, how it runs, its state, Enabled, its tools, **Refresh tools**, **Set key…** or **Remove key**, **Show log**; **Limits**: Most tools offered to cloud models, Most tokens for their descriptions (cloud), Most tools offered to local models, Most tokens for their descriptions (local), Stop an idle server after ([mcp.md](mcp.md)) |
| **Keybindings** | Every shortcut by group (General, Session, Composer, Approvals), with **Search shortcuts**. Click a shortcut and press the new keys; a key another action has says "Used by …" with **Replace**; each changed row can be reset, and **Reset all…** resets them all ([keys.md](keys.md)) |
| **Context** | Compact automatically, Warn at, Compact at (local, cloud), Longest tool result (local, cloud), Largest window for cloud models, Memory files, Memory budget (local, cloud); **Prompt cache**: Keep the instructions cached for, Keep the conversation cached for ([caching.md](caching.md)); Remind the model to say what it is doing; Most steps for one message |
| **Projects** | Each project with its folder, **Trusted** and **Pinned** ([trust.md](trust.md)), and a menu with Show in the file manager and Remove from LOW; **Locate…** for a folder that moved; **Add a project…** |
| **Advanced** | Renderer (Automatic, OpenGL, wgpu; after a restart); Files (config.toml, the themes folder, sessions and logs, each with **Open**; `credentials.toml` is named, never opened); Engine; Fall back to another Claude model after a refusal; Diagnostics (**Copy diagnostics**, what `low doctor` prints, without keys); Setup (**Run setup again**); **Sub-agents**: Let the model start sub-agents, Also for local models, Run at once, On this computer (how many at once on the local model loaded now), Most steps, Time limit, Most input tokens, Most input tokens per turn, Time limit per turn, Most cost per turn, Tools ([agents.md](agents.md#config)); **Commands**: A command's time limit, The longest a command may ask for, Background commands at once, and on Windows Shell on Windows (Automatic, Git Bash, PowerShell 7, Windows PowerShell 5.1, cmd) and Where the shell is ([config.md](config.md#shell)); **Rewind**: Rewind covers commands, with the bounds in effect ([config.md](config.md#rewind)); **Review**: Open files with (the command that opens a file at a line, such as `code -g {path}:{line}`) |
| **About** | The version, **Check for updates** (then **Update** and **What's new**), the licence (MIT or Apache-2.0), links to the documentation, the source and the issue tracker (not active yet), the privacy line ("No telemetry. Requests go only to the providers you set up, and to Hugging Face when you download a model."), and the licences of bundled components |

In `low-app` the engine runs inside the app, so Advanced › Engine's **Restart the engine**
is disabled ("The engine runs inside LOW; it restarts with LOW.").

### Low-memory mode

On a computer with 8 GB of memory or less, Settings › Appearance › Low-memory mode
(Automatic) turns on, and LOW says so once. It leaves room for a local model: no launch
animation, shorter transcript windows (100 entries), slower spinners and streaming, no
shadows, less motion, no syntax highlighting, no thumbnails, and sessions in the
background stop after 3 idle minutes instead of 10. Turn it On or Off yourself in the same
row.

## The command palette and the switcher

**The command palette** (Ctrl+K or Ctrl+Shift+P) finds sessions, actions, commands,
projects and settings: "Search sessions, actions and settings". With nothing typed it
shows Recent and Suggested. `>` lists actions only, `/` commands only. ↑ ↓ Page Up Page
Down move, Enter runs, Esc closes, and Backspace in an empty field goes back a step. Its
actions include every shortcut in the table below and Change model, Set effort, Set mode,
Switch theme (which previews as you move), Toggle compact density, Text size, Add a
project…, Compact the conversation, Clear the conversation, Rewind the last turn…, Copy
the resume command, Rename the session, Archive the session, Check for updates and Fork
this session.

**The switcher** (Ctrl+Tab, on every system) shows your 9 most recent sessions while you
hold Ctrl: Tab and Shift+Tab move, releasing Ctrl opens one, Esc closes it. A quick
Ctrl+Tab goes straight back to the previous session.

## Notifications

When a session that is not on screen finishes, needs approval, asks a question or fails
(Settings › General › Notifications), `low-app` shows a toast with **Show** while it is in
front, and asks the taskbar or the Dock for attention while it is behind other windows;
the window's title then counts the sessions that need you. It does not post system
notifications yet; `LOW.app` does ([mac-app.md](mac-app.md#notifications)).

Toasts sit at the bottom right, at most three, for 5 seconds (longer while you point at
one); errors stay until you close them. Esc closes the newest.

## Very broad folders and scratch folders

The new-session view says where the chat works, "Working in ~/code/api-server", and the
project's name in the header shows its folder when you point at it.

A very broad folder (your home folder, `/`, a drive's root, `/Users`, `/home`, `/root`,
`C:\Users`, and your home folder's own Desktop, Documents and Downloads) is never worked in
without asking ([trust.md](trust.md#very-broad-folders)):

- **New session**, when the project it would use is one, starts in a new scratch folder
  instead, listed under "No project". The new-session view says where, with **Choose a
  folder…** under it to pick one of yours; that adds the folder and starts the session
  there.
- **Naming such a project** (New session here, its **+**, a project in the palette,
  `low-app ~`, `low app ~`, a `low://` link) or **adding one** (Add a project…) asks
  first: "This is your home folder." (or "This is a very broad folder.") "LOW can read
  everything in it.", with **Cancel**, **Work here** and **Use a scratch folder** (the
  default). Work here is remembered, for the apps and the terminal, in `acks.toml`.

Scratch folders are made in the data folder, `scratch/20261130-1015`, and trusted. Each
shows as "No project" in the sidebar. `low-app` never opens the folder it was started in
as a project: give it a folder (`low-app ~/code/api`) to do that.

## Keyboard shortcuts

Mod is Ctrl on Windows and Linux and ⌘ on a Mac. In `low-app` on a Mac, the keys show as
words ("Shift+Cmd+G").

**General**, from anywhere in the window:

| Action | Windows, Linux | macOS |
|---|---|---|
| Command palette | Ctrl+K, Ctrl+Shift+P | ⌘K, ⇧⌘P |
| New session | Ctrl+N | ⌘N |
| New session in a chosen project | Ctrl+Shift+N | ⇧⌘N |
| Rich or terminal view | F2 | F2 |
| Show or hide the sidebar | Ctrl+B | ⌘B |
| Show or hide the inspector | Ctrl+Shift+B | ⌥⌘B |
| Open the Review tab | Ctrl+Shift+D | ⇧⌘D |
| Show agents | Ctrl+Shift+G | ⇧⌘G |
| Most recent sessions | Ctrl+Tab, Ctrl+Shift+Tab | ⌃Tab, ⌃⇧Tab |
| Session 1 to 9 in the sidebar | Ctrl+1 to Ctrl+9 | ⌘1 to ⌘9 |
| Session above, below | Ctrl+Page Up, Ctrl+Page Down | ⇧⌘[, ⇧⌘] |
| Next session that needs you | Ctrl+Shift+A | ⇧⌘A |
| Search sessions | Ctrl+Shift+F | ⇧⌘F |
| Model manager | Ctrl+Shift+M | ⇧⌘M |
| Settings | Ctrl+, | ⌘, |
| List of shortcuts (Settings › Keybindings) | Ctrl+/ | ⌘/ |
| Next pane, previous pane | F6, Shift+F6 | F6, ⇧F6 |

**Session**, in the rich view:

| Action | Windows, Linux | macOS |
|---|---|---|
| Go to the message box | Ctrl+L | ⌘L |
| Stop the turn | Esc | Esc |
| Next permission mode | Shift+Tab | ⇧Tab |
| Show or hide reasoning | Ctrl+T | ⌃T |
| Open or close the last tool | Ctrl+O | ⌃O |
| Jump to latest | End, Ctrl+End | End, ⌘↓ |
| Previous, next message of yours | Alt+↑, Alt+↓ | ⌥↑, ⌥↓ |
| Copy the last reply | Ctrl+Shift+C | ⇧⌘C |
| Attach files | Ctrl+Shift+I | ⇧⌘I |

**Approvals**, while a card waits:

| Action | Windows, Linux | macOS |
|---|---|---|
| Allow once | Ctrl+Enter | ⌘↩ |
| Allow for this session | Ctrl+Shift+Enter | ⇧⌘↩ |
| Deny | Ctrl+Shift+Backspace | ⇧⌘⌫ |

The message box, the approval card, the Review tab, the Agents tree, the tray of attached
files and the sidebar have keys of their own, given in their sections above. Usage, text
size and Quit have no key in `low-app`: use the sidebar, Settings › Appearance › Text
size, or the palette.

Settings › Keybindings (`[keys]` in `config.toml`, [keys.md](keys.md)) rebinds the
palette, the switcher, Show agents, Next and Previous pane, and the session keys for
reasoning, the last tool, your messages, copying the reply and attaching files. In the
rich view of `low-app` the other keys in these tables keep their defaults for now; the
terminal view follows `[keys]` for all of them.

## Checking for updates and updating

LOW never checks or updates on its own. **Check now** beside "Check for updates" in
Settings › General, **Check for updates** in Settings › About, or "Check for updates" in
the palette asks the releases page once and says "LOW 0.3.0 is available." and "LOW
restarts when the update is ready.", "LOW 0.2.1 is the latest version." or "Could not
check: …". **What's new** opens the release page.

**Update** downloads the new version and checks it against the release's `SHA256SUMS`
("Downloading LOW 0.3.0…", with **Cancel**; "Checking the download…"; "Getting LOW 0.3.0
ready…"). Then "LOW 0.3.0 is ready. Restart LOW to finish.": when no session is working
and no message is half-typed, LOW restarts by itself; otherwise click **Restart now**, or
quit, which installs it too. After the restart a toast says "Updated to LOW 0.3.0." A
failure says "Could not update: …" with **Try again**.

The Windows installer's folder, the `.zip` and `.tar.gz` archives and AppImages update
this way. For LOW's `.deb`, Update downloads and checks the package, then shows the
`sudo apt install` to run, with **Copy**. Homebrew, `cargo install` and builds from source
show the command to run instead of Update ([updates.md](updates.md#each-kind-of-installation)).

## `low app`

`low app` opens the app from a terminal:

```sh
low app                  # the app that runs comes to the front, or one starts
low app ~/code/project   # on that folder
low app --resume ID      # a saved session (see `low sessions`)
low app --dry-run        # print what it would do, and do nothing
```

It asks the app that runs to open the folder or session (with neither, to come to the
front); if none runs, it opens the `LOW.app` that holds this `low`, else starts `low-app`
from beside `low`, then from your `PATH`, and returns at once. `low gui` is the same
command. Only one app runs per user: a second `low-app` hands its request to the first
and exits.

In the terminal interface, `/app` (or `/gui`) moves the session you are in to the app: the
terminal saves and unlocks it, the app resumes it, and a local model's server the terminal
started is handed over, so the model does not read the conversation again.

With `[ui] frontend = "gui"` in `config.toml`, plain `low` opens the app instead of the
terminal interface ([config.md](config.md)).

`low-app` itself takes `[FOLDER | low://LINK]`, `-m MODEL`, `-r ID`, `--self-test`,
`--version` and a few more ([cli.md](cli.md#low-app)). `LOW_RENDERER=glow` or `wgpu`
chooses how it draws, over Settings › Advanced › Renderer: by default Metal (wgpu) on
macOS and OpenGL elsewhere. `low-app` writes no log file of its own; the servers it starts
log to the state folder's `logs/`.

## Where files live

LOW keeps four folders, the same for the apps and the terminal. `LOW_HOME` moves all four
under one folder (`config`, `data`, `state` and `cache` in it).

| Folder | macOS and Linux | Windows |
|---|---|---|
| config | `~/.config/low` (`$XDG_CONFIG_HOME/low`) | `%APPDATA%\low` |
| data | `~/.local/share/low` (`$XDG_DATA_HOME/low`) | `%LOCALAPPDATA%\low\data` |
| state | `~/.local/state/low` (`$XDG_STATE_HOME/low`) | `%LOCALAPPDATA%\low\state` |
| cache | `~/.cache/low` (`$XDG_CACHE_HOME/low`) | `%LOCALAPPDATA%\low\cache` |

macOS uses the same paths as Linux on purpose: one layout to document. The files the app
itself keeps:

| File | What |
|---|---|
| config `config.toml` | your settings; Settings edits it in place and keeps your comments |
| state `projects.toml`, `trust.toml`, `acks.toml` | the projects in the sidebar, which folders you trust, and your confirmations (Allow everything, Work here) |
| state `sessions/` | each session's log; `sessions/index.json` lists them |
| state `app.toml` | `low-app`'s window size, panes and their widths, the inspector's tab, open and collapsed projects, recent sessions, each session's view, and the Review tab's choices |
| state `ui.toml` | theme, reasoning display and whether the launch animation was seen, shared by the apps and the terminal |
| state `files/` | attached files, one copy each ([attachments.md](attachments.md#where-files-are-kept)) |
| state `app.sock` | where a running app listens for `low app` (Windows: the named pipe `\\.\pipe\low-app-<user>`) |
| data `models/`, `scratch/` | downloaded models, and scratch folders |

[files.md](files.md) lists every file, what is safe to delete, how to back up and how to
remove everything. Keys are looked up in the provider's environment variable, then in the
OS keychain (service `low`), then in `credentials.toml`; they never go into `config.toml`
or a log.

## Packaging, for maintainers

`cargo xtask help` lists the build tasks. Besides the Mac app (`bundle-mac`, `dmg`,
`notarize`; see [mac-app.md](mac-app.md#building-lowapp)):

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
that fails to make an installer never stops the release. The macOS archives are built with
`MACOSX_DEPLOYMENT_TARGET=11.0`, and the Linux ones on Ubuntu 22.04 to keep the glibc
requirement low. `scripts/smoke-app.sh` checks built programs: `low-app --version`, `low
app --dry-run`, and `low-app --self-test` (under `xvfb-run` on Linux without a display;
on a screen only with `LOW_UI_TESTS=1` or where `CI` is set, as the window would show).
[app-perf.md](app-perf.md) describes the self-test.

On Windows with the MSVC toolchain, `crates/low-app/build.rs` gives `low-app.exe` its
version information (the numbers from the package version, ProductName "LOW",
OriginalFilename `low-app.exe`) and its icon, the `.ico` named by `LOW_APP_ICO`. It writes
a resource file itself (`crates/low-app/build/winres.rs`) that the linker takes as an
input, so no resource compiler is needed. Without `LOW_APP_ICO` only the version goes in,
and a problem making the file is a build warning, never a failed build. The release
workflow sets `LOW_APP_ICO` to the `low.ico` that `cargo xtask icon` makes. Elsewhere the
build script does nothing.
