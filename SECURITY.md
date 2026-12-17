# Security policy

LOW runs commands and edits files on behalf of a language model, and keeps API keys and
sign-ins on your computer, so security reports are taken seriously.

## Reporting a vulnerability

Please report vulnerabilities **privately**, never in a public issue, pull request or
discussion:

1. Open the repository's **Security** tab and click **Report a vulnerability**
   ([direct link](https://github.com/mayankhansraj12/LOW/security/advisories/new)). This
   uses GitHub's private vulnerability reporting, so only you and the maintainers see the
   report.
2. Include what you found, steps to reproduce, the affected version (`low --version`),
   your platform, and which interface you used (the terminal, `LOW.app` or `low-app`).
   Remove keys, tokens and anything personal from logs before you attach them.

You will get an answer in the advisory thread. Once a fix is ready, it is released and the
advisory is published, with credit to you unless you prefer otherwise.

Issues that affect users of Sign in with ChatGPT (for example a way to read or misuse
their sign-in) are also reported to OpenAI promptly once confirmed, as its terms for
apps that use the sign-in require.

## Supported versions

LOW is pre-1.0. Security fixes go into `main` and the next release; older releases are not
patched.

| Version | Supported |
|---|---|
| The latest release, and `main` | Yes |
| Older releases | No: update with `low update` or the latest download |

## Scope

In scope, among others:

- **The OS sandbox**: a sandboxed command that writes outside the project, the session's
  folder, the temporary folders and `add_dirs`; reads a credential store such as `~/.ssh`;
  writes `.low/`, `.git/hooks` or `.git/config`; reaches the network when it is off; or
  runs unsandboxed after a failed check ([docs/sandbox.md](docs/sandbox.md)).
- **Permissions**: a tool call that runs without the approval its mode and rules require,
  an edit outside the project, or a way past the credential-store guard
  ([docs/permissions.md](docs/permissions.md)).
- **Keys and sign-ins**: an API key, ChatGPT token or MCP key that reaches `config.toml`,
  a log, a session, the app protocol, a tool's environment, or any host other than the one
  it belongs to.
- **Sign in with ChatGPT**: the local callback, `state`, PKCE and nonce checks, ID token
  validation, token refresh and storage, and sign-out.
- **Workspace trust**: a project's settings, commands, MCP servers or hooks that take
  effect before you trust the folder.
- **Attached files**: a file that makes a reader escape its child process or, on macOS,
  its sandbox.
- **Downloads and updates**: a way to make the install scripts, `low update` or a model
  download accept a file that does not match its checksum.

Out of scope: what a model says or does within the permissions you granted (including in
Allow everything mode, or with `--dangerously-auto`); the security of the providers,
llama.cpp, MCP servers or hooks you configure; Windows having no OS sandbox yet; and the
Mac app and Windows installer being unsigned for now.

## Security model

- **Permission modes:** `plan` (read-only), `ask` (default: edits and commands ask first),
  `accept-edits`, `auto`, and Allow everything. Auto mode is offered only when the OS
  sandbox is on and its check passed, or when LOW is started with `--dangerously-auto`.
- **Path guard:** writes stay inside the workspace (plus folders listed in
  `permissions.add_dirs`); sensitive locations such as `~/.ssh`, `~/.aws` and `~/.gnupg`
  are denied in every mode.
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
- **OS sandbox (`[sandbox] enabled`, off by default).** With it on, commands from the
  `bash` tool, from `!` and background commands run inside Seatbelt on macOS, or
  bubblewrap, else Landlock with a seccomp filter, on Linux. They can write only to the
  project, LOW's session folder, the temporary folder and the project's tool-cache folder.
  They cannot read `~/.ssh` and similar secrets, LOW's own `credentials.toml` and sign-in
  state, or other tools' token files; cannot write `.low/`, `.git/hooks`, `.git/config` or
  the session files LOW reads back; and have no network unless you allow it. LOW runs a
  battery of probes before it trusts the sandbox. If a probe fails, commands are refused
  rather than run unsandboxed. With the sandbox off, or no sandbox on the system, commands
  run with your own rights, and `low doctor` and each session say so. A command leaves the
  sandbox only when you approve it, or, in Allow everything, without asking unless
  `[sandbox] always_ask_to_leave = true`. Windows has no OS sandbox yet, and the Linux
  paths are checked in CI. See [docs/sandbox.md](docs/sandbox.md).
- **Attached files** are parsed in a short-lived child process with a time limit and an
  empty environment; on macOS it also runs in a strict Seatbelt profile.
- **MCP servers and hooks** from a project run only when the project is trusted and the
  command is pinned. A changed command asks again. MCP keys are kept like API keys and are
  sent only to the server they belong to.
