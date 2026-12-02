# The Mac app

`LOW.app` is the native app for macOS 14 and later: a SwiftUI program (`apps/macos`)
with the `low` command inside it as a helper. The app starts the helper as
`low host --stdio` and talks to it as `docs/bridge-protocol.md` describes; the helper runs
the sessions and the models, the app draws them. On Windows, Linux and older macOS the
egui app, the separate `low-app` program, is the graphical interface. Either way `low app`
and `/app` in a terminal reach the app that runs (the helper listens on the app's socket
and passes each request on as `host.external`), or start it.

```text
LOW.app/Contents/Info.plist        from apps/macos/Support/Info.plist.in
LOW.app/Contents/MacOS/LOW         the SwiftUI app (SwiftPM product LowApp)
LOW.app/Contents/Helpers/low       the CLI, built without the egui interface
LOW.app/Contents/Resources/AppIcon.icns   once apps/macos/Support/AppIcon.png exists
```

The helper sits in `Contents/Helpers`, where Apple puts helper tools, rather than next to
the app's executable: `LOW` and `low` are the same name on a case-insensitive disk.

## What you need

- Xcode, not only the Command Line Tools, which cannot build or test the app. The scripts
  use `/Applications/Xcode.app` unless `DEVELOPER_DIR` points elsewhere; they never
  change `xcode-select`.
- The Rust toolchain from `rust-toolchain.toml`. A universal build also needs both
  targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.

## Working on the app

```sh
scripts/swift.sh build
scripts/swift.sh test
scripts/swift.sh format lint --strict -r Sources Tests Package.swift
scripts/swift.sh run LowApp --demo      # the app on a recorded conversation, no Rust
```

`--demo` replays `tests/fixtures/bridge/chat_basic.jsonl` through FakeHost (`--fixture
NAME|PATH` picks another, `--pace-ms N` sets the speed). The app finds the fixtures from
the path it was compiled at; `LOW_FIXTURES` points elsewhere.

## Building LOW.app

```sh
cargo xtask bundle-mac                      # dist/LOW.app for this Mac, signed ad hoc
cargo xtask bundle-mac --release --universal --sign "Developer ID Application: Name (TEAMID)"
```

| Flag | Effect |
|---|---|
| `--release` | Builds `low` with the release profile (LTO, stripped) and strips the app's local symbols. Without it `low` is a debug build, so a quick bundle reuses `cargo build -p low`. The app itself is always a release build. |
| `--universal` | arm64 and x86_64 in one bundle, joined with `lipo`. Without it, this Mac's architecture only. |
| `--sign IDENTITY` | The `codesign` identity. `-`, the default, signs ad hoc. |
| `--bundle-id ID` | `CFBundleIdentifier`. The default `org.example.low` is a placeholder (see the end). |

`LOW_SIGN_IDENTITY` and `LOW_BUNDLE_ID` do the same as the flags; flags win and an empty
variable counts as unset. `cargo xtask help` lists every command.

What `bundle-mac` does, in order:

1. `cargo build -p low` for each architecture.
2. `swift build -c release --product LowApp --triple <arch>-apple-macosx14.0` for each,
   with its own scratch folder in `apps/macos/.build/xtask/`, and the binary's path from
   `--show-bin-path`.
3. Puts the real SDK version back into the app's `LC_BUILD_VERSION` when SwiftPM left a
   lower one. Its default build system links without `SDKROOT`, so the linker records
   the deployment target (14.0) as the SDK, and AppKit and SwiftUI then behave as for an
   app built against the macOS 14 SDK: on this Mac the demo self-test of the same binary
   measured 34 MB with SDK 14.0 recorded and 38 MB with SDK 27.2, the SDK it was compiled
   with. `vtool -show-build` shows both values.
4. `lipo` for a universal build; `strip -x` the app for a release build.
5. Writes `Info.plist` from the template (bundle id, the workspace version), checks it
   with its own reader and `plutil -lint`, and adds `PkgInfo` and the icon.
6. Signs inside out, without `--deep`: the helper (identifier `<bundle id>.helper`),
   then the bundle, which signs the main executable and seals the rest. A named identity
   adds `--timestamp --options runtime` (the hardened runtime), which notarization
   requires. No entitlements: the app is not sandboxed and loads no code but its own.
7. `codesign --verify --deep --strict`.

Measured here (Apple M5, macOS 27, arm64 only): a release bundle is 7.5 MB (the app
1.9 MB, the helper 5.6 MB) and its disk image 3.6 MB. A universal app binary is 4.0 MB
stripped, so a universal bundle should come to about 16 MB and its image to about 8 MB;
CI prints the real size.

## The icon

`bundle-mac` writes `Contents/Resources/AppIcon.icns` with the ten sizes `iconutil` writes
(16 to 512 points, at 1x and 2x). The icon is drawn from LOW's mark
(`docs/design/brand/mark.toml`, drawn by `xtask/src/brandicon.rs`): the mark in paper on an
ink tile, averaged down from 1024 px, with the 16 px image drawn at its own size from the
mark's hinted geometry. A 1024 x 1024 PNG at `apps/macos/Support/AppIcon.png` replaces the
drawing. `cargo xtask icon` makes every icon without bundling: the `.icns` (`--out`, default
`dist/AppIcon.icns`) and `dist/icons/` (`--icons DIR`), which holds `low.ico` for Windows
(16 to 256 px) and the Linux sizes as `hicolor/<n>x<n>/apps/low.png` (16 to 512 px); it
also takes `--png` or `LOW_ICON_PNG`.

