# Command-line reference

LOW has two programs:

- `low`, the terminal command: the terminal interface, one-off prompts for scripts, and
  every command below;
- `low-app`, the desktop app for Windows, Linux and macOS ([app.md](app.md)). On macOS 14
  and later the native `LOW.app` carries its own `low` ([mac-app.md](mac-app.md)).

`low --help` lists the commands, and `low <command> --help` (or `low help <command>`)
shows one command's options. `low --version` prints the version.

## At a glance

```sh
low                                  # the terminal interface in this folder
low -p "what does this project do?"  # one prompt; the answer on stdout
low setup                            # choose where models run and write config.toml
low doctor                           # check the installation
```

| Command | What it does |
|---|---|
| (none) | Opens the terminal interface ([below](#low-with-no-command)) |
| `-p PROMPT` | Runs one prompt without the interface and prints the answer ([below](#low--p-one-prompt-from-a-script)) |
| [`setup`](#low-setup) | Chooses where models run (this computer or a cloud API) and writes the config |
| [`doctor`](#low-doctor) | Checks the installation: paths, hardware, llama-server, providers, the sandbox, MCP servers |
| [`tui`](#low-tui) | Opens the terminal interface, whatever `[ui] frontend` says |
| [`app`](#low-app-and-low-gui) (alias `gui`) | Opens the LOW app: the one running, or starts it |
| [`auth`](#low-auth) | Saves or checks API keys, or signs in with ChatGPT |
| [`sessions`](#sessions) | Lists this folder's saved sessions, forks or exports one |
| [`export`](#low-export) | Exports a session as Markdown or JSON |
| [`local`](#low-local) | Manages local GGUF models (llama.cpp) |
| [`mcp`](#low-mcp) | Lists MCP servers, lists their tools again, or saves their keys |
| [`usage`](#low-usage) | Tokens and cost over time, kept on this computer |
| [`settings`](#low-settings) | Settings, the model manager and Usage in the terminal, or one setting from a script |
| [`update`](#low-update) | Installs the latest release of `low` in place of this one |
| [`host`](#low-host) | Serves the app protocol for the Mac app (hidden from `--help`) |

## Options

These options go before or after the command (`low -m local/granite-4.2-3b`, `low app -m
...`). Each matters only where the table says.

| Option | Value | Default | Used by | What it does |
|---|---|---|---|---|
| `-m`, `--model` | `PROVIDER/MODEL` | `default_model` in `config.toml` | `low`, `-p`, `app`, `usage` | The model to use. `anthropic` or `claude` alone is Anthropic's default model; `chatgpt` alone is the first model your plan lists. With `--base-url` it is the server's own model name. `low app` passes it only to an app it starts. `low usage` filters by it. |
| `--base-url` | `URL` | | `low`, `-p` | Talks to an OpenAI-compatible server directly (llama-server, Ollama, LM Studio, vLLM), with no configuration. Without `-m`, the first model the server lists. |
| `--api-key-env` | `VAR` | | `low`, `-p` | The environment variable that holds the key for `--base-url`. |
| `--effort` | `off`, `low`, `medium`, `high`, `xhigh`, `max` | `default_effort`, else the model's own | `low`, `-p` | How hard the model thinks. `none`, `med` and `x-high` are accepted too. A level the model lacks becomes the nearest one below. |
| `--profile` | `ID` | `low` | `low`, `-p` | Runs as one of your own profiles ([profiles.md](profiles.md)). |
| `--mode` | `plan`, `ask`, `accept-edits`, `auto`, `allow-all` | `permissions.default_mode` (`ask`) | `low`, `-p` | The permission mode ([permissions.md](permissions.md)). `default`, `edits`, `bypass` and `yolo` are accepted too. |
| `--allow` | `RULE` | | `low`, `-p` | Allows a tool call pattern without asking, such as `bash(cargo test*)` or `mcp(tracker:create_*)`. Repeat it for more rules. |
| `--dangerously-auto` | | off | `low`, `-p`, `host` | Permits `auto` mode without the OS sandbox's check. In this mode `fetch` and MCP tools run without asking too. |
| `--dangerously-allow-all` | | off | `low`, `-p` | Permits `allow-all` without the project's confirmation. A headless run (`-p --mode allow-all`) needs it. Implies `--dangerously-auto`. |
| `-c`, `--continue` | | | `low`, `-p`, `app` | Continues the most recent session in this folder. |
| `-r`, `--resume` | `ID` | | `low`, `-p`, `app` | Resumes a saved session: its id, a unique start of it, or the path of its `.jsonl` log. |

These go before the command, or with no command at all:

| Option | Value | Default | Used by | What it does |
|---|---|---|---|---|
| `-p`, `--print` | `PROMPT` | | | Runs one prompt and prints the answer ([below](#low--p-one-prompt-from-a-script)). |
| `--output-format` | `text`, `json`, `stream-json` | `text` | `-p` | How `-p` prints. |
| `--attach` | `PATH` or `PATH:3-5` | | `-p` | Attaches a file to the prompt. Repeatable. |
| `--show-thinking` | | off | `-p` | Prints the model's reasoning to stderr in `text` format. |
| `--no-tools` | | off | `-p` | Plain chat: one request, no tools, no session. |
| `--system` | `TEXT` | | `low`, `-p` | Extra system prompt text. |
| `--max-tokens` | `N` | `32000` for a Claude model on Anthropic's API, else `8192` | `low`, `-p` | The most output tokens per model request. Anthropic's API is given at most the model's own limit; the ChatGPT plan's route sends none. |
| `--max-steps` | `N` | `[agent] max_steps` (200) | `low`, `-p` | The most model requests for one message. At the limit the model is asked once more, without running tools, what is done and what is not. |
| `-h`, `--help` | | | all | Prints help. |
| `-V`, `--version` | | | all | Prints `low` and its version. |

A wrong option or value stops `low` before it does anything, with exit status 2.

## `low` with no command

`low` opens the terminal interface ([tui.md](tui.md)) on a new session in the current
folder. Before it does:

1. With `[ui] frontend = "app"` (or `"gui"`) in `config.toml`, it acts as `low app`
   instead. `low tui` always opens the terminal.
2. With no `config.toml` yet, and no `-m`, `--base-url`, `-r` or `-c`, it says "Welcome to
   LOW. No model is set up yet." and offers to run `low setup`.
3. It needs an interactive terminal. With stdin or stdout redirected it stops with "the
   terminal interface needs an interactive terminal; use `low app`, or `low -p "..."` in
   scripts".
4. In a very broad folder (your home folder, `/`, the top-level Desktop, Documents or
   Downloads) it asks where to work: **Use a scratch folder** (the default), **Work here**
   or **Cancel**. A resumed session that lives there does not ask
   ([trust.md](trust.md#very-broad-folders)).
5. In a folder with its own settings or commands that you have not answered for, it asks
   `Trust ~/code/website? [y/N]` ([trust.md](trust.md#trusting-a-folder)).
6. A trusted folder's `default_model` wins over `config.toml`'s when you gave no `-m`.
7. With `[sandbox] enabled = true` and no cached result, the sandbox's check runs once
   (about a second), so the session knows whether `auto` mode is offered.

A local model loads when you send the first message, not when `low` opens. When you quit,
`low` stops the local models it started (with `keep_alive = "session"`, the default) and
the MCP servers. `/app` hands the session to the app instead ([app.md](app.md#low-app)).

```sh
low                         # a new session
low -c                      # the latest session in this folder
low --resume 20261128-1934  # a saved session, by a unique start of its id
low -m anthropic/claude-opus-5-5 --effort high
low --base-url http://127.0.0.1:8080/v1     # a llama-server you started yourself
```

## `low -p`: one prompt from a script

`low -p PROMPT` sends one prompt, runs the agent's tools as the permission mode allows,
prints the answer and exits. It never opens the interface and never asks a question.

```sh
low -p "summarise the last commit"
git diff | low -p "review this diff"                  # stdin is added to the prompt
low -p "what is in this report?" --attach report.pdf:1-3
low -p "run the tests and fix what fails" --mode accept-edits --allow 'bash(cargo test*)'
low -p "list the TODOs" --output-format json | jq -r .result
```

- **Input.** Piped stdin is added after the prompt, separated by a blank line. A pipe that
  stays open with nothing in it (cron, CI, an IDE task) is not waited for.
- **Output.** In `text` format the answer goes to stdout. Tool steps, notices, read
  progress and web searches go to stderr, and so does a closing line of statistics when
  stderr is a terminal. `--show-thinking` adds the model's reasoning to stderr.
- **Sessions.** A `-p` run is a session like any other: `-c` and `--resume` continue one,
  and `low --resume <session_id>` continues it in the terminal afterwards.
- **Questions it would ask.** A `-p` run never asks for permission, trust or a broad
  folder. An undecided folder is not trusted. In a very broad folder it goes on and says
  so on stderr: `low: working in your home folder (~); LOW can read everything in it`.
- **Permissions.** A tool call that would ask is refused, and the model reads why:
  "Permission needed for `…`; this headless run can't ask (rerun with --mode accept-edits
  or --allow '…')", with the rule that would allow it. The run then exits with status 2.
  Allow what the task needs with `--mode` and `--allow`. `--mode auto` needs the OS sandbox checked,
  or `--dangerously-auto`; `--mode allow-all` needs `--dangerously-allow-all`.
- **Local models.** A local model loads at once, since `-p` sends straight away. With
  `keep_alive = "session"`, a server this run started stops when it ends.
- **Attached files.** `--attach PATH` sends an image, a PDF, a document, a spreadsheet or
  a text file with the prompt ([attachments.md](attachments.md)). `PATH:3-5` sends pages
  (or lines) 3 to 5, and `PATH:7` one. `~/` is your home folder. A file that cannot go
  stops the run before any request, with the reason and exit status 2. `--attach` without
  `-p` is refused: use `/attach` in the terminal interface.
- **`--no-tools`.** One plain request with no tools, no session and no permission checks.
  `--system`, `--max-tokens`, `--effort` and `--attach` still apply. If the model asks
  for a tool anyway, stderr says so and the answer ends there.

### Output formats

| `--output-format` | What `low -p` prints |
|---|---|
| `text` | The answer, as it streams |
| `json` | One JSON object when the turn ends |
| `stream-json` | Each event as one line of JSON while it streams, and nothing else |

The `json` object has these fields:

| Field | What |
|---|---|
| `result` | The answer's text |
| `session_id` | The session, for `--resume` (not with `--no-tools`) |
| `model` | `provider/model` |
| `stop_reason` | Why the turn ended |
| `num_requests` | Model requests in the turn (not with `--no-tools`) |
| `usage`, `timings` | Tokens, and the server's timings where it reports them |
| `duration_ms` | The turn's wall time (not with `--no-tools`) |
| `permission_denials` | Tool calls refused because nobody could approve them (not with `--no-tools`) |
| `thinking` | The model's reasoning (`--no-tools` only) |
| `is_error` | Whether the turn ended in an error |
| `files` | With `--attach`: each file's `name`, `kind`, how it was `sent` and its `tokens` |

### Exit status

| Status | When |
|---|---|
| 0 | The turn finished |
| 1 | An error: no model configured, a missing key, a provider error, a full context, a config file that does not parse |
| 2 | A tool call needed permission and nobody could give it; a file given to `--attach` could not go; `--attach` without `-p`; a wrong option |
| 3 | The model refused to answer |
| 130 | Interrupted with Ctrl+C. The first Ctrl+C stops the turn; a second one exits at once |

## `low setup`

```sh
low setup
```

Asks where models run and writes `config.toml`: a local model on this computer (with
llama.cpp), your ChatGPT plan, Anthropic, OpenAI, OpenRouter, Venice, Ollama running on this
computer, or another OpenAI-compatible server. It saves the key or signs you in, sets
`default_model`, and, when it finds the LOW app (around or beside `low`, or on your
`PATH`), asks which interface plain `low` opens. Run it again at any time; it shows the current default model first.

It asks questions, so it needs a terminal. In scripts, save keys with `low auth set` and
edit `config.toml`, or use `low settings set`.

## `low auth`

Keys and sign-ins are kept out of `config.toml`: in the OS keychain, or in
`credentials.toml` (readable only by you) with `[secrets] store = "file"`,
`LOW_KEYCHAIN=off`, or no keychain ([providers.md](providers.md#how-keys-are-stored)).

| Command | What it does |
|---|---|
| `low auth set PROVIDER` | Saves an API key. It is read without echo, or from stdin when stdin is not a terminal. |
| `low auth status` | Shows which providers have a key or a sign-in, and where each comes from. |
| `low auth rm PROVIDER` | Removes a saved key. |
| `low auth login [PROVIDER]` | Signs in with ChatGPT in the browser, so requests use your ChatGPT plan. `PROVIDER` defaults to `chatgpt`. |
| `low auth logout [PROVIDER]` | Revokes LOW's ChatGPT tokens at OpenAI and forgets them here. `PROVIDER` defaults to `chatgpt`. |

`PROVIDER` is a provider id: `anthropic`, `openai`, `openrouter`, `venice`, or a `[providers.<id>]`
of yours. `set` and `rm` refuse a sign-in provider, and `login` and `logout` refuse one
that takes a key; each says which command to use instead.

```sh
low auth set anthropic                      # typed, hidden
printf '%s\n' "$OPENAI_KEY" | low auth set openai
low auth status
```

`low auth status` lists `anthropic`, `openai`, `openrouter`, `venice` and your configured providers
("key from $ANTHROPIC_API_KEY", "key from credentials.toml", "no key (set
OPENROUTER_API_KEY or run `low auth set openrouter`)"), then each ChatGPT sign-in
("signed in as you@example.com · ChatGPT plan", "sign-in expired …", "not signed in …").
A key in the provider's environment variable wins over a saved one.

### `low auth login`

| Option | What it does |
|---|---|
| `--as NAME` | Adds another ChatGPT account or workspace as the provider `chatgpt-NAME`, and writes its `[providers.chatgpt-NAME]` section |
| `--consent` | Asks OpenAI's consent page again, to turn on ChatGPT plan use |
| `--fresh` (alias `--new`) | Registers LOW with OpenAI again instead of reusing the saved registration |
| `--no-browser` | Prints the sign-in page's address and opens no browser |

The sign-in waits for the browser on a local page, `http://127.0.0.1:<port>/auth/callback`
(`LOW_AUTH_PORT` picks the port). Ctrl+C cancels the wait. See
[providers.md](providers.md#your-chatgpt-plan) for what is kept and where.

```sh
low auth login                    # the built-in chatgpt provider
low auth login chatgpt --as work  # a second account, as chatgpt-work
low auth login --consent          # turn plan use on after declining it
low auth logout chatgpt-work
```

Claude needs an API key: Anthropic does not allow third-party apps to use the claude.ai
sign-in.

## Sessions

Sessions are listed and found per folder: run these in the folder the session worked in.
Wherever a command takes a session `ID`, a unique start of the id works too, and so does
the path of a session's `.jsonl` log.

### `low sessions`

```sh
low sessions
```

Lists the 30 most recent sessions of this folder: id, when it last changed, its turns and
its title. Resume one with `low --resume ID`, or the latest with `low -c`.

### `low sessions fork`

```sh
low sessions fork ID [--at ITEM]
```

Copies a saved session into a new one with the same model and profile, so the fork's
first request reads the parent's prompt cache. `--at ITEM` keeps the conversation up to
that item; without it, all of it. It prints the new id and the command that resumes it.

### `low export`

```sh
low export ID [--format md|json] [--files DIR]
low sessions export ID [--format md|json] [--files DIR]
```

Prints a session as Markdown (`md`, the default) or JSON (`json`: `id`, `title`, `model`,
`items`, `stats`) on stdout. `--files DIR` also copies the files the session's messages
attached into `DIR`, named by turn and number (`6-1-report.pdf`); a file the store no
longer holds is named on stderr. The two commands are the same.

```sh
low export 20261128-1934 > session.md
low sessions export 20261128 --format json --files ./attached > session.json
```

## `low local`

Manages local GGUF models, which LOW runs with llama.cpp's `llama-server`
([local-models.md](local-models.md)). `MODEL` is a configured model's id (`local/<id>`
without `local/`) or, where the table says so, the path of a `.gguf` file.

| Command | What it does |
|---|---|
| `low local catalog` | Suggested models to download, and whether each fits this machine |
| `low local pull REPO` | Downloads a GGUF model from Hugging Face and adds it to `config.toml` |
| `low local list` (alias `ls`) | Configured and downloaded models, partial downloads included |
| `low local inspect MODEL` | What a model needs in memory, from its file's metadata only. `MODEL` may be a path. |
| `low local plan MODEL` | The settings LOW would use to run the model on this machine, and why. `MODEL` may be a path. |
| `low local run MODEL` | Starts the model in the background with `llama-server`. `MODEL` may be a path. |
| `low local ps` | Running models: id, process, address, context and log file |
| `low local stop MODEL` | Stops a running model |
| `low local stop --all` | Stops every model LOW started |
| `low local bench MODEL` | Measures prompt reading and generation speed, and saves them as `read_tps` and `gen_tps` |

### `low local pull`

```sh
low local pull REPO [--rev REV] [--list] [-y] [--id ID] [--no-register]
```

`REPO` is a catalog id (`low local catalog`), `owner/name`, `owner/name:QUANT` (one
quantisation, such as `Q4_K_M`), `owner/name:FILE`, or a `huggingface.co` link.

| Option | Default | What it does |
|---|---|---|
| `--rev REV` | `main` | A branch, tag or commit |
| `--list` | | Only shows the files and how each would run on this machine |
| `-y`, `--yes` | | Takes the recommended file without asking |
| `--id ID` | from the file name | The id to register the model under, used as `local/<ID>` |
| `--no-register` | | Downloads only, and leaves `config.toml` alone |

With several files and a terminal, `pull` asks which to take. Without a terminal it needs
`:QUANT` or `--yes`. A download resumes when you run the same command again. `HF_TOKEN`
opens gated and private repositories, and `HF_ENDPOINT` points at a mirror.

```sh
low local pull bonsai-2.5-27b
low local pull prism-ml/Ternary-Bonsai-2.5-27B-GGUF --list
low local pull org/Model-GGUF:Q4_K_M --id model-q4
low local pull https://huggingface.co/org/Model-GGUF/blob/main/Model-Q8_0.gguf
```

### `low local plan` and `low local run`

```sh
low local plan MODEL [--ctx N] [--kv f16|q8_0|q4_0]
low local run MODEL [--ctx N] [--kv f16|q8_0|q4_0] [--port PORT]
```

| Option | Default | What it does |
|---|---|---|
| `--ctx N` | automatic | The context size to aim for, in tokens |
| `--kv TYPE` | automatic | The KV cache type: `f16`, `q8_0` or `q4_0` |
| `--port PORT` | `[local] port`, else a free port | `run` only: a fixed port |

`plan` exits with status 2 when the model does not fit. `run` refuses a model that does
not fit and says how much memory it needs. Once the server answers, `run` prints its
address and how to try and stop it:

```text
ready in 9.1s · http://127.0.0.1:52811/v1 · context 65536
  try:   low -p "hello" --model local/bonsai-2.5-27b
  stop:  low local stop bonsai-2.5-27b
```

The server keeps running after `low local run` returns. Stop it with `low local stop`.

## `low mcp`

Lists and manages the MCP servers in `config.toml` and in this folder's trusted project
files ([mcp.md](mcp.md)).

| Command | What it does |
|---|---|
| `low mcp list` | Every server, where it is configured, how LOW reaches it, its state and its command line or URL. Starts nothing. |
| `low mcp refresh NAME` | Starts the server, lists its tools again, and prints each tool and whether it is offered |
| `low mcp key NAME` | Saves the server's key, read without echo, or from stdin when stdin is not a terminal |
| `low mcp key NAME --remove` | Removes the saved key |

`NAME` is the server's name in `[mcp.servers.<name>]`.

## `low usage`

Tokens and cost over time, from the usage history on this computer ([usage.md](usage.md)).

```sh
low usage [--day | --week | --month | --year | --all] [--from DATE] [--to DATE]
          [--by day|week|month|project|model|provider|kind|session]
          [--project PATH] [-m PROVIDER/MODEL] [--provider ID] [--kind KIND] [--session ID]
          [--records] [--reprice] [--format table|json|csv]
low usage prices [--format table|json|toml] [--update]
low usage rebuild [--from-logs]
```

| Option | Default | What it does |
|---|---|---|
| `--day`, `--week`, `--month`, `--year`, `--all` | `--week` | Today, the last 7, 30 or 365 days, or everything |
| `--from DATE`, `--to DATE` | `--to` is today | The first and last day, `YYYY-MM-DD`, both included |
| `--by` | `model` | How rows are grouped |
| `--project PATH` | | Only this project folder; `.` is the current one |
| `-m`, `--model` | | Only this `provider/model` |
| `--provider ID` | | Only this provider |
| `--kind` | | Only `turn`, `compaction`, `sub-agent`, `prewarm` or `bench` requests |
| `--session ID` | | Only this session and its sub-agents |
| `--records` | | Lists the requests themselves, newest first |
| `--reprice` | | Adds what the same tokens cost at today's prices |
| `--format` | `table` | `table`, `json` or `csv` |

`low usage prices` prints the prices LOW costs requests with: yours, fetched, and LOW's
own. `--format toml` prints them as `[[prices]]` rows to copy into `config.toml`, and
`--update` asks LOW's price table for newer prices (one request). `low usage rebuild`
folds the ledgers again from their first line; `--from-logs` also reads the session logs
again and adds what the ledgers lack.

The first `low usage` reads older sessions in, once, with a progress line on stderr.

## `low settings`

```sh
low settings [SECTION]
low settings list [--changed] [--section SECTION] [--json]
low settings get KEY
low settings set KEY VALUE [--local]
low settings unset KEY [--local]
```

`low settings` opens the terminal's Settings screen with no session; Esc quits
([tui.md](tui.md#settings)). `SECTION` opens one page: `general`, `appearance`,
`providers`, `local-models`, `permissions`, `mcp-servers`, `hooks`, `skills`,
`keybindings`, `context`, `projects`, `desktop-app`, `advanced`, `about`,
`model-manager` or `usage`. The start of a page's name works, and so do `keys`, `mcp`,
`local`, `models` and `desktop`. Other words search the settings.

The four plain commands read and write `config.toml` the way the screen does, for scripts
and screen readers:

| Command | What it does |
|---|---|
| `list` | Every setting as one line: `Context › Warn at = 70 %  (default)  [context.warn_pct]`. `--changed` keeps those changed from LOW's defaults, `--section` one page, `--json` prints JSON. |
| `get KEY` | The value in effect in this folder |
| `set KEY VALUE` | Writes one key to `config.toml`, keeping its comments, and says when the change applies |
| `unset KEY` | Takes a key out of `config.toml`, so its default applies again |

`--local` writes this project's own file for this computer, `.low/settings.local.toml`.
LOW never writes a project's shared `.low/settings.toml`. Exit status: 0 done; 1 the
setting could not be read or written; 2 a section that does not exist.
[config.md](config.md#low-settings) has the details.

```sh
low settings set context.warn_pct 60
low settings set default_model anthropic/claude-opus-5-5
low settings get permissions.allow
low settings unset context.warn_pct
low settings list --changed
```

## `low doctor`

```sh
low doctor
```

Prints what LOW can see on this computer, the same report as "Copy diagnostics" in the
apps:

- the version, the system (OS, CPU, memory and swap) and LOW's four folders;
- `llama-server`: where it is, its build, its devices, and any option LOW uses that it
  lacks; the GPUs; each configured local model and whether its file is there;
- the default model, each provider with whether its key is set and whether its server
  answers, and each ChatGPT sign-in;
- the shell commands run in, with its version and path (`shell: Git Bash 2.47.1 ·
  C:\Program Files\Git\bin\bash.exe`), and a line when the shell `[shell] windows`
  chose was not found;
- how the attached-file readers are held (`readers: …`);
- the OS sandbox: first whether commands run inside it now (`sandbox: on · commands run
  inside seatbelt · network off`, `sandbox: off · commands run unsandboxed …`, `sandbox:
  unavailable · …`, or that commands are refused because the check failed), then what
  its check found (`check: …`), which runs every time, as if it were on when it is off,
  with each failing probe and what to do ([sandbox.md](sandbox.md));
- the usage history: its folder, size and requests, and problems in your `[[prices]]`;
- the last requests that read less from the provider's cache than expected, for no
  reason LOW knows of;
- the MCP servers and their state.

It contains no keys, but it shows folder paths. It asks each configured server for its
models, so it may take a few seconds. It reads `config.toml` first, so a file that does
not parse stops it; see [troubleshooting.md](troubleshooting.md#configtoml-does-not-parse).

## `low update`

```sh
low update --check   # is there a newer release? One request, nothing else
low update           # install it in place of this low
```

`low update` downloads the release archive for this computer, checks it against the
release's `SHA256SUMS`, tries the new `low --version`, and renames it over this one. With
`low-app` beside `low`, both are replaced. It runs before `config.toml` is read, so a
broken config never stops an update.

It leaves alone a `low` that something else manages and says what to do instead (exit
status 1): the one inside LOW.app, Homebrew's, a system package's, an AppImage's, one from
`cargo install`, one from LOW's Windows installer, and a build from source. LOW.app, the
Windows installer's folder and AppImages update themselves with Update in the apps'
Settings. [install.md](install.md#updating) and [updates.md](updates.md) have the details.

## `low tui`

```sh
low tui
```

Opens the terminal interface, as `low` does, even with `[ui] frontend = "app"`.

## `low app` and `low gui`

```sh
low app [PATH] [--dry-run]
```

Hands a request to the LOW app: the app that runs, or else `LOW.app` around this `low`,
else `low-app` beside `low`, then on your `PATH`, started detached. `low` returns at once
and never draws a window.

| Argument | What it does |
|---|---|
| `PATH` | A folder to open in the app |
| `-r ID`, `-c` | A saved session to open, in its own folder |
| `-m PROVIDER/MODEL` | The model for new sessions, passed to a `low-app` this command starts (a running app keeps its own) |
| `--dry-run` | Prints which app would be used and how, and starts nothing. Exit status 1 when no app is found. |

With neither a folder nor a session, it asks a running app to come to the front, or
starts one. `low gui` is the same command. See [app.md](app.md#low-app).

```sh
low app ~/code/api-server
low app --resume 20261128-1934
low app --dry-run
```

## `low host`

```sh
low host --stdio [--mock FILE]
```

Serves the app protocol, JSON lines on stdin and stdout, for the Mac app
([bridge-protocol.md](bridge-protocol.md)). stdout carries only protocol lines; the log
goes to stderr at `LOW_LOG`'s level (warnings by default). `--stdio` is required.
`--mock FILE` answers with the scripted replies in `FILE` instead of real models, for
tests. `--dangerously-auto` applies to its sessions. You do not need to run it yourself.

## `low-app`

```sh
low-app [OPTIONS] [FOLDER | low://LINK]
```

The desktop app. Started from the desktop it takes no arguments. From a terminal:

| Argument | What it does |
|---|---|
| `FOLDER` | A project folder to open and start a session in |
| `low://LINK` | What a link opens: `low://session/ID`, `low://project/PATH` or `low://open?project=PATH&session=ID`; another link brings LOW to the front |
| `-m`, `--model MODEL` | `provider/model` for new sessions (default: `default_model` in `config.toml`) |
| `-r`, `--resume ID` | Opens a saved session (of `FOLDER`'s project, when `FOLDER` is given) |
| `--owned-server MODEL` | Adopts the running server of a local model, as if this app started it (what `/app` passes) |
| `--self-test` | Opens a scripted session in a temporary home, prints timings and memory as JSON, and exits ([app-perf.md](app-perf.md)) |
| `--case NAME` | With `--self-test`: also holds a screen still and counts its frames. `workspace`, `terminal`, `models`, `settings`, `usage`, `background`, `settle`, `review`, `launch`, `attach`, `attach_drop`, `agents`, or `all`; repeatable |
| `-V`, `--version` | Prints `low-app` and its version |
| `-h`, `--help` | Prints the help |

- When an app already runs, a second `low-app` hands it the folder or session and exits.
- With no `config.toml`, or no default model in it, the app opens on onboarding.
- A `config.toml` that does not parse shows "LOW cannot read its settings" with the
  reason, and the app exits with status 1.
- Started in a very broad folder (your home folder, `/` from the Dock), the app does not
  open it as a project.
- A link whose folder is not there is left out, and the app opens anyway.
- An unknown option stops it: `low-app: unknown option `--x` (see --help)`, status 1.

`LOW_RENDERER=glow` or `wgpu` picks how it draws, over `[app] renderer` in
`config.toml` ([config.md](config.md)).

## Environment variables

### Folders

| Variable | What it does |
|---|---|
| `LOW_HOME` | Puts all of LOW's files under one folder: `config`, `data`, `state` and `cache` in it. Handy for trying LOW without touching your own settings. |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME` | macOS and Linux: the parents of LOW's four folders, when set to an absolute path |
| `APPDATA`, `LOCALAPPDATA` | Windows: where the config folder, and the data, state and cache folders, go |

[files.md](files.md) lists what each folder holds.

### Keys and sign-ins

| Variable | What it does |
|---|---|
| `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `VENICE_API_KEY` | The key for that provider. A key in the environment wins over a saved one. |
| `GROQ_API_KEY`, `TOGETHER_API_KEY`, `DEEPSEEK_API_KEY`, `MISTRAL_API_KEY` | The key for an `openai-compatible` provider named `groq`, `together`, `deepseek` or `mistral` |
| the provider's `api_key_env` | The key for a provider of yours that names a variable ([config.md](config.md)) |
| the one `--api-key-env` names | The key for `--base-url` |
| `LOW_KEYCHAIN` | `off` (or `0`, `no`, `false`, `file`) keeps saved keys and sign-ins in `credentials.toml` for this run, and never touches the OS keychain |
| `LOW_AUTH_PORT` | The port of the local page the ChatGPT sign-in returns to; default a free one |

### Local models

| Variable | What it does |
|---|---|
| `LLAMA_SERVER` | The `llama-server` to run, when `config.toml` names none (`[local] server_binary`, a model's `binary`); else `PATH` is searched |
| `HF_TOKEN` (or `HUGGING_FACE_HUB_TOKEN`) | Opens gated and private Hugging Face repositories. Sent to huggingface.co only. |
| `HF_ENDPOINT` | A Hugging Face mirror. Your token is not sent to it. |

### Network and updates

| Variable | What it does |
|---|---|
| `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY` | The proxy for LOW's requests. The system's proxy settings are read too. |
| `LOW_API_BASE` | Check for updates, Update and `low update`: another releases API, for mirrors and tests ([install.md](install.md#corporate-proxies-and-mirrors)). `https`, or `http` to `127.0.0.1` or `localhost` only |
| `LOW_RELEASES_BASE` | The same: another download address for release files |
| `LOW_UPDATE_AS` | A version, such as `0.0.1`, that LOW compares with the latest release instead of its own, to try an update ([updates.md](updates.md#the-releases-address)). For testing |

The install scripts also read `LOW_VERSION`, `LOW_INSTALL_DIR` and `LOW_MODIFY_PATH`
([install.md](install.md)).

### The terminal

| Variable | What it does |
|---|---|
| `NO_COLOR` | Any value: the `mono` theme, in the terminal's own colours (the apps follow it too) |
| `LOW_ASCII=1` | Draws the mark, the launch and the working light in ASCII. LOW also does this when `LC_ALL`, `LC_CTYPE` or `LANG` names a character set other than UTF-8. |
| `LOW_INTRO=0` | No launch animation. `TERM=dumb` does the same. |
| `LOW_TUI_MOUSE=0` | The terminal interface does not take the mouse; the wheel and selection stay the terminal's |
| `COLORTERM`, `TERM`, `TERM_PROGRAM` | How many colours the terminal has: true colour, 256 or 16 |
| `SSH_TTY`, `SSH_CONNECTION` | The launch draws 15 frames a second instead of 30 |
| `VISUAL`, `EDITOR` | The editor Settings opens a file in (`e`), before `[app] editor`; else `vi` (`notepad` on Windows) |

### Logs and the app

| Variable | What it does |
|---|---|
| `LOW_LOG` | Turns on `low`'s log, with a level or filter such as `debug` or `low_core=debug`. `low` writes it to `logs/low.log` in the state folder; `low host` writes it to stderr (warnings by default). |
| `LOW_RENDERER` | `low-app`: `glow` (OpenGL) or `wgpu`, over `[app] renderer` |
| `SHELL` | macOS and Linux: started from the desktop with a minimal `PATH`, `low-app` and `low host` read your login shell's `PATH`, so MCP servers and hooks find `npx` and the like |

### Set by LOW for the programs it starts

| Variable | Set for |
|---|---|
| `LOW_AGENT=1`, `NO_COLOR=1` | Commands the agent runs with `bash` |
| `LOW_HOOK_EVENT`, `LOW_PROJECT_DIR`, `LOW_SESSION_ID` | Hooks ([hooks.md](hooks.md)) |

Variables that look like credentials (`*_API_KEY`, `*_TOKEN`, `*_SECRET`, `*_PASSWORD`,
`HF_TOKEN`, `AWS_SECRET*`) are taken out of the environment of MCP servers that run on
this computer ([mcp.md](mcp.md)).

### For tests and development

These exist for LOW's own tests and scripts. You do not need them.

| Variable | What it does |
|---|---|
| `LOW_SANDBOX_MECHANISM` | `seatbelt`, `bwrap`, `landlock` or `none`: try only that sandbox ([sandbox.md](sandbox.md)) |
| `LOW_MOCK_SCRIPT=FILE` | `low` and `low -p` answer with `FILE`'s text, streamed line by line, instead of a model |
| `LOW_MOCK_PACE_MS` | With `LOW_MOCK_SCRIPT`: milliseconds between lines (default 40) |
| `LOW_MOCK_VISION=1` | With `LOW_MOCK_SCRIPT`: the scripted model reads pictures and PDFs |
| `LOW_MOCK_REPLIES=FILE` | `low` and `low -p` answer with the scripted replies of `low host --mock`'s format |

`LOW_OWNED_SERVER`, `LOW_ATTACH_WORKER` and `LOW_SANDBOX_PROBE` are set by LOW for copies
of itself. Do not set them.

## Exit status

| Status | Meaning |
|---|---|
| 0 | Done |
| 1 | An error, printed after `low: ` (or `low settings: `, `low-app: `) |
| 2 | The command line is wrong (an unknown option or value, `--attach` without `-p`, an unknown `low settings` section); `low -p` could not get a permission or send an attached file; `low local plan` found the model does not fit |
| 3 | `low -p`: the model refused |
| 130 | Interrupted with Ctrl+C (`low -p`, or a second Ctrl+C while `low auth login` waits) |

Each command's own section above says what else it does with its status.
