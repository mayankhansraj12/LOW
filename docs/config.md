# Configuration

LOW reads one file, `config.toml`. Every setting has a default, so an empty file (or no
file) is valid. `low setup` writes the common settings for you, `low local pull` adds
downloaded models, and Settings (in the apps, `/settings` in the terminal, or `low
settings`) changes any of them. Each edits the file in place and keeps your comments.

| | macOS and Linux | Windows |
|---|---|---|
| `config.toml`, `credentials.toml`, `themes/`, `commands/`, `skills/`, `profiles/`, global `LOW.md` | `~/.config/low/` | `%APPDATA%\low\` |
| downloaded models (`models/`) | `~/.local/share/low/` | `%LOCALAPPDATA%\low\data\` |
| sessions, logs, running servers, `ui.toml`, `trust.toml`, the usage history | `~/.local/state/low/` | `%LOCALAPPDATA%\low\state\` |
| caches LOW can make again (`gguf-meta.json`, pasted images) | `~/.cache/low/` | `%LOCALAPPDATA%\low\cache\` |

`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` and `XDG_CACHE_HOME` are honoured when
they hold an absolute path. `LOW_HOME=/some/dir` puts everything under
`/some/dir/{config,data,state,cache}`, which is handy for testing. [files.md](files.md)
lists every file in these folders.

A key LOW does not know is ignored, so a misspelt key changes nothing; `low settings get
KEY` refuses a key that is not a setting, which is a quick way to check one. A value of the
wrong type, or a word outside a setting's choices, makes the file fail to read, and LOW
says which file and why.

API keys never go in `config.toml`. LOW looks for a key in the provider's environment
variable first, then in the system keychain (the macOS Keychain, Windows Credential
Manager, or the Secret Service on Linux, under the service `low`), then in
`credentials.toml`. `low auth set <provider>` and `low setup` save keys to the keychain, or
to `credentials.toml` (readable only by you) when there is no keychain, when
`[secrets] store = "file"`, or when `LOW_KEYCHAIN=off` is set. `low auth status` shows
where each key comes from. [providers.md](providers.md) covers each provider.

A ChatGPT plan takes no key: you sign in with `low auth login chatgpt` instead, and the
sign-in is kept the same way, in the keychain or else in `credentials.toml`
([ChatGPT plan](#chatgpt-plan) below).

## Settings and `low settings`

You rarely need to edit the file by hand. Settings changes it in place and keeps your
comments: in the apps, and in the terminal with `/settings` or `low settings`
([tui.md](tui.md#settings)). Each table below is on a page of the terminal's Settings:

| Settings page | Tables |
|---|---|
| General | `[ui]` `frontend`, `mouse`, `intro`, `bell`; `[tools]`; `[attachments]`; `[usage] record`; updates |
| Appearance | the theme and "Show reasoning" (`ui.toml`), `ui.reasoning`, `app.reduce_motion` |
| Providers | `default_model`, `default_effort`, `[providers.<id>]` (including `hide` and `web_search`), keys and sign-ins, `[secrets] store` |
| Local models | `[local]` |
| Permissions | `[permissions]`, `[sandbox]` |
| MCP servers | `[mcp]` and each server's `enabled` |
| Hooks | `[hooks]`, shown; `e` opens the file |
| Skills | the skills, each on or off (`[skills] disabled`) |
| Keybindings | `[keys]` ([keys.md](keys.md)) |
| Context | `[context]`, `[memory]`, `[cache]`, `[agent]` |
| Projects | the projects LOW knows, and which are trusted ([trust.md](trust.md)) |
| Desktop app | `[app]` (`app.renderer` and `app.editor` too), `[app.notify]`, `ui.follow_system`, `ui.theme_light`, `ui.theme_dark`: the LOW app's own |
| Advanced | `[shell]` (the shell itself on Windows only), `[rewind] commands`, `[agents]`, `[anthropic]`, the files, diagnostics, Setup |
| About | the version, "Check for updates", the licence and links |

The apps group a few rows differently (their Appearance page holds the app's look, for
example), but the keys are the same. `ui.bell` is the terminal's alone, and the apps show
`shell.windows` and `shell.path` only on Windows.

**Where Settings writes.** Settings writes your own settings to `config.toml`. For a
project, it writes only to the project's `.low/settings.local.toml`, this computer's own
file, and never to the shared `.low/settings.toml` that is kept with the repository: edit
that one by hand. This holds for the apps, for the terminal's Settings and for
`low settings`.

### `low settings`

```sh
low settings [SECTION]                    # the settings screen, with no session
low settings list [--changed] [--section SECTION] [--json]
low settings get KEY
low settings set KEY VALUE [--local]
low settings unset KEY [--local]
```

- `SECTION` opens one page: `general`, `appearance`, `providers`, `local-models` (or
  `local`), `permissions`, `mcp-servers` (or `mcp`), `hooks`, `skills`, `keybindings` (or
  `keys`), `context`, `projects`, `desktop-app` (or `desktop`), `advanced`, `about`,
  `model-manager` (or `models`) and `usage`. The start of a name is enough. Words that name
  no page open Settings searching for them.
- `list` prints every row of Settings as one line, as the screen shows it:
  `Context › Warn at = 70 %  (default)  [context.warn_pct]`. The part in parentheses says
  who set the value: `default`, `your settings` (config.toml), `this project`, `this
  project, only you`, a flag or a variable. `--changed` keeps the rows changed from LOW's
  defaults, `--section` one page (`context`, `providers`, `mcp`, …), and `--json` prints
  each row's `section`, `page`, `id`, `key`, `label`, `value`, `source`, `changed` and
  `applies`.
- `get KEY` prints the value in effect in this folder: a trusted project's files first,
  then `config.toml`, then LOW's default. A string prints as it is; anything else as JSON
  (`["bash(ls)"]`).
- `set KEY VALUE` writes one key, checked as Settings checks it: `VALUE` is read as JSON
  (`60`, `true`, `["a", "b"]`) and otherwise as text, and a setting that holds text takes
  it as text (`low settings set default_model anthropic/claude-opus-5-5`). It says where
  it wrote and when the change applies ("It applies now.").
- `unset KEY` takes the key out, so the default (or the layer below) applies again. A
  whole table works too (`low settings unset context`, or `providers.lab` for a provider of
  your own).
- The keys are those of this page, a provider's fields (`providers.lab.base_url`,
  `providers.lab.headers.x-team`), an MCP server's `enabled` (`mcp.servers.files.enabled`),
  and `secrets.store`, `usage.record`, `app.editor`, `ui.bell`, the keys of `[shell]` and
  `[rewind]`, and `sandbox.allow_sets` and `allow_domains`, which are left out of the
  defaults while they are the default. `agents.parallel` and `providers.<id>.parallel`
  take a whole number from 1 to 24. `low settings set sandbox.network allowlist` turns
  the allowlist on, and `low settings set sandbox.allow_sets '["rust", "npm"]'` chooses
  its sets.

**Scopes.** Without a flag, `set` and `unset` write `config.toml`. `--local` writes this
project's own file for this computer, `.low/settings.local.toml`, made when missing; it
holds only what a project may hold (the default model and effort, `[permissions]`,
`[context]`, `[memory]`, `[anthropic]`, MCP servers and hooks: [trust.md](trust.md)), and
LOW reads it once you trust the folder. LOW never writes a project's shared
`.low/settings.toml`: `--project` is refused with "LOW does not write a project's shared
.low/settings.toml; edit it by hand." A folder is a project when it has a `.low` folder or
LOW lists it.

**Exit codes**: 0 done; 1 the setting could not be read or written (a key that is not a
setting, a value the file's schema refuses, a file that does not read, `--local` outside a
project, the shared project file); 2 the command line is wrong (a section that does not
exist). The reason is printed after `low settings: `, and nothing is written when a write
is refused. [cli.md](cli.md#low-settings) lists every command of `low`.

### When a change applies

A change reaches an open session as the key allows. Settings says which for every row, and
`low settings set` prints it.

| When | Keys |
|---|---|
| now, also in an open session | `ui.mouse`, `ui.bell`, `usage.record`, `app.reduce_motion`, `permissions.allow`, `ask`, `deny` and `add_dirs`, `context.auto_compact`, `warn_pct`, `compact_pct_local`, `compact_pct_cloud`, `max_read_secs_per_result`, `cloud_result_cap` and `cloud_max_tokens`, `agent.narrate`, `agent.max_steps` (from your next message), `agents.parallel`, `max_steps`, `timeout_secs`, `max_tokens`, `turn_max_tokens`, `turn_timeout_secs`, `turn_max_cost_usd` and `tools` (from the next batch of sub-agents), `shell.timeout_secs`, `max_timeout_secs` and `background_max`, the theme, "Show reasoning", `[keys]` |
| from a session's next context (a compaction, `/clear` or a change of model, so the prompt cache is not broken in the middle of one) | `tools.web_search`, `ui.reasoning`, `memory.files`, `budget_local` and `budget_cloud`, `cache.stable_ttl` and `tail_ttl`, `agents.enabled` and `local`, `[skills] disabled`, `shell.windows` and `path` (so a new conversation starts in the new shell) |
| to sessions opened afterwards | `default_model`, `default_effort`, `permissions.default_mode`, `[sandbox]` (with the allowlist's `network`, `allow_sets` and `allow_domains`), `[rewind]`, `[mcp]` limits, `anthropic.fallbacks`, `attachments.image_detail` and `pdf`, `[providers.<id>] parallel` |
| the next time a model loads | `[local]`: `server_binary`, `keep_alive`, `idle_minutes`, `port`, `gpu_headroom_mib` |
| when LOW restarts | `ui.frontend`, `ui.intro`, `attachments.strip_metadata`, `max_file_mb` and `keep_days`, `secrets.store`, `app.renderer` |
| in the LOW app | the rest of `[app]` and `[app.notify]`, `ui.follow_system`, `ui.theme_light`, `ui.theme_dark` |

## Default model

```toml
default_model = "local/bonsai-2.5-27b"   # provider/model
default_effort = "medium"                # off, low, medium, high, xhigh or max
```

| Key | Default | Meaning |
|---|---|---|
| `default_model` | none | The model new sessions use, as `provider/model`. With none, `low` tries a llama-server on the default port, then asks you to run `low setup` |
| `default_effort` | none | How hard new sessions' models think: `off`, `low`, `medium`, `high`, `xhigh` or `max`. Left out, each model decides |

| Provider | Example | Needs |
|---|---|---|
| `local` | `local/bonsai-2.5-27b` | a `[[local.models]]` entry (LOW starts llama-server) |
| `anthropic` | `anthropic/claude-opus-5-5` (or just `claude`) | `ANTHROPIC_API_KEY` or `low auth set anthropic` |
| `openai` | `openai/<model>` | `OPENAI_API_KEY` or `low auth set openai` |
| `openrouter` | `openrouter/<vendor>/<model>` | `OPENROUTER_API_KEY` or `low auth set openrouter` |
| `venice` | `venice/<model>` | `VENICE_API_KEY` or `low auth set venice` |
| `chatgpt` | `chatgpt/<model>` (or just `chatgpt` for the first model your plan lists) | `low auth login chatgpt` |
| `ollama` | `ollama/qwen3:8b` | Ollama running on `127.0.0.1:11434` |
| your own | `lab/my-model` | a `[providers.lab]` section |

`--model` (`-m`) overrides it for one run, and `--base-url` talks to an OpenAI-compatible
server directly without any configuration. A trusted project can name its own
`default_model` in `.low/settings.toml` or `.low/settings.local.toml`
([trust.md](trust.md)); it wins over this one for that folder's new sessions. In a session,
`/model` (or the app's model picker) switches the model for that session only.

`default_effort` matters only for models whose reasoning can be set; a level the model
lacks becomes the nearest one below it, or its lowest. `--effort` overrides it for one run,
and `/effort` changes it within a session.

## `[ui]`

```toml
[ui]
frontend = "tui"          # what plain `low` opens: "tui" (terminal) or "gui" (window)
theme = "low-dark"        # low-dark, low-light, high-contrast, mono, or a custom theme
show_thinking = false     # show the model's reasoning by default
follow_system = false     # follow the system's light or dark appearance with the two below
theme_light = "low-light" # the theme in light mode, when follow_system is on
theme_dark = "low-dark"   # the theme in dark mode
mouse = true              # the terminal's wheel scrolls the chat; false leaves the mouse to the terminal
reasoning = "notes"       # what the model's reasoning shows: "notes", "summaries" or "off"
intro = "always"          # the terminal's launch animation: "always", "once" or "never"
bell = "unfocused"        # when the terminal rings: "unfocused", "always", "notify" or "off"
```

| Key | Default | Meaning |
|---|---|---|
| `frontend` | `"tui"` | What `low` with no command opens: `"tui"`, the terminal interface, or `"gui"` (also written `"app"`), the LOW app. `low tui` and `low app` always open their own |
| `theme` | `"low-dark"` | The theme: `low-dark`, `low-light`, `high-contrast`, `mono` (short names `dark`, `light`, `contrast`, `none`), or one of yours in `themes/` ([themes.md](themes.md)) |
| `show_thinking` | `false` | Show the model's reasoning by default. Once you switch it (Ctrl+T, `/thinking`, Settings › Appearance › Show reasoning), `ui.toml` remembers your choice and wins over this |
| `follow_system` | `false` | The apps follow the system's light or dark appearance, with `theme_light` and `theme_dark` in place of `theme` |
| `theme_light` | `"low-light"` | The apps' theme in light mode, with `follow_system` |
| `theme_dark` | `"low-dark"` | The apps' theme in dark mode, with `follow_system` |
| `mouse` | `true` | The terminal interface takes the wheel and clicks, so the wheel scrolls the chat. Off, the terminal selects text and PgUp and PgDn scroll |
| `reasoning` | `"notes"` | What the model's reasoning shows: `"notes"` (short progress notes it writes between steps), `"summaries"` (summaries of its reasoning), or `"off"` |
| `intro` | `"always"` | The terminal's launch animation: `"always"` (every start), `"once"` (once per LOW minor version) or `"never"` |
| `bell` | `"unfocused"` | When the terminal rings, after a turn that took over 5 s ends or while an approval or a question waits: `"unfocused"` (only while the terminal reports it is not in front; one that never reports focus counts as in front), `"always"`, `"notify"` (a desktop notification through the terminal, OSC 9, instead of the bell) or `"off"`. An interrupted turn is silent. The terminal only: Settings › General › This terminal › "Ring when a turn ends or waits" |

`reasoning` goes with every request and is fixed for a context epoch: a change applies from
a session's next one, because the provider may read the whole conversation again for it.
With `"notes"`, Claude models that write progress updates send them as notes, which title
the steps of the transcript; others show their reasoning as before.

With `mouse = true` the terminal interface reads the wheel and clicks: the wheel scrolls
the chat, and Shift (Option in iTerm2) still selects text. `/mouse on|off` switches it for
the run, and `LOW_TUI_MOUSE=0` turns it off. `LOW_INTRO=0` turns the launch animation off,
whatever `intro` says. See [tui.md](tui.md).

Switching the theme or the reasoning display (`/theme`, Ctrl+T, Settings › Appearance) is
remembered in the state folder's `ui.toml`, which wins over `theme` and `show_thinking`.
See [themes.md](themes.md).

## `[app]` and `[app.notify]`

How the desktop app looks and behaves. Its Settings pages write these for you, in place;
the terminal shows them on Settings › Desktop app.

```toml
[app]
default_view = "rich"     # what a session opens in: "rich" (the app's own view) or "terminal"
on_start = "reopen"       # "reopen": the sessions open when the app quit; "new": a new session
send_key = "enter"        # "enter" sends and Shift+Enter adds a line, or "mod_enter":
                          # Cmd+Enter (Ctrl+Enter on Windows and Linux) sends and Enter adds a line
