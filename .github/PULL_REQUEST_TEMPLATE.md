## What and why

<!-- What this changes, and the problem it solves. Link the issue: "Fixes #123". -->

## How it was tested

<!-- The tests you ran or added, and the interfaces, systems, models or providers you tried. -->

## Screenshots

<!-- For interface changes: before and after, in a dark and a light theme. Use demo data, not your own folders or sessions. -->

## Checklist

- [ ] `cargo fmt --all`
- [ ] `cargo clippy --workspace --exclude low-app --all-targets -- -D warnings` and `cargo clippy -p low-app --no-default-features --all-targets -- -D warnings`
- [ ] Targeted tests for what changed pass, and new behaviour has tests
- [ ] Swift changes: `scripts/swift.sh test` and `scripts/swift.sh format lint --strict -r Sources Tests Package.swift`
- [ ] Idle CPU stays at zero and memory use did not grow noticeably
- [ ] No telemetry, and no secrets in logs, config files or fixtures
- [ ] A new dependency has a permissive licence and `cargo deny check` passes
- [ ] Docs and `CHANGELOG.md` updated if users will notice the change
