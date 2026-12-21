# Where LOW keeps its files

LOW keeps everything it writes in four folders of your own, plus the system keychain for
saved keys. The terminal command, the desktop app and the Mac app share them, so a
setting, key, session or model made in one is there in the others. This page lists every
file and folder LOW reads or writes, what each holds, which ones are safe to delete, and
how to move, back up or remove them.

## The four folders

| Folder | What goes there | macOS and Linux | Windows |
|---|---|---|---|
| config | your settings, and files you write yourself | `~/.config/low` | `%APPDATA%\low` |
| data | downloaded models, scratch folders | `~/.local/share/low` | `%LOCALAPPDATA%\low\data` |
| state | sessions, history, and what LOW remembers between runs | `~/.local/state/low` | `%LOCALAPPDATA%\low\state` |
| cache | things LOW can make again | `~/.cache/low` | `%LOCALAPPDATA%\low\cache` |

macOS uses the same paths as Linux on purpose, so there is one layout to learn. `low
doctor` prints the four paths in effect, and the apps' Settings › Advanced opens the main
files and folders.

### Moving them: `LOW_HOME` and XDG variables

| Variable | Effect |
|---|---|
| `LOW_HOME=/some/dir` | everything goes under one folder: `/some/dir/config`, `/some/dir/data`, `/some/dir/state` and `/some/dir/cache`. It wins over everything below. An empty value is ignored |
| `XDG_CONFIG_HOME` | macOS and Linux: config is `$XDG_CONFIG_HOME/low` |
| `XDG_DATA_HOME` | macOS and Linux: data is `$XDG_DATA_HOME/low` |
| `XDG_STATE_HOME` | macOS and Linux: state is `$XDG_STATE_HOME/low` |
| `XDG_CACHE_HOME` | macOS and Linux: cache is `$XDG_CACHE_HOME/low` |
| `APPDATA`, `LOCALAPPDATA` | Windows: where config, and the other three, live. Windows ignores the XDG variables |

An XDG variable that holds a relative path is ignored, as the XDG specification says.

A separate `LOW_HOME` is a separate LOW: its own settings, sessions, trusted folders and
ChatGPT sign-ins, and a new computer as far as OpenAI's sign-in is concerned. API keys and
MCP keys saved in the system keychain are the exception: they are filed by provider and
server name only, so every `LOW_HOME` on your account sees the same ones unless it uses
`[secrets] store = "file"`.

Set these variables for every program, not only your shell. An app opened from the
Finder, the Dock or a desktop launcher does not read your shell's startup files, so it
would use the default folders while the terminal uses yours.

## The config folder

Everything here is yours: LOW reads it, and writes only `config.toml` and
`credentials.toml`, when you change a setting or save a key.

