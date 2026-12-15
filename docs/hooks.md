# Hooks

Hooks are your own commands, run by LOW at three moments: before a tool call, after it,
and when a turn ends. A hook can stop a call before LOW asks you about it, tell the model
something after a call, or let you know a turn finished. A hook can never allow a call:
every call that a hook lets through still needs its permission.

```toml
[[hooks.pre_tool_use]]
match = "bash"                # a permission rule; left out, every tool
command = "scripts/check-push.sh"
timeout_secs = 30             # default 30, 1 to 600

[[hooks.post_tool_use]]
match = "edit(src/**)"
command = "cargo fmt --all"

[[hooks.stop]]
command = "notify-send LOW done"
```

## Where hooks come from

The lists add up, in this order:

1. `config.toml`;
2. the project's `.low/settings.toml`;
3. the project's `.low/settings.local.toml`.

A project's hooks are commands someone else may have written, so they run only in a
folder you trusted, and only as they were when you trusted it. When a `git pull` adds or
changes a hook, LOW asks about the folder again and lists each command. Until you answer,
the project's hooks (and its MCP servers) are left out and yours still run.
[trust.md](trust.md) has the details.

## `match`

`match` is written as a permission rule ([permissions.md](permissions.md#rules)):

| `match` | Runs for |
|---|---|
| left out, or `*` | every tool call |
| `bash` | every `bash` command |
| `bash(cargo *)` | `bash` commands that start with `cargo ` |
| `edit(src/**)` | edits and new files under `src/` |
| `fetch(domain:docs.rs)` | fetches from `docs.rs` and its subdomains |
| `mcp(tracker:create_*)` | the `tracker` MCP server's `create_…` tools |
| `mcp(tracker)` | every tool of the `tracker` server |

A `bash` pattern is matched against the whole command as the model wrote it. Unlike a
`deny` or `ask` rule, it is not matched against each part of a compound command:
`bash(git push*)` does not run for `cd app && git push`. Use `bash` with no pattern and
look at the command yourself when that matters (the example below does).

A `match` that is not a rule (`bash(git push`, with no closing bracket) never runs, and
every tool call shows a warning that names it. `match` is ignored on `stop` hooks.

Hooks run for every tool call except `ask`, `exit_plan`, `recall` and `task`. A
sub-agent's own calls do run them.

## How a hook runs

- With `/bin/sh -c` (`cmd /D /S /C` on Windows), in the project folder, in a process group
  of its own (a Job object on Windows).
- The environment is LOW's own without the variables that look like secrets, as for
  `bash`: `*_API_KEY`, `*_TOKEN`, `*_SECRET`, `*_PASSWORD`, `HF_TOKEN` and `AWS_SECRET*`
  are removed. LOW adds `LOW_HOOK_EVENT` (`pre_tool_use`, `post_tool_use` or `stop`),
  `LOW_PROJECT_DIR` and `LOW_SESSION_ID`.
- Its stdin is one JSON object and a newline, then end of file. A hook does not have to
  read it.
- The first 64 KB of its stdout and of its stderr are kept. LOW uses only stderr; stdout
  is read so a hook never blocks on it.
- When it runs longer than `timeout_secs`, or you interrupt the turn, its whole process
  group is killed.
- Hooks are not sandboxed, and `!` commands run none.

## What each exit means

| Event | Exit 0 | Exit 2 | Any other exit, a timeout, a command that cannot start |
|---|---|---|---|
| `pre_tool_use` | The call goes on to its permission check. | The call is not run, and nobody is asked about it. The model reads "Blocked by a hook (`<command, 60 characters>`): <stderr, 2 KB>". Later hooks are skipped. | A warning; the call goes on. |
| `post_tool_use` | Nothing. | Its stderr (the first 2 KB) is added to the result the model reads, as `[hook] <stderr>`. An empty stderr adds nothing. | A warning. |
| `stop` | Nothing. | A warning. | A warning. |

A pre-tool hook that times out or cannot start does not block the call: a broken hook
should not stop your work. If a check must hold, make the hook fail fast with exit 2.

Pre-tool hooks run in list order, before the permission check. Post-tool hooks run after
a call that ran, whether it failed or not, before LOW shows its summary; a call that was
denied, blocked or interrupted gets none. Stop hooks run once per turn, before the turn is
shown as finished; they cannot make the model go on. A warning is a notice in the
transcript, with the hook's command and the first 300 characters of its stderr.

Sub-agents that run at the same time ([agents.md](agents.md#several-at-once)) run their
`pre_tool_use` and `post_tool_use` hooks at the same time too: one process per call, so two
calls from different sub-agents may each have a hook running at once. A hook that writes a
shared file should append one line at a time, or take a lock of its own. The input's
`agent` says which sub-agent the call is from. Stop hooks still run once, when your turn
ends.

## What a hook reads

Before a call:

```json
{"event":"pre_tool_use","session":"20261128-2210-k3f9aq","cwd":"/work/app","mode":"ask",
 "tool":"bash","call":"toolu_01","title":"bash git push","input":{"command":"git push"}}
```

After a call (here an MCP tool, which adds `mcp`):

```json
{"event":"post_tool_use","session":"20261128-2210-k3f9aq","cwd":"/work/app","mode":"ask",
 "tool":"mcp__tracker__create_issue","mcp":{"server":"tracker","tool":"create_issue"},
 "call":"toolu_02","title":"mcp tracker:create_issue","input":{"title":"Crash"},
 "ok":true,"output":"Created #12","output_truncated":false,"elapsed_ms":812}
```

When a turn ends:

```json
{"event":"stop","session":"20261128-2210-k3f9aq","cwd":"/work/app","reason":"end_turn",
 "turn":7,"last_message":"The tests pass now."}
```

- Each object is on one line; they are wrapped here to fit.
- `mode` is `plan`, `ask`, `accept-edits`, `auto` or `allow-all`.
- `output` is the first 16 KB of the call's result, and `output_truncated` says whether
  there was more. `last_message` is the first 4 KB of the turn's last answer.
- `reason` is `end_turn`, `max_tokens`, `interrupted`, `refusal`, `context_overflow`,
  `pause_turn`, `tool_use` or `other`.
- `turn` is the number of the turn that ended.
- A sub-agent's calls (the `task` tool) add `"agent":"<the task's description>"` at the
  end.

## Example: no force pushes

```toml
[[hooks.pre_tool_use]]
match = "bash"
command = "scripts/check-push.sh"
```

```sh
#!/bin/sh
# scripts/check-push.sh
input=$(cat)
case "$input" in
  *"git push"*--force*)
    echo "Force pushes are off in this repository; push without --force." >&2
    exit 2 ;;
esac
```

The script reads the JSON on stdin, so it sees the whole command the model asked for,
`cd app && git push --force` included. Make it executable (`chmod +x`).

## Settings › Hooks

In the terminal, `/settings hooks` (or `low settings hooks`) lists every hook from
`config.toml`, `.low/settings.toml` and `.low/settings.local.toml`, by event, with its
`match`, command and time limit, and says which wait for trust. The page is read-only:
`e` opens the file that holds the selected hook. You add and change hooks in the files.

## Windows

Hooks run with `cmd /D /S /C`, whatever `[shell] windows` says: they are your own
commands, written for cmd. `/D` skips the AutoRun commands in the registry, and `/S` runs a
command that starts and ends with quotes as written. A hook has no console window and runs
in a Job object, so a timeout or an interrupt stops the programs it started too, and they
end with LOW.
