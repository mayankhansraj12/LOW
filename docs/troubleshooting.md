# Troubleshooting

This page lists the problems you are most likely to meet, in the words LOW uses for them,
and what to do about each. Messages from the terminal command start with `low: `; the apps
show the same problems as banners and cards.

## Start here

1. **Run `low doctor`.** It prints what LOW can see: your system, LOW's folders,
   `llama-server` and its build, your local models, each provider and whether its key is
   set, your ChatGPT sign-ins, the shell commands run in, the OS sandbox (checked again on
   every run) and the attached-file readers' sandbox, the usage history and your MCP
   servers. In the apps, Settings › Advanced › Copy diagnostics
   copies the same report. See [cli.md](cli.md#low-doctor).
2. **Check the version** with `low --version` (in the apps, Settings › About), and update
   if a newer release exists: **Update** in Settings › About, or `low update`
   ([updates.md](updates.md)).
3. **Try a clean setup without touching yours.** `LOW_HOME` moves every LOW file into one
   folder, so this starts LOW as if on a new computer, with keys read from the environment
   only:

   ```sh
   LOW_HOME="$(mktemp -d)" LOW_KEYCHAIN=off low
   ```

   If the problem goes away, it comes from your settings: see
   [Resetting settings safely](#resetting-settings-safely).

## Installing and opening LOW

### macOS: "Apple could not verify LOW is free of malware"

The Mac app is not yet signed with a Developer ID or notarized, so macOS blocks it the
first time. On macOS 15 and later:

1. Open LOW once and click **Done** in the warning.
2. Open **System Settings › Privacy & Security**, scroll to **Security**, and click
   **Open Anyway** next to the line about LOW. Confirm with your password.
3. Open LOW again and click **Open Anyway**.

From a terminal, `xattr -dr com.apple.quarantine /Applications/LOW.app` does the same. A
`low-app` or `low` unpacked from an archive your browser downloaded is asked about the same
way; Open Anyway works for it too. The install script's `low` is never asked about,
because files that curl or wget download are not quarantined. See
[mac-app.md](mac-app.md#signed-unsigned-and-what-users-see).

### Windows: SmartScreen warns about an unknown publisher

The Windows installer and programs are not signed yet. When SmartScreen says "Windows
protected your PC", click **More info**, then **Run anyway**. The installer needs no
administrator rights ([app.md](app.md#installing)).

### `low` is not found after installing

`install.sh` puts `low` in `~/.local/bin` and never edits your shell's startup files. When
that folder is not on your `PATH`, it prints the exact line to add for your shell. Run the
installer again with `LOW_MODIFY_PATH=1` to have it add the line. On Windows, `install.ps1`
adds its folder to your user `PATH`: open a new terminal afterwards
([install.md](install.md)).

### The install script stops

| Message | What to do |
|---|---|
| `could not reach … (check your network, or set HTTPS_PROXY for a proxy)` | Check your connection, or set `HTTPS_PROXY` |
| `GitHub's API limit was reached and the releases page named no release; try again later, or choose one with LOW_VERSION=vX.Y.Z` | Wait, or name the release with `LOW_VERSION` |
| `… does not match SHA256SUMS …; nothing was installed` | The download was damaged or changed. Run it again; if it happens again, report it. |
| `LOW for aarch64 Linux needs glibc 2.35 or newer` | Build from source. On x86_64 the script takes the static `x86_64-unknown-linux-musl` build by itself. |

[install.md](install.md#corporate-proxies-and-mirrors) covers proxies, firewalls and
mirrors.

### `low update` leaves this `low` alone

`low update` replaces only a `low` that it or the install scripts put there. For any other,
it changes nothing, exits with status 1 and says what to do instead:

| Message | What to do |
|---|---|
| "This `low` is part of LOW.app: update the app instead." | Click Update in LOW.app's Settings › About, or install the new disk image |
| "This `low` was installed with Homebrew: run `brew upgrade low`." | `brew upgrade low` |
| "This `low` was installed from LOW's .deb package: install the new .deb …" | `sudo apt install ./LOW-<version>-linux-<arch>.deb` |
| "This `low` belongs to your system's package manager: update it with that." | Use your package manager |
| "This `low` is part of an AppImage: download the new AppImage." | Download the new AppImage |
| "This `low` was built with `cargo install`: run the same `cargo install` again." | Run `cargo install` again |
| "This `low` was installed with LOW's Windows installer: run the new LOW-<version>-windows-x64-setup.exe." | Run the new installer |
| "This `low` is a build from source: pull and build it again." | `git pull`, then build |

Other messages: "could not check for updates: …" means the releases page did not answer
(check your connection or proxy). "cannot write to …" means LOW cannot replace the file;
nothing was changed, so install it again with the install script. Every failed update
leaves the old `low` as it was.

### Updating from the app

**Update** in Settings says "Could not update: …" with the reason, and "Nothing was
changed." when your installation is as it was ([updates.md](updates.md)). Click
**Try again** once the cause is fixed.

| What it says, or what happens | What to do |
|---|---|
| The download stops, or "could not reach …" | Check your connection or proxy (`HTTPS_PROXY`), and Try again. A mirror needs `LOW_API_BASE` and `LOW_RELEASES_BASE` ([install.md](install.md#corporate-proxies-and-mirrors)) |
| "… does not match SHA256SUMS" | The download was damaged or changed. Try again; if it happens again, report it |
| The release has no file for this installation | The release is still being published, or that download failed to build. Try later, or install by hand |
| LOW cannot write to the folder it is installed in | No Update button: move LOW to a folder you own (on a Mac, `/Applications` from an administrator account, or `~/Applications`), or install the new version by hand |
| Mac: LOW runs from the disk image, or from a downloaded copy macOS has not moved (App Translocation) | Drag LOW to Applications, open it from there, and check again |
| Mac: the update is blocked, or macOS asks to let LOW update apps | System Settings › Privacy & Security › App Management: turn on LOW, then Try again |
| Mac: the new app's signature or version does not check out | Nothing was changed. Download the disk image from the release page and report it |
| Mac: the keychain asks for your password after an update | An ad hoc build's signature changes with every build. Click Always Allow, or keep keys in a file ([below](#keys-and-the-keychain)) |
| Linux `.deb`: it shows `sudo apt install …` instead of restarting | LOW cannot install a system package itself. Run the command (Copy puts it on the clipboard), then restart LOW |
| Homebrew, `cargo install`, a build from source or a system package: no Update button | Run the command Settings shows (`brew upgrade low`, the same `cargo install`, `git pull` and build) |
| After the restart: "LOW could not finish updating to X: …" | LOW put the old version back and opened it. Fix what it names, check again and Update |

After an update on Windows, `low.exe.old` and `low-app.exe.old` may stay in the install
folder (Windows cannot delete a program that was running); the next update and the
uninstaller remove them.

### `low` refuses to start without a terminal

- "the terminal interface needs an interactive terminal; use `low app`, or `low -p "..."`
  in scripts": plain `low` draws a full-screen interface, so stdin and stdout must be a
  terminal. Use `low -p` in scripts ([cli.md](cli.md#low--p-one-prompt-from-a-script)).
- "`low setup` asks questions, so it needs a terminal": in scripts, save keys with
  `low auth set` and set the model with `low settings set default_model PROVIDER/MODEL`.

## Models and providers

### "no model configured yet"

```text
low: no model configured yet.
  Set one up:                low setup
  Or use a running server:   low --base-url http://127.0.0.1:8080/v1
  Or set `default_model` in ~/.config/low/config.toml
```

Run `low setup`, or name a model with `-m provider/model`. With no model configured, LOW
first tries a llama-server already running on `127.0.0.1:8080`, and says this only when
there is none.

Related messages: "unknown provider `x`; add it under [providers.x] in config.toml" (the
provider is not built in and not configured), and "invalid --model: expected
provider/model, got `x`" (write the model as `provider/model`).

### An API key is missing

```text
low: no Anthropic API key: set ANTHROPIC_API_KEY or run `low auth set anthropic`
low: no openrouter API key: set OPENROUTER_API_KEY or run `low auth set openrouter`
```

Save the key with `low auth set <provider>` (it is read without echo, or from stdin), or
set the variable. `low auth status` shows which providers have a key and where it comes
from.

### An API key is rejected

The terminal says "authentication failed: …" (or "authentication failed: permission
denied: …" for a key without access); the apps say "Anthropic rejected the key (401)."
with **Open Providers**.

- Save the key again: `low auth set <provider>`, or Settings › Providers.
- **A key in the environment wins over a saved one.** An old `ANTHROPIC_API_KEY`,
  `OPENAI_API_KEY` or `OPENROUTER_API_KEY` in your shell hides the key you just saved.
  `low auth status` says "key from $ANTHROPIC_API_KEY" when that is the case: unset the
  variable or update it.
- Claude needs an API key. Anthropic does not allow third-party apps to use the claude.ai
  sign-in, so a Claude subscription cannot be used in LOW.

### ChatGPT plan: not signed in, expired, or plan use off

| Message | What to do |
|---|---|
| "not signed in to ChatGPT: run `low auth login chatgpt`" | Sign in: `low auth login` |
| "your ChatGPT sign-in has expired or was disconnected; sign in again: `low auth login chatgpt`" | Sign in again. Disconnecting LOW in ChatGPT's settings ends the sign-in too. |
| "ChatGPT plan use isn't enabled for LOW: enable it with `low auth login chatgpt --consent`, or use an API key" | On OpenAI's consent page you turned plan use off. Run `low auth login --consent` and keep it on. |
| "This sign-in doesn't authorise ChatGPT plan use for LOW. Choose Enable ChatGPT plan usage." | The same: `low auth login --consent` |
| "OpenAI no longer recognises LOW's registration for this account. Choose Register again (`low auth login chatgpt --new`)." | `low auth login --new` |
| "Your ChatGPT plan can't be used in LOW for this account, workspace or policy. Use another account or an API key." | Your plan, workspace or its policy does not allow it. Use another account (`low auth login chatgpt --as <name>`) or an API key. |
| "This model isn't available on your plan; pick another." | Choose another model with `/model` or `-m chatgpt/<model>` |
| "OpenAI refused this request (403): …. This can be a policy or region restriction." | Check your account's region and workspace policy |
| "Could not reach OpenAI to renew the sign-in; retrying." | A network problem; LOW tries again. Your sign-in is kept. |

For a second account, the command names its provider: `low auth login chatgpt-work`.
`low auth status` shows the state of each sign-in. See
[providers.md](providers.md#your-chatgpt-plan).

### The ChatGPT sign-in does not finish

`low auth login` opens OpenAI's page in your browser and waits for it to come back to a
page on this computer, `http://127.0.0.1:<port>/auth/callback`.

- "(could not open a browser: …; open the page yourself)": open the printed address
  yourself. `--no-browser` only prints it.
- "Sign-in timed out. Try again. If the browser showed an error from OpenAI, choose
  Register again.": run `low auth login` again; if OpenAI showed an error, run
  `low auth login --new`.
- "LOW could not listen for the browser on this computer (…).": LOW could not open the
  local page the browser returns to. If you set `LOW_AUTH_PORT`, another program may hold
  that port: pick another, or unset it so the system picks a free one.
- "You declined to connect LOW to your ChatGPT plan. Nothing was changed.": you chose not
  to on OpenAI's page.
- "You signed in as …, but this account is …. Nothing was changed.": you signed in to
  another account in the browser. Add it as its own provider with
  `low auth login chatgpt --as <name>`.

The browser must run on the same computer as LOW, because it returns to `127.0.0.1`.
Ctrl+C cancels the wait.

### Rate limits and "retrying in …"

When a provider answers 429 (too many requests), 529 (overloaded) or another 5xx error, or
cannot be reached, LOW waits and sends the same request again, up to three times:

```text
warning: HTTP 429: rate_limit_error: …; retrying in 2s (1/3)
```

It waits as long as the provider's `Retry-After` says, or 2, 4 and 8 seconds, at most 30.
After the third retry the turn ends with the error; send your message again later. Several
sub-agents share one throttle and slow down together ([agents.md](agents.md#rate-limits)).

### Usage and spend limits

These are not retried, because waiting a few seconds does not help:

- **ChatGPT plan**: "Usage limit reached. Review your plan or app limit in ChatGPT
  settings: https://chatgpt.com/settings/usage". The turn stops. Check your plan's usage
  there, wait for it to reset, or choose another model. LOW never switches account, or
  falls back to an API key, by itself.
- **Anthropic**: "Anthropic: You have reached your specified workspace API usage limits."
  (or a message naming your spend limit). Raise the limit in Anthropic's console.
- "ChatGPT plan usage is temporarily unavailable. Your sign-in was kept." is a temporary
  error on OpenAI's side, and is retried like the others above.

### No connection

`cannot reach <url>: …` in the terminal, "No connection to api.anthropic.com." in the apps
(with **Try again** and **Use a local model**). LOW retries three times first. Check your
connection and proxy (`HTTPS_PROXY`, or the system proxy). For Ollama, setup says "Ollama
is not answering on 127.0.0.1:11434.": start it with `ollama serve` and get a model with
`ollama pull <model>`.

### "The context is full. Compact it to continue."

The conversation no longer fits the model's context. Run `/compact` (the apps' banner has
**Compact…**), or start a new session. With `context.auto_compact` on, LOW compacts before
it gets there ([context.md](context.md)). In `low -p` a turn that overflows ends with
status 1.

## Local models

### "llama-server not found"

```text
llama-server not found: set `local.server_binary` in config.toml, $LLAMA_SERVER, or put llama-server on PATH
```

The apps say "llama.cpp was not found. Local models need it." with **How to install** and
**Locate…**. LOW never downloads programs itself. Install llama.cpp:

| | |
|---|---|
| macOS | `brew install llama.cpp` |
| Windows | `winget install llama.cpp` |
| Linux | `brew install llama.cpp`, your package manager, or a release from [github.com/ggml-org/llama.cpp/releases](https://github.com/ggml-org/llama.cpp/releases) |

Or point LOW at one you have: `low settings set local.server_binary /path/to/llama-server`,
or `LLAMA_SERVER=/path/to/llama-server`. `low doctor` shows which one LOW finds.

### llama-server is too old for a model

LOW reads the options `llama-server --help` lists and leaves out the ones a build lacks.
`low doctor` names them on its `flags` line: `missing --cache-ram, --ctx-checkpoints (LOW
will skip them)`. The model still runs without them. Update llama.cpp to get them back.

A model whose architecture is newer than your build fails to load, and the server log
says `unknown model architecture`. Update llama.cpp. A model that needs a fork of
llama.cpp can name its own build with `binary = "/path/to/llama-server"` in its
`[[local.models]]` entry ([config.md](config.md)).

### A model does not fit

Before it starts a model, LOW works out what it needs in memory. When it does not fit:

```text
low: cannot start local model `bonsai-2.5-27b`: bonsai-2.5-27b does not fit on this machine.
```

followed by what it would need. The apps say "Not enough memory for bonsai-2.5-27b. It
needs 11.2 GB; 10.6 GB is available." with a button for each remedy that would work:

| Remedy | By hand |
|---|---|
| "Use a 32K context (needs …)" | `ctx = 32768` in the model's `[[local.models]]` entry, or `low local run <id> --ctx 32768` |
| "Use a q8_0 KV cache (needs …)" | `kv = "q8_0"` in the entry, or `--kv q8_0` |
| "Pick a smaller file" | `low local pull <repo> --list` shows which files fit |
| "Close other applications, then try again" | Browsers count |

`low local plan <id>` shows what LOW would start, and why, without starting it. On Apple
silicon, macOS lets the GPU use about 65–75 % of memory; see
[local-models.md](local-models.md#when-memory-is-short).

While a model loads, LOW also reads llama-server's own projection. When it is over the
budget, LOW stops the server before it loads the weights: "llama-server projects … MiB of
GPU memory but the budget is … MiB; stopped before loading the weights (try a smaller
context or KV type)". `[local] gpu_headroom_mib` (default 1024) is the memory LOW leaves
free for the system and other apps.

### A model could not be loaded, or stopped

| Message | What it means |
|---|---|
| "bonsai-2.5-27b could not be loaded." (apps), `llama-server exited (…)` and its last log lines (terminal) | llama-server stopped while loading. Read the log lines: `failed to allocate` and `out of memory` mean memory (above); `unknown model architecture` an old build; `unknown argument` or `invalid argument` an option your build does not take (check `extra_args`); `address already in use` a port another program holds (change or remove `[local] port`). |
| `llama-server startup timed out after …s` | The server did not answer in time (2 minutes, plus 20 seconds per GB of model). A slow disk or a busy machine; try again, or a smaller file. |
| "The model stopped (exit code 137). The system may have run out of memory." | The system killed the server, most often for memory. **Restart the model**, close other apps, or use a smaller context. |
| "The model was stopped." | You, or LOW making room for another model, pressed Stop while it answered. Send the message again. |
| "unknown local model `x` (configured: …)" | No `[[local.models]]` entry has that id. `low local list` shows them. |

The full server logs are `server-<model>-<time>.log` in the state folder's `logs/`
(`~/.local/state/low/logs/` on macOS and Linux). `low local ps` names the log of each
running model, and the model manager shows it under **Server log**.

### A download fails

| Message | What to do |
|---|---|
| "cannot open `owner/name`: check the name; private or gated models need HF_TOKEN (and their terms accepted on huggingface.co)" | Check the name. For a gated model, accept its terms on huggingface.co and set `HF_TOKEN`. |
| "not enough disk space for …: needs … more, … free" | Free disk space, then run the same command again |
| "… has N model files; pick one with `low local pull …:<QUANT>`, or pass --yes to take the recommended one" | Without a terminal, name the file or pass `--yes` |
| `download of … failed: …` | Run the same command again: downloads resume |
| "warning: … is probably too big for this machine" | The file you chose may not fit; `--list` shows the ones that do |

`HF_ENDPOINT` points LOW at a mirror; your token is not sent there.

### A local model is slow to answer

- **It loads at your first message**, not when the session opens. The status line says
  `Not loaded · the model loads when you send a message`, then the load's stage and time
  left. Use `keep_alive = "always"` in `[local]` to leave models running between runs.
- **"Queued for <model>"**: llama-server keeps one conversation in its cache, so sessions
  that share a local model take turns ([local-models.md](local-models.md#several-sessions-on-one-model)).
- **"This session is not in the model's cache: about 2.5 min to re-read 18K tokens."**
  Another session used the model since; the first message reads the conversation again.
- Run `low local bench <id>` once, so LOW knows the model's real speeds and sizes its
  context and tool output to them.

### Low-memory mode

On a computer with 8 GB of memory or less, the apps run in low-memory mode (`[app]
low_memory = "auto"`, the default) to leave room for a local model:

- they keep fewer messages and sessions ready, draw less often, and turn off code
  colours, shadows and animations;
- a session you are not looking at sleeps after 3 idle minutes instead of 10;
- a local model LOW started stops after 5 idle minutes instead of 15;
- an MCP server stops after 3 idle minutes instead of 10.

Set `low_memory = "on"` to use it on a bigger computer, or `"off"` to turn it off
([config.md](config.md)).

## Folders, trust and permissions

### "This is your home folder. LOW can read everything in it."

LOW asks before it works in a very broad folder: your home folder, `/`, a drive's root,
`/Users` or `/home`, and the top-level Desktop, Documents and Downloads. **Use a scratch
folder** (the default) starts in a new empty folder and says where; **Work here** starts
in the folder and is remembered; **Cancel** starts nothing. The better answer is usually
to `cd` into a project folder first. `low -p` never asks and prints
`low: working in your home folder (~); LOW can read everything in it` on stderr.

To be asked again after Work here, remove the folder's line under `[work_here]` in
`acks.toml` in the state folder ([trust.md](trust.md#very-broad-folders)).

### "Trust this folder?"

LOW asks before the first session in a folder that has its own LOW files: a
`.low/settings.toml` or `.low/settings.local.toml`, a `.low/commands` folder, or a
`LOW.md` or `AGENTS.md` that imports other files with `@path` lines. Anyone could have
written them, so LOW uses them only when you say yes. "No" is the default.

- To change the answer later: Settings › Projects (in the apps, `/settings projects` in
  the terminal), or edit `trust.toml` in the state folder.
- It asks again when a trusted folder's MCP servers or hooks change ("This folder's
  commands for LOW changed since you trusted it:").
- `low -p` never asks: an undecided folder is not trusted, so its settings, commands and
  MCP servers are not used. Answer once in the terminal or the app first.

See [trust.md](trust.md).

### A project's settings are ignored, or a session does not start

- **Ignored**: the folder is not trusted. Trust it (above).
- **"invalid config in …/.low/settings.toml: … belongs in config.toml, not here"**: a
  project file may hold only what belongs to a session (the default model and effort,
  `[permissions]`, `[context]`, `[memory]`, `[anthropic]`, MCP servers and hooks).
  `[ui]`, `[app]`, `[local]`, `[providers]` and `[keys]` go in your own `config.toml`.
  A trusted folder's sessions do not start until the file is fixed.

### A tool call was denied

The model reads why in the tool's result:

| Message | Why | What to do |
|---|---|---|
| "Permission denied: blocked by the rule `…`" | A `deny` rule of yours or the project's | Change the rule ([config.md](config.md#permissions)) |
| "Permission denied: … holds …; LOW never touches it" | A credential store (`~/.ssh`, `~/.aws`, the keychain, …) | Nothing: LOW never reads or writes these |
| "Permission denied: … is outside the workspace; writes must stay inside …" | Edits outside the project are refused in every mode | Add the folder to `[permissions] add_dirs`, or start LOW in a folder that holds both |
| "Permission denied: plan mode: no edits yet. …" | Plan mode | Approve the plan, or change mode (Shift+Tab, `/mode`) |
| "The user denied `…`." | You chose Deny | |

A read of an `.env` file needs a rule that names it, such as `read(.env)`. See
[permissions.md](permissions.md).

### `low -p` exits with status 2

Nobody can approve a tool call in a headless run, so a call that would ask is refused:

```text
Permission needed for `…`; this headless run can't ask (rerun with --mode accept-edits or --allow '…').
```

Rerun with the mode or the rules the message names, for example
`--mode accept-edits --allow 'bash(cargo test*)'`. The JSON output's
`permission_denials` counts them. Status 2 also means a file given to `--attach` could not
be sent; the reason is on stderr ([cli.md](cli.md#exit-status)).

### `auto` or Allow everything is refused

- "auto mode needs the OS sandbox on and checked (Settings › Permissions), or
  --dangerously-auto": turn the sandbox on (`[sandbox] enabled = true`) and let its check
  pass (`low doctor`), or pass `--dangerously-auto`.
- "Allow everything needs its confirmation in this project first (the mode picker asks),
  or --dangerously-allow-all": choose it once in the mode picker (`/mode allow-all`), which
  asks for the confirmation.
- "a run without a person to confirm Allow everything needs --dangerously-allow-all": in
  `low -p`, add `--dangerously-allow-all`.

`permissions.default_mode = "allow-all"` is a config error: Allow everything is never a
default.

## The OS sandbox

The sandbox is off until you turn it on (`[sandbox] enabled = true`); then the commands
the agent runs go through the operating system's sandbox ([sandbox.md](sandbox.md)). Each
session says beside its mode whether its own commands run inside it ("sandbox on",
"sandbox off", …): a session keeps the sandbox it was opened with, so after you change
Settings, open a new session. `low doctor` says first whether commands run inside it now,
then checks it: `sandbox: on · commands run inside seatbelt · network off` and `check:
seatbelt · verified (14 probes) · network off`, or the probes that failed and what to do.

| Message | What to do |
|---|---|
| "The sandbox check failed (…); commands are not run. Turn the sandbox off in Settings › Permissions or see `low doctor`." | LOW never runs commands unsandboxed when the check fails. Run `low doctor` to see the failing probe, then fix it, or turn the sandbox off. |
| "the sandbox did not start (…); commands are not run until its check passes again (`low doctor`)" | The wrapper failed at run time. Run `low doctor`, or Settings › Permissions › Sandbox › Check again. |
| "[sandbox] This command was kept from writing outside the project or from using the network. If the task needs that, run it again with outside_sandbox: true; the user may be asked first." | The command needed a folder or the network the sandbox keeps it from. Add the folder to `[permissions] add_dirs`, set `[sandbox] network = true`, or approve the model's request to run it outside the sandbox ("this pattern" allows the same pattern to leave it for the session; Allow everything does not ask unless `always_ask_to_leave` is set). Its row then says "outside the sandbox". |
| "[sandbox] This tool tried to start its own sandbox, which cannot run inside LOW's; look for a flag that turns it off (swift build --disable-sandbox)." | Use the tool's flag that turns its own sandbox off |
| "Install bubblewrap (apt install bubblewrap). Until then commands run unsandboxed; auto mode needs --dangerously-auto." | Linux without bubblewrap: install it |
| "Ubuntu limits user namespaces: sudo apt install apparmor-profiles, then …" | Ubuntu 24.04 and later: load bubblewrap's AppArmor profile as the message says ([sandbox.md](sandbox.md#linux-bubblewrap-then-landlock)) |
| "[sandbox] The allowlist blocked: registry.npmjs.org." | In allowlist mode the command reached for a domain that is not allowed, and nobody could be asked (a background command, a sub-agent, `low -p`) or the question went unanswered for 30 s. Turn on the set that holds it, or add it to Other domains, in Settings › Permissions › Sandbox ([sandbox.md](sandbox.md#the-network-allowlist)). |
| "[sandbox] The allowlist blocked: example.internal resolves to 10.0.0.5, an address on this computer or its network. To allow it, add the address itself." | A domain cannot lead to your own computer or network. Add the address (`10.0.0.5`, or with its port) to Other domains. |
| "[sandbox] This command tried to reach the network directly. In allowlist mode only programs that use the proxy get through." | The program ignores `HTTPS_PROXY` and `ALL_PROXY`, or uses SSH (git over SSH). Use its HTTPS form, give it the proxy, or set the network to On for this work. |
| "The allowlist needs bubblewrap." | Linux on Landlock cannot hold commands to the proxy. Install bubblewrap (and on Ubuntu its AppArmor profile, above), or choose On or Off. |

LOW's proxy connects to an allowed domain directly, not through a proxy of your own
(`HTTPS_PROXY`), so where the network needs that proxy, the allowlist cannot reach out.

Tools that keep caches in your home folder (cargo updating `~/.cargo`, npm writing
`~/.npm`) cannot write them from inside the sandbox on macOS. LOW points compilers' module
caches and Go's build cache to the project's own cache folder
([sandbox.md](sandbox.md#tool-caches)); `swift build` needs `--disable-sandbox`.

**On Windows** LOW has no OS sandbox for commands yet: the status says it is not
available ("LOW has no OS sandbox on Windows yet"), commands run with your own rights in a
Job object, `auto` needs `--dangerously-auto`, and the allowlist is not offered. For full
isolation, run LOW inside WSL 2 ([sandbox.md](sandbox.md#windows)).

**Attached-file readers.** `low doctor` prints how they are held (`readers: seatbelt`,
`readers: bubblewrap + landlock ABI 5 + seccomp`, `readers: appcontainer + job`). `readers:
no sandbox (the process boundary only): <why>` means the sandbox could not start here (no
`sandbox-exec`, user namespaces refused, a kernel without Landlock, an AppContainer
Windows refused); the readers then run in their own short-lived process only, and work as
before ([sandbox.md](sandbox.md#the-reader-child)).

## Commands and shells

`low doctor` names the shell commands run in: `shell: bash 5.2.37 · /bin/bash`, or on
Windows `shell: Git Bash 2.47.1 · C:\Program Files\Git\bin\bash.exe`.
[permissions.md](permissions.md#how-a-command-runs) says how LOW chooses it and starts it.

| Problem | What to do |
|---|---|
| On Windows, commands run in PowerShell, and you want Git Bash | LOW did not find Git for Windows. Install it ([install.md](install.md#windows)), or set `[shell] path` to its `bin\bash.exe`. |
| `[shell] windows = "git-bash" was not found; set [shell] path to where it is` (in `low doctor`) | The shell you chose is not where LOW looks, so another runs. Set `[shell] path` (Settings › Advanced › Commands › Where the shell is). |
| "[shell] PowerShell's execution policy stopped a script. "npm.cmd test" runs the same thing." | Your execution policy does not let PowerShell run `npm.ps1` and the like. Use the `.cmd` the line names; the model reads the line too. LOW leaves the policy alone: `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned` changes it, if you want that. |
| On Windows, a command written for bash fails in PowerShell or cmd | The model is told which shell it writes for. Git Bash runs POSIX commands; choose it with `[shell] windows = "git-bash"`. A change applies from a session's next context (`/clear`, a compaction or a change of model). |
| "[timed out after 600s; process killed] The longest a command may run here is 600 s; …" | Raise The longest a command may ask for (`[shell] max_timeout_secs`, up to 3600) in Settings › Advanced › Commands, or let the model run it in the background ([agents.md](agents.md#background-commands)). |
| "8 background commands already run in this session; stop one with bash_kill first." | Stop one in the Agents tab (or `s` on the terminal's Agents screen), or raise Background commands at once (`[shell] background_max`). |

## MCP servers

`low mcp list` shows each server's state without starting it, and `low mcp refresh <name>`
starts it and lists its tools, with the error if it fails. In the apps and the terminal's
Settings, MCP servers › Show log shows the server's last stderr lines.

| State or message | What to do |
|---|---|
| "could not start `npx`: it is not on the PATH (…)" | Install the program, or give its full path in `command`. Started from the desktop, the apps read your login shell's `PATH` to find it. |
| "MCP server `x` did not start: …" | Read the reason; run the server's command by hand to see its own error |
| "it did not answer within 30 s" | It is slow to start (an `npx` download, say). Raise `start_timeout_secs`. |
| "the server stopped unexpectedly 3 times in 5 minutes; use Refresh tools to start it again" | Fix what makes it crash (Show log), then `low mcp refresh <name>` |
| "Needs a key: use Set key, or `low mcp key <name>`" | `low mcp key <name>` |
| "Needs a key: the saved key was for …" | The server's address or command changed, so its key is not sent. Save the key again. |
| "Asks for OAuth sign-in, which LOW does not do yet" | Use a token or API key instead, if the server takes one ([mcp.md](mcp.md#keys)) |
| "Needs trust": "Trust this project to use its MCP servers." or "The project's commands changed since you trusted it." | Trust the folder (above) |
| "Hidden by your server of the same name" | Your own server of that name wins. Rename one. |
| "the server wrote more than 100 lines on stdout that are not MCP messages" | The server logs to stdout. Make it log to stderr. |
| "set either `command` or `url`, not both", "`url` must be https, not http" | Fix its `[mcp.servers.<name>]` entry. Plain `http` works only for `localhost` and `127.0.0.1`. |
| "the header `…` looks like a secret; save it with Set key instead" | Move the token out of `headers` or `env` and save it with `low mcp key` |

## Sessions

| Message | What to do |
|---|---|
| "no session `x` in this folder (see `low sessions`)" | Sessions are found per folder: run the command in the folder the session worked in, or give the path of its `.jsonl` log |
| "`x` matches 3 sessions; give more of the id" | Type more of the id |
| "no previous session in this folder" | `low -c` found none here; start one with `low` |
| "this session is already open in another LOW window (process …, terminal)" | Close it there, or move it with `/app`. A lock left by a process that has ended does not count. |
| "low: found no LOW app; install low-app next to low, or on PATH" | `/app` needs the desktop app installed |
| "The folder ~/code/api-server was not found." | The apps: **Locate…** where the project is now, or **Remove the project** |

Each session's log is `sessions/<project>/<id>.jsonl` in the state folder. `low export <id>`
prints one as Markdown.

## The terminal's display

| Problem | What to do |
|---|---|
| Boxes or question marks instead of dots and lines | Set a UTF-8 locale, or `LOW_ASCII=1`. LOW switches to ASCII by itself when `LC_ALL`, `LC_CTYPE` or `LANG` names another character set. |
| Colours look wrong | `COLORTERM=truecolor` if your terminal has true colour; `NO_COLOR=1` for the terminal's own colours |
| You cannot select text | Hold Shift (Option in Terminal and iTerm2) while you drag, or turn the mouse off: `/mouse off`, `[ui] mouse = false`, or `LOW_TUI_MOUSE=0` |
| A shortcut with Ctrl+, does nothing | Most terminals do not pass it on. Give the action a key your terminal sends in `[keys]` ([keys.md](keys.md)). |
| The launch animation is in the way | `[ui] intro = "never"`, or `LOW_INTRO=0`. Any key ends it. |

## The desktop app

- **"LOW cannot read its settings"**: `config.toml` does not parse (below). While the app
  runs, the same problem is a banner, "config.toml has an error on line 14: …", with
  **Open config.toml** and **Reload**.
- **The window stays blank or draws badly** (the egui `low-app`): try the other renderer
  with `LOW_RENDERER=glow` or `LOW_RENDERER=wgpu`, or `[app] renderer` in `config.toml`.
  "auto" is `wgpu` on macOS and OpenGL elsewhere; the Linux build has OpenGL only.
- **MCP servers or hooks cannot find `npx`, `node` or `uv`**: started from the desktop,
  the app reads your login shell's `PATH` once at start. Make sure your shell's startup
  files put the program on `PATH`, or use its full path.
- **macOS asks for your password for the keychain** (again after each update of an
  unsigned app): keep keys in a file instead, below.

## Keys and the keychain

Saved keys and ChatGPT sign-ins go to the OS keychain (the macOS Keychain, Windows
Credential Manager, the Secret Service on Linux), else to `credentials.toml` in the config
folder (readable only by you on macOS and Linux).

- **To stop keychain prompts**, set `[secrets] store = "file"` (or
  `low settings set secrets.store file`), then save your keys again with `low auth set`
  and sign in to ChatGPT again: keys in the keychain are not read any more.
  `LOW_KEYCHAIN=off` does the same for one run.
- "note: the system keychain could not be used (…)": there is no usable keychain (often a
  Linux server without the Secret Service), so the key went to `credentials.toml`.

## `config.toml` does not parse

```text
low: invalid config in …/.config/low/config.toml: TOML parse error at line 14, column 9 …
```

Open the file in an editor and fix the line it names. Every command that reads the config
stops until then, `low doctor` included. `low update` does not read it, so an update still
works. A value LOW does not take is an error too, with the key named: for example
`[app] check_updates` other than `"never"`, or `permissions.default_mode = "allow-all"`.

## Logs

| What | Where |
|---|---|
| `low`'s own log | Off by default. Run with `LOW_LOG=debug` (or a filter such as `low_core=debug`); it goes to `logs/low.log` in the state folder |
| `low host` (the Mac app's engine) | stderr, at `LOW_LOG`'s level, warnings by default; the Mac app shows its last lines when the host stops |
| llama-server | `logs/server-<model>-<time>.log` in the state folder; the model manager's **Server log** |
| MCP servers | their stderr, in Settings › MCP servers › Show log |
| Sessions | `sessions/<project>/<id>.jsonl` in the state folder |

The state folder is `~/.local/state/low/` on macOS and Linux and
`%LOCALAPPDATA%\low\state\` on Windows, or `$LOW_HOME/state` ([files.md](files.md#the-state-folder)).
Logs and sessions can hold your prompts, file contents and folder paths. Read them before
you share them.

## Resetting settings safely

Go from the smallest change to the largest. None of these touch your sessions or models.

| To reset | Do this |
|---|---|
| One setting | `low settings unset KEY` (add `--local` for this project's own file). `low settings list --changed` shows what differs from the defaults. |
| Everything in `config.toml` | Move it aside, then run `low setup`: `mv ~/.config/low/config.toml ~/.config/low/config.toml.bak`. Your keys and sign-ins stay. |
| The theme and reasoning display | Remove `ui.toml` in the state folder |
| A folder's trust answer | Settings › Projects, or its line in `trust.toml` in the state folder |
| "Work here" for a broad folder | Its line under `[work_here]` in `acks.toml` in the state folder |
| Allow everything's confirmations | Settings › Permissions › Forget confirmations |
| A saved key, a sign-in | `low auth rm <provider>`, `low auth logout <provider>` |
| The usage totals | `low usage rebuild` (add `--from-logs` to read the session logs again) |
| What LOW read from model files | Delete `gguf-meta.json` in the cache folder; LOW reads the headers again |
| The sandbox's last check | Settings › Permissions › Sandbox › Check again, or `low doctor` |

Do not delete `credentials.toml` by hand while LOW runs; use `low auth` instead. To see
whether a problem comes from your settings at all, run LOW with a fresh `LOW_HOME`
([Start here](#start-here)).

## Reporting a bug

Search the [existing issues](https://github.com/mayankhansraj12/LOW/issues) first, then
open a [new issue](https://github.com/mayankhansraj12/LOW/issues/new/choose) with the bug
report form. It asks for:

- what you did, what you expected, and what happened, with steps to reproduce;
- where it happened: the terminal (`low`), `low -p`, LOW.app, `low-app`, the apps'
  terminal view, or the install script and `low update`;
- your operating system, and `low --version`;
- the provider and model, as `provider/model`, and for a local model `llama-server
  --version`;
- the output of `low doctor`. It holds no keys, but it shows folder paths;
- a log, from running with `LOW_LOG=debug`.

Remove keys, tokens and anything personal from what you post. Questions and ideas go to
[Discussions](https://github.com/mayankhansraj12/LOW/discussions). A security problem
goes through [Report a vulnerability](https://github.com/mayankhansraj12/LOW/security/advisories/new),
never a public issue ([SECURITY.md](../SECURITY.md)).
