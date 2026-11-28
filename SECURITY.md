# Security policy

LOW runs commands and edits files on behalf of a language model, so security reports are
taken seriously.

## Reporting a vulnerability

Please report vulnerabilities privately through the repository's security advisory
feature ("Report a vulnerability") rather than a public issue. Include steps to
reproduce, the affected version (`low --version`) and your platform.

Issues that affect users of Sign in with ChatGPT (for example a way to read or misuse
their sign-in) are also reported to OpenAI promptly once confirmed, as its terms for
apps that use the sign-in require.

## Security model (v0.1)

- **Permission modes:** `plan` (read-only), `ask` (default: edits and commands ask first),
  `accept-edits`, and `auto` (requires an explicit `--dangerously-auto` flag until OS
  sandboxing lands).
- **Path guard:** writes stay inside the workspace (plus folders listed in
  `permissions.add_dirs`); sensitive locations such as `~/.ssh`, `~/.aws` and `~/.gnupg`
  are denied.
- **Command classifier:** compound shell commands are split and each part must be allowed;
  `sudo`, destructive deletes, `curl | sh` and paths outside the workspace always ask.
- **Secrets:** API keys come from the environment, the OS keychain, or a credentials file
  readable only by you (`credentials.toml`, mode 0600). They are never written to
  `config.toml` or logs, and are removed from the environment of tool subprocesses.
  `HF_TOKEN` is sent only to huggingface.co.
- **Sign in with ChatGPT:** the browser returns to a one-time page on 127.0.0.1 (never
  `localhost`), checked with a fresh `state`, PKCE and nonce for every attempt; the ID
  token's signature and claims are checked against OpenAI's published keys. Tokens are
  kept like API keys (keychain, else `credentials.toml`), never appear in URLs, logs,
  `config.toml`, sessions or the app protocol, and are sent only to OpenAI. Refresh tokens
  rotate; renewals are serialised across processes and saved before use. Sign-out
  revokes the session at OpenAI. If you think a sign-in was exposed, disconnect LOW in
  ChatGPT settings.
- **Local servers:** managed llama-server instances bind to 127.0.0.1 with a random API key.
- **No OS sandbox yet.** macOS `sandbox-exec` and Linux Landlock profiles are planned for
  v0.2. Until then, review approvals carefully when using untrusted models or repositories.
