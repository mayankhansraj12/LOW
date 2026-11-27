# Configuration

LOW reads one file, `config.toml`. Every setting has a default, so an empty file (or no
file) is valid. `low setup` writes the common settings for you, and `low local pull` adds
downloaded models. Both edit the file in place and keep your comments.

| | macOS and Linux | Windows |
|---|---|---|
| `config.toml`, `credentials.toml`, `themes/`, global `LOW.md` | `~/.config/low/` | `%APPDATA%\low\` |
| downloaded models (`models/`) | `~/.local/share/low/` | `%LOCALAPPDATA%\low\data\` |
| sessions, logs, running servers, `ui.toml` | `~/.local/state/low/` | `%LOCALAPPDATA%\low\state\` |

`XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME` are honoured. `LOW_HOME=/some/dir`
puts everything under `/some/dir/{config,data,state,cache}`, which is handy for testing.

API keys never go in `config.toml`. LOW looks for a key in the provider's environment
variable first, then in the system keychain (the macOS Keychain, Windows Credential
Manager, or the Secret Service on Linux, under the service `low`), then in
`credentials.toml`. `low auth set <provider>` and `low setup` save keys to the keychain, or
to `credentials.toml` (readable only by you) when there is no keychain or
`LOW_KEYCHAIN=off` is set. `low auth status` shows where each key comes from.

## Default model

```toml
default_model = "local/bonsai-2.5-27b"   # provider/model
```

| Provider | Example | Needs |
|---|---|---|
| `local` | `local/bonsai-2.5-27b` | a `[[local.models]]` entry (LOW starts llama-server) |
| `anthropic` | `anthropic/claude-opus-5-5` (or just `claude`) | `ANTHROPIC_API_KEY` or `low auth set anthropic` |
| `openai` | `openai/<model>` | `OPENAI_API_KEY` or `low auth set openai` |
| `openrouter` | `openrouter/<vendor>/<model>` | `OPENROUTER_API_KEY` or `low auth set openrouter` |
| `ollama` | `ollama/qwen3:8b` | Ollama running on `127.0.0.1:11434` |
| your own | `lab/my-model` | a `[providers.lab]` section |

`--model` (`-m`) overrides it for one run, and `--base-url` talks to an OpenAI-compatible
server directly without any configuration.

```toml
default_effort = "medium"   # how hard new sessions' models think: off, low, medium, high, xhigh or max
```

Leave `default_effort` out to let each model decide. It matters only for models whose
reasoning can be set; a level the model lacks becomes the nearest one below it, or its
lowest. `--effort` overrides it for one run, and `/effort` changes it within a session.

## `[ui]`

```toml
[ui]
frontend = "tui"          # what plain `low` opens: "tui" (terminal) or "gui" (window)
theme = "low-dark"        # low-dark, low-light, high-contrast, mono, or a custom theme
show_thinking = false     # show the model's reasoning by default
follow_system = false     # follow the system's light or dark appearance with the two below
theme_light = "low-light" # the theme in light mode, when follow_system is on
theme_dark = "low-dark"   # the theme in dark mode
```

Switching theme or reasoning display in the app (`/theme`, Ctrl+T) is remembered in the
state folder's `ui.toml`, which wins over these defaults. See [themes.md](themes.md).

## `[app]` and `[app.notify]`

How the desktop app looks and behaves. Its Settings pages write these for you, in place.

```toml
[app]
default_view = "rich"     # what a session opens in: "rich" (the app's own view) or "terminal"
on_start = "reopen"       # "reopen": the sessions open when the app quit; "new": a new session
send_key = "enter"        # "enter" sends and Shift+Enter adds a line, or "mod_enter":
                          # Cmd+Enter (Ctrl+Enter on Windows and Linux) sends and Enter adds a line
density = "comfortable"   # or "compact": shorter rows and less padding
text_scale = 100          # text size in percent: 85, 92, 100, 110, 125 or 150
wide_transcript = false   # a transcript column 960 points wide instead of 760
tool_steps = "grouped"    # "grouped": runs of read-only steps fold into one row;
                          # "each": a row per step; "open": a row per step, output shown
wrap_code = false         # wrap long lines in code blocks instead of scrolling sideways
reduce_motion = false     # no animations (on macOS the system's setting decides)
low_memory = "auto"       # "auto": on with 8 GB of memory or less; "on"; "off"

[app.notify]
finished = true           # a session finished its turn
needs_user = true         # a session needs an approval or asks a question
failed = true             # a session stopped with an error
downloads = true          # a model download finished or failed
background_only = true    # use the system's notifications only while LOW is in the
                          # background, and a message in the window otherwise
sound = false             # play a sound with each notification
```

Low-memory mode leaves room for a local model: the app keeps fewer messages of each
session and fewer sessions ready, draws less often, and turns off code colours, shadows
and animations. The app never notifies you about the session you are looking at.

## `[local]` and `[[local.models]]`

```toml
[local]
server_binary = "/opt/llama.cpp/bin/llama-server"  # default: $LLAMA_SERVER, then PATH
keep_alive = "session"     # "session": stop the models LOW started when you quit
                           # "always": leave them running for the next session
port = 8090                # fixed port; default: a free one
gpu_headroom_mib = 1024    # GPU memory kept free for the OS and other apps

