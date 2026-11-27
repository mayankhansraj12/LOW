# Contributing to LOW

Thanks for helping! LOW aims to be small, fast and kind to old hardware, so a few
ground rules shape every change.

## Ground rules

- **Low-end first.** Measure memory and CPU. Avoid heavy dependencies; justify new ones in
  the PR. Idle CPU must stay at zero (redraw only when something changed).
- **Append-only context.** Code that builds model requests must not change bytes already
  sent within an epoch. The prefix-stability tests in `low-core` guard this.
- **No telemetry.** Do not add analytics, crash reporting or phone-home code.
- **Never log secrets.** Use `Secret` for credentials; never print headers or keys.
- **Licences.** Dependencies must be under permissive licences (MIT, Apache-2.0, BSD,
  ISC, Zlib and the others listed in `deny.toml`), or offer one as an option. No GPL,
  LGPL or MPL-only crates. CI runs `cargo deny check`.

## Workspace layout

| Crate | Purpose |
|---|---|
| `low-types` | Shared serde types (no IO) |
| `low-providers` | Provider trait, SSE, OpenAI-compatible / Anthropic adapters |
| `low-local` | Hardware probe, GGUF reader, memory fit, llama-server lifecycle |
| `low-core` | Config, engine, context management, tools, permissions, sessions |
| `low-view` | Shared view-model, markdown, themes, slash commands |
| `low-tui` | Terminal UI (ratatui) |
| `low-app` | The desktop app (egui) and the `low-app` program |
| `low` | The binary |

## Before opening a PR

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

All tests run offline: providers and downloads are tested against small local HTTP
servers, and the engine against a scripted mock model. If you changed a dependency, also
run `cargo deny check` (install it with `cargo install cargo-deny`).

Keep commits small and focused, with a short imperative summary line.
