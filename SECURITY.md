# Security policy

LOW runs commands and edits files on behalf of a language model, so security reports are
taken seriously.

## Reporting a vulnerability

Please report vulnerabilities privately through the repository's security advisory
feature ("Report a vulnerability") rather than a public issue. Include steps to
reproduce, the affected version (`low --version`) and your platform.

## Security model (v0.1)

- **Permission modes:** `plan` (read-only), `ask` (default: edits and commands ask first),
  `accept-edits`, and `auto` (requires an explicit `--dangerously-auto` flag until OS
  sandboxing lands).
- **Path guard:** writes stay inside the workspace (plus `--add-dir` roots); sensitive
  locations such as `~/.ssh`, `~/.aws` and `~/.gnupg` are denied.
- **Command classifier:** compound shell commands are split and each part must be allowed;
  `sudo`, destructive deletes, `curl | sh` and paths outside the workspace always ask.
- **Secrets:** API keys come from the environment or OS keychain, are never written to
  config files or logs, and are removed from the environment of tool subprocesses.
- **Local servers:** managed llama-server instances bind to 127.0.0.1 with a random API key.
- **No OS sandbox yet.** macOS `sandbox-exec` and Linux Landlock profiles are planned for
  v0.2. Until then, review approvals carefully when using untrusted models or repositories.