density = "comfortable"   # or "compact": shorter rows and less padding
text_scale = 100          # text size in percent: 85, 92, 100, 110, 125 or 150
wide_transcript = false   # a transcript column 960 points wide instead of 760
tool_steps = "grouped"    # "grouped": tool calls fold into titled steps ("Steps");
                          # "each": a row per call; "open": a row per call, output shown
wrap_code = false         # wrap long lines in code blocks instead of scrolling sideways
reduce_motion = false     # no animations (on macOS the system's setting decides)
motion = "auto"           # how much moves: "auto", "full", "balanced" or "reduced"
intro = "always"          # the launch animation: "always", "once" or "never"
low_memory = "auto"       # "auto": on with 8 GB of memory or less; "on"; "off"
renderer = "auto"         # what the egui app draws with: "auto", "opengl" or "wgpu"
check_updates = "never"   # the only value: LOW checks only when you ask
# editor = "code -g {path}:{line}"   # how the Review tab opens a file at a line; left out:
                          # the system's default application for the file

[app.notify]
finished = true           # a session finished its turn
needs_user = true         # a session needs an approval or asks a question
failed = true             # a session stopped with an error
downloads = true          # a model download finished or failed
background_only = true    # use the system's notifications only while LOW is in the
                          # background, and a message in the window otherwise
