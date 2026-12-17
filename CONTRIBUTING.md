# Contributing to LOW

Thanks for helping. LOW aims to be small, fast and kind to old hardware, so a few ground
rules shape every change. This page covers building, testing, what a pull request needs,
and where to start.

By taking part you agree to the [code of conduct](CODE_OF_CONDUCT.md). Security issues go
through [SECURITY.md](SECURITY.md), never a public issue.

## Ground rules

- **Low-end first.** Measure memory and CPU. Avoid heavy dependencies, and justify new
  ones in the pull request. Idle CPU must stay at zero: redraw only when something changed.
- **Append-only context.** Code that builds model requests must not change bytes already
  sent within an epoch ([docs/context.md](docs/context.md)). The prefix-stability tests in
  `low-core` guard this.
- **No telemetry.** Do not add analytics, crash reporting or phone-home code.
- **Never log secrets.** Use `Secret` for credentials; never print headers or keys.
- **Never spoof another client** or reuse another app's credentials.
- **Licences.** Dependencies must be under permissive licences (MIT, Apache-2.0, BSD,
  ISC, Zlib and the others listed in [`deny.toml`](deny.toml)), or offer one as an option.
  No GPL, LGPL or MPL-only crates. CI runs `cargo deny check`.

## Building

You need Rust from [rustup.rs](https://rustup.rs); the repository pins its toolchain in
`rust-toolchain.toml`, and the minimum supported Rust version is 1.96.

```sh
git clone https://github.com/mayankhansraj12/LOW low && cd low

cargo build -p low                  # the low command and terminal interface
cargo run -p low-app                # the egui desktop app
cargo xtask bundle-mac              # dist/LOW.app, the native Mac app
```

- **Linux:** the desktop app needs `libxkbcommon-dev libwayland-dev libgl1-mesa-dev
  libx11-dev`.
- **macOS app:** needs Xcode, not only the Command Line Tools. `scripts/swift.sh` runs
  SwiftPM in `apps/macos` with Xcode's toolchain and never changes `xcode-select`
  ([docs/mac-app.md](docs/mac-app.md)).
- **Local models:** need llama.cpp's `llama-server` on your `PATH`
  ([docs/local-models.md](docs/local-models.md)).

### Trying your build without touching your own setup

Point LOW at a scratch home and keep it out of the system keychain:

```sh
export LOW_HOME="$(mktemp -d)"      # config, data, state and cache all go under it
export LOW_KEYCHAIN=off             # keys go to a credentials.toml under it
cargo run -p low
```

`LOW_LOG=debug` writes a detailed log to the state folder's `logs/low.log`.

## Tests

Every test runs offline: providers and downloads are tested against small local HTTP
servers, ChatGPT sign-in against a fake OpenAI on `127.0.0.1`, and the engine against a
scripted mock model. Tests use an in-memory key store, never the real keychain, and the
CLI tests run `low` against a temporary `LOW_HOME`.

```sh
cargo test --workspace --exclude low-app       # everything but the desktop app
cargo test -p low-app --no-default-features    # the desktop app's UI, without a window
cargo test -p low-core context                 # one crate, filtered by test name

scripts/swift.sh test                          # the Mac app's Swift tests
cargo build -p low && LOW_HOST_BIN="$PWD/target/debug/low" scripts/swift.sh test --filter Integration
```

Run the tests for what you changed, not the whole suite each time; CI runs everything on
Linux, macOS and Windows (see [`.github/workflows/ci.yml`](.github/workflows/ci.yml)).

Tests run in the background: nothing appears on the screen, nothing takes focus, and no
other app is launched. The desktop app's tests draw with `egui_kittest`, without a window.
The Mac app's UI tests host their views in windows that are never ordered in
(`TestWindow`, in `apps/macos/Tests/LowUITests/OffScreen.swift`), and the test process
never becomes an active app. `LOW_UI_TESTS=1` opts into windows on screen: the Swift UI
tests then order their windows in, a test with the `.shownWindow` trait runs, and
`scripts/smoke-mac.sh` and `scripts/smoke-app.sh` run the app's self-test, which opens its
window. CI sets it; a local run does not need it. Files and links open through a recording
opener in tests (`AppEnvironment.testing()` in Swift, `SessionUi::set_opener` in the
desktop app), never the system's.
[docs/architecture.md](docs/architecture.md#tests) says how each layer is tested.

## Before opening a pull request

- [ ] `cargo fmt --all`
- [ ] `cargo clippy --workspace --exclude low-app --all-targets -- -D warnings`
- [ ] `cargo clippy -p low-app --no-default-features --all-targets -- -D warnings`
- [ ] Targeted tests for the crates you changed pass, with new tests for new behaviour
- [ ] Swift changes: `scripts/swift.sh test` and `scripts/swift.sh format lint --strict -r Sources Tests Package.swift`
- [ ] A changed dependency: `cargo deny check` (install it with `cargo install cargo-deny`)
- [ ] No telemetry, and no secrets in logs, config files or test fixtures
- [ ] Docs and `CHANGELOG.md` updated when users will notice the change

## Commits

- One commit per finished change: a feature, a fix, or one coherent part of a larger
  piece of work. Fold small fix-ups into it before you push.
- A plain summary line that says what changed, in the project's own words, then an
  optional short body listing the main changes.
- No generated attribution lines or tags in the message.

## Workspace layout

| Path | What lives there |
|---|---|
| `crates/low-types` | Shared serde types and the engine contract; no I/O |
| `crates/low-providers` | The provider trait and adapters: OpenAI-compatible, Anthropic, the ChatGPT plan; SSE |
| `crates/low-local` | Hardware probe, GGUF reader, memory fit, llama-server lifecycle, Hugging Face downloads |
| `crates/low-core` | Config, secrets, engine, context management, tools, permissions, sessions, the host |
| `crates/low-attach` | Readers for attached files, run in a short-lived child process |
| `crates/low-view` | Shared view model, markdown, themes, slash commands |
| `crates/low-fx` | The app model's effects, run without an interface (the terminal's Settings) |
| `crates/low-tui` | The terminal interface (ratatui) |
| `crates/low-app` | The egui desktop app and the `low-app` program |
| `crates/low-bridge` | The host protocol the Mac app speaks to `low host --stdio` |
| `crates/low` | The `low` binary: CLI, subcommands, terminal interface, `low host` |
| `apps/macos` | `LOW.app`, the SwiftUI app |
| `xtask` | Bundling, disk images, icons and installers (`cargo xtask`) |

[docs/architecture.md](docs/architecture.md) explains how they fit together, and
[docs/design/ui-spec.md](docs/design/ui-spec.md) is the design both apps follow,
including the words the interface uses.

## Where to start

- Read [docs/architecture.md](docs/architecture.md), then the doc for the area you want
  to work on.
- Look for issues labelled `good first issue` or `help wanted`.
- Reports from real hardware are especially useful: an old laptop, a small GPU, Linux
  desktops and Windows. Run `low doctor` and `low local bench <id>` and say what you saw.
- Docs fixes are welcome; keep the words plain and the facts checkable in the code.

For anything large, open an issue first so we can agree on the shape before you write it.

## Licence

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in LOW by you, as defined in the Apache-2.0 license, shall be dual licensed
under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), without any additional terms or
conditions.