## Running it

```sh
open dist/LOW.app
dist/LOW.app/Contents/MacOS/LOW --demo     # in a terminal, with its output there
```

The app starts its helper from `Contents/Helpers/low`.

## The self-test

`LOW --self-test` opens the window, runs one turn, then watches two idle seconds, the
terminal view and a jump from the top of a long transcript, runs the cases asked for with
`--case` (those of [app-perf.md](app-perf.md#the-cases-of-ui-specmd-105-both-apps)), and
prints one line of JSON. It exits 0 when nothing happened while idle, the answer arrived
(at least two cells) and every case passed, 1 otherwise, with a `problem` field saying
why.

```sh
dist/LOW.app/Contents/MacOS/LOW --self-test --demo --case all   # on FakeHost: no Rust, no files
dist/LOW.app/Contents/MacOS/LOW --self-test --case all          # on the bundled host (see below)
```

The line holds the fields both apps report (`ui`, `ok`, `first_frame_ms`, `memory_mb`,
`cases` and `problem`, described in app-perf.md), then the Mac app's own:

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

The host's fields are `null` with `--demo`. Against the real host the test makes its own
`LOW_HOME` in the temporary folder (a config whose default model is the mock, a project
folder, and the mock model's script, passed as `low host --stdio --mock FILE`), keeps
the helper out of the keychain (`LOW_KEYCHAIN=off`), adds the project, opens a new
session, sends one message and waits for the scripted answer. It stops before touching
anything if the helper reports any other `LOW_HOME`, and deletes its folder at the end
(`LOW_SELF_TEST_KEEP=1` keeps it and prints where). This needs `main.swift` to call
`SelfTest.prepareHost()` before starting the helper and to pass the arguments it returns.

The arm64 release bundle with `--demo`, on an Apple M5 with macOS 27 that was busy
building other things at the time:

| | |
|---|---|
| First frame | 190 to 280 ms; the first launch of each new build takes 500 to 1100 ms |
| Memory | 38 MB |
| Idle | 0 updates, 1 wakeup (up to 7 on a first launch), 0.2 to 0.5 ms of CPU in 2 s |

`scripts/smoke-mac.sh` does what CI does: bundles (passing on flags such as `--release`),
checks the plist and the signature, and runs the demo self-test; `--app PATH` and
`--dmg PATH` test something already built, `--host` adds the self-test on the real host.
It points `LOW_HOME` at an empty temporary folder for everything it starts.

## Attached files

The app attaches files through its helper: the picker, a drop or a paste hands the helper
paths (never bytes, [bridge-protocol.md](bridge-protocol.md)), and the helper copies,
reads and plans them, so the readers run in a child of `low`, in the OS sandbox
([sandbox.md](sandbox.md#the-reader-child)), never in the app. Session › Attach Files…
(⇧⌘I) opens the same chooser as the add menu's **Attach files…**. Preview opens Quick Look on
the store's copy under the file's own name. A HEIC picture is converted to JPEG with the
system's own converter before it is read. ⌘V in the composer pastes whatever the
pasteboard holds: files, a screenshot or other image with no text (PNG or TIFF), or text;
Paste is enabled for each of them, not only for text. The self-test's `attach` and
`attach_drop` cases hold a tray of three files with a gallery, and a drag entering and
leaving, still; `--screens` draws `attach-composer`, `attach-choice` and
`attach-transcript`.

The composer checks the command a message starts with against the same rules as the
terminal and `low-app` (`tests/fixtures/ui/slash.json`): known in the accent colour,
unknown in the warning colour with "No command /xyz · Tab to see them" said as an alert.
Enter keeps an unknown command in the box rather than sending it to the helper, Tab lists
every command, Esc closes the list, and a message that starts with `//` goes as text.
`--screens` draws `mac-menu-slash`, `mac-menu-filter`, `mac-menu-unknown`,
`mac-menu-unknown-enter` and `mac-menu-known`.

## Sub-agents

The app shows sub-agents as [app.md](app.md#sub-agents) describes: the header's chip, the
status line, the transcript's sub-agent steps, the sidebar's marker, and the inspector's
Agents tab. View › Agents and ⇧⌘G (**Show agents**) open the tab; again, they close the
inspector. In the tree `S`, `C` and `L` stop the selected sub-agent, show it in the chat
and open its log; **Open log**'s menu has Reveal in Finder and Copy path.

The helper sends the session's sub-agents in `session.update` (`agents`, the nodes that
changed, and `agent_steps`); the app computes the tree, the chip, the status line and the
transcript's steps itself, against the same fixtures as `low-view`
(`tests/fixtures/ui/agents.json` and `steps.json`). Opening a finished sub-agent whose
steps are not in memory asks the helper with `session.agent`, which reads its log, so the
app never parses a sub-agent's log itself ([bridge-protocol.md](bridge-protocol.md#910-sub-agents)).
"Stop this sub-agent" sends the `stop_agent` op, and `/agents` comes back from
`session.send` as the `agents` action, which opens the tab.

The self-test's `agents` case opens the Agents tab on a finished batch with a sub-agent
selected, and must draw nothing in two idle seconds:

```sh
dist/LOW.app/Contents/MacOS/LOW --self-test --demo --case agents
```

<!-- confirm (PA-MACU): the menu item's name and place (View › Agents, after Review); the self-test case name "agents" on the Mac; a --screens capture name if one is added. -->

## Disk image and notarization

```sh
cargo xtask dmg                       # dist/LOW.dmg: the app and an Applications link
cargo xtask dmg --out dist/LOW-x.dmg --sign "Developer ID Application: Name (TEAMID)"
cargo xtask notarize dist/LOW.dmg --keychain-profile low
```

`dmg` runs `hdiutil create -format UDZO`, verifies the image, and signs it when given a
named identity. `notarize` submits with `xcrun notarytool submit --wait`, prints the
service's log if the submission is not accepted, then staples the ticket (`xcrun stapler
staple`) and validates it. It signs in with one of:

| Credentials | Flags | Variables |
|---|---|---|
| A keychain profile, made once with `xcrun notarytool store-credentials` | `--keychain-profile NAME` | `LOW_NOTARY_PROFILE` |
| An App Store Connect API key (best for CI) | `--key FILE.p8 --key-id ID --issuer UUID` | `LOW_NOTARY_KEY`, `LOW_NOTARY_KEY_ID`, `LOW_NOTARY_ISSUER` |
| An Apple ID with an app-specific password | `--apple-id EMAIL --team-id TEAM --password PW` | `LOW_NOTARY_APPLE_ID`, `LOW_NOTARY_TEAM_ID`, `LOW_NOTARY_PASSWORD` |

Without credentials `notarize` says so and does nothing; half of a set is an error.
Passwords are shown as `***` in the commands it prints. Only an app signed with a
Developer ID and the hardened runtime can be notarized.

## Signed, unsigned, and what users see

Without an Apple Developer ID the app is signed ad hoc. It runs on the Mac that built it,
and macOS blocks it anywhere else once it was downloaded: the first time, macOS says
Apple could not verify that LOW is free of malware. On macOS 15 and later the
Control-click, Open way around this is gone. Instead:

1. Open LOW once and click Done in the warning.
2. Open System Settings, Privacy & Security, scroll to Security, and click Open Anyway
   next to the line about LOW. Confirm with your password.
3. Open LOW again and click Open Anyway.

From a terminal, `xattr -dr com.apple.quarantine /Applications/LOW.app` does the same.
Two more effects of an ad-hoc signature, not yet checked on a clean account: the
signature changes with every build, so macOS may ask again for keychain access after an
update, and a privacy prompt for Desktop, Documents or Downloads may name the helper
rather than LOW. A Developer ID signature with notarization removes the warning.

## CI and releases

- CI (`.github/workflows/ci.yml`, job `swift`, on the runner's default Xcode): `swift
  build`, `swift test` and `swift format lint`; `cargo build -p low`; the Swift
  integration tests against that `low` (`LOW_HOST_BIN=target/debug/low swift test
  --filter Integration`); `cargo xtask bundle-mac --sign -`; then the demo self-test of
  the bundle, whose JSON goes into the job summary. The xtask unit tests run with the
  rest of the workspace.
- Release (`.github/workflows/release.yml`, job `macos-app`): both Rust targets,
  `bundle-mac --release --universal`, `dmg`, `notarize`, the smoke test on the mounted
  image, and `LOW-<tag>-macos-universal.dmg` for the draft release. Job
  `macos-app-intel` runs the same image's self-test on an Intel runner, so the x86_64
  half runs too. Secrets switch on signing and notarization: `MACOS_CERTIFICATE_P12`
  (the Developer ID Application certificate as a base64 `.p12`) and
  `MACOS_CERTIFICATE_PASSWORD`; `NOTARY_KEY_P8`, `NOTARY_KEY_ID` and `NOTARY_ISSUER` (an
  App Store Connect API key). Without them the image is signed ad hoc. The repository
  variable `LOW_BUNDLE_ID` sets the bundle identifier. The egui and terminal-only
  archives are built as before.

## Decisions for the owner

- **Bundle identifier.** `org.example.low` is a placeholder from a domain reserved for
  examples, so it cannot clash with anyone's app. Pick the real one (for example
  `io.github.<owner>.low`) before the first release: notifications, saved window state
  and keychain access are tied to it, and changing it later resets them. Set it with
  `--bundle-id` or the `LOW_BUNDLE_ID` repository variable.
- **Signing.** A Developer ID needs the Apple Developer Program (99 USD a year). Until
  then releases are ad hoc and users follow the steps above.
- **Icon.** `apps/macos/Support/AppIcon.png`, 1024 x 1024.
