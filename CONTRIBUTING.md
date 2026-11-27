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
- **Licences.** Dependencies must be MIT, Apache-2.0, BSD, ISC, Zlib or similar
  permissive licences (no GPL/MPL).

## Workspace layout

| Crate | Purpose |
|---|---|
| `low-types` | Shared serde types (no IO) |
| `low-providers` | Provider trait, SSE, OpenAI-compatible / Anthropic adapters |
| `low-local` | Hardware probe, GGUF reader, memory fit, llama-server lifecycle |
| `low-core` | Config, engine, context management, tools, permissions, sessions |
| `low-view` | Shared view-model, markdown, themes, keymap |
| `low-tui` | Terminal UI (ratatui) |
| `low-gui` | GUI (egui), optional |
| `low` | The binary |

## Before opening a PR

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Tests that need a real model are `#[ignore]`d; run them with a local llama-server:

```sh
LOW_SMOKE_BASE_URL=http://127.0.0.1:8080/v1 cargo test --workspace -- --ignored
```

Keep commits small and focused, with a short imperative summary line.