sound = false             # play a sound with each notification
```

| Key | Default | Meaning |
|---|---|---|
| `default_view` | `"rich"` | What a session opens in: the app's own view, or `"terminal"`, the terminal interface drawn in the window |
| `on_start` | `"reopen"` | `"reopen"` the sessions that were open when the app quit, or start with a `"new"` one |
| `send_key` | `"enter"` | `"enter"` sends and Shift+Enter adds a line; `"mod_enter"` sends with Cmd+Enter (Ctrl+Enter on Windows and Linux) and Enter adds a line |
| `density` | `"comfortable"` | Or `"compact"`: shorter rows and less padding |
| `text_scale` | `100` | Text size in percent: `85`, `92`, `100`, `110`, `125` or `150`. Any other number makes the file fail to read |
| `wide_transcript` | `false` | A transcript column 960 points wide instead of 760 |
| `tool_steps` | `"grouped"` | `"grouped"`: tool calls fold into titled steps; `"each"`: a row per call; `"open"`: a row per call with its output shown |
| `wrap_code` | `false` | Long lines in code blocks wrap instead of scrolling sideways |
| `reduce_motion` | `false` | No animations. On macOS the system's Reduce motion decides instead. In the terminal it also turns the launch animation off |
| `motion` | `"auto"` | How much moves: `"auto"` (full; balanced while this computer runs a local model; reduced with the system's Reduce motion or in low-memory mode), `"full"`, `"balanced"` or `"reduced"`. `"reduced"` also turns the terminal's launch animation off |
| `intro` | `"always"` | The app's launch animation: `"always"` (every cold launch, never when a window reopens), `"once"` (once per LOW minor version) or `"never"` |
| `low_memory` | `"auto"` | Low-memory mode: `"auto"` turns it on when the computer has 8 GB of memory or less; `"on"`; `"off"` |
| `renderer` | `"auto"` | What the egui app draws with: `"auto"`, `"opengl"` or `"wgpu"` |
| `check_updates` | `"never"` | The only value. LOW asks its releases page only when you click "Check for updates" ([updates.md](updates.md)) |
| `editor` | none | The command the Review tab runs to open a changed file at a line (below) |
| `notify.finished` | `true` | Notify when a session finishes its turn |
| `notify.needs_user` | `true` | Notify when a session needs an approval or asks a question |
| `notify.failed` | `true` | Notify when a session stops with an error |
| `notify.downloads` | `true` | Notify when a model download finishes or fails |
| `notify.background_only` | `true` | Use the system's notifications only while LOW is in the background, and a message in the window otherwise |
| `notify.sound` | `false` | Play a sound with each notification |

Low-memory mode leaves room for a local model: the app keeps fewer messages of each
session and fewer sessions ready, draws less often, and turns off code colours, shadows
and animations. A local model LOW started stops after 5 idle minutes instead of 15 (when
`[local] idle_minutes` is left at 15), and with `low_memory = "on"` an idle MCP server
stops after 3 minutes. The app never notifies you about the session you are looking at.

`renderer` applies when the egui app starts (Settings › Advanced › Renderer in the app,
Desktop app › Drawing in the terminal). `"auto"` is `wgpu` (Metal) on macOS and OpenGL
elsewhere, since OpenGL 2.0 runs on the oldest GPUs. The Linux build has no `wgpu`, so
there `"wgpu"` means `"auto"`. The `LOW_RENDERER` environment variable (`glow` or `wgpu`)
wins over it. The macOS app ignores the key.

`editor` is the command the Review tab runs to open a changed file at a line (its path, or
O): `{path}` becomes the file's absolute path and `{line}` the line, each passed as one
argument, without a shell (`"zed {path}:{line}"`, `"subl {path}:{line}"`, `"code -g
{path}:{line}"`). Without it, the file opens in the system's default application. The
terminal's Settings also uses it to open `config.toml` when neither `$VISUAL` nor
`$EDITOR` is set ([tui.md](tui.md#the-editor)).

## `[local]` and `[[local.models]]`

Models LOW runs itself with llama.cpp's `llama-server` ([local-models.md](local-models.md)).

```toml
[local]
server_binary = "/opt/llama.cpp/bin/llama-server"  # default: $LLAMA_SERVER, then PATH
keep_alive = "session"     # "session": stop the models LOW started when you quit
                           # "always": leave them running for the next session
port = 8090                # fixed port; default: a free one
gpu_headroom_mib = 1024    # GPU memory kept free for the OS and other apps
idle_minutes = 15          # stop a model LOW started after this long without a turn; 0: never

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
mmproj = "/models/mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf"   # image projector: the model reads pictures
```

| Key | Default | Meaning |
|---|---|---|
| `server_binary` | none | The `llama-server` to run. Without it LOW uses `$LLAMA_SERVER`, then `PATH`. A model's own `binary` wins over it |
| `keep_alive` | `"session"` | `"session"`: LOW stops the models it started when you quit (and in the cases below); `"always"`: they keep running for the next session |
| `port` | none | A fixed port for the servers LOW starts. Left out, a free one |
| `gpu_headroom_mib` | `1024` | GPU memory, in MiB, kept free for the OS and other apps when LOW fits a model |
| `idle_minutes` | `15` | Stop a model LOW started after this many minutes without a turn; `0` never. Left at 15, it is 5 in low-memory mode |
| `models` | none | The `[[local.models]]` entries, one per model |

| `[[local.models]]` key | Default | Meaning |
|---|---|---|
| `id` | required | The model's name: `local/<id>` |
| `path` | required | The GGUF file, as an absolute path (`~` is not expanded) |
| `binary` | none | A `llama-server` for this model only |
| `ctx` | `"auto"` | The context size in tokens, or `"auto"` to let LOW fit it |
| `kv` | none | The KV cache type: `f16`, `q8_0`, `q4_0` (or another llama.cpp type). Left out, LOW fits it |
| `thinking` | none | How to turn reasoning up, down or off (below). Left out, LOW reads the chat template |
| `sampling` | none | Sampling settings (below) |
| `extra_args` | `[]` | Arguments appended to the `llama-server` command line |
| `source` | none | Where the file came from; written by `low local pull`, informational |
| `read_tps` | none | Measured prompt-reading speed, tokens a second; written by `low local bench` |
| `gen_tps` | none | Measured writing speed, tokens a second |
| `mmproj` | none | The model's image projector file: the server starts with `--mmproj`, and the model reads pictures |

`ctx` and `kv` are the two entries the apps and the terminal's Model manager change for
you. When a model does not fit, they offer a smaller context or a smaller KV cache that
would ("Use 32K", "Use q8_0"), and choosing one writes `ctx` or `kv` into that model's
entry in place, keeping your comments. Taking one out again leaves the rest of the entry
as it was.

`read_tps` matters: LOW sizes tool output and the default context by how fast the model
reads (see [context.md](context.md)). Without it, LOW starts from a cautious guess and
corrects it from llama-server's timings as the session goes.

### When a local model runs

A local model loads when something needs it: the first message of a session that uses
it (or a compaction), or Run in the model manager. Opening or resuming a session, choosing
a model and listing models never start llama-server, so a session opens at once and shows
the model loading when you send its first message.

With `keep_alive = "session"`, LOW stops a model it started:

- when you press Stop;
- 30 seconds after the last session using it closes, unless one opens on it again;
- after `idle_minutes` without a turn. The default is 15 minutes, or 5 in low-memory mode
  (`[app] low_memory`); 0 turns this off;
- when another model does not fit beside it and it has no turn in progress;
- when you quit.

With `keep_alive = "always"` only Stop does, and a model keeps running after LOW quits for
the next session to use. Stop also stops a model another program started.

Stop ends the turn of a session answering with that model, with "The model was stopped."
The other sessions on it are not changed: they load the model again on their next
message.

To fit a model to the machine, LOW reads its GGUF file's header (layers, context length,
attention shape) once and keeps it, with the fit it last worked out, in
`<cache>/gguf-meta.json`. Each entry has the file's size and modification time, and a
file that changed is read again. Deleting `gguf-meta.json` is safe: LOW reads the headers
again when it next needs them.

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

| Key | Default | Meaning |
|---|---|---|
| `style` | `"template_kwargs"` | `"template_kwargs"`: levels go to llama.cpp's `chat_template_kwargs`; `"always_on"`: the model always reasons and has no control; `"none"` |
| `levels` | `[]` | The levels the template accepts |
| `level_key` | `"reasoning_effort"` | The template variable that carries the level |
| `default` | none | What is sent when you have not picked a level |
| `off` | none | What is sent for `/effort off` |

A requested level the model lacks maps to the nearest level below it (`high` becomes
`medium` above), or to its lowest when none is below.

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

Each table takes `temperature`, `top_p`, `top_k`, `min_p` and `presence_penalty`; a key
left out is the server's own. Use the values the model's authors recommend. Claude models
choose their own sampling, so these settings never apply to them.

## `[providers.<id>]`

For servers and services that are not built in, or to change a built-in one
([providers.md](providers.md) walks through each):

```toml
[providers.lab]
type = "openai-compatible"     # openai-compatible, llama-server, ollama, openai, openrouter, venice, anthropic, chatgpt
base_url = "http://10.0.0.5:8000/v1"
api_key_env = "LAB_API_KEY"    # or store one with: low auth set lab
headers = { "X-Team" = "research" }
models = [{ id = "qwen3-32b", context_window = 32768 }]   # windows the server does not report
```

| Key | Default | Meaning |
|---|---|---|
| `type` | the id, for a built-in id | `openai-compatible`, `llama-server`, `ollama`, `openai`, `openrouter`, `venice`, `anthropic` or `chatgpt`. A built-in id (`anthropic`, `openai`, `openrouter`, `venice`, `ollama`, `chatgpt`) may leave it out; any other id needs it |
| `base_url` | the provider's own | The server's address |
| `api_key_env` | the provider's usual variable | The environment variable that holds the key. Keys never go in this file |
| `headers` | none | Extra HTTP headers sent with every request |
| `models` | `[]` | Facts the server does not report, one entry per model: `id`, `context_window`, `vision` (the model reads pictures) and `pdf` (it reads a PDF itself; left out, it follows `vision`) |
| `hide` | `[]` | Model ids left out of every model picker |
| `body_encoding` | `"auto"` | ChatGPT plan only: `"auto"` compresses a request body over 768 KiB with zstd; `"none"` never does |
| `web_search` | on; off for a ChatGPT plan | Whether this provider's own web search may be offered ([web-search.md](web-search.md)) |
| `parallel` | none | Sub-agents at once on this provider, 1 to 24 (below) |

Then use `default_model = "lab/qwen3-32b"`. LOW asks llama-server for its context size;
for other servers it uses the model list, then `models`, then a conservative default.
`vision` and `pdf` decide how attached files are sent ([attachments.md](attachments.md)).
Without `api_key_env`, an OpenAI-compatible provider named `groq`, `together`, `deepseek`
or `mistral` reads `GROQ_API_KEY`, `TOGETHER_API_KEY`, `DEEPSEEK_API_KEY` or
`MISTRAL_API_KEY`.

`hide` leaves models out of every model picker (the apps' Settings › Providers › Models
toggles write it). A built-in provider needs no `type`: its id says it, so this is enough:

```toml
[providers.anthropic]
hide = ["claude-haiku-5-5"]    # model ids as the provider lists them
```

`parallel` sets how many sub-agents run at once on this provider, 1 to 24, in place of
`[agents] parallel`. Without it, a server on this computer or a private network (loopback,
10/8, 172.16/12, 192.168/16, link-local, IPv6 unique-local, `.local`) and Ollama run one
at a time, and any other provider gets `[agents] parallel`. A model LOW runs itself takes
its number from the computer, whatever this says
([local-models.md](local-models.md#sub-agents-on-this-computer)).
It has no row in Settings (`low settings set providers.together.parallel 4` writes it),
and applies to sessions opened afterwards ([agents.md](agents.md#several-at-once)).

```toml
[providers.together]
type = "openai-compatible"
base_url = "https://api.together.xyz/v1"
parallel = 4                   # sub-agents at once on this provider
```

## ChatGPT plan

With a ChatGPT plan (Plus or Pro), eligible requests in LOW can use the usage included in
your plan or credits balance. LOW is free and adds no charge. It uses OpenAI's documented
sign-in for open-source apps: your browser opens OpenAI's page, you approve LOW there,
and requests go straight to `https://api.openai.com/v1/responses`.

```sh
low auth login chatgpt        # opens the browser; --no-browser prints the address instead
low auth status               # who is signed in, and whether plan use is enabled
```

```toml
default_model = "chatgpt/<model>"   # a model your plan lists; just "chatgpt" takes the first
```

The models are your account's own: LOW asks OpenAI for the list each time (`low setup`, the
model pickers), so none is built in.

**Plan use must be allowed.** On the consent page, keep "use your ChatGPT plan" on. If you
turned it off, LOW keeps the sign-in but makes no requests with it; turn it on later with
`low auth login chatgpt --consent`, or use an API key.

**A second account or workspace** is another provider of the same type, with its own
sign-in:

```toml
[providers.chatgpt-work]
type = "chatgpt"
models = [{ id = "<model>", context_window = 200000 }]   # optional: a window to use
```

`low auth login chatgpt --as work` creates this section and signs in to it; then use
`default_model = "chatgpt-work/<model>"`. LOW never switches account, or falls back to an
API key, by itself: not when a limit is reached, not ever. You choose the account by
choosing its model.

**What is ignored.** For `type = "chatgpt"`, `base_url`, `headers` and `api_key_env` are
ignored, so the sign-in's token only ever goes to OpenAI. `models` is honoured: a
`context_window` there wins over the one OpenAI's model list names (else 128,000).

**Where things are kept.**
- The sign-in (OpenAI's client id for LOW's registration, your account's id and email,
  the granted scopes, and the access, refresh and ID tokens) is one record per provider,
  in the system keychain (service `low`), or in `credentials.toml` (readable only by you)
  when there is no keychain, `[secrets] store = "file"` or `LOW_KEYCHAIN=off`. It is never
  written to `config.toml`, logs, sessions or the app's protocol.
- This computer's id for OpenAI (`ext_agent_host_id`, a random key's thumbprint, not
  your email or account) is in `<state>/auth/host-id`. It is the same for every account
  on this computer and is not removed by signing out. A new `LOW_HOME` is a new computer.
- Your email and account id stay on this computer; LOW sends them nowhere but to OpenAI's
  sign-in page, as a hint for signing in again.
- Tokens are renewed as they expire (about every hour), and the replacement is saved
  before it is used, so several LOW windows and terminals can share one sign-in.

**`LOW_AUTH_PORT`** picks the port of the local page the browser returns to
(`http://127.0.0.1:<port>/auth/callback`). Without it the system picks a free one. The
sign-in waits ten minutes for the browser.

**Web search on the plan** is off until you turn it on for the provider (Settings ›
Providers, "Let ChatGPT search the web", writes it):

```toml
[providers.chatgpt]
web_search = true    # offer ChatGPT's own web search; the default is false
```

Then LOW offers the plan's built-in `web_search` tool where `[tools] web_search`, the
session's profile and your permission rules allow it, as for Claude models. The plan's
model list does not say which models take hosted tools, so the setting alone decides. If
the plan route refuses the tool for a model (an HTTP 400 that names `tools`,
`web_search` or a hosted tool), LOW sends the same turn again once without it, notes
"ChatGPT plan: web search is not available for this model.", and remembers that per
provider and model in `<state>/refusals.toml`, so later requests and sessions leave it out
(the plan's card in Settings says so). Like `[tools] web_search` it is fixed for a context
epoch. Each search shows in the transcript as a step ("Searched the web · query"), and the
answer's cited pages as a "Sources" row. On Anthropic, `web_search = false` turns its
search off. [web-search.md](web-search.md) has the rest.

**Limits of the plan route.** No output cap, sampling settings or exact token counting
(context use is an estimate); no server-side conversation state or background mode; no
hosted tools but web search, which is opt-in (file search, code interpreter and the like);
no audio, video or file uploads; no cost display; effort levels only as each model takes
them (OpenAI's model list names them; a level a model lacks sends the nearest one below,
`off` it lacks sends no reasoning settings, and a model the list does not name takes low,
medium and high); and no sign-in on a computer without a browser.

**Usage and sign-out.** Review usage, and LOW's limit, at
[ChatGPT settings, Usage](https://chatgpt.com/settings/usage). When a limit is reached
LOW stops the turn and links there; it does not retry. `low auth logout chatgpt` asks
OpenAI to end the session, then forgets the tokens on this computer (the registration is
kept for the next sign-in). If OpenAI could not be reached, LOW says so; you can
disconnect LOW in ChatGPT settings at any time. If OpenAI forgot LOW's registration,
`low auth login chatgpt --new` registers it again.

## `[context]`

How much of the context window each part may take, and when LOW compacts
([context.md](context.md)).

```toml
[context]
cloud_max_tokens = 200000        # cap on a cloud model's window, even if it allows more
max_read_secs_per_result = 15.0  # local tool output is capped at what the model reads in this time
cloud_result_cap = 10000         # tool output cap (tokens) for cloud models
warn_pct = 70                    # context meter takes the warning colour here
compact_pct_local = 90           # compaction is suggested (or run) at this fill, local models
compact_pct_cloud = 80           # same, cloud models
auto_compact = true              # compact automatically instead of only suggesting it
```

| Key | Default | Settings row | Meaning |
|---|---|---|---|
| `cloud_max_tokens` | `200000` | Largest window for cloud models | A cloud model's window counts as at most this, even when the model allows more |
| `max_read_secs_per_result` | `15.0` | Longest tool result, local models | A local model's tool output is capped at what it reads in this many seconds, clamped to 600 to 4,000 tokens |
| `cloud_result_cap` | `10000` | Longest tool result, cloud models | The tool output cap, in tokens, for cloud models |
| `warn_pct` | `70` | Warn at | The context meter takes the warning colour at this fill, in percent |
| `compact_pct_local` | `90` | Compact at, local models | Compaction is suggested, or run, at this fill |
| `compact_pct_cloud` | `80` | Compact at, cloud models | The same, for cloud models |
| `auto_compact` | `true` | Compact automatically | Compact automatically instead of only suggesting it |

Output beyond a cap is saved to a file the model can page through. Each cap is also held to
a quarter of the room left in the window, never below 600 tokens.

## `[cache]`

```toml
[cache]
stable_ttl = "1h"   # how long the provider keeps the tools and system prompt: "5m" or "1h"
tail_ttl = "5m"     # how long it keeps the conversation: "5m" or "1h"
```

| Key | Default | Meaning |
|---|---|---|
| `stable_ttl` | `"1h"` | How long the provider keeps the tools and the system prompt cached (Settings: "Keep the instructions cached for") |
| `tail_ttl` | `"5m"` | How long it keeps the conversation cached ("Keep the conversation cached for") |

Each takes `"5m"` or `"1h"` (also written `"short"` and `"long"`). Only the routes that
take explicit cache breakpoints use them: Anthropic, and OpenRouter's Claude models. There
the stable prefix, which is the same across sessions and days, is kept for an hour by
default: writing it costs more once an hour and saves reading it again after every pause
longer than five minutes. `"1h"` on the tail suits people who think long between messages.
OpenAI's API and the ChatGPT plan cache prefixes on their own (LOW sends a
`prompt_cache_key` so a session's requests reach the same cache), and a local model keeps
its own KV cache, so `[cache]` changes nothing there. A change applies from a session's
next context epoch. [caching.md](caching.md) explains what each route caches.

## `[agent]`

```toml
[agent]
narrate = "on"      # after five tool steps in a row with nothing said, remind the model to
                    # say what it is doing (at most twice a turn, never headless); or "off"
max_steps = 200     # model requests for one message
```

| Key | Default | Meaning |
|---|---|---|
| `narrate` | `"on"` | After five tool steps in a row with nothing said, remind the model to say in a few words what it is doing, at most twice a turn and never in `low -p`. `"off"` leaves it silent. Settings: Context › "Remind the model to say what it is doing" |
| `max_steps` | `200` | The most model requests one message makes. At the limit LOW asks the model once more, without running any tool it calls, to say what is done, what is not and what it would do next; that answer ends the turn. `--max-steps` overrides it for one run. Applies from your next message |

When an answer ends the turn while the model's todo list still has items that are not
done, LOW names those items to the model once and lets it go on: it finishes them, or
updates the list and answers. Not in Plan mode, not for sub-agents, and not when the answer
asks you something.

## `[permissions]`

```toml
[permissions]
default_mode = "ask"     # plan, ask, accept-edits, auto or allow-all
allow = ["bash(cargo test*)", "edit(src/**)", "fetch(domain:docs.rs)"]
ask = ["bash(git *)"]
deny = ["bash(git push*)"]
add_dirs = ["../shared-lib"]   # folders outside the project the agent may write to
```

| Key | Default | Meaning |
|---|---|---|
| `default_mode` | `"ask"` | The mode new sessions start in: `plan` (read-only), `ask`, `accept-edits` or `auto`. `auto` needs the OS sandbox on and checked, or `--dangerously-auto`; without either a session in it does not start. `allow-all` is read only from this file (a project's settings that set it are refused) and applies only where it was confirmed (below) |
| `allow` | `[]` | Rules that let a call through without asking |
| `ask` | `[]` | Rules that ask every time, whatever was allowed before |
| `deny` | `[]` | Rules that refuse the call |
| `add_dirs` | `[]` | Folders outside the project the agent may also write to |

Rules are `tool(pattern)`, or a bare `tool` for every use of it. In a command pattern
(`bash(…)`) and a URL pattern, `*` matches any run of characters, `/` included; in a path
pattern (`read`, `write`, `edit`, `glob`, `grep`) `*` stays inside one folder and `**`
crosses folders, and paths are relative to the project folder. `fetch(domain:x)` matches
`x` and its subdomains. A command's rules are matched against the whole command and
against each part of it, so `bash(git push*)` catches `cd app && git push`. An `edit` rule
covers `write` too (new files under its pattern); a `write` rule covers only `write`. Deny
wins over ask, and ask wins over allow. `deny = ["web_search"]` turns the provider's web
search off. [permissions.md](permissions.md#rules) has the full syntax.

Some things are never allowed whatever the rules say: LOW's own tools never read or write
`~/.ssh`, `~/.aws`, `~/.gnupg`, the keychain and similar credential stores. Reading a `.env`
file asks unless an allow rule names it, in every mode but Allow everything.

[permissions.md](permissions.md) has the whole order of the checks, what each choice on an
approval grants, how a shell command is split into parts, and what Allow everything still
asks about or blocks.

`default_mode = "allow-all"` (Allow everything) makes new and resumed sessions start in it,
but only in a folder where Allow everything was confirmed: the confirmation is still one
per folder, given the first time you choose the mode there (kept in `<state>/acks.toml`;
Settings › Permissions › "Forget confirmations" clears them). In any other folder a
session starts in Ask, and says why once. Chosen in a session instead, the mode lasts only
for that session. A headless run (`low -p --mode allow-all`, or a default of `allow-all`)
needs `--dangerously-allow-all`, which also implies `--dangerously-auto`; without it a
default of `allow-all` starts in Ask.

### Rules for one project: `.low/settings.toml`

A project can keep its own rules in `.low/settings.toml` inside its folder, for example to
share them with everyone who works on the repository:

```toml
[permissions]
allow = ["bash(cargo test*)", "edit(src/**)"]
ask = ["bash(git *)"]
deny = ["bash(git push*)"]
```

LOW reads them only for a project you trust (the "Trusted" switch in Settings › Projects,
in the apps and in the terminal). In any other folder they are ignored, since anyone could
have written them. They add to the rules in config.toml, with the same order: deny wins
over ask, and ask over allow. A trusted project whose file does not parse does not start a
session until the file is fixed.

Beside it, `.low/settings.local.toml` holds your own settings for the folder (not for
committing); it is the only project file Settings and `low settings --local` write.
Either file may set `default_model`, `default_effort`, `[permissions]`, `[context]`,
`[memory]` and `[anthropic]`. Any other table there is an error that names the file. LOW
asks whether to trust a folder before its first session when the folder has something to
trust, and keeps the answers in `trust.toml` in the state folder. [trust.md](trust.md) has
the whole story: which file wins, what LOW asks, and where the answers live. The folder's
own slash commands (`.low/commands`) are in [keys.md](keys.md#your-own-slash-commands).

A project file may also add MCP servers (`[mcp.servers.<name>]`, never the `[mcp]` caps)
and hooks (`[[hooks.pre_tool_use]]`, `[[hooks.post_tool_use]]`, `[[hooks.stop]]`). These
are commands LOW runs, so trusting the folder approves them as they are then: when a server
or hook is added or changed later (a `git pull`), the folder asks for trust again, listing
each command, and its servers and hooks are left out until you answer. A project server
named like one of config.toml's is ignored; yours is used.

Choosing "This pattern, for this project" on an approval card adds the rule to the shared
`.low/settings.toml` (creating it if needed) and keeps the file's comments. The rule is
allowed for the rest of the session at once; in a project you have not trusted yet it
applies to later sessions once you trust it.

## `[memory]`

```toml
[memory]
files = ["LOW.md", "AGENTS.md"]   # checked in each folder from the repository root down; first match wins
budget_local = 2000               # most tokens of memory files for a local model
budget_cloud = 8000               # same, for cloud models
```

| Key | Default | Meaning |
|---|---|---|
| `files` | `["LOW.md", "AGENTS.md"]` | The file names LOW looks for in each folder from the repository root down to the session's folder; in each folder the first that exists is read |
| `budget_local` | `2000` | The most tokens of memory files a local model gets |
| `budget_cloud` | `8000` | The same, for cloud models |

The global `LOW.md` in the config folder is read first, and `LOW.local.md` (not for
committing) last. A line `@path/to/file.md` imports another file. A change applies from a
session's next context epoch, and `/memory reload` reads the files again.
[context.md](context.md) has the details.

## `[anthropic]`

```toml
[anthropic]
fallbacks = "default"   # "off" disables server-side fallback to another model after a refusal
```

| Key | Default | Meaning |
|---|---|---|
| `fallbacks` | `"default"` | On the Claude models that offer it, the server may answer with another Claude model after a refusal. `"off"` turns that off. Settings: Advanced › "Fall back to another Claude model after a refusal" |

## `[keys]`

Key bindings by action name, in the terminal and both apps:

```toml
[keys]
"app.settings" = ["ctrl+,", "f7"]
"tool.toggle_last" = []
```

[keys.md](keys.md) lists every action and its default chords.

## `[mcp]`

Tools from Model Context Protocol servers. The caps are config.toml only; servers may also
come from a trusted project (above). [mcp.md](mcp.md) describes the servers, their keys,
their states and the limits.

```toml
[mcp]
max_tools_full = 40      # most MCP tools offered to a cloud model
max_tokens_full = 6000   # most tokens their specs may cost a cloud model's prompt
max_tools_lean = 8       # the same for local models; 0 offers them none
max_tokens_lean = 1000
idle_minutes = 10        # a server with no call for this long is stopped

[mcp.servers.files]      # a server run as a child process
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "."]
enabled = true

[mcp.servers.tracker]    # a server reached over HTTP
url = "https://mcp.example.com/mcp"
key_header = "X-API-Key"
```

| `[mcp]` key | Default | Meaning |
|---|---|---|
| `max_tools_full` | `40` | The most MCP tools offered to a cloud model |
| `max_tokens_full` | `6000` | The most tokens their descriptions may add to a cloud model's prompt |
| `max_tools_lean` | `8` | The same for local models; `0` offers them none |
| `max_tokens_lean` | `1000` | The same for local models |
| `idle_minutes` | `10` | A server with no call for this long is stopped; the next call starts it again. With `[app] low_memory = "on"` it is 3 |

| `[mcp.servers.<name>]` key | Default | Meaning |
|---|---|---|
| `command` | none | The program to run as a child process. Exactly one of `command` and `url` |
| `args` | `[]` | Its arguments |
| `env` | none | Extra environment for the child. Not for secrets |
| `key_var` | none | The variable the saved key is passed to the child in |
| `url` | none | The address of a server reached over Streamable HTTP |
| `headers` | none | Fixed HTTP headers. Not for secrets |
| `key_header` | `Authorization: Bearer <key>` | The header the saved key goes in |
| `key_env` | none | A variable of LOW's environment to read the key from before the saved one |
| `tools` | `[]` | Globs of the server's tools to offer; empty offers all |
| `exclude` | `[]` | Globs of tools never offered |
| `timeout_secs` | `60` | How long one call may take, 1 to 600 seconds |
| `start_timeout_secs` | `30` | How long the server may take to start and answer its first request |
| `enabled` | `true` | Off, the server is never started (Settings › MCP servers switches it) |
| `protocol` | none | Pin the protocol version (`"2025-11-25"`) instead of asking the server |

A server's name is 1 to 32 letters, digits, `-` or `_`, without `__`. A server that breaks
a rule (both `command` and `url`, a timeout out of range) is shown with its error, and the
rest of the file still reads. Save a server's key with `low mcp key <name>` or Settings ›
MCP servers ([mcp.md](mcp.md#keys)).

## `[hooks]`

Commands run before and after tool calls and when a turn ends; they add up across
config.toml and the project's files. [hooks.md](hooks.md) describes what each hook
receives, how one blocks a call, and its timeout.

```toml
[[hooks.pre_tool_use]]
match = "bash"                 # a permission rule; left out, every tool
command = "scripts/check-push.sh"
timeout_secs = 30
```

| Key | Meaning |
|---|---|
| `[[hooks.pre_tool_use]]` | Runs before a tool call, before its permission check. Exit 2 blocks the call |
| `[[hooks.post_tool_use]]` | Runs after a tool call. Exit 2 adds its stderr to the result |
| `[[hooks.stop]]` | Runs when a turn ends |
| `match` | A permission rule that picks the calls (`bash`, `edit(src/**)`, `mcp(tracker:*)`); left out, every tool |
| `command` | The command, run with `sh -c` (`cmd /D /S /C` on Windows) in the project folder |
| `timeout_secs` | Seconds it may take: 30 by default, at most 600 |

## `[secrets]`

Where LOW keeps the API keys and sign-ins it saves (config.toml only).

```toml
[secrets]
store = "keychain"   # the OS keychain (default); macOS may ask for your password
# store = "file"     # credentials.toml in this folder, readable only by you; the keychain is never touched
```

| Key | Default | Meaning |
|---|---|---|
| `store` | `"keychain"` | `"keychain"`: the OS keychain. `"file"`: `credentials.toml` in the config folder, readable only by you. Settings: Providers › "Keep keys and sign-ins in" |

With `"file"`, LOW never reads or writes the keychain, so it never asks for a password.
Keys saved in the keychain earlier are not read any more: add them again (`low auth set
<provider>`, or Settings › Providers) and sign in to ChatGPT again. `LOW_KEYCHAIN=off` (or
`0`, `no`, `false`, `file`) in the environment does the same for one run. A change takes
effect when LOW restarts.

## `[sandbox]`

```toml
[sandbox]          # config.toml only
enabled = false    # run `bash` and `!` commands in the OS sandbox
network = false    # sandboxed commands' network: false, true or "allowlist"
# allow_sets = ["rust", "npm"]                            # with "allowlist": LOW's named sets
# allow_domains = ["internal.example.com", "10.1.2.3:8443"]  # with "allowlist": more domains
# always_ask_to_leave = false  # true: leaving the sandbox asks every time, in every mode
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Run `bash` and `!` commands in the OS sandbox |
| `network` | `false` | What sandboxed commands may reach: `false` (or `"off"`) nothing, `true` (or `"on"`) any address, or `"allowlist"`: only the domains of `allow_sets` and `allow_domains`, through LOW's own proxy. An older file's `true` or `false` reads as before |
| `allow_sets` | `[]` | With the allowlist, LOW's named sets of domains, all off until chosen: `rust` (crates.io, static.crates.io, index.crates.io, static.rust-lang.org), `npm` (registry.npmjs.org), `python` (pypi.org, files.pythonhosted.org), `go` (proxy.golang.org, sum.golang.org), `maven` (repo.maven.apache.org, repo1.maven.org), `rubygems` (rubygems.org), `nuget` (api.nuget.org, globalcdn.nuget.org) and `github` (github.com, githubusercontent.com; GitHub can also receive data) |
| `allow_domains` | `[]` | With the allowlist, more domains, such as `internal.example.com`, or an address with a port, `10.1.2.3:8443`. Each domain covers its subdomains; ports 80 and 443 unless the entry names one; an address needs its own entry |
| `always_ask_to_leave` | `false` | A `bash` call that leaves the sandbox (`outside_sandbox`) asks every time, in every mode, Allow everything included, and "this pattern" is not offered. With `false`, Allow everything runs it without asking (but once for a command flagged with a risk that is asked every time, such as a credential store or administrator), and the other modes can allow its pattern for the session ([sandbox.md](sandbox.md#leaving-the-sandbox)) |

The allowlist works where the sandbox can hold commands to the proxy: Seatbelt on macOS
and bubblewrap on Linux. With Landlock Settings says "The allowlist needs bubblewrap.",
and it is not offered on Windows. The proxy decides by host name only and does not read
TLS; programs that ignore `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` (git over SSH, for
one) cannot connect. While a foreground command waits for a domain the list does not
hold, LOW asks: Allow once, For this session, or Deny.

LOW has no OS sandbox on Windows: commands run with your own rights, and the sandbox's
status says so. For a sandbox there, run LOW inside WSL 2, where it uses bubblewrap.

Settings › Permissions › Sandbox shows these rows: the network as Off, On or Allowlist, a
switch for each set, the other domains, and the status, which also says how the
attached-file readers are held (`readers`). A change applies to sessions opened
afterwards. [sandbox.md](sandbox.md) describes what the sandbox allows on each platform,
the check LOW runs before it trusts it, and its known limits.

## `[shell]`

```toml
[shell]                  # config.toml only
windows = "auto"         # the shell on Windows: auto, git-bash, pwsh, powershell or cmd
# path = 'C:\Program Files\Git\bin\bash.exe'   # where the chosen one is, when LOW cannot find it
timeout_secs = 120       # a command's time limit when the model sets none
max_timeout_secs = 600   # the longest a command may ask for (at most 3600)
background_max = 8       # background commands at once in a session
```

| Key | Default | Meaning |
|---|---|---|
| `windows` | `"auto"` | The shell commands run in on Windows. `"auto"` takes the first found of Git Bash, PowerShell 7 and Windows PowerShell 5.1; `"git-bash"`, `"pwsh"`, `"powershell"` and `"cmd"` choose one (cmd runs only when chosen). macOS and Linux always use `/bin/bash`, else `/bin/sh` |
| `path` | none | Where the chosen shell's program is, when LOW cannot find it |
| `timeout_secs` | `120` | How long a foreground command may run when the call sets no limit, from 1 s to `max_timeout_secs` |
| `max_timeout_secs` | `600` | The most a call may ask for, from 1 s to 3600 |
| `background_max` | `8` | Background commands that run at once in a session; another is refused until one stops |

The shell is named in the prompt, so `windows` and `path` are fixed for a context: a change
applies to new conversations, and to an open one from its next context (a compaction,
`/clear` or a change of model). The limits apply at once, also in an open session.
Settings › Advanced › Commands shows them as "A command's time limit", "The longest a
command may ask for" and "Background commands at once"; "Shell on Windows" and "Where the
shell is" only on Windows.

## `[rewind]`

```toml
[rewind]               # config.toml only
commands = true        # rewind and Review cover what commands change, not only edits
max_files = 20000      # more files than this (not ignored): commands are not tracked
max_file_mb = 2        # a larger file is noted as changed but not kept
max_scan_ms = 1500     # a scan that takes longer: this command is not tracked
```

| Key | Default | Meaning |
|---|---|---|
| `commands` | `true` | Rewind and Review also undo what `bash` commands change in the project |
| `max_files` | `20000` | A project with more files than this that are not ignored: commands are not tracked, and a notice says so once a session |
| `max_file_mb` | `2` | A file larger than this is noted as changed but not kept, so it cannot be put back |
| `max_scan_ms` | `1500` | A command whose scan of the project takes longer is not tracked |

Never tracked: your own `!` commands, background commands, and changes outside the
project. Settings › Advanced › Rewind has the switch ("Rewind covers commands") and says
the bounds in effect; the bounds are set here. A change applies to sessions opened
afterwards.

## `[agents]`

```toml
[agents]                  # config.toml only
enabled = true
local = false             # also for local models (LOW's server then gets a slot per sub-agent)
parallel = 8              # sub-agents at once on a cloud model, 1 to 24
max_steps = 40            # of one sub-agent
timeout_secs = 900        # of one sub-agent
max_tokens = 300000       # of one sub-agent; 0 for no limit
turn_max_tokens = 3000000 # input tokens of all the sub-agents one message starts; 0 for no limit
turn_timeout_secs = 1800  # their time together, not counting time spent waiting for you; 0 for no limit
turn_max_cost_usd = 0     # their cost together, in dollars, on a model paid per token; 0 for no limit
tools = ["bash", "fetch", "glob", "grep", "read"]
```

| Key | Default | Settings row | Meaning |
|---|---|---|---|
| `enabled` | `true` | Let the model start sub-agents | Offer the `task` tool |
| `local` | `false` | Also for local models | Offer it to local models too, and give LOW's own llama-server a slot for each sub-agent this computer can run beside the conversation |
| `parallel` | `8` | Run at once | Sub-agents at once on a cloud model, read as 1 to 24 |
| `max_steps` | `40` | Most steps | Model steps of one sub-agent, then one request for its report |
| `timeout_secs` | `900` | Time limit | Seconds one sub-agent may run |
| `max_tokens` | `300000` | Most input tokens | Prompt tokens over one sub-agent's run; 0 for no limit |
| `turn_max_tokens` | `3000000` | Most input tokens per turn | Input tokens of all the sub-agents one message starts; 0 for no limit |
| `turn_timeout_secs` | `1800` | Time limit per turn | Their time together, not counting time spent waiting for you; 0 for no limit |
| `turn_max_cost_usd` | `0` | Most cost per turn | Their cost together in dollars, on a model paid per token; 0 for no limit |
| `tools` | `["bash", "fetch", "glob", "grep", "read"]` | Tools | The built-in tools a sub-agent gets |

The `task` tool runs a read-only sub-agent with its own limits, several at once when the
model asks for several in one step; [agents.md](agents.md) describes it. On a model LOW
runs itself the number comes from the computer: Settings › Advanced › Sub-agents › On this
computer shows it, and it has no key
([local-models.md](local-models.md#sub-agents-on-this-computer)). Ollama and other local
servers run one at a time, and a provider can set its own number with
`[providers.<id>] parallel`.
`turn_max_cost_usd` may hold a fraction (`2.5`); Settings shows it as "$2.50" and its field
takes whole dollars. The three `turn_` keys bound all the sub-agents one message starts
together: when one is reached, the running ones stop, the queued ones do not start, and the
turn goes on with what they wrote.

The rows are on Settings › Advanced › Sub-agents, in the order of the table, with On this
computer after Run at once. A 0 in a
token, time or cost limit reads "No limit". `enabled` and `local` apply from a session's
next context epoch; the others apply at once, from the next sub-agent or batch.

## `[profiles]`

```toml
[profiles]
default = "writer"   # one of your own; "low" (LOW's own) when left out
```

| Key | Default | Meaning |
|---|---|---|
| `default` | `"low"` | The profile new sessions start with, in the terminal and in the apps, unless `low --profile` names another |

Advanced. LOW's own profile, `low`, works for every task and is the default; your own
profiles are files in `<config>/profiles/<id>.toml`, described in
[profiles.md](profiles.md). The names of earlier built-ins (`code`, `general`, `research`)
mean `low`, and an id no profile has falls back to it.

## `[skills]`

```toml
[skills]
disabled = ["release-notes"]   # left out of every session's index of skills
```

| Key | Default | Meaning |
|---|---|---|
| `disabled` | `[]` | Skills left out of every session's index. Settings › Skills switches each one |

Skills are folders with a `SKILL.md` in `<config>/skills/` and, in a trusted project,
`.low/skills/`; [skills.md](skills.md) describes them. A change applies from a session's
next context epoch.

## `[tools]`

```toml
[tools]
web_search = true   # offer the provider's own web search to cloud models
```

| Key | Default | Meaning |
|---|---|---|
| `web_search` | `true` | Offer the provider's own web search to cloud models. Settings: General › "Let cloud models search the web" |

Two providers have a search LOW can offer: Anthropic, for the Claude models LOW lists, and
the ChatGPT plan, only with `[providers.<id>] web_search = true` (see [ChatGPT
plan](#chatgpt-plan)). The OpenAI API, OpenRouter, Ollama, other servers and local models
have none. It is offered only where the session's profile allows it;
`[providers.<id>] web_search = false` turns it off for one provider, and a
`deny = ["web_search"]` rule turns it off everywhere. A search is never asked about: an
`ask` rule for it does nothing, so the way to keep searches out of a session is to turn
search off before it starts, or deny it.

The tools offered are fixed for a context epoch, so a change takes effect from the next
one (a compaction, `/clear`, a change of model) and the cache is kept
([context.md](context.md)). Every search the provider runs
shows in the transcript as a step ("Searched the web · rust 2027 edition · 5 results",
which opens to the results as links), and the pages an answer cited as a "Sources" row
under it; the usage record counts them (`web_searches`). [web-search.md](web-search.md)
has the rest.

## `[attachments]`

How attached files are sent and kept ([attachments.md](attachments.md)).

```toml
[attachments]
image_detail = "auto"     # "auto": pictures up to what the model reads natively (2576 px on
                          # newer Claude models); "standard": at most 1568 px, about a third
                          # of the tokens
pdf = "auto"              # "auto": a PDF itself when the model reads PDFs, it is at most 8 MB
                          # and takes at most a quarter of the room left; else its text.
                          # "native": always the PDF; "text": always its text
strip_metadata = true     # remove location, camera and time details from pictures
max_file_mb = 30          # the largest file LOW attaches
keep_days = 7             # remove stored files no conversation uses after this many days,
                          # once a day when LOW is idle; 0: only when you clean up
```

| Key | Default | Settings row (General › Attached files) | Meaning |
|---|---|---|---|
| `image_detail` | `"auto"` | Image detail | `"auto"` (Automatic): pictures up to what the model reads natively; `"standard"`: at most 1568 px |
| `pdf` | `"auto"` | PDFs | `"auto"`, `"native"` (Always the original) or `"text"` (Always as text) |
| `strip_metadata` | `true` | Remove location and camera details from images | Remove location, camera and time details from pictures before they are stored |
| `max_file_mb` | `30` | Largest file | The largest file LOW attaches, 1 to 1024 MB |
| `keep_days` | `7` | Remove unused files after | Days before stored files no chat uses are removed, once a day while LOW is idle, 0 to 3650; `0` removes them only when you clean up |

`image_detail` and `pdf` apply to sessions opened afterwards; the other three when LOW
restarts. Files live in `<state>/files/`
([attachments.md](attachments.md#where-files-are-kept)).

## `[usage]` and `[[prices]]`

```toml
[usage]            # config.toml only
record = true      # keep every request's tokens and cost in <state>/usage/

[[prices]]         # config.toml only: your own price, per million tokens in USD
provider = "work"  # a provider's name from [providers], or a type such as "openai"
model = "gpt-x"    # an exact model id, or a prefix ending in `*`
input = 1.50
output = 6.00
cache_read = 0.15  # left out: billed as input
cache_write = 1.90 # writes at the default cache lifetime; left out: billed as input
cache_write_long = 3.00  # writes at the longer lifetime (1 h); left out: as cache_write
# reasoning = 6.00 # left out: reasoning tokens bill as output
# max_prompt = 272000  # above this many prompt tokens: no price
as_of = "2026-11-29"   # optional: the day you read the price
source = "https://example.com/pricing"  # optional

[[prices.tier]]    # optional: another price above a prompt size
above = 200000
input = 3.00
output = 12.00
```

| Key | Default | Meaning |
|---|---|---|
| `[usage] record` | `true` | Keep every request's tokens and cost in `<state>/usage/`. Settings: General › "Keep the usage history" |
| `provider` | required | A provider's name from `[providers]`, or a provider type (`anthropic`, `openai`, `openai-compatible`, …) |
| `model` | required | An exact model id, or a prefix ending in `*` |
| `input`, `output` | required | Dollars per million tokens |
| `cache_read` | as `input` | Cache reads |
| `cache_write` | as `input` | Cache writes at the default lifetime |
| `cache_write_long` | as `cache_write` | Cache writes at the longer lifetime, such as Anthropic's 1 hour |
| `reasoning` | as `output` | Reasoning tokens |
| `max_prompt` | none | Above this many prompt tokens a request has no price |
| `as_of`, `source` | none | The day you read the price (`YYYY-MM-DD`) and its page |
| `tier` | none | `[[prices.tier]]` rows: `above` a prompt size, with their own `input`, `output`, `cache_read`, `cache_write`, `cache_write_long` and `reasoning` |

LOW keeps the tokens of every model request on this computer, with its cost when a price
applies, so the Usage screen and `low usage` can show them by day, model, project and
session. Nothing is sent anywhere. With `record = false` the history stops; each session's
own log still keeps its requests.

Costs are estimates from list prices. LOW ships the prices of the models it offers
(`crates/low-core/src/prices.toml`, each with the date it was read and its page). A
`[[prices]]` row wins over them: first a row naming the provider, then one naming its type.
A ChatGPT plan is "Included in your ChatGPT plan" (with what it would have cost at OpenAI's
API prices), and a model on this computer or a local server is "Local". A model with no row
shows "no price" with its tokens; a row of zeros is a valid price. A row LOW cannot use (a
negative number, a `*` in the middle) is ignored, and `low doctor` and the Prices dialog say
why. Unlike the rest of the file, a price row with a key LOW does not know makes
config.toml fail to read. Changing a price never changes a cost already recorded; "Current
prices" on the Usage screen shows the difference.

"Check for latest prices" (the Usage screen's Prices dialog, `low usage prices --update`)
would ask LOW's own repository for a newer `prices.toml`, only when you click. This build
has no address for it, so it says "Price updates are not set up in this build."
[usage.md](usage.md) describes the history.

`[app] check_updates` takes only `"never"`: LOW asks its releases page only when you click
"Check for updates" ([updates.md](updates.md)).
