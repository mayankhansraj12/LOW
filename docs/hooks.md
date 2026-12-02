# Hooks

Hooks are your own commands, run by LOW at three moments: before a tool call, after it,
and when a turn ends. A hook can stop a call before LOW asks you about it, tell the model
something after a call, or let you know a turn finished. A hook can never allow a call:
every call that a hook lets through still needs its permission.

```toml
[[hooks.pre_tool_use]]
match = "bash(git push*)"     # a permission rule; left out, every tool
command = "scripts/check-push.sh"
timeout_secs = 30             # default 30, at most 600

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

`match` is a permission rule, and it means what it means in `[permissions]`:

| `match` | Runs for |
|---|---|
| left out | every tool call |
| `bash(cargo *)` | `bash` commands that start with `cargo ` |
| `edit(src/**)` | edits of files under `src/` |
| `mcp(tracker:create_*)` | the `tracker` MCP server's `create_…` tools |
| `mcp(tracker)` | every tool of the `tracker` server |

A `match` that is not a rule (`bash(git push`, with no closing bracket) never runs, and
each call it would have seen shows a warning. `match` is ignored on `stop` hooks.

## How a hook runs

- With `sh -c` (`cmd /C` on Windows), in the project folder, in a process group of its
  own.
- The environment is the one `bash` gets: variables that look like secrets
  (`*_API_KEY`, `*_TOKEN`, `*_SECRET`, `*_PASSWORD`, `HF_TOKEN`, `AWS_SECRET*`) are
  removed. LOW adds `LOW_HOOK_EVENT` (`pre_tool_use`, `post_tool_use` or `stop`),
  `LOW_PROJECT_DIR` and `LOW_SESSION_ID`.
- Its stdin is one JSON object and a newline, then end of file. A hook does not have to
  read it.
- The first 64 KB of its stdout and of its stderr are kept.
- When it runs longer than `timeout_secs`, or you interrupt the turn, its whole process
  group is killed.
- Hooks are not sandboxed, and `!` commands run none.

## What each exit means

| Event | Exit 0 | Exit 2 | Any other exit, a timeout, a command that cannot start |
|---|---|---|---|
| `pre_tool_use` | The call goes on to its permission check. | The call is not run, and nobody is asked about it. The model reads "Blocked by a hook (`<command, 60 characters>`): <stderr, 2 KB>". Later hooks are skipped. | A warning; the call goes on. |
| `post_tool_use` | Nothing. | Its stderr is added to the result the model reads, as `[hook] <stderr>`. | A warning. |
| `stop` | Nothing. | A warning. | A warning. |

A pre-tool hook that times out or cannot start does not block the call: a broken hook
should not stop your work. If a check must hold, make the hook fail fast with exit 2.

Pre-tool hooks run in list order, before the permission check. Post-tool hooks run after
the call, before LOW shows its summary. Stop hooks run once per turn, before the turn is
shown as finished; they cannot make the model go on.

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
- `mode` is `plan`, `ask`, `accept-edits` or `auto`.
- `output` is the first 16 KB of the call's result, and `output_truncated` says whether
  there was more. `last_message` is the first 4 KB of the turn's last answer.
- `reason` is `end_turn`, `max_tokens`, `interrupted`, `refusal`, `context_overflow`,
  `pause_turn`, `tool_use` or `other`.
- A sub-agent's calls (the `task` tool) add `"agent":"<the task's description>"` at the
  end.

## Example: no force pushes

```sh
#!/bin/sh
# scripts/check-push.sh, for match = "bash(git push*)"
if grep -q -- '--force' ; then
  echo "Force pushes are off in this repository; push without --force." >&2
  exit 2
fi
```

`grep` reads the JSON on stdin, so the hook sees the command the model asked for.

## Windows

Hooks run with `cmd /C`. Windows has no process groups here: a timeout kills the hook,
but programs it started may keep running.