| Path | What it holds |
|---|---|
| `config.toml` | Every setting ([config.md](config.md)), including your MCP servers (`[mcp.servers.*]`), hooks, key bindings (`[keys]`) and local models (`[[local.models]]`). LOW edits it in place and keeps your comments. A symbolic link (into a dotfiles repository, say) stays a link |
| `credentials.toml` | Saved API keys, MCP keys and ChatGPT sign-ins, when `[secrets] store = "file"` or `LOW_KEYCHAIN=off`, or when there is no system keychain or it refused the key. On macOS and Linux, created readable only by you. Treat it like a password |
| `LOW.md` | Instructions for every project, read before a project's own ([config.md](config.md#memory)) |
| `themes/` | Your themes, one `.toml` file each ([themes.md](themes.md)) |
| `commands/` | Your slash commands, one `.md` file each ([keys.md](keys.md#your-own-slash-commands)) |
| `skills/` | Your skills, a folder with a `SKILL.md` each ([skills.md](skills.md)) |
| `profiles/` | Your profiles, `<id>.toml` each ([profiles.md](profiles.md)) |

## The data folder

| Path | What it holds |
|---|---|
| `models/<owner>/<repo>/` | GGUF models downloaded with `low local pull` or the app, with their image projectors. A download that stopped keeps a `.part` file beside it, so the next pull resumes ([local-models.md](local-models.md)) |
| `scratch/` | Scratch folders: a session with no project, or one started from a very broad folder, works in a new folder here, named for the minute it was made (`20261130-1015`). The apps list them under "No project" |

## The state folder

| Path | What it holds |
|---|---|
| `sessions/<project>/<id>.jsonl` | Each session's log: every message, answer, tool call and tool output, appended as it happens and never rewritten. `<project>` is the project folder's full path, each character other than a letter, a digit, `.` or `_` turned into `-` (`-Users-you-code-app`); `<id>` is the minute it started and six random letters and digits (`20261130-1015-k3x9qa`) |
| `sessions/<project>/<id>/` | Beside each log: `spill/` (long tool output the model pages through, pictures or files an MCP tool returned, and each background command's output, `b1.txt`, up to 32 MB), `procs.json` (the next background command's id and the ones running, so the next open of the session can stop one that outlived a crash; [agents.md](agents.md#background-commands)), `snapshots/` (files as they were before an edit or a command changed them, for rewind and Review), `manifest.json` (what the last scan for commands found in the project: each file's size, times, mode, link target and the SHA-256 of its kept content) and `agents/` (the logs of its sub-agents) |
| `sessions/<project>/pool/` | The content the scans for commands keep, one copy of each per project, named by its SHA-256. A session's `snapshots/` holds hard links to it (copies where the disk has no links), so a pool file with one link is in no session and is deleted after an hour (on macOS and Linux) ([below](#what-commands-change)) |
| `sessions/<project>/<id>.lock` | Which program has the session open, so two never write it at once. A lock left by a program that has ended does not count |
| `sessions/index.json` | A summary of each log for the sidebar, so it does not read every log. Rebuilt from the logs when it is missing |
| `sessions/archived.json` | The sessions you archived, which the app's list leaves out. Their logs are not touched |
| `files/` | Attached files: `blobs/` (one copy of each, named by its SHA-256), `forms/` (the text, smaller pictures and page images LOW made from it), `tmp/` ([attachments.md](attachments.md#where-files-are-kept)) |
| `usage/` | The usage history: a ledger per month (`2026-11.jsonl`), its totals (`2026-11.idx.json`), `prices.jsonl`, and `prices-fetched.toml` ([usage.md](usage.md#where)) |
| `projects.toml` | The projects in the apps' sidebar |
| `trust.toml` | The folders you trust, or chose not to ([trust.md](trust.md)) |
| `acks.toml` | The projects where you confirmed Allow everything (`[allow_all]`), and the very broad folders where you chose Work here (`[work_here]`) |
| `ui.toml` | The theme and "Show reasoning" you last chose, and the version whose launch animation you last saw. The terminal and both apps share it |
| `app.toml` | The desktop app's window, sidebar and open sessions (`low-app`; the Mac app keeps its own, below) |
| `jobs.json` | Model downloads that have not finished, so they can resume |
| `models.toml` | How long each local model took to load, stage by stage, to show progress next time |
| `local-ctx.json` | The context size each local model's server last started with |
| `providers.toml` | When you last tested each provider's key, and whether it worked |
| `refusals.toml` | Optional request fields a provider refused, by model, so LOW stops sending them. Cleared by a new LOW version ([caching.md](caching.md#refusals-kept)) |
| `auth/host-id` | This computer's id for OpenAI's sign-in: a random key's thumbprint, not your email or account. Made on the first ChatGPT sign-in |
| `auth/<provider>.lock` | Keeps two LOW programs from renewing the same ChatGPT sign-in at once |
| `servers/<model>.json` | Each llama-server LOW started: its process id, port and the random key it was given. On macOS and Linux, readable only by you |
| `logs/server-<model>-<time>.log` | What each llama-server printed. One file per start; LOW never deletes them |
| `logs/low.log` | LOW's own log, written only when you set `LOW_LOG` (for example `LOW_LOG=debug`) |
| `update-result.json` | How the last update went (`from`, `to`, and an error if it could not finish), read once by the next LOW to start, which shows "Updated to LOW X." and deletes it ([updates.md](updates.md)) |
| `app.sock` | Where a running app listens for `low app` and `/app` (macOS and Linux). Windows uses the named pipe `\\.\pipe\low-app-<user>` instead, which is not a file |

On macOS and Linux, session logs, the usage ledgers, `credentials.toml`, attached files,
`servers/`, `auth/` and `app.sock` are created readable only by you. On Windows these
folders are inside your user profile, which other users cannot read by default.

## The cache folder

Everything here can be deleted at any time; LOW makes it again when it needs it.

| Path | What it holds |
|---|---|
| `gguf-meta.json` | What LOW read from each model file's header, and the fit it worked out |
| `chatgpt-models.json` | The model list each ChatGPT plan gave last, so the apps can list them before asking again |
| `sandbox-probe.json` | The last check of the OS sandbox ([sandbox.md](sandbox.md)) |
| `mcp/<server>-<hash>.json` | Each MCP server's tool list, so a session can offer its tools without starting it ([mcp.md](mcp.md)) |
| `preview/` | Links to attached files under their own names, for previewing or opening them |
| `paste/` | Pictures pasted into the terminal, before they are attached |
| `update/` | A new LOW being downloaded and checked after you click Update ([updates.md](updates.md)); emptied once it is installed |
| `scripts/` | On Windows, a command too long for a command line, written for its shell to run ([permissions.md](permissions.md#how-a-command-runs)). Git Bash and PowerShell delete theirs once read; the rest go after a day |
| `powershell/` | PowerShell's module cache for the commands LOW runs (Windows) |
| `netproxy/` | The Unix socket of a session's allowlist proxy, which bubblewrap's relay reaches (Linux; [sandbox.md](sandbox.md#the-network-allowlist)) |
| `commands/<project>/` | The tool caches of a project's sandboxed commands: `clang/` (`CLANG_MODULE_CACHE_PATH`, for `clang -fmodules` and `swiftc`) and `go-build/` (`GOCACHE`), unless LOW's own environment sets those variables. The sandbox lets a project's commands write its own folder here. `<project>` is the project folder's full path with links resolved, in the form `sessions/<project>` uses (its last 120 characters at most), then `-` and the first 12 hex digits of the path's SHA-256, so two paths that read alike in that form (`/p/a-b` and `/p/a/b`) never share a folder ([sandbox.md](sandbox.md#tool-caches)) |

## In the system keychain

When keys are kept in the keychain (the default), LOW files each one under the service
`low`, with these account names:

| Account | What it is |
|---|---|
| a provider's id (`anthropic`, `openai`, `openrouter`, `venice`, `lab`, …) | that provider's API key |
| `mcp.<server>` | an MCP server's key |
| `<provider>#oauth@<tag>` | a ChatGPT sign-in: tokens, the account's id and email, the scopes granted |
| `low#host-key@<tag>` | the private key behind `auth/host-id` |

`<tag>` is eight hex digits that stand for the state folder, so each `LOW_HOME` keeps its
own sign-ins. Find them in Keychain Access (macOS), Credential Manager (Windows) or Seahorse
and other Secret Service tools (Linux) by searching for `low`. With `[secrets] store =
"file"`, the same entries go in `credentials.toml` instead.

## In your projects

LOW reads these files in a project, and writes only the ones marked.

| Path | What it holds |
|---|---|
| `.low/settings.toml` | Settings shared with everyone on the repository: permission rules, the default model, MCP servers, hooks. Commit it. LOW adds a rule here when you choose "This pattern, for this project" on an approval, and never writes it otherwise ([trust.md](trust.md)) |
| `.low/settings.local.toml` | Your own settings for this folder on this computer. Do not commit it. Written by `low settings set --local`, the terminal's Settings in "this project, only you", and an MCP server's Enabled toggle |
| `.low/commands/` | The project's slash commands |
| `.low/skills/` | The project's skills |
| `LOW.md` or `AGENTS.md` | Instructions, the first of the two in each folder from the repository root down to the working folder (`[memory] files` changes the names). A message of the form `# note` adds a line to the working folder's `LOW.md`, making it if needed |
| `LOW.local.md` | Your own instructions for the working folder. Do not commit it |
| `.lowignore` | Files and folders, in `.gitignore`'s form, that the scans for commands leave out, beside what `.gitignore` and `.git/info/exclude` leave out ([below](#what-commands-change)) |

LOW reads a project's `.low/` files only once you trust the folder. Everything else LOW
writes in a project is what the agent edits there, with your permission.

### What commands change

So that rewind and Review cover what a `bash` command changed, not only edits, LOW looks
through the project before and after each command it runs for the agent (not your own `!`
commands, not background commands, and not commands the permission classifier calls
read-only). A file that changed since the last look is kept first, so nothing you or an
edit changed is blamed on the command. The first command of a session keeps a copy of each
file, once per content, in the project's `pool/` in the state folder. When the look
before a command takes longer than 300 ms, the command's row says "preparing rewind…".

- **Left out:** what `.gitignore`, `.git/info/exclude` and `.lowignore` leave out, and
  `.git`. In a project with neither a `.gitignore` nor a `.lowignore` at its root, also
  `node_modules`, `target`, `.venv`, `venv`, `__pycache__`, `.tox`, `.gradle`, `.next` and
  `dist`. Hidden files are included; links are kept as links, never followed. A rewind
  does not undo changes to these files.
- **Bounds**, in `config.toml` only:

  ```toml
  [rewind]
  commands = true    # false: commands are not tracked
  max_files = 20000  # more files than this (not left out): commands are not tracked
  max_file_mb = 2    # a larger file is noted as changed but not kept
  max_scan_ms = 1500 # a look that takes longer: commands are not tracked
  ```

  Past `max_files` or `max_scan_ms`, the session says once that commands are not tracked
  in this project, and rewind and Review cover edits only. A file larger than
  `max_file_mb` is listed as changed by a command but cannot be put back.
- **Git:** a rewind puts files back, never history. When a command made a commit or
  changed the branch, the rewind dialog says so.

## The Mac app's own files

LOW.app (bundle identifier `io.github.mayankhansraj12.low`) runs the same `low` inside it
and uses the four folders above. It keeps a few things of its own in macOS's preferences
for the app, `~/Library/Preferences/io.github.mayankhansraj12.low.plist`:

- each window's layout, the sidebar and which sessions were open;
- the inspector's tab, the Model manager's tab, and recently used models and sessions;
- the last 50 messages you sent in each project folder, for ↑ and ↓ in the message box;
- the ChatGPT accounts it has shown the first-time welcome for, by provider and the
  account's name or email, and whether it has shown the low-memory notice.

To clear them, quit LOW.app and run:

```sh
defaults delete io.github.mayankhansraj12.low
```

## What is safe to delete

Quit every LOW program first (the terminal, the apps, `low -p` runs) before deleting
anything outside the cache folder.

| You can delete | And lose |
|---|---|
| the cache folder, or anything in it | nothing; LOW makes it again |
| `logs/` | old llama-server output; the Model manager's server log starts again |
| `sessions/index.json` | nothing; it is rebuilt from the logs |
| `refusals.toml`, `providers.toml`, `models.toml`, `local-ctx.json` | what LOW learned; it learns it again (a refused field costs one failed request) |
| `jobs.json` | the list of unfinished downloads; the `.part` files stay, and pulling the same model again resumes |
| a session (`<id>.jsonl` and the `<id>/` folder beside it) | that conversation, its snapshots and sub-agents' logs. Its attached files go after `keep_days` once no other session uses them |
| `sessions/<project>/pool/` | nothing a session needs: its snapshots are links of their own. The space comes back once no session links a file |
| `files/` | attached files; the conversations keep their words but cannot send the files again |
| `usage/` | your usage history ([usage.md](usage.md)) |
| a model under `models/` | the download. Remove its `[[local.models]]` entry too, or remove the model in the Model manager, which does both |
| `scratch/` | the scratch folders and anything the agent wrote in them |
| `ui.toml`, `app.toml` | your theme choice and window layout |
| `trust.toml`, `acks.toml` | your trust answers and confirmations; LOW asks again |
| `auth/host-id` | nothing you would notice, but OpenAI sees a new computer at the next sign-in. Keep it while you are signed in |

Do not delete `servers/`, a `.lock` file or `app.sock` while LOW runs: they are how LOW
finds the servers it started and its other windows.

## Backing up, and moving to a new computer

Quit every LOW program, then copy:

| Copy | Notes |
|---|---|
| the config folder | your settings, instructions, themes, commands, skills and profiles. `credentials.toml`, if you have one, holds keys: copy it only somewhere as safe as your password store |
| `state/sessions/` and `state/files/` | your conversations and their attached files, together |
| `state/usage/` | your usage history |
| `state/projects.toml`, `state/trust.toml`, `state/acks.toml` | your projects and answers |
| `data/models/` | optional: models can be downloaded again |

Leave out the cache folder, `state/auth/`, `state/servers/`, `state/logs/`, lock files and
`app.sock`: they belong to this computer.

On the new computer:

1. Install LOW ([install.md](install.md)) and put the folders in place.
2. Add your keys again with `low auth set <provider>`, or the app's Settings › Providers.
   Keys in the system keychain do not travel with the folders.
3. Sign in to ChatGPT again with `low auth login chatgpt`. A sign-in belongs to the
   computer and the state folder it was made with.
4. If your home folder's path changed, fix the `path` of each `[[local.models]]` entry in
   `config.toml`, which LOW writes in full.
5. Sessions are filed by their project folder's full path. Put your projects at the same
   paths to see their sessions beside them. A session filed under an old path can still
   be read: `low export <path to its .jsonl>` prints it as Markdown.

`trust.toml` and `acks.toml` name folders by their full path too, so on a computer where
your projects live elsewhere, LOW asks about them again.

## Removing everything

1. Sign out of ChatGPT on each account (`low auth logout chatgpt`), so OpenAI ends the
   session as well as LOW forgetting it.
2. Remove saved keys: `low auth rm <provider>` for each one `low auth status` lists, and
   `low mcp key <server> --remove` for MCP servers. Or delete the `low` items in your
   keychain directly.
3. Stop the local models LOW started: `low local stop --all`.
4. Delete the four folders: on macOS and Linux `~/.config/low`, `~/.local/share/low`,
   `~/.local/state/low` and `~/.cache/low`; on Windows `%APPDATA%\low` and
   `%LOCALAPPDATA%\low`. Use your own paths if you set `LOW_HOME` or an XDG variable.
5. On a Mac, delete the app's preferences: `defaults delete io.github.mayankhansraj12.low`.
6. Remove the programs: [install.md](install.md#uninstalling).

Your projects' `.low/` folders and `LOW.local.md` files stay in the projects; delete them
there if you want. [privacy.md](privacy.md) lists what LOW sent, and to whom.
