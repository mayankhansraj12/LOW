# Sub-agents

A model working on a large job can hand a self-contained part of it to a **sub-agent**
with the `task` tool: "find where the input is parsed", "read the tests of the lexer and
say what they cover". The sub-agent is a second session of its own, with its own context,
that reads, searches and runs commands, then answers with a report. Only that report goes
back into your conversation, so the reading it did costs your session's context nothing.

A sub-agent is **read-only**: it cannot edit or write files, ask you questions, keep a
todo list or start sub-agents of its own. Several can run at the same time.

## When it is offered

The model gets the `task` tool when all of these hold:

- `[agents] enabled` is on (the default);
- the session's model is a cloud model, or `[agents] local` is on;
- the session's profile offers `task` (LOW's own profile does; [profiles.md](profiles.md));
- the session is not itself a sub-agent.

Local models do not get it by default. Here a local model is one LOW runs itself
([local-models.md](local-models.md)) or one served by Ollama. By default a local server
has one slot: a sub-agent's prompt would push your conversation out of the server's
cache, and the conversation would be read again after each task. With `local = true` the
tool is offered, and LOW starts its own llama-server with a slot for each sub-agent this
computer can run beside the conversation ([Local models](#local-models) below). On
Ollama, or when no second slot fits, each batch ends with a notice that says how long
the re-read takes.

Switching a session's model changes this at once: a session moved from a local model to a
cloud one is offered `task` from its next message. Turning `enabled` or `local` on or off
in Settings applies to an open session from its next context epoch (after a compaction,
`/clear` or a model change; [context.md](context.md#append-only-epochs)), because the tool
list is part of the cached prefix.

## When the model uses them

The prompt and the `task` tool's description tell the model what sub-agents are good
for: searching or reading several places at once, comparing options, and an independent
review or check of a result it made. It is told to brief each one fully (the goal, what
is already known, what to return), since a sub-agent sees nothing of your conversation,
to start independent ones together in one step, and to do small or dependent steps
itself. A sub-agent checks that its report covers every part of its task and says what
it could not find.

## Several at once

The model asks for several sub-agents by calling `task` several times in the same step.
The tool's description tells it to do so for jobs that do not depend on each other. There
is no batch tool and no new parameter.

- **A batch** is a run of adjacent `task` calls in one answer. They start together; any
  other call keeps its place, so in `read A, task X, task Y, bash Z, task W` the command
  runs after X and Y end and before W starts.
- **How many run at once** is `[agents] parallel` on a cloud model (8 by default, 1 to
  24). A batch larger than that queues in call order: a queued sub-agent shows "queued"
  and starts when one ends.
- **At most 24 start from one step.** Past that, each extra call's result is "This
  sub-agent was not started: one step starts at most 24." and one notice says how many
  were left out: "Only 24 sub-agents start from one step; 4 were not started."
- **Results go back in call order**, whichever finished first, so the next request's
  bytes, and the provider's prompt cache, do not depend on timing. Each result is that
  sub-agent's own report.

| The session's model | At once |
|---|---|
| A local model LOW runs itself | what this computer allows, 1 to 24 ([Local models](#local-models)); `[agents] parallel` does not apply |
| A provider with `[providers.<id>] parallel = n` | n (1 to 24) |
| Ollama, or another local server | 1 |
| An OpenAI-compatible server on this computer or a private network (`localhost`, loopback, 10/8, 172.16/12, 192.168/16, link-local, IPv6 unique-local, a `.local` name) | 1 |
| The ChatGPT plan, and any other cloud model | `[agents] parallel` |

How many requests at once the ChatGPT plan takes from one account depends on the
provider; the shared throttle below slows a batch that the plan refuses for rate.

A route that returns one call per answer still works: its sub-agents run one per step.
A llama-server with one slot is told not to return several calls at once, so a local
model there asks for one at a time.

### Rate limits

A batch shares one throttle:

- When a sub-agent's request is refused for rate (429 or 529), nobody in the batch starts
  a request before the provider's `Retry-After` (at most 30 s) or 2, 4, 8 s. One refusal
  holds them all back once, instead of each finding out for itself.
- The number at once **halves** (never below 1) for the rest of the batch, and grows back
  by one for each minute without a refusal. Nothing running is stopped.
- Each sub-agent adds up to a quarter to its own wait, so they do not all come back in the
  same instant.
- The first halving says so once: "The provider is limiting requests. Sub-agents now run 2
  at a time and wait before they retry." A sub-agent that waits reads "waiting to retry ·
  0:08".
- A sub-agent still gives up after three retries of one request; its result then ends
  `[the sub-agent failed: …]` and the model may start it again.
- A refusal that says your organisation's spend limit is reached (Anthropic's
  `enforced_spend_limit_reached`) is not retried and does not halve the batch.

### On the ChatGPT plan

Each sub-agent is its own conversation with its own cache key and affinity headers, so
each keeps its own prompt cache. Eight sub-agents at once use the plan's five-hour and
weekly allowance about eight times as fast as one. When one of them reaches the plan's usage limit, the
batch starts no more and stops the ones running; each result says so, and the session is
then held with the usual words.

Whether the plan route returns several `task` calls in one answer, and whether a
sub-agent's later requests read its earlier ones from the plan's cache, depends on the
provider. A route that returns one call per answer runs its sub-agents one per step.

## Config

`[agents]` lives in `config.toml` only. A project's `.low/settings.toml` or
`.low/settings.local.toml` that sets it is an error that names the file
([config.md](config.md)):

```toml
[agents]
enabled = true
local = false             # also offer it to local models
parallel = 8              # sub-agents at once on a cloud model, 1 to 24
max_steps = 40            # model steps of one sub-agent
timeout_secs = 900        # wall clock of one sub-agent; time spent waiting on you is not counted
max_tokens = 300000       # prompt tokens over its run; 0 for no limit
turn_max_tokens = 3000000 # input tokens of all the sub-agents one message starts; 0 for no limit
turn_timeout_secs = 1800  # their time together, not counting time spent waiting on you; 0 for no limit
turn_max_cost_usd = 0     # their cost together on a model paid per token; 0 for no limit
tools = ["bash", "fetch", "glob", "grep", "read"]
```

`tools` names the built-in tools a sub-agent gets. `edit`, `write`, `ask`, `todo`,
`exit_plan` and `task` are never given, whatever the list says. MCP tools are not given
either.

`parallel` is read as 1 to 24 whatever the file says; `low settings set agents.parallel`
refuses a number outside that range. `turn_max_cost_usd` is dollars and may
hold a fraction (`2.5`). A provider of your own can set its own number at once with
`[providers.<id>] parallel` ([config.md](config.md#providersid)).

Settings › Advanced › Sub-agents has a row for each key, in the apps and in the terminal
(`/settings advanced` in a session, or `low settings advanced`):

| Row | Key | Applies |
|---|---|---|
| Let the model start sub-agents | `enabled` | from a session's next context epoch |
| Also for local models | `local` | from a session's next context epoch |
| Run at once | `parallel` | from the next batch, also in an open session |
| On this computer | none: shown, not set | how many at once on the local model loaded now |
| Most steps | `max_steps` | from the next sub-agent |
| Time limit | `timeout_secs` | from the next sub-agent |
| Most input tokens | `max_tokens` | from the next sub-agent |
| Most input tokens per turn | `turn_max_tokens` | from your next message |
| Time limit per turn | `turn_timeout_secs` | from your next message |
| Most cost per turn | `turn_max_cost_usd` | from your next message |
| Tools | `tools` | from the next sub-agent |

A limit of 0 shows as "No limit".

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
  as `agent` in the hooks' input, and hooks may run at the same time for different
  sub-agents ([hooks.md](hooks.md)); the stop hooks run once, when your turn ends.
- **One level deep.** A sub-agent never starts sub-agents of its own.

### Commands

Sub-agents share your project folder, and a read-only sub-agent can still run a build or a
test that writes. So among a session's sub-agents:

- a command the permission classifier calls read-only (`ls`, `git status`, `rg`, …) runs
  at once, beside any other;
- any other command waits until the one before it has ended. A sub-agent that waits reads
  "Waiting for a command to finish".

Reads, searches, fetches and model requests are never made to wait. A sub-agent's `bash`
runs with `GIT_OPTIONAL_LOCKS=0`, so `git status` in one does not take the index lock from
another. A sub-agent's time limit runs while it waits for a command, so a long test in one
can stop another at its own limit; the result then says which.

## Limits

Each sub-agent stops at the first of:

| Limit | Set by | Its result ends with |
|---|---|---|
| Model steps | `max_steps` | `[stopped: step limit of 40]` |
| Wall clock | `timeout_secs` | `[stopped: time limit of 900 s]` |
| Prompt tokens over its run | `max_tokens` | `[stopped: token limit of 300000]` |

Its time does not run before it starts, nor while its own approval waits for you.

At its step limit a sub-agent is asked once more, without running any tool it calls, to
say what it found, what it did not, and what it would do next; that answer is its report,
with the marker after it.

All the sub-agents one message starts share three more:

| Limit | Set by | Default | Counts |
|---|---|---|---|
| Input tokens | `turn_max_tokens` | 3,000,000 | the input tokens of all of them |
| Time | `turn_timeout_secs` | 1800 s (30 min) | the time during which at least one runs and is not waiting for you |
| Cost | `turn_max_cost_usd` | none | their cost on a model paid per token; requests with no price are not counted |

When one of these is reached:

1. The running sub-agents are stopped and give what they wrote, ending `[stopped: this
   turn's sub-agents reached their token limit of 3000000]` (or `… time limit of 1800 s`,
   `… cost limit of $2.00`).
2. The queued ones are not started: "This sub-agent was not started: this turn's
   sub-agents reached their token limit of 3000000."
3. A later `task` call in the same turn is refused with the same sentence.
4. One notice says so: "Sub-agents stopped: this turn reached its limit of 3M input tokens
   for sub-agents. Change it in Settings › Advanced › Sub-agents."
5. **The turn goes on.** The model gets every result and answers with what it has.

Your session's own requests are not part of these limits; the context meter and the usage
history cover them.

What a sub-agent wrote before it stopped is kept, with the marker after it, so the model
can use what it found or start a narrower task.

## Approvals

When a sub-agent's call needs your approval, LOW first checks it against the session's
rules as they are now: a call a rule allows since the sub-agent started is allowed without
asking, and one a rule denies is denied. Only what the rules ask about reaches you.

The card says **From the sub-agent:** and the task's description above its usual
question; in the apps it is a link that shows that sub-agent in the Agents tab. The
sub-agent's row in the transcript reads "waiting for approval"; the other sub-agents keep
running.

- **Allow once** and **Deny** answer that one call.
- **This pattern, for this session** (and **every call of the tool, this session**)
  allows it for the rest of the session: for this sub-agent, for the next ones, for the
  session's own calls, **and for the other sub-agents' requests already waiting**, which
  leave the queue at once.
- **This pattern, for this project** saves the rule to `.low/settings.toml` as for any
  call.
- **Stop turn** stops every sub-agent and your turn.

When several sub-agents ask the same thing (the same tool with the same command or target)
while one of them waits, you are asked once: the card names the first sub-agent, and your
answer goes to each of them, **Allow once** and **Deny** included. A sub-agent that asks
the same after you allowed it once is asked again, unless what you chose allowed it for
the session. A sub-agent started in Allow everything asks nothing that its parent would
not ([permissions.md](permissions.md#allow-everything)).

Requests from several sub-agents queue in the order asked, each named by its sub-agent.
The card's "2 more waiting" badge is a button, **Next request**: it shows the next request
without answering this one (`]` and `[` with focus on the card; Tab in the terminal). An
answer goes to the request on the card, whichever it is. A call asked about every time (a
flagged command, a read outside the project, …) is still asked for each sub-agent.

A headless run (`low -p`) cannot ask, so a sub-agent's call that needs an approval is
denied with an explanation, as the session's own would be.

## Stopping

| You | Does |
|---|---|
| **Stop this sub-agent** (the Agents tab's foot, a sub-agent row's menu, `S` in the apps' tree, `s` on the terminal's Agents screen) | Stops that one. A queued one is never started. A running one is told to stop and has 5 s to end its turn; its requests leave the queue. Its result is what it wrote, then `[stopped by the user: do not start it again unless asked]`. The other sub-agents and your turn go on. There is no confirmation. |
| Esc, **Stop turn** | Stops every sub-agent and your turn, with one shared 5 s grace. Queued ones get "Interrupted by the user before this ran." |
| Closing the session | Shuts every sub-agent down with it. |

There is no "stop every sub-agent but keep the turn": Esc already stops everything. To
stop only the sub-agent that asks, deny its call or stop it.

A stop also ends a sub-agent's wait to retry at once.

## Seeing them

| Where | What |
|---|---|
| The header (apps) | A chip, "3 sub-agents", while the turn has sub-agents: "3 sub-agents · 1 waiting" when one needs you, "· 1 failed" or "· 1 stopped" once they ended. It leaves when the turn ends. A click opens the Agents tab. |
| The status line | "3 sub-agents working · 1 waiting for you", "4 sub-agents working · 2 queued · 0:42", "1 sub-agent working · grep parse src · 0:12". |
| The transcript | One sub-agent is a step "Sub-agent · Find where tokens are made" with its newest steps; adjacent ones are one step, "3 sub-agents", with a line each. Ended: "12 steps · 48K tok · 0:32", or "1 done · 1 failed · 1 stopped · 1:12"; opened, each one's report. |
| The sidebar (apps) | The row's second line says "3 sub-agents working", with a marker and the live count at its end. |
| The Agents tab (apps) | A tree of turns, sub-agents and their steps, with the selected one's task, report, limits and cost, and Stop this sub-agent, Show in chat and Open log. |
| A sub-agent's conversation | Everything it said and did, as a normal chat: its messages, reasoning, tool calls and their results, live while it runs and from its log after. In the apps a click on its line in the chat, **Open transcript** in the Agents tab (or `T`, or a double-click on its row) opens it in a sheet over the window; in the terminal `t` on its row in the Agents screen opens it as a page. `[` and `]` show the turn's other sub-agents; Esc closes it. It is read-only: a request it makes is answered in the chat, and the sheet says so with **Review in chat**. |
| The terminal | The same lines in the activity line and the transcript, and the Agents screen on Ctrl+G or `/agents`: the same tree full screen, with the selected row's details beside or under it. ↑ ↓ (or `j` `k`) move, → and ← open and close, `s` stops the selected sub-agent, `c` goes back to the chat at its row, `l` copies its log's path, Esc or `q` closes ([tui.md](tui.md#the-agents-screen)). |

**Show agents** (`view.agents`, ⇧⌘G on a Mac, Ctrl+Shift+G on Windows and Linux, "Show
agents" in the palette, `/agents`) opens the Agents tab; again, it closes the inspector.
The tab is there in a session that has had a sub-agent or a background command.
[app.md](app.md#sub-agents) and
[tui.md](tui.md#sub-agents) describe each interface.

A sub-agent's status is one of queued, running (also "waiting to retry" and "waiting for a
command to finish"), waiting for approval, done, failed and stopped. A stopped one says
why: "step limit of 40", "time limit of 900 s", "token limit of 300K", "the turn's token
limit of 3M", "the turn's time limit of 30 min", "the turn's cost limit of $2.00", "the
plan's usage limit", "stopped with the turn", or "stopped" when you stopped it. One never
started says "not started · the turn's token limit of 3M" or "not started · more than 24 in
one step".

### After the turn, and after a resume

Each sub-agent's final state is kept with its `task` call in the session's log, so the
tree, the transcript's rows and their counts are the same after a resume. A finished
sub-agent's steps are not copied into your session: they are read from its own log when
you open it. When that log was removed, the tab says "Its steps are not shown: this
sub-agent's log was removed. Its report is in the chat."

A session saved by a version of LOW from before parallel sub-agents shows its tasks as
"Sub-agent · {task}" rows; the Agents tab does not list them.

## Usage and cost

The tokens and cost of a sub-agent count in the turn that started it. The Agents tab shows
each one's own steps, input and output tokens, and cost ("$0.006", "$0.006 +" when a
request had no price, "ChatGPT plan", "—" for a local model). Each usage record of a
sub-agent names its task (`agent`), so siblings can be told apart
([usage.md](usage.md#what-is-kept)).

## Logs

Each sub-agent's session log is kept with its parent session's:

```
<sessions>/<project>/<session id>/agents/<sub-agent id>.jsonl
<sessions>/<project>/<session id>/agents/<sub-agent id>/spill/
```

`<sessions>` is `~/.local/state/low/sessions` on macOS and Linux
([files.md](files.md) lists every folder LOW uses).

Sub-agents' logs are not sessions of their own: the sidebar and `sessions.list` never list
them. The last line of a task's result names its log, and the Agents tab's **Open log**
opens it.

## Local models

With `[agents] local = true`, a sub-agent on a local model uses its parent's turn of the
model: it never waits in line behind the session that waits for it, and another session
that wants the model still waits until your turn ends ([local-models.md](local-models.md)).
While a sub-agent's approval waits for you, the model may be lent to a session that waits
for it, as for any approval; the sub-agent then waits its turn again.

**How many at once** on a model LOW runs itself comes from this computer, never from a
setting. When the model loads with `local = true`, LOW works out how many sub-agents fit
beside the conversation, each in a llama-server slot of its own with the conversation's
context window ([local-models.md](local-models.md#sub-agents-on-this-computer)), and starts
the server with one slot for the conversation and one for each of them. That many run at
once, at most 24. Each request names its slot, so the conversation keeps its own slot and
its prompt cache while they run, and the model may ask for several tools in one answer.
Settings › Advanced › Sub-agents › On this computer shows the number: "Up to 3 at once
with qwen3-8b", "One at a time on this computer" when no second slot fits, "Chosen when a
local model is loaded" before one loads, "Off for local models" with `local` off.

When no second slot fits, the server keeps one slot: several `task` calls in one answer
queue and run one at a time, in call order, and the notice that the conversation is read
again comes once, after the batch. Turning `local` on or off takes effect the next time
the model loads.

Ollama counts as a local model here too: `task` is offered on it only with
`local = true`, and its sub-agents run one at a time unless its
`[providers.<id>] parallel` says otherwise.

A server of your own on this computer or a private network runs one sub-agent at a time
too, unless its `[providers.<id>] parallel` says otherwise. A hosted OpenAI-compatible
provider (a public address) gets `[agents] parallel`.

## Background commands

A server, a watcher or anything else that should keep running after its call is a
**background command**: `bash` with `background: true` starts it and returns at once with
its id, `b1`, `b2`, … (never reused in a session, also after it hibernated or LOW
restarted). The model reads what it printed with `bash_output` and stops it with
`bash_kill`. Both are offered wherever `bash` is, on cloud and local models alike; a
profile's `tools` list need not name them ([profiles.md](profiles.md)).

- **Start.** "Started in the background as b1 (pid 48213). …" A command that ends within
  300 ms is a normal result that ends "[ended at once; not kept in the background]".
- **Limits.** At most `[shell] background_max` (8) run at once; the next is refused: "8
  background commands already run in this session; stop one with bash_kill first."
- **Sub-agents** cannot start one: "Sub-agents cannot start background commands; run it in
  the foreground or leave it to the main agent." `bash_output` and `bash_kill` are never
  among a sub-agent's tools. A sub-agent ends in minutes and would leave a process with no
  owner; the main agent can start the server and put its address in the task's prompt.
- **Sandbox and approvals** are a foreground command's: the same permission check, and the
  same sandbox. Its approval card adds "Runs in the background until you stop it or the
  session closes." In allowlist mode a background command cannot be asked about a new
  domain: the domain is refused ([sandbox.md](sandbox.md#the-network-allowlist)).
- **Not in rewind's scan.** What a background command changes is not tracked by rewind or
  Review: your edits made meanwhile could not be told from its own
  ([files.md](files.md#what-commands-change)).
- **Output.** Cleaned text (no colours; a progress bar as its last state) goes to
  `<session>/spill/b1.txt`, which `read` and `grep` can open. At most 32 MB a command is
  kept, then "[output past 32 MB was not kept]"; the last 256 KB also stay in memory.
- **`bash_output`** gives what was printed since the last read, after a first line
  `[b1 · running · 0:42]`, `[b1 · exited 0 · 1:12]`, `[b1 · exit code 101 · 0:07]` or
  `[b1 · stopped]`. More than 32 KB of new output gives its tail and "[… 1,204 earlier
  lines not shown; all of it: <path>]". With `wait_ms` (at most 600000) it waits for the
  command to end, or with `until` for a new line that matches that regular expression,
  whichever comes first; a match adds "[matched: …]".
- **Its end.** A command has ended when its shell has exited and its stdout and stderr have
  both closed. The model hears of it with its next request (a step of a turn, or your next
  message): "Background command b1 (npm run dev) ended with exit code 1.", unless
  `bash_output` already showed the end. LOW never starts a turn for it. When you stop one,
  the model hears that too. A new context epoch (a compaction, `/clear`, another model)
  carries "Background commands still running: b1 `npm run dev` (started 12:03)."
- **Stopping** stops the command and all it started: `SIGTERM` to its process group, then
  `SIGKILL` 2 s later (macOS, Linux); its Job object is terminated (Windows). An interrupt
  stops foreground calls only.
- **The session's close**, LOW quitting or the handover to the app stops every one, with
  one notice: "Stopped 2 background commands." On Windows the Job object ends them even
  when LOW crashes. On macOS and Linux `<session>/procs.json` keeps the running ones (id,
  process group, start time): when the session opens again, a group that outlived a crash
  is stopped and listed as stopped (`crashed`); the start time guards against a reused pid.
- **A rewind** to a message stops the commands started after it, before any file is put
  back.
- **Hibernation** waits while one runs; its end lets an idle session hibernate again.
- **Keep running in the background.** A running `bash` call can be moved to the background
  by the user (`background_call`): the call returns what it printed so far and "[moved to
  the background as b2 by the user]", and the command goes on in the table. Nothing moves
  there by itself.

A command's time limit in the foreground is `[shell] timeout_secs` (120) when the call
sets none, and at most `[shell] max_timeout_secs` (600, up to 3600); your own `!`
commands get the most. Both apply to an open session from its next call. A call that runs
out of the longest time reads "The longest a command may run here is 600 s; start long
commands with background."

**Headless.** `low -p` may start background commands in its one turn; they are stopped
when it exits, with one line on stderr ("Stopped 1 background command.").

**Where you see them.** The Agents tab in the apps, and the terminal's Agents screen
(Ctrl+G or `/agents`), open with a section "Background commands · 2 running": a row per
command, its label (or the command), "running · 3:12 · 42 lines", "exited 0 · 1:12", "exit
code 1 · 0:07", "stopped" or "stopped when the session closed", and its id. Selected, a
command shows its whole command, its output and its log, with **Stop** (no confirmation),
**Show output**, **Show in chat**, **Copy command** and **Open log**; **Stop all** when two or
more run. The apps' tab is there in a session that has had a sub-agent or a background
command. The `bash` call that started one says "started · b1". The status line says "1
background command running" in the LOW app and the terminal. [app.md](app.md#background-commands),
[mac-app.md](mac-app.md#sub-agents-and-background-commands) and
[tui.md](tui.md#background-commands) have each interface's keys.

Background commands reach a frontend as the event `process` (the whole node: on start, on
each change of state, and a busy command's line and byte counts at most once a second; a
quiet one sends nothing), the snapshot's `processes`, and the ops `stop_process` and
`background_call`.

## For frontends

Sub-agents reach a frontend as additive events (`agent`, `agent_step`, `held`), the op
`stop_agent`, the snapshot's `agents`, and on the bridge `SessionState.agents`, the
update's `agents` and `agent_steps`, an approval's `call`, and `session.agent`, which
returns one sub-agent in full ([bridge-protocol.md](bridge-protocol.md#910-sub-agents)).
`session.agent_attach` serves a sub-agent's conversation as a session view addressed by its
own session id: live while it runs, from its log once it ended; `session.update`,
`session.cells`, `session.cell_text` and `session.detach` work on that id as on any
session, and nothing streams for a sub-agent unless a view is attached. In the engine,
`EngineHandle::attach_agent` and `subagent::watch` reach a live child or read its log; the
requests sent to the model are the same whether or not anyone watches.