[[local.models]]
id = "bonsai-2.5-27b"                      # used as local/<id>
path = "/models/Ternary-Bonsai-2.5-27B-PTQ1_0.gguf"
binary = "/opt/prism/llama-server"         # this model needs another llama.cpp build
ctx = "auto"                               # or a fixed number of tokens, e.g. 32768
kv = "q8_0"                                # KV cache type: f16, q8_0 or q4_0 (default: fit)
extra_args = ["--threads", "8"]            # appended to the llama-server command line
source = "https://huggingface.co/..."      # informational; written by `low local pull`
read_tps = 118.0                           # measured prompt-reading speed, tokens/s
gen_tps = 12.5                             # measured writing speed, tokens/s
```

`read_tps` matters: LOW sizes tool output and the default context by how fast the model
reads (see [context.md](context.md)). Without it, LOW starts from a cautious guess and
corrects it from llama-server's timings as the session goes.

### Thinking controls

LOW reads the model's chat template and works out how to turn reasoning up, down or off,
so most models need nothing here. To override it:

```toml
[local.models.thinking]
style = "template_kwargs"               # or "always_on" (no control), "none"
levels = ["low", "medium", "xhigh"]     # levels the template accepts
level_key = "reasoning_effort"          # template variable that carries the level
default = { reasoning_effort = "medium" }   # sent when you have not picked a level
off = { enable_thinking = false }           # sent for /effort off
```

A requested level the model lacks maps to the nearest level below it (`high` becomes
`medium` above).

### Sampling

```toml
[local.models.sampling.thinking]   # used while the model reasons
temperature = 0.6
top_p = 0.95
top_k = 20
min_p = 0.0

[local.models.sampling.plain]      # used with reasoning off
temperature = 0.7
top_p = 0.8
presence_penalty = 1.0
```

Use the values the model's authors recommend. Claude models choose their own sampling,
so these settings never apply to them.

## `[providers.<id>]`

For servers and services that are not built in, or to change a built-in one:

```toml
[providers.lab]
type = "openai-compatible"     # openai-compatible, llama-server, ollama, openai, openrouter, anthropic
base_url = "http://10.0.0.5:8000/v1"
api_key_env = "LAB_API_KEY"    # or store one with: low auth set lab
headers = { "X-Team" = "research" }
models = [{ id = "qwen3-32b", context_window = 32768 }]   # windows the server does not report
```

Then use `default_model = "lab/qwen3-32b"`. LOW asks llama-server for its context size;
for other servers it uses the model list, then `models`, then a conservative default.

## `[context]`

```toml
[context]
cloud_max_tokens = 200000        # cap on a cloud model's window, even if it allows more
max_read_secs_per_result = 15.0  # local tool output is capped at what the model reads in this time
cloud_result_cap = 10000         # tool output cap (tokens) for cloud models
warn_pct = 70                    # context meter turns yellow here
compact_pct_local = 90           # compaction is suggested (or run) at this fill, local models
compact_pct_cloud = 80           # same, cloud models
auto_compact = true              # compact automatically instead of only suggesting it
```

The local cap is clamped to 600–4,000 tokens. Output beyond a cap is saved to a file the
model can page through.

## `[permissions]`

```toml
[permissions]
default_mode = "ask"     # plan (read-only), ask, accept-edits; auto also needs --dangerously-auto
allow = ["bash(cargo test*)", "edit(src/*)", "fetch(domain:docs.rs)"]
ask = ["bash(git *)"]
deny = ["bash(git push*)"]
add_dirs = ["../shared-lib"]   # folders outside the project the agent may write to
```

Rules are `tool(pattern)`, or a bare `tool` for every use of it. In a pattern, `*` matches
anything, including `/`. Commands are matched as typed, paths relative to the project
folder, and `fetch(domain:x)` matches `x` and its subdomains. Deny wins over ask, and ask
wins over allow. Some things are never allowed whatever the rules say: reading or writing
`~/.ssh`, `~/.aws`, `~/.gnupg`, the keychain and similar credential stores. Touching a
`.env` file asks unless an allow rule names it.

### Rules for one project: `.low/settings.toml`

A project can keep its own rules in `.low/settings.toml` inside its folder, for example to
share them with everyone who works on the repository:

```toml
[permissions]
allow = ["bash(cargo test*)", "edit(src/**)"]
ask = ["bash(git *)"]
deny = ["bash(git push*)"]
```

LOW reads them only for a project you trust (the "Trusted" toggle in the app's Settings,
under Projects; the terminal `low` follows the same list). In any other folder they are
ignored, since anyone could have written them. They add to the rules in config.toml, with
the same order: deny wins over ask, and ask over allow. A trusted project whose file does
not parse does not start a session until the file is fixed.

Choosing "Always allow, for this project" when LOW asks adds the rule to this file
(creating it if needed) and keeps the file's comments. The rule is allowed for the rest of
the session at once; in a project you have not trusted yet it applies to later sessions
once you trust it.

## `[memory]`

```toml
[memory]
files = ["LOW.md", "AGENTS.md"]   # checked in each folder from the repository root down; first match wins
budget_local = 2000               # most tokens of memory files for a local model
budget_cloud = 8000               # same, for cloud models
```

The global `LOW.md` in the config folder is read first, and `LOW.local.md` (not for
committing) last. A line `@path/to/file.md` imports another file.

## `[anthropic]`

```toml
[anthropic]
fallbacks = "default"   # "off" disables server-side fallback to another model after a refusal
```
