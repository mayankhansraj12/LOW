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

A project file may also name the model its new sessions use:

```toml
default_model = "local/granite-4.2-3b"
```

In a trusted folder it wins over `config.toml`'s `default_model` for sessions started
without a model (a model you choose, or `--model`, still wins over both). In any other
folder it is ignored, like the rest of the file.

Anything else (`[ui]`, `[app]`, `[local]`, `[providers]`, `[keys]`, or a misspelt table)
is an error that names the file and the table, and a trusted folder's sessions do not
start until it is fixed. Those settings belong to you or to this computer, so they stay in
`config.toml` ([config.md](config.md)).

## Which setting wins

From lowest to highest:

1. LOW's defaults
2. `config.toml`
3. `.low/settings.toml`
4. `.low/settings.local.toml`
5. the command line (`--effort`, `--mode`, `--allow`)

The rule lists in `[permissions]` (`allow`, `ask`, `deny` and `add_dirs`) add up across
all five, and deny still wins over ask, and ask over allow, wherever each rule came from:
a `deny` in your local file beats an `allow` on the command line. Any other value comes
from the highest layer that sets it.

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
Settings still writes your own.

## Trusting a folder

A folder is **undecided** until you answer. While it is undecided, or after you choose
"Don't trust", LOW ignores its `.low/settings.toml`, `.low/settings.local.toml` and
`.low/commands`.

LOW asks "Trust this folder?" before the first session of an undecided folder that has
something to trust: either settings file, a `.low/commands` folder, or a `LOW.md` or
`AGENTS.md` that imports other files with `@path` lines.

- **The app** (both the Mac app and the one for Windows and Linux) shows a dialog before
  the session opens. "Don't trust" is the default and what Esc does. The session opens
  once the answer is saved.
- **The terminal** asks before the interface starts: `Trust ~/code/website? [y/N]`.
- **`low -p`** never asks; an undecided folder is not trusted.

Settings › Projects shows each folder's answer with its "Trusted" toggle, and "Not
decided yet" for a folder that has not been answered. The toggle changes the answer;
trusting asks first.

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
  name (its "New session here"), or such a folder added as a project (Open folder…, a
  folder dropped on the window, `low app ~`), asks the same question in a dialog. A folder
  added only for this is removed again unless the answer is Work here. A project that is
  already listed (an earlier version may have listed your home folder) is kept; the
  first new chat in it asks.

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
Linux, `%LOCALAPPDATA%\low\state\` on Windows), one line per folder, by its full path:

```toml
[folders]
"/Users/you/code/website" = true
"/Users/you/Downloads/someone-elses-repo" = false
```

You can edit it by hand; LOW changes only the line of the folder you answer for, and keeps
your comments. Before this file existed, the "Trusted" toggle was kept in `projects.toml`;
those folders are copied into `trust.toml` the first time LOW starts without one.
