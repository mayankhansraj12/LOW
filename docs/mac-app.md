# The Mac app

`LOW.app` is the native app for macOS 14 and later: a SwiftUI program (`apps/macos`)
with the `low` command inside it as a helper. The app starts the helper as
`low host --stdio` and talks to it as [bridge-protocol.md](bridge-protocol.md) describes;
the helper runs the sessions and the models, the app draws them. It follows the same
design as `low-app`, the egui desktop app for Windows, Linux and older macOS
([app.md](app.md)), and shares its projects, sessions, settings, keys and models: you can
close one, open the other, and use `low` in a terminal in between.

This page is the user's guide to `LOW.app`, then the contributor's: building, signing,
notarizing and testing it. Where the two apps behave the same, it points to
[app.md](app.md) for the details.

## System requirements

- macOS 14 Sonoma or later.
- A Mac with Apple silicon or an Intel processor: the app is universal.
- For local models, llama.cpp's `llama-server` (`brew install llama.cpp`,
  [local-models.md](local-models.md)). Cloud models need only a key or a sign-in
  ([providers.md](providers.md)).

On macOS 11 to 13, use `low-app` ([app.md](app.md#installing)).

## Installing

1. Download `LOW-<tag>-macos-universal.dmg` from the release, and check it against the
   release's `SHA256SUMS` if you like: `shasum -a 256 -c SHA256SUMS --ignore-missing`.
2. Open the disk image and drag **LOW** onto **Applications**.
3. Eject the disk image and open LOW from Applications or Launchpad.

The first time, LOW opens on onboarding ([app.md](app.md#first-run)): what LOW sends
where, where your models run, and the folder of your first project. macOS may ask whether
LOW may read your Desktop, Documents or Downloads folder, or a removable or network
volume, when you open a project there: "LOW reads and edits the files of projects you
open …, and runs commands in them when you allow it." Allow it, or keep your projects
elsewhere.

The `low` inside the app is at `/Applications/LOW.app/Contents/Helpers/low`. `low app`
run from it, or from a link to it, opens `LOW.app` even when it is not running; a `low`
installed with the install script ([install.md](install.md)) reaches `LOW.app` only while
it runs.

### Signed, unsigned, and what users see

A release built with the project's Developer ID is signed and notarized, and opens like
any other app. A build without them is signed ad hoc: it runs on the Mac that built it,
and macOS blocks it anywhere else once it was downloaded. The first time, macOS says Apple
could not verify that LOW is free of malware. On macOS 15 and later the Control-click,
Open way around this is gone. Instead:

1. Open LOW once and click Done in the warning.
2. Open System Settings › Privacy & Security, scroll to Security, and click Open Anyway
   next to the line about LOW. Confirm with your password.
3. Open LOW again and click Open Anyway.

From a terminal, `xattr -dr com.apple.quarantine /Applications/LOW.app` does the same. An
ad-hoc signature also changes with every build, so macOS may ask again for keychain
access after an update, and a privacy prompt for Desktop, Documents or Downloads may name
the helper rather than LOW. [troubleshooting.md](troubleshooting.md) has more.

## Uninstalling

1. Quit LOW (⌘Q). It asks first if sessions are still working.
2. Drag LOW from Applications to the Bin.

Your settings, sessions, keys and models stay in LOW's four folders, which the terminal
and `low-app` share. The app also keeps a few things in its own preferences,
`~/Library/Preferences/io.github.mayankhansraj12.low.plist`: the window's layout, recent
models and sessions, the last 50 messages you sent in each project folder (for ↑ in the
message box), and the name or email of each ChatGPT account it has welcomed. To remove
them too, quit LOW and run `defaults delete io.github.mayankhansraj12.low`;
[files.md](files.md#removing-everything) removes the rest, keys in the keychain included.

## The window

One window, at least 640 by 400 points: the sidebar, the session, and the inspector.
Window tabs are off, and the window remembers its size and layout.

- **The sidebar** is [app.md's](app.md#the-sidebar): the LOW mark as a status light,
  **New session** (⌘N; ⇧⌘N lists your projects to choose one, then "Add a project…"),
  **Search sessions** (⇧⌘F) with **Filter sessions** (Group by project, Most recent
  first, Show archived), the projects with their sessions, "No project" for scratch
  folders, and the footer: the local model's row, downloads, then **Models**, **Usage**
  (⇧⌘U) and **Settings** (⌘,). Folders dropped on the sidebar are added as projects.
  ↑ ↓ move, Delete archives the session, and a right click opens the same menus as in
  `low-app` (a session: Open, Rename, Fork, Copy resume command, Archive or Unarchive).
- **The toolbar** has **Sidebar** (⌘B), the project (a menu: New session here, Show in
  the file manager, Copy path; pointing at it shows its folder), the session's title
  (double-click, or Enter, to rename it in place), then **Allow everything** while the
  session is in that mode, the sub-agents chip, the **View** switch (Rich, Terminal; F2),
  **Review 4** once files changed (⇧⌘D), **Inspector** (⌥⌘B) and **More actions** (Rename,
  Copy resume command, Archive). On the Usage and Models pages it shows that page's
  controls instead.
- **The session** is [app.md's](app.md#the-new-session-view): the new-session view (a
  new session is a draft until its first message), the transcript with its steps,
  reasoning, live web-search rows and Sources, the **Jump to latest** pill and the
  following rules, approval, plan and question cards, queued messages, the plan strip,
  the message box and the status line with its context meter.
- **The inspector** has the same five tabs, Review, Plan, Context, Model and Agents
  ([app.md](app.md#the-inspector)). The Mac app has no drawer: below 1180 points wide only
  one side pane stays docked, so opening one closes the other, and opening the inspector
  widens a small window.

**The message box** works as in [app.md](app.md#the-message-box): **+** (Attach files…
⇧⌘I, Mention a file `@`, Command `/`, Remember a note in LOW.md `#`), the mode, the
session's own sandbox ("sandbox on", "sandbox off", …; pointing at it says what that means
for its commands, [sandbox.md](sandbox.md#what-each-session-says)), the model
(your recent models first, then the rest, with "Filter models" and **Manage models**), the
effort, and Send or Stop. Enter sends, Shift+Enter, ⌥Enter or ⌃J adds a line, ↑ in an
empty box recalls your last messages, Tab accepts a completion, ⇧Tab changes the mode,
and Esc closes a completion or, with an empty box, stops the turn. The slash menu, `@`
mentions, `#6` handles and `!` commands are the same as in `low-app`
([app.md](app.md#the-slash-menu)).

**Approvals** take Y (allow once), A (for the session), T (the whole tool for the
session), N (deny), `]` and `[` (the next and previous request) and 1 to 9 (a question's
options) with focus on the card, and ⌘↩, ⇧⌘↩ and ⇧⌘⌫ from anywhere unless you are typing.

**The terminal view** (F2, View › Terminal View, the toolbar's switch, `/tui`) draws
LOW's terminal interface in the chat area. The app keeps every ⌘ key, its global
shortcuts (F2, ⌃Tab, F6, ⌘1 to ⌘9 …) and passes every other key to the terminal program,
Esc, ⌃T, ⌃O, ⇧Tab and ⌃G included. Its right-click menu has Copy, Paste, Select all and
Switch to the rich view. Files dropped on it are mentioned as `@path`.

**If the engine stops.** The helper restarts at once, up to three times a minute, with
"LOW's engine stopped. Restarting (attempt 1 of 3)." If it keeps stopping: "The engine
keeps stopping. Your sessions are saved. They resume when it runs again.", with **Try
again**, **Copy details** and **Open the logs folder**. Settings › Advanced › **Restart
the engine** restarts it by hand.

## The menu bar

Every global shortcut is a menu item, so it works wherever focus is, the terminal view
included. The shortcuts are the ones Settings › Keybindings holds.

| Menu | Items |
|---|---|
| LOW | About LOW, Settings… (⌘,), the system's Services and Hide items, Quit LOW (⌘Q) |
| File | New Session (⌘N), New Session In… (⇧⌘N), Add Project… |
| Edit | the system's: Undo, Redo, Cut, Copy, Paste, Select All, and the rest |
| View | Sidebar (⌘B), Inspector (⌥⌘B), Review (⇧⌘D), Show agents (⇧⌘G), Reset Pane Widths · Rich View, Terminal View (F2) · Zoom In (⌘=), Zoom Out (⌘-), Actual Size (⌘0), Compact Density · Command Palette (⌘K), Search Sessions (⇧⌘F), Model Manager (⇧⌘M), Usage (⇧⌘U) · Next Pane (F6), Previous Pane (⇧F6) |
| Session | Attach Files… (⇧⌘I) · Stop, Next Mode, Model…, Effort…, Compact…, Rewind Last Turn… · Rename, Fork, Archive · Previous Session (⇧⌘[), Next Session (⇧⌘]), Next Session That Needs You (⇧⌘A), Recent Session (⌃Tab) · Session 1 to Session 9 (⌘1 to ⌘9) |
| Window | the system's |
| Help | Keyboard Shortcuts (⌘/), which opens Settings › Keybindings |

A `·` in the table is a separator in the menu. Sidebar, Inspector, Rich View, Terminal
View and Compact Density show a check mark when on. The Session menu works on the session on screen; Effort… is available only for a model
with a reasoning control. Reset Pane Widths puts the panes back to their default widths,
as a double click on a pane's edge does.

## Keyboard shortcuts

**General**, from anywhere in the window:

| Action | Keys |
|---|---|
| Command palette | ⌘K, ⇧⌘P |
| New session | ⌘N |
| New session in a chosen project | ⇧⌘N |
| Rich or terminal view | F2 |
| Show or hide the sidebar | ⌘B |
| Show or hide the inspector | ⌥⌘B |
| Open the Review tab | ⇧⌘D |
| Show agents | ⇧⌘G |
| Most recent sessions | ⌃Tab, ⌃⇧Tab |
| Session 1 to 9 in the sidebar | ⌘1 to ⌘9 |
| Session above, below | ⇧⌘[, ⇧⌘] |
| Next session that needs you | ⇧⌘A |
| Search sessions | ⇧⌘F |
| Model manager | ⇧⌘M |
| Usage | ⇧⌘U |
| Settings | ⌘, |
| List of shortcuts (Settings › Keybindings) | ⌘/ |
| Next pane, previous pane | F6, ⇧F6 |
| Text size: larger, smaller, reset | ⌘=, ⌘-, ⌘0 |
| Quit | ⌘Q |

**Session**, in the rich view:

| Action | Keys |
|---|---|
| Stop the turn (from an empty message box, or the card) | Esc |
| Next permission mode | ⇧Tab |
| Show or hide reasoning | ⌃T |
| Open or close the last tool | ⌃O |
| Jump to latest | End, ⌘↓ |
| Previous, next message of yours | ⌥↑, ⌥↓ |
| Copy the last reply | ⇧⌘C |
| Attach files | ⇧⌘I |

**Approvals**: Allow once ⌘↩, Allow for this session ⇧⌘↩, Deny ⇧⌘⌫.

The message box, the approval card, the Review tab, the Agents tree, the tray of attached
files, the sidebar, the palette and the switcher have keys of their own; they are the same
as in `low-app` ([app.md](app.md#keyboard-shortcuts)). Inside the transcript (F6 to reach
it), ↑ and ↓ move between entries, Enter or Space opens one, and ⌘C copies a focused
code block.

Settings › Keybindings changes these keys ([keys.md](keys.md)), with these limits in the
Mac app for now: an action keeps only the first chord you give it; an action you set to no
key keeps its default; Esc and ⇧Tab in the message box, ⌘1 to ⌘9, Fork and "Go to the
attached files" cannot be rebound; and "Go to the composer" (⌘L) works only from the
palette.

## The command palette and the switcher

The palette (⌘K or ⇧⌘P): "Search actions, sessions and commands", with Recent and
Suggested before you type, `>` for actions only and `/` for commands only. Besides the
shortcuts above it has Change model, Set effort, Set mode, Switch theme, Toggle compact
density, Text size, Add a project…, Compact the conversation, Clear the conversation,
Rewind the last turn…, Copy the resume command, Rename the session, Archive the session,
Check for updates, Restart the engine, and the pages of Settings. ↑ ↓ Page Up Page Down
move, ↩ runs, Esc closes, ⌫ in an empty field goes back a step.

The switcher (⌃Tab) shows your 9 most recent sessions after Control is held a moment:
Tab and ⇧Tab move, releasing Control opens one. A quick ⌃Tab goes straight back to the
previous session.

## Settings

Settings (⌘,) opens in a window of its own, with **Search settings** and the pages of
[app.md](app.md#settings): General, Appearance, Providers, Local models, Permissions, MCP
servers, Keybindings, Context, Projects, Advanced and About, with the same rows. In the
Mac app:

- There is no Renderer row: the app draws with AppKit and SwiftUI.
- Appearance › Reduce motion follows System Settings › Accessibility › Display, and is
  also on with `reduce_motion = true` under `[app]` in config.toml. With it (or with
  Motion set to Reduced), the working indicator in the chat's status line stands still
  with its light at the hole, and running spinners stand still. Otherwise the spinner of
  what runs turns, in the accent colour: a running tool's row, a running sub-agent's
  line, its row in the sub-agent sheet and in the Agents tab; in low-memory mode they
  turn half as often and the working indicator is a stepped spinner. Spinners in buttons,
  chips and pages that load are still.
- The skills LOW found, each with a switch, are under Context.
- General › Notifications says when macOS has notifications for LOW turned off, with
  **Open System Settings**.
- Advanced › Engine says Running or Stopped, and **Restart the engine** restarts the
  helper.
- General › The low command says where `low` is installed; the app cannot install it yet
  ([install.md](install.md)).
- Advanced › Commands has the command limits; the shell on Windows is not shown, since the
  app runs on macOS only.
- Advanced › Sub-agents › On this computer says how many sub-agents work at once on the
  local model the helper loaded last, as the helper reports it when Settings opens.

## Models, usage and sessions

- **The model manager** (⇧⌘M, or **Models** in the sidebar) has Library, Discover and
  Activity, as in [app.md](app.md#the-model-manager). Esc closes a model's details, then
  leaves the page.
- **Usage** (⇧⌘U) is [app.md's](app.md#usage): the range and **Export…** (CSV or JSON, by
  the name you give the file) in the toolbar, the tiles, the chart with **Stack by**, the
  insights and the table. Esc closes a session's requests, then undoes a narrowing, then
  leaves.
- **Sessions** are drafts until their first message, and can be renamed, forked (Fork,
  or Fork from here on a message), archived (with **Undo**) and rewound, as in
  [app.md](app.md#sessions). Archiving a session that works asks first: "1 session is
  still working. It stops now and can be resumed later."
- **Very broad folders** ask before LOW works in them, and a new session in one starts in
  a scratch folder, as in [app.md](app.md#very-broad-folders-and-scratch-folders).

## Notifications

When a session that is not on screen needs approval, asks a question, fails or finishes,
or a model download ends, LOW posts a notification: "Approval needed", "LOW has a
question", "Session failed", "Finished" (with how long it took), "Model ready" or
"Download failed", with the session's title and project. A click brings LOW to the front
on that session. A newer notification about a session replaces the older one, and looking
at the session takes it back. macOS asks for permission the first time.

With **Only when LOW is in the background** on (the default), LOW in front shows a toast
instead. The Dock icon's badge counts the sessions that need you. Which events notify, and
the sound, are in Settings › General › Notifications.

## Attached files

The app attaches files through its helper, as [app.md](app.md#attached-files) describes:
**Attach files…** (⇧⌘I) opens the file chooser ("Images, PDFs, documents, spreadsheets,
text and code"), files dropped on the chat are attached (folders and the project's text
files become `@` mentions), and ⌘V in the message box pastes whatever the pasteboard
holds: files copied in the Finder, a screenshot or other picture with no text (PNG, JPEG
or TIFF) as "Pasted image", a long text as "Pasted text", or text. Paste is enabled for
each of them, not only for text. Preview opens Quick Look on LOW's copy under the file's
own name; ← and → go through the message's files. A HEIC picture is converted to JPEG with
macOS's own converter before it is read.

The app hands the helper paths, never bytes ([bridge-protocol.md](bridge-protocol.md)),
and the helper copies, reads and plans the files, so the readers run in a child of `low`,
in the OS sandbox ([sandbox.md](sandbox.md#the-reader-child)), never in the app.

## Sub-agents and background commands

The app shows sub-agents as [app.md](app.md#sub-agents) describes: the toolbar's chip,
the status line, the transcript's sub-agent steps, the sidebar's marker, and the
inspector's Agents tab. View › Show agents and ⇧⌘G open the tab; again, they close the
inspector. In the tree `S`, `C` and `L` stop the selected sub-agent, show it in the chat
and open its log; **Open log**'s menu has Open log, Reveal in Finder and Copy path.
A click on a sub-agent's line in the chat, **Open transcript** in the tab, `T` or a
double-click on its row opens the sub-agent's whole conversation in a sheet over the window,
live while it runs ([app.md](app.md#a-sub-agents-conversation)).

Background commands are the Agents tab's first section, "Background commands · 2 running",
as in [app.md](app.md#background-commands), with **Stop**, **Show output**, **Show in
chat**, **Copy command** and **Open log** (with Reveal in Finder and Copy path), and **Stop
all** when two or more run; `S`, `O`, `C`, `Y` (copy the command) and `L` act on the
selected command, and `S` on the section's row stops them all. A running `bash` call's row
offers **Keep running in the background**. The status line and the session's second line in
the sidebar say "1 background command running" while one runs, and quitting, or archiving a
session, while commands run asks first: "Close and stop" stops them.

## Checking for updates and updating

**Check now** beside "Check for updates" in Settings › General, **Check for updates** in
Settings › About, or "Check for updates" in the palette asks the releases page once
([updates.md](updates.md)). It says "LOW 0.3.0 is available." with **Update** and
**What's new** (the release page), "LOW 0.2.1 is the latest version." or "Could not
check: …". LOW › About LOW shows the version too.

**Update** downloads the release's disk image, checks it against `SHA256SUMS`, and checks
that the app in it is LOW, is signed, and is the version the release names. When it is
ready, LOW restarts by itself if no session is working and no message is half-typed;
otherwise **Restart now** does it, and so does quitting. LOW quits, the new LOW.app takes
the old one's place, the `low` inside it included, and opens with "Updated to LOW 0.3.0."

- LOW updates itself where it is, so it needs to be able to write to that folder. In
  `/Applications` an administrator account can; otherwise Settings says why and offers no
  Update button.
- It does not update while it runs from the disk image, or from where macOS runs a
  downloaded app that was never moved (App Translocation): drag LOW to Applications first.
- macOS may ask you to allow LOW under System Settings › Privacy & Security › App
  Management. Turn it on and click Try again.
- A build signed ad hoc may ask again for keychain access after an update
  ([above](#signed-unsigned-and-what-users-see)).

You can still update by hand: download the new disk image and drag the new LOW onto the
old one in Applications.

## `low app` and links

`low app` and `/app` in a terminal reach the app that runs (the helper listens on the
app's socket and passes each request on), or start it ([app.md](app.md#low-app)).
`LOW.app` also opens `low://` links: `low://session/<id>` (with `#6.3` to scroll to a
handle), `low://project/<path>` and `low://open?project=<path>&session=<id>`; any other
link brings LOW to the front.

A link in a message that names a file (a relative path, which is the session's folder's,
an absolute path, a `~/` path or a `file:` URL, with or without spaces) opens the file in
its default application, and a folder in Finder. A text file the session changed opens its
diff in the inspector instead; a binary one, such as a video it made, has no lines to show
and opens as the file. A file no application opens, or a program or script that would
run, is shown selected in Finder; a file that is not there is said in a toast ("Could not
open out/clip.mp4: it is not there"). Web and mail links open in the browser and Mail.

## For contributors

### What you need

- Xcode, not only the Command Line Tools, which cannot build or test the app. The scripts
  use `DEVELOPER_DIR` when it is set, else `/Applications/Xcode.app`; `cargo xtask` then
  falls back to the Xcode that `xcode-select` chose. They never change `xcode-select`.
- The Rust toolchain from `rust-toolchain.toml`. A universal build also needs both
  targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.

### Working on the app

```sh
scripts/swift.sh build
scripts/swift.sh test --no-parallel
scripts/swift.sh format lint --strict -r Sources Tests Package.swift
scripts/swift.sh run LowApp --demo      # the app on a recorded conversation, no Rust
```

`scripts/swift.sh` runs `swift` in `apps/macos` with the full Xcode. The package and its
targets are described in [architecture.md](architecture.md#the-mac-apps-swift-package).
`--no-parallel` is how CI runs the tests: the UI tests drive the main run loop, and in
parallel they wait on each other. A local run shows no window and takes no focus: the UI
tests lay their views out in windows that are never ordered in. `LOW_UI_TESTS=1` orders
them in, as CI does, and runs the tests marked `.shownWindow`.

`--demo` replays `tests/fixtures/bridge/chat_basic.jsonl` through FakeHost (`--fixture
NAME|PATH` picks another, `--pace-ms N` sets the speed, 30 by default). The app finds the
fixtures from the path it was compiled at; `LOW_FIXTURES` points elsewhere. `--screens DIR`
draws every screen of the design review (`mac-workspace-chat`, `mac-review-mode`,
`mac-attach-composer`, `mac-menu-slash`, `mac-agents-tab` and the rest, with `mac-light-`
variants) into `DIR` and exits. `--hero-frames DIR [--light]` draws the frames of the
README's animated picture (the launch, then a message sent and answered on the agents
screen) into `DIR` and exits; `scripts/hero-gif.sh` turns them into
`docs/assets/hero-mac-dark.gif` and `hero-mac-light.gif`. Both draw in windows far off
the screens and never become the active app, so they take no focus. `--help` lists the
options.

To run the integration tests against a real helper:

```sh
cargo build -p low
LOW_HOST_BIN="$PWD/target/debug/low" scripts/swift.sh test --filter Integration
```

The app finds its helper in this order: `LOW_HOST_BIN` (which must be an executable
file), `Contents/Helpers/low` in the bundle, then `low` on your `PATH`.

### The bundle

```text
LOW.app/Contents/Info.plist        from apps/macos/Support/Info.plist.in
LOW.app/Contents/PkgInfo
LOW.app/Contents/MacOS/LOW         the SwiftUI app (SwiftPM product LowApp)
LOW.app/Contents/Helpers/low       the CLI, built without the egui interface
LOW.app/Contents/Resources/AppIcon.icns
```

The helper sits in `Contents/Helpers`, where Apple puts helper tools, rather than next to
the app's executable: `LOW` and `low` are the same name on a case-insensitive disk.
`Info.plist` sets the bundle identifier, the version (the workspace's, for both
`CFBundleShortVersionString` and `CFBundleVersion`), `LSMinimumSystemVersion` 14.0, the
`low` URL scheme, the developer-tools category, and the reasons macOS shows when LOW asks
for the Desktop, Documents, Downloads, removable and network volumes.

### Building LOW.app

```sh
cargo xtask bundle-mac                      # dist/LOW.app for this Mac, signed ad hoc
cargo xtask bundle-mac --release --universal --sign "Developer ID Application: Name (TEAMID)"
```

| Flag | Effect |
|---|---|
| `--release` | Builds `low` with the release profile (LTO, stripped) and strips the app's local symbols. Without it `low` is a debug build, so a quick bundle reuses `cargo build -p low`. The app itself is always a release build. |
| `--universal` | arm64 and x86_64 in one bundle, joined with `lipo`. Without it, this Mac's architecture only. |
| `--sign IDENTITY` | The `codesign` identity. `-`, the default, signs ad hoc. |
| `--bundle-id ID` | `CFBundleIdentifier`. The default is `io.github.mayankhansraj12.low`. |

`LOW_SIGN_IDENTITY` and `LOW_BUNDLE_ID` do the same as the flags; flags win and an empty
variable counts as unset. `cargo xtask help` lists every command.

The bundle identifier must not change from one release to the next: notification
permission, saved window state, preferences and keychain access are tied to it, and a
change resets them. A fork that ships its own build sets its own identifier with
`--bundle-id` or the `LOW_BUNDLE_ID` repository variable.

What `bundle-mac` does, in order:

1. `cargo build -p low` for each architecture.
2. `swift build -c release --product LowApp --triple <arch>-apple-macosx14.0` for each,
   with its own scratch folder in `apps/macos/.build/xtask/`, and the binary's path from
   `--show-bin-path`.
3. Puts the real SDK version back into the app's `LC_BUILD_VERSION` when SwiftPM left a
   lower one. Its default build system links without `SDKROOT`, so the linker records the
   deployment target (14.0) as the SDK, and AppKit and SwiftUI then behave as for an app
   built against the macOS 14 SDK. `vtool -show-build` shows both values.
4. `lipo` for a universal build; `strip -x` the app for a release build.
5. Writes `Info.plist` from the template (bundle id, the workspace version), checks it
   with its own reader and `plutil -lint`, and adds `PkgInfo` and the icon.
6. Clears extended attributes (`xattr -cr`), then signs inside out, without `--deep`: the
   helper (identifier `<bundle id>.helper`), then the bundle, which signs the main
   executable and seals the rest. A named identity adds `--timestamp --options runtime`
   (the hardened runtime), which notarization requires. No entitlements: the app is not
   sandboxed and loads no code but its own.
7. `codesign --verify --deep --strict`.

[app-perf.md](app-perf.md#figures-with-attached-files-30-november-2026) has the sizes of a
release bundle; CI prints the disk image's size.

### The icon

`bundle-mac` writes `Contents/Resources/AppIcon.icns` with the ten sizes `iconutil` writes
(16 to 512 points, at 1x and 2x). The icon is drawn from LOW's mark
(`docs/design/brand/mark.toml`, drawn by `xtask/src/brandicon.rs`): the mark in paper on an
ink tile, averaged down from 1024 px, with the 16 px image drawn at its own size from the
mark's hinted geometry. A 1024 x 1024 PNG at `apps/macos/Support/AppIcon.png` replaces the
drawing. `cargo xtask icon` makes every icon without bundling: the `.icns` (`--out`, default
`dist/AppIcon.icns`) and `dist/icons/` (`--icons DIR`), which holds `low.ico` for Windows
(16 to 256 px) and the Linux sizes as `hicolor/<n>x<n>/apps/low.png` (16 to 512 px); it
also takes `--png` or `LOW_ICON_PNG`.

### Running it

```sh
open dist/LOW.app
dist/LOW.app/Contents/MacOS/LOW --demo     # in a terminal, with its output there
```

### The self-test

`LOW --self-test` opens the window, runs one turn, then watches two idle seconds, the
terminal view and a jump from the top of a long transcript, runs the cases asked for with
`--case` ([app-perf.md](app-perf.md#the-self-test-cases-both-apps)), and prints one line
of JSON. It exits 0 when nothing happened while idle or in the terminal view, the answer
arrived (at least two cells), the jump landed at the end without the pill, every case
passed, and the switches and the history's counts were within their limits; 1 otherwise,
with a `problem` field saying why. Times are held to their limits in a release build only:
a build for debugging, or a bundle whose helper is one (`LOW_SELF_TEST_DEBUG=1`, as CI sets),
reports `"debug":true` and is held to the counts.

```sh
dist/LOW.app/Contents/MacOS/LOW --self-test --demo --case all   # on FakeHost: no Rust, no files
dist/LOW.app/Contents/MacOS/LOW --self-test --case all          # on the bundled host (see below)
dist/LOW.app/Contents/MacOS/LOW --self-test --case switch --case history   # switching, history
```

`--case` takes `workspace`, `terminal`, `models`, `settings`, `usage`, `background`,
`settle`, `review`, `launch`, `attach`, `attach_drop`, `agents`, `switch`, `history` or
`all`. `--demo --case all` leaves out `switch` and `history`, which need the real host's
saved sessions.

- `switch` saves four sessions in the test's project, the biggest shaped like R5K (715
  turns, 5,005 cells), and shows each in turn three times round, as a click in the sidebar
  does; from the second round each is kept (five are kept, parked while another is on
  screen; the case keeps five also where the app would keep one, with 8 GB or less). Then it
  scrolls the long one up by the wheel, leaves it, and shows it again: it must come back
  within 1 point, by the rows laid out both times, else by the scroll view's offset. `LOW_SELF_TEST_SESSIONS` may name
  a folder of session logs to measure too (the five biggest, copied in), and with
  `LOW_SELF_TEST_SWITCH_LOG=1` each switch's numbers go to standard error.
- `history` saves another session of 5,005 cells, shows it at its end, and turns the wheel
  towards the top on every frame until its first cell is at the top: for 15 seconds at
  G2's 3,000 points a second (no frame may show the first cell held while earlier ones
  exist), then 600 points a frame, faster than the pages are fetched ahead for, where the
  top sentinel shows and each wait for a page is measured (G3). The transcript fetches
  earlier pages by itself on the way. The wheel turns on the
  scroll view the transcript's own view found (`TranscriptProbe.scrollView(of:)`), and the
  window is laid out after each turn and before each measurement, so a window that does not
  draw (CI's) scrolls as one that does. Then "Jump to latest", and
  the screen is held still.

CI runs both on its bundle (`cargo xtask bundle-mac --sign -`) after the demo self-test,
with `LOW_SELF_TEST_DEBUG=1` ([app-perf.md](app-perf.md#the-self-test-cases-both-apps)).

The line holds the fields both apps report (`ui`, `ok`, `debug`, `first_frame_ms`,
`memory_mb`, `launch_ms`, `launch_live`, `switch_ms`, `switch_back_ms`, `switch_cold_ms`,
`switch_kept_ms`, the `history_` fields, `cases` and `problem`, described in app-perf.md),
then the Mac app's own:

| Field | Meaning |
|---|---|
| `host` | `fake` (with `--demo`) or `real` |
| `first_frame_ms` | process start to the first main-loop turn after the window's content appeared |
| `memory_mb` | the app's physical footprint with one session open (the same figure as `footprint_mb`) |
| `footprint_mb`, `host_footprint_mb` | physical footprint of the app and of the helper (Activity Monitor's Memory) |
| `idle_updates_2s` | host event batches applied in the two idle seconds after the turn. Must be 0. |
| `idle_events` | the kinds of those batches' events, if any |
| `idle_wakeups_2s` | times the main thread woke up meanwhile (the sleep that ends the window counts once) |
| `idle_input_events_2s` | input received meanwhile (moving the pointer over the window wakes the app) |
| `idle_cpu_ms_2s`, `host_idle_cpu_ms_2s` | CPU time each process used in the idle seconds (`proc_pid_rusage`) |
| `cells` | cells in the session at the end; at least 2 |
| `term_idle_updates_2s` | host event batches applied in two idle seconds with the session in the terminal view. Must be 0. |
| `term_idle_events` | the kinds of those batches' events, if any |
| `jump_distance`, `jump_pill` | "Jump to latest" from the top of 400 rows of mixed height: how far from the end the view landed (at most 1) and whether the pill stayed (it must not) |
| `switch_reparsed` | with `switch`: messages whose markdown a switch back to a kept session cut into segments again. Must be 0. |
| `switch_kept_moved_pt` | with `switch`: how far the long session, left scrolled up, moved when it was shown again: the most any row laid out both times moved in the view, else how far the scroll view's offset moved. At most 1. |
| `switch_kept_at` | with `switch`: where the long session was left and where it came back, in words (the offset and the rows laid out) |
| `switch_not_shown` | with `switch`: the switches no frame showed within the watch (up to 8 seconds), by session and whether it was kept, with why the first was not (its last row not laid out, the view away from the end, or how far from where it was left). The median such a switch belongs to is null |
| `history_frames`, `history_pages` | with `history`: the frames the wheel turned on, and the pages of earlier cells that went in |
| `history_moving_frames`, `history_stalled_frames`, `history_irregular_frames`, `history_held_frames` | with `history`: frames in which the view moved; in which the wheel turned and it did not; in which it moved by other than the step with nothing changed above the row read; in which something above changed and the row stayed put (the step taken back while the place was held). Reported, no limit: they tell the wheel's doing from the transcript's, and none counts as drift |
| `history_pace_frames`, `history_pace_pages` | with `history`: the frames at 3,000 points a second, and the pages that went in meanwhile; `history_gap_frames` counts theirs |
| `history_fast_gap_frames`, `history_sentinels`, `history_sentinel_ms_max` | with `history`, after that, at 600 points a frame: the frames with the top sentinel in view, the runs of them, and the longest run in ms, from its first frame to the first without (G3: at most 250 in a release build) |
| `history_drift_at`, `history_estimate_drift_at` | with `history`: the frame the drift came in, in words: the row, where it was in the view before and after, the view's top, the wheel's step, how far the row moved in the content, and whether a page was going in. The first is for `history_drift_pt` (a page or a piece going in, or its hold running), the second for `history_estimate_drift_pt` (no page going in: the lazy stack's own estimates). The probe's notes at those frames go to standard error |
| `low_memory` | on the real host: whether it runs in low-memory mode (8 GB or less, as CI's runner) |

The host's fields are `null` with `--demo`. Against the real host the test makes its own
`LOW_HOME` in the temporary folder (a config whose default model is the mock, a project
folder, and the mock model's script, passed as `low host --stdio --mock FILE`), keeps
the helper out of the keychain (`LOW_KEYCHAIN=off`), adds the project, opens a new
session, sends one message and waits for the scripted answer. It stops before touching
anything if the helper reports any other `LOW_HOME`, and deletes its folder at the end
(`LOW_SELF_TEST_KEEP=1` keeps it and prints where). This needs `main.swift` to call
`SelfTest.prepareHost()` before starting the helper and to pass the arguments it returns.
The self-test never posts notifications and keeps its preferences in memory.

[app-perf.md](app-perf.md) has the figures, for both apps.

`scripts/smoke-mac.sh` does what CI does: bundles (passing on flags such as `--release`),
checks the plist and the signature, and runs the demo self-test; `--app PATH` and
`--dmg PATH` test something already built, `--host` adds the self-test on the real host.
The self-test opens the app's window, so it runs only with `LOW_UI_TESTS=1` or where `CI`
is set; otherwise the script skips it and says so.
It points `LOW_HOME` at an empty temporary folder for everything it starts.

The self-test's `attach` and `attach_drop` cases hold a tray of three files with a
gallery, and a drag entering and leaving, still. The `agents` case opens the Agents tab on
a finished batch with a sub-agent selected:

```sh
dist/LOW.app/Contents/MacOS/LOW --self-test --demo --case agents
```

### How the app uses the protocol

- The composer checks the command a message starts with against the same rules as the
  terminal and `low-app` (`tests/fixtures/ui/slash.json`), and keeps an unknown command in
  the box rather than sending it to the helper.
- Attached files go to the helper as paths (`attach.stage`), and it answers with what
  each costs (`attach.plan`).
- The helper sends the session's sub-agents in `session.update` (`agents`, the nodes that
  changed, and `agent_steps`); the app computes the tree, the chip, the status line and
  the transcript's steps itself, against the same fixtures as `low-view`
  (`tests/fixtures/ui/agents.json` and `steps.json`). Opening a finished sub-agent whose
  steps are not in memory asks the helper with `session.agent`, which reads its log, so
  the app never parses a sub-agent's log itself
  ([bridge-protocol.md](bridge-protocol.md#910-sub-agents)). "Stop this sub-agent" sends
  the `stop_agent` op, and `/agents` comes back from `session.send` as the `agents`
  action, which opens the tab.
- The keyboard map comes from the helper's `hello` (`keymap`), with your `[keys]` over the
  defaults, and Settings › Keybindings writes it back with `keymap.set`.

### Disk image and notarization

```sh
cargo xtask dmg                       # dist/LOW.dmg: the app and an Applications link
cargo xtask dmg --out dist/LOW-x.dmg --sign "Developer ID Application: Name (TEAMID)"
cargo xtask notarize dist/LOW.dmg --keychain-profile low
```

`dmg` (`--app PATH`, default `dist/LOW.app`) runs `hdiutil create -format UDZO`, verifies
the image, and signs it when given a named identity (`--sign`, or `LOW_SIGN_IDENTITY`).
`notarize` takes a `.dmg`, `.app` or `.zip` (default `dist/LOW.dmg`), submits it with
`xcrun notarytool submit --wait`, prints the service's log if the submission is not
accepted, then staples the ticket (`xcrun stapler staple`) and validates it. It signs in
with one of:

| Credentials | Flags | Variables |
|---|---|---|
| A keychain profile, made once with `xcrun notarytool store-credentials` | `--keychain-profile NAME` | `LOW_NOTARY_PROFILE` |
| An App Store Connect API key (best for CI) | `--key FILE.p8 --key-id ID --issuer UUID` | `LOW_NOTARY_KEY`, `LOW_NOTARY_KEY_ID`, `LOW_NOTARY_ISSUER` |
| An Apple ID with an app-specific password | `--apple-id EMAIL --team-id TEAM --password PW` | `LOW_NOTARY_APPLE_ID`, `LOW_NOTARY_TEAM_ID`, `LOW_NOTARY_PASSWORD` |

Without credentials `notarize` says so and does nothing; half of a set is an error.
Passwords are shown as `***` in the commands it prints. Only an app signed with a
Developer ID and the hardened runtime can be notarized; a Developer ID needs a membership
of the Apple Developer Program.

### CI and releases

- **CI** (`.github/workflows/ci.yml`, job `swift`, on `macos-26` with the runner's default
  Xcode and `LOW_UI_TESTS=1`): `scripts/swift.sh build`, `scripts/swift.sh test
  --no-parallel` and `scripts/swift.sh format lint --strict -r Sources Tests
  Package.swift`; `cargo build -p low`; the Swift integration tests against that `low`
  (`LOW_HOST_BIN="$PWD/target/debug/low" scripts/swift.sh test --filter Integration`);
  `cargo xtask bundle-mac --sign -`; then `plutil -lint` on its `Info.plist`, the demo
  self-test of the bundle, and the `switch` and `history` cases on the bundled host with
  `LOW_SELF_TEST_DEBUG=1` (counts held, times reported), whose JSON goes into the job
  summary. The xtask unit tests run with the rest of the workspace.
- **Release** (`.github/workflows/release.yml`, job `macos-app`, on `macos-26`): both Rust
  targets; then, when the repository has the `MACOS_CERTIFICATE_P12` secret (the
  Developer ID Application certificate as a base64 `.p12`) and
  `MACOS_CERTIFICATE_PASSWORD`, imports it into a temporary keychain and sets
  `LOW_SIGN_IDENTITY`; `bundle-mac --release --universal`; `dmg --out
  dist/LOW-<tag>-macos-universal.dmg`, signed with the same identity; when signing was set
  up, `notarize` with the App Store Connect key in `NOTARY_KEY_P8`, `NOTARY_KEY_ID` and
  `NOTARY_ISSUER` (without them it notarizes nothing); `scripts/smoke-mac.sh --dmg` on the
  image; and the image for the draft release. Without the certificate the app and the
  image are signed ad hoc and not notarized. Job `macos-app-intel` (on `macos-26-intel`)
  runs `scripts/smoke-mac.sh --dmg` on the same image, so the x86_64 half runs too. The
  repository variable `LOW_BUNDLE_ID` sets the bundle identifier. The egui and
  terminal-only archives are built by the other jobs ([app.md](app.md#installing)).
