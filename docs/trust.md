# Project settings and workspace trust

A project can carry its own LOW settings in its folder. Because anyone could have written
them (a repository you just cloned, say), LOW uses them only in folders you have said you
trust.

## The two project files

| File | What it is for |
|---|---|
| `.low/settings.toml` | Settings shared with everyone who works on the repository. Commit it. |
| `.low/settings.local.toml` | Your own settings for this folder on this computer. Do not commit it. |

Both hold the same things, and only what belongs to a session:

```toml
default_effort = "medium"   # off, low, medium, high, xhigh or max

[permissions]
default_mode = "accept-edits"
allow = ["bash(cargo test*)", "edit(src/**)"]
ask = ["bash(git *)"]
deny = ["bash(git push*)"]
add_dirs = ["../shared-lib"]

[context]
warn_pct = 60

[memory]
files = ["AGENTS.md"]

[anthropic]
fallbacks = "off"
```

They may also add MCP servers (`[mcp.servers.<name>]`, never the `[mcp]` caps) and hooks
(`[[hooks.pre_tool_use]]`, `[[hooks.post_tool_use]]`, `[[hooks.stop]]`). These are
commands LOW runs, so trust covers them as they were when you gave it
([below](#commands-a-project-runs)). [mcp.md](mcp.md#project-servers) and
[hooks.md](hooks.md#where-hooks-come-from) have the details.

A project file may also name the model its new sessions use:

```toml
default_model = "local/granite-4.2-3b"
```

In a trusted folder it wins over `config.toml`'s `default_model` for sessions started
without a model (a model you choose, or `--model`, still wins over both). In any other
folder it is ignored, like the rest of the file.

Anything else (`[ui]`, `[app]`, `[local]`, `[providers]`, `[keys]`, `[sandbox]`,
`[agents]`, `[secrets]` and the other tables, or a misspelt one) is an error that names the
file and the table, and a trusted folder's sessions do not start until it is fixed. So is
a value of the wrong type. Those settings belong to you or to this computer, so they stay
in `config.toml` ([config.md](config.md)). So does `[permissions] default_mode =
"allow-all"`: a project's file may set another default mode, but one that makes Allow
everything the default is refused the same way, since the repository would choose it.

## Which setting wins

From lowest to highest:

1. LOW's defaults
2. `config.toml`
3. `.low/settings.toml`
4. `.low/settings.local.toml`
5. the command line (`--effort`, `--mode`, `--allow`)

The rule lists in `[permissions]` (`allow`, `ask`, `deny` and `add_dirs`) add up across
all five, and deny still wins over ask, and ask over allow, wherever each rule came from:
a `deny` in your local file beats an `allow` on the command line. Hooks add up too, in the
same order. Any other value comes from the highest layer that sets it; a list that is not
a rule list (`[memory] files`) is replaced, not added to.

A project's `add_dirs` let LOW's edit tools write there, but they never widen the OS
sandbox: only `config.toml`'s do ([sandbox.md](sandbox.md)).

"This pattern, for this project", when LOW asks for permission, adds the rule to
`.low/settings.toml` and keeps the file's comments.

## Settings and a project's files

The terminal's Settings (`/settings`, `low settings`) shows the value in effect in this
folder and who set it: a row the project sets says "this project", and one this
computer's file sets says "this project, only you". `s` switches what the screen writes
to between your `config.toml` and this project's `.low/settings.local.toml` ("this
project, only you"), which it makes on the first write after asking; rows a project cannot
hold are dimmed there. `low settings set KEY VALUE --local` does the same from a script.

Settings never writes `.low/settings.toml`, the file you share: its rows are shown, and
`e` opens it in your editor. Neither file is read until you trust the folder, though
Settings still writes your own. [config.md](config.md#settings-and-low-settings) has more
on `low settings`.

## Trusting a folder

A folder is **undecided** until you answer. While it is undecided, or after you choose
"Don't trust", LOW ignores its `.low/settings.toml`, `.low/settings.local.toml` (with the
MCP servers and hooks in them) and `.low/commands`. Its memory files (`LOW.md`, `AGENTS.md`)
are still read, but their `@path` lines import nothing ([context.md](context.md)).

LOW asks "Trust this folder?" before the first session of an undecided folder that has
something to trust: either settings file, a `.low/commands` folder, or a `LOW.md` or
`AGENTS.md` that imports other files with `@path` lines. The question lists each of them,
and each command the settings would run (`MCP server db: db-mcp --ro`, `stop hook:
notify-send done`).

- **The app** (both the Mac app and the one for Windows and Linux) shows a dialog before
  the session opens. "Don't trust" is the default and what Esc does. The session opens
  once the answer is saved.
- **The terminal** asks before the interface starts: `Trust ~/code/website? [y/N]`. It
  asks only when someone can answer (stdin and stderr are a terminal).
- **`low -p`** never asks; an undecided folder is not trusted.

Settings › Projects shows each folder's answer with its "Trusted" toggle, and "Not
decided yet" for a folder that has not been answered. The toggle changes the answer;
trusting asks first.

## Commands a project runs

MCP servers and hooks in a project's files are commands LOW runs on your computer, so
trusting a folder approves them as they are at that moment. LOW keeps a digest of them
with the answer. When they change (a `git pull` adds a server or edits a hook), the
folder waits for trust again:

- until you answer, the project's servers and hooks are left out; its other settings, and
  your own servers and hooks, still apply;
- the next session asks again and lists the commands; the terminal says "This folder's
  commands for LOW changed since you trusted it", and Settings › MCP servers shows the
  project's servers as waiting for trust;
- `low -p` never asks, so changed commands stay unused there.

Answering "Don't trust" (or `N`) then makes the folder untrusted as a whole. A project
server named like one of yours in `config.toml` is never used; yours is.
[mcp.md](mcp.md#project-servers) has more.

## Very broad folders

Some folders are too broad to work in without asking, since LOW can read everything in
them: your home folder, `/`, `/Users`, `/home`, `/root`, a drive's root (`C:\`) or
`C:\Users`, and your home folder's own `Desktop`, `Documents` and `Downloads`. Folders
inside them are not: `~/code/api` and `~/Documents/thesis` are projects like any other.
(The rule is `low_core::project::broad`.)

No chat works in one of these without asking:

- **The terminal**, started in one, asks before the interface opens:

  ```text
  This is your home folder. LOW can read everything in it.
    s  Use a scratch folder (default)
    w  Work here
    c  Cancel
  [S/w/c]
  ```

  (or "This is a very broad folder." for the others). **Use a scratch folder**, the
  default, starts the session in a new scratch folder and says where; **Work here**
  starts it in the folder and remembers the answer, so it is not asked again; **Cancel**
  starts nothing. `low --resume` and `low -c` of a session that lives there do not ask.
- **`low -p`** never asks, so scripts go on; it prints one line on stderr, `low: working
  in your home folder (~); LOW can read everything in it`.
- **The apps** never start a new chat in one without asking. New session, when the
  project it would use (the selected session's, or the most recent) is such a folder,
  starts in a new scratch folder under "No project" instead; the new-session view says
  where the chat works and offers "Choose a folder…". A new session in such a project by
  name (its "New session here"), or such a folder added as a project (Add a project…,
  `low app ~`), asks the same question in a dialog. A folder
  added only for this is removed again unless the answer is Work here. A project that is
  already listed (your home folder, say) is kept; the first new chat in it asks.

Work here is kept in `acks.toml` in the state folder, under `[work_here]`, by the folder's
full path, and applies to the terminal and both apps:

```toml
[work_here]
"/Users/you" = 1795773600
```

Remove the line to be asked again. "Forget confirmations" in Settings › Permissions
clears Allow everything's confirmations, not these.

The new-session view of both apps always says where a chat works ("Working in
~/code/api-server"), and the project's name in the header shows its folder when you
point at it.

## Where answers are kept

Answers are kept in `trust.toml` in the state folder (`~/.local/state/low/` on macOS and
Linux, `%LOCALAPPDATA%\low\state\` on Windows; [files.md](files.md)), one line per
folder, by its full path:

```toml
[folders]
"/Users/you/code/website" = true
"/Users/you/Downloads/someone-elses-repo" = false

[commands]
"/Users/you/code/website" = "3f1c…"   # a digest of its MCP servers and hooks
```

You can edit it by hand; LOW changes only the line of the folder you answer for, and keeps
your comments. A file that does not parse counts as no answers, and LOW never writes over
it: saving an answer fails with an error until you fix or remove the file.

When there is no `trust.toml` yet, folders that `projects.toml` marks `trusted = true` (an
older layout) are copied into it.
