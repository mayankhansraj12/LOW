# Sub-agents

A model working on a large job can hand a self-contained part of it to a **sub-agent**
with the `task` tool: "find where the input is parsed", "read the tests of the lexer and
say what they cover". The sub-agent is a second session of its own, with its own context,
that reads, searches and runs commands, then answers with a report. Only that report goes
back into your conversation, so the reading it did costs your session's context nothing.

In v0.2 a sub-agent is **read-only**: it cannot edit or write files, ask you questions,
keep a todo list or start sub-agents of its own.

## When it is offered

The model gets the `task` tool when all of these hold:

- `[agents] enabled` is on (the default);
- the session's model is a cloud model, or `[agents] local` is on;
- the session is not itself a sub-agent.

Local models do not get it by default. A local server has one slot: a sub-agent's prompt
would push your conversation out of the server's cache, and the conversation is read again
after each task. With `local = true` the tool is offered anyway, and each task ends with a
notice that says how long that re-read takes.

Switching a session's model changes this at once: a session moved from a local model to a
cloud one is offered `task` from its next message.

## Config

In `config.toml` only (a project's `.low/settings.toml` cannot change it):

```toml
[agents]
enabled = true
local = false          # also offer it to local models
max_steps = 25         # model steps of one sub-agent
timeout_secs = 900     # wall clock of one sub-agent; time spent waiting on you is not counted
max_tokens = 300000    # prompt tokens over its run; 0 for no limit
tools = ["bash", "fetch", "glob", "grep", "read"]
```

`tools` names the built-in tools a sub-agent gets. `edit`, `write`, `ask`, `todo`,
`exit_plan` and `task` are never given, whatever the list says. MCP tools are not given
either.

## What a sub-agent is

- **Its model** is the session's, as it is when the task starts, with the same effort.
- **Its context** is its own: a short system prompt that says it does one task, cannot
  ask or edit, and must end with a report that names files and lines; your project's
  memory files; and the task's `prompt`. It sees nothing of your conversation, so the
  model is told to put everything the sub-agent needs in the prompt.
- **Its permissions** are the session's: the same mode, the same rules, and every rule
  you allowed "for this session" so far. `bash` runs under the same rules and the same
  sandbox as the session's own commands.
- **Its hooks** are the session's. A sub-agent's tool calls carry its task's description
  as `agent` in the hooks' input (`hooks.md`); the stop hooks run once, when your turn ends.
- **One at a time**, and never nested.

## Limits

A sub-agent stops at the first of:

| Limit | Set by | Its result ends with |
|---|---|---|
| Model steps | `max_steps` | `[stopped: step limit of 25]` |
| Wall clock | `timeout_secs` | `[stopped: time limit of 900 s]` |
| Prompt tokens over its run | `max_tokens` | `[stopped: token limit of 300000]` |

What it wrote before it stopped is kept, with the marker after it, so the model can use
what it found or start a narrower task.

## Approvals

When a sub-agent's call needs your approval, the session asks you, on the `task` call's
row, which shows "waiting for approval". The card says **From the sub-agent:** and the
task's description above its usual question.

- **Allow once** and **Deny** answer that one call.
- **This pattern, for this session** (and **every call of the tool, this session**)
  allows it for the rest of the session: for this sub-agent, for the next ones, and for
  the session's own calls.
- **This pattern, for this project** saves the rule to `.low/settings.toml` as for any
  call.
- **Stop turn** stops the sub-agent and your turn.

A headless run (`low -p`) cannot ask, so a sub-agent's call that needs an approval is
denied with an explanation, as the session's own would be.

## Stopping

An interrupt (Esc, Stop, `Op::Interrupt`) stops both the sub-agent and your turn: the
sub-agent is told to stop and is given 5 s to end its turn, then it is shut down. Closing
the session shuts a running sub-agent down with it.

## In the transcript

A task is one tool row in both apps (the terminal shows the same lines under its title):

- the verb `task` and the task's description;
- while it runs, the newest step (`grep parse src · 0:12`); the row's card shows the steps
  as they start, a line `failed: …` under any that failed;
- while one of its calls waits for you, "waiting for approval";
- when done, its steps and the prompt tokens it read, and how long it took
  (`12 steps · 48K tokens · 32.0 s`); the card then shows the report and, last, the
  sub-agent's log.

A task row never folds into an "explored" group. A session opened again from its log shows
the report only.

The tokens and cost of a sub-agent count in the turn that started it.

## Logs

Each sub-agent's session log is kept with its parent session's:

```
<sessions>/<project>/<session id>/agents/<sub-agent id>.jsonl
<sessions>/<project>/<session id>/agents/<sub-agent id>/spill/
```

Sub-agents' logs are not sessions of their own: the sidebar and `sessions.list` never list
them. The last line of a task's card names its log.

## Local models

With `[agents] local = true`, a sub-agent on a local model uses its parent's turn of the
model: it never waits in line behind the session that waits for it, and another session
that wants the model still waits until your turn ends (`local-models.md`). While a
sub-agent's approval waits for you, the model may be lent to a session that waits for it,
as for any approval; the sub-agent then waits its turn again.
