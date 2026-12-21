# The LOW host protocol, version 1

How the macOS app (`LOW.app`, Swift) talks to the engine (`low host --stdio`, Rust). The
app starts the bundled `low` binary as a helper process and exchanges JSON messages with
it, one per line, in JSON-RPC 2.0 shapes. The host runs the sessions, the markdown parser
and the terminal interface; the app draws what the host sends and owns everything about
presentation (selection, focus, drafts, scroll position, windows).

The contract has four parts that must agree, and tests on both sides check that they do:

| Part | Where |
|---|---|
| This document | `docs/bridge-protocol.md` |
| Recorded conversations | `tests/fixtures/bridge/*.jsonl` (section 14) |
| Rust types | `crates/low-bridge/src/wire.rs`, checked by `crates/low-bridge/tests/wire_fixtures.rs` |
| Swift types | `apps/macos/Sources/LowProtocol/`, checked by `apps/macos/Tests/LowProtocolTests` |

Version 1 is frozen: section 15 says how it may change, and section 16 lists proposals.

Contents: 1 Transport · 2 Messages · 3 Errors · 4 Conventions · 5 Lifecycle · 6 Method
summary · 7 Methods · 8 Notifications · 9 The session view · 10 The terminal view · 11 Jobs
· 12 Models, settings, themes, keys · 13 Engine types · 14 Fixtures · 15 Rule for change ·
16 Proposed · 17 Type names.

## 1. Transport

- The app starts `low host --stdio` (in the bundle: `Contents/Helpers/low`) with three
  pipes. The client writes requests to the host's stdin; the host writes replies and
  notifications to its stdout.
- Every message is one JSON object in UTF-8 on one line, ended by `\n`. JSON escaping keeps
  newlines out of the line. Empty lines are ignored.
- Lines can be long: an attach reply with 200 cells is a few hundred KB. Readers accept
  lines of at least 16 MB.
- stdout carries nothing but protocol lines. The host logs to stderr; the app keeps the last
  50 lines for the "the host stopped" banner.
- When stdin reaches end of file the host shuts down (section 5) and exits. A crashed app
  therefore leaves no host behind.

## 2. Messages

```
request       {"id":7,"method":"session.send","params":{...}}         client to host
reply         {"id":7,"result":{...}}                                  host to client
              {"id":7,"error":{"code":-32000,"kind":"locked","message":"..."}}
notification  {"method":"session.update","params":{...}}               host to client
```

- `id` is a non-negative integer chosen by the client, unique among its requests still
  waiting for a reply (a counter is fine).
- Requests always carry `params`, `{}` when the method takes none. A request without
  `params` is read as if it had `{}`.
- A reply has exactly one of `result` and `error`. `result` is always present on success:
  `{}` when there is nothing to return.
- Replies can arrive in any order, and notifications can arrive between a request and its
  reply. Match replies by `id`.
- Only the host sends notifications; the host never sends requests.
- A `jsonrpc` member is accepted and ignored. Neither side sends it.
- A line the host cannot read as a request with an `id` and a `method` is logged to stderr
  and dropped: there is no id to answer.

## 3. Errors

```json
{"id":5,"error":{"code":-32000,"kind":"locked","message":"this session is open in another LOW process (terminal, pid 4242); close it there first","data":{"pid":4242,"app":"terminal"}}}
```

Clients switch on `kind` and show `message` as it is (it is written for people). `code`
follows JSON-RPC: -32601 for `unknown_method`, -32602 for `bad_params`, -32000 for the rest.
`data` (optional, left out when there is none) carries facts for the app's own words, by
kind:

| `kind` | `data` |
|---|---|
| `locked` | `{pid, app?}`: the process that has the session open, and which program it is as its lock names it (`app`, `terminal`; older versions wrote `interactive` or `headless`). For "This session is open elsewhere. It is in use by low in a terminal (process 4242)." |

| `kind` | When |
|---|---|
| `bad_params` | The params do not match the method (a missing field, a wrong type, an unknown variant), or a value is out of range. |
| `unknown_method` | No such method in this protocol. |
| `unknown_project` | No project has this id. |
| `unknown_session` | No open session has this id (open it first, or it was closed). |
| `not_attached` | The method needs `session.attach` (or `term.open`) first. |
| `locked` | The session is open in another LOW process, e.g. `low` in a terminal ("open elsewhere"); `data` names it. |
| `open_failed` | The session could not start: no model configured, a missing API key, a local server that failed to load, an unreadable session log. |
| `io` | Reading or writing a file failed. |
| `cancelled` | The request was still running when the host shut down. |
| `unsupported` | The host does not implement this yet, or the client speaks another protocol version. |
| `offline` | A request LOW made for the user did not get through: no network, a timeout, a server error (`usage.update_prices`). |
| `not_configured` | This build lacks what the method needs (`usage.update_prices` without a prices address). |
| `invalid` | What came back could not be used, and nothing was changed (`usage.update_prices`: not a valid price table). |

A kind a client does not know (from a newer host) is treated as a generic failure.

## 4. Conventions

**Fields.**

- A field that is not optional is always present, including `false`, `0`, `""` and `[]`.
  The exceptions are the style bits `s` of a span and `a` of a terminal run, left out when 0.
- An optional field is left out when it has no value. The host never writes `null` in its
  own types.
- Types the host passes through from the engine (section 13: `Op`, `AppEvent`,
  `OpenSession` and the leaf types of `Status`) keep the engine's serde shapes. Two of them
  write `null`: `OpenSession` `new.model` and `Op` `set_reasoning.level`. Clients write
  them the same way.
- Unknown fields are ignored by both sides.

**Values.**

- Counts, sizes, ids and times are integers. Floating-point fields are written with a
  fraction by the host (`0.0`, `412.5`); clients may write whole numbers for them.
- Times are Unix seconds, or Unix milliseconds when the field name ends in `_ms`
  (`phase_since_ms`). Durations end in `_ms` or `_secs` and say so.
- Paths are strings. Paths inside a project are relative to it, with `/`.
- String enums are snake_case, except permission modes, which are kebab-case
  (`accept-edits`) because the engine and config.toml spell them that way.
- Tagged unions name their variant in one member: `type` (engine types, `PendingView`),
  `op` (`CellPatch`), `kind` (`Block`, `JobSpec`, `JobResult`). The rest of the variant's
  fields sit beside it, except in engine types, which nest them under `data`.

**Ids.** Session ids are strings such as `20261127-0915-k3f9aq`. Project ids are 12 hex
digits of a hash of the folder's path. Item ids (transcript items), request ids (pending
approvals and questions) and job ids are integers.

**Values a client does not know.** A newer host may send an enum value, a union variant or
a notification this client does not know. Clients decode it as "unknown" and ignore it
(the Swift types have an `unknown` case for exactly this), so one new value never breaks a
whole message. The host answers anything it does not know with `bad_params` or
`unknown_method`.

## 5. Lifecycle

1. **Start.** The app starts the host and sends `hello` before anything else. The reply
   carries what the app needs before it draws: whether config.toml exists (onboarding when
   it does not), the paths, the theme, the slash commands and the key map. A host that
   speaks another protocol version answers `unsupported`.
2. **Projects and sessions.** `projects.list`, then `sessions.list` per project, fill the
   sidebar. `app.event` keeps it current: status dots, titles, "re-list this project".
3. **Showing a session.** `session.open` (resume a saved one, or start a new one), then
   `session.attach`, then `session.seen`. Leaving it: the app parks a session it keeps
   (`session.visible {visible:false}`) and detaches one it does not (`session.detach`);
   either way its engine keeps running and its status keeps arriving as `app.event`. The
   app keeps the five most recent sessions (one in low-memory mode), so going back is
   instant: `session.visible {visible:true}` shows it again as it was left, and one update
   brings what changed meanwhile, when anything did. A session that was detached is
   attached again.
   A new session is a draft: the host writes and lists nothing of it until its first
   message, `!command` or turn, so `sessions.list` leaves it out until then (the app keeps
   its own transient row). An app that leaves a draft closes it (`session.close`), and
   nothing of it remains.
4. **Time limits.** A request that has no reply after 10 s fails on the client.
   `session.open` gets 180 s. Opening never waits for a model: a local model loads on the
   session's first message that needs it, or on `models.run`. Opening can still ask a
   provider or a server about the model, and resuming reads the session log.
5. **Hidden window.** `ui.visible {visible:false}` when the window is minimised or
   covered: the host stops `session.update` and `term.frame` (even mid-turn) and resumes
   with one catch-up update per attached session on `ui.visible {visible:true}`.
6. **Quitting.** `shutdown`: the host closes every session, stops the local servers it
   started (unless `keep_alive = "always"`), answers requests still running with
   `cancelled`, then replies to `shutdown` and exits. End of stdin does the same without the
   reply.
7. **Host crash.** The app marks its sessions disconnected, shows the stderr tail, and
   starts a new host, at most three times a minute. It says `hello` again and re-opens
   (`resume`) and re-attaches the sessions it was showing. Stale session locks are detected
   by pid, so resuming works.

## 6. Method summary

Timeouts are 10 s unless noted. A host that does not implement a method answers
`unsupported`.

| Method | Params | Result |
|---|---|---|
| `hello` | `{protocol, client}` | `Hello` |
| `shutdown` | `{}` | `{}` |
| `ui.visible` | `{visible}` | `{}` |
| `projects.list` | `{}` | `{projects}` |
| `projects.add` | `{path}` | `Project` |
| `projects.remove` | `{id}` | `{}` |
| `projects.update` | `{id, name?, pinned?, trusted?, path?, work_here?}` | `Project` |
| `projects.scratch` | `{}` | `Project` |
| `sessions.list` | `{project, archived?}` | `{sessions}` |
| `sessions.rename` | `{project, id, title}` | `{}` |
| `sessions.archive` | `{project, id, archived}` | `{}` |
| `sessions.fork` (60 s) | `{project, id, at?}` | `SessionRow` |
| `session.open` (180 s) | `OpenSession` | `{id, project, model}` |
| `session.close` | `{id}` | `{}` |
| `session.attach` | `{id, window}` | `SessionState` |
| `session.detach` | `{id}` | `{}` |
| `session.visible` | `{id, visible}` | `{}` |
| `session.cells` | `{id, before, limit}` | `{cells}` |
| `session.cell_text` | `{id, index}` | `{text}` |
| `session.send` | `{id, text, images?, files?}` | `{action, arg?}` |
| `session.op` | `{id, op}` | `{}` |
| `session.seen` | `{id}` | `{}` |
| `session.diff` | `{id, path}` | `{path, lines}` |
| `session.agent` | `{id, call}` | `{call, prompt?, steps, earlier, missing}` |
| `session.agent_attach` | `{id, call, window}` | `{call, session?, live, missing?, state?}` |
| `session.process_output` | `{id, proc, before?, limit?}` | `{text, start, end, total}` |
| `complete.files` | `{id, query, limit}` | `{items}` |
| `complete.refs` | `{id, query, limit}` | `{refs}` |
| `profiles.list` | `{}` | `{profiles, default}` |
| `skills.list` | `{project?}` | `{skills}` |
| `term.open` | `{id, cols, rows}` | `TermFrame` |
| `term.input` | `{id, key}`, `{id, text}`, `{id, paste}`, `{id, scroll}` or `{id, click}` | `{}` or `{action, arg?}` |
| `term.resize` | `{id, cols, rows}` | `{}` |
| `term.close` | `{id}` | `{}` |
| `jobs.start` | `{spec}` | `{job}` |
| `jobs.cancel` | `{job}` | `{}` |
| `jobs.list` | `{}` | `{jobs}` |
| `jobs.discard` | `{job}` | `{}` |
| `models.overview` | `{}` | `ModelsOverview` |
| `models.list` | `{}` | `{models}` |
| `models.run` | `{model}` | `{}` |
| `models.stop` | `{model}` | `{}` |
| `models.delete` | `{id, delete_file?}` | `{}` |
| `models.add_file` | `{path}` | `{id}` |
| `models.files` | `{spec}` | `RepoFiles` |
| `models.plan` | `{model, ctx?, kv?}` | `MemoryPlan` |
| `server.log` | `{model, lines}` | `{lines}` |
| `settings.get` | `{}` | `Settings` |
| `settings.set` | `{key, value, model?, project?}` | `{}` |
| `settings.unset` | `{key, model?}` | `{}` |
| `config.reload` | `{}` | `{config_problem?}` |
| `prefs.set` | `{theme?, show_thinking?}` | `{}` |
| `themes.list` | `{}` | `{names}` |
| `themes.get` | `{name}` | `Theme` |
| `keys.status` | `{}` | `{keys}` |
| `keys.set` | `{provider, key}` | `{}` |
| `keys.remove` | `{provider}` | `{}` |
| `keymap.set` | `{action, chords?}` | `{}` |
| `rules.check` | `{rule}` | `{ok, error?}` |
| `mcp.list` | `{project?}` | `{servers}` |
| `mcp.refresh` (60 s) | `{name, project?}` | `McpServer` |
| `mcp.set_key` | `{name, project?, key}` | `{}` |
| `mcp.remove_key` | `{name, project?}` | `{}` |
| `sandbox.status` | `{}` | `SandboxStatus` |
| `sandbox.check` (60 s) | `{}` | `SandboxStatus` |
| `permissions.allow_all_info` | `{project}` | `AllowAllInfo` |
| `permissions.ack_allow_all` | `{project}` | `{}` |
| `permissions.forget_acks` | `{}` | `{}` |
| `permissions.acks` | `{}` | `{"count"}` |
| `app.check_updates` | `{}` | `{current, latest?, url?, install?}` |
| `app.update_restart` | `{}` | `{}`; `bad_params` while no update is ready |
| `app.diagnostics` (90 s) | `{}` | `{text}` |
| `usage.summary` | `UsageQuery` | `UsageSummary` |
| `usage.records` | `{session?, from?, to?, project?, provider?, model?, kind?, before?, limit}` | `{records, more, next?, session?}` |
| `usage.export` (60 s) | `{query, what, format, path}` | `{path, rows, bytes}` |
| `usage.prices` | `{}` | `{version, currency, as_of?, updated?, prices, problems, can_update}` |
| `usage.update_prices` (20 s) | `{}` | `{as_of, changed, added, removed}`; `not_configured` without a prices address |
| `attach.stage` (120 s) | `{files: [{token, path, name?, temp?}]}` | `{files: [{token, file?, refused?}]}` |
| `attach.again` | `{blob}` | `StagedFile` |
| `attach.plan` | `{id?, model?, files: [FileSend]}` | `{plans: [FilePlan], total: FileTotal}` |
| `attach.preview` | `{blob, name}` | `{path}` |
| `attach.text` | `{blob, pages?, lines?}` | `{text, from, to, of}` |
| `attach.page` | `{blob, page, edge}` | `{path}`; `unsupported` without the PDF renderer |
| `attach.remove` | `{blob}` | `{}` |
| `attach.usage` | `{}` | `{files, bytes, unused_files, unused_bytes}` |
| `attach.sweep` | `{}` | `{removed, bytes}` |

| Notification | Params | Sent |
|---|---|---|
| `app.event` | `AppEvent` (section 13) | Sidebar-level changes. Background status changes at most 4 a second. |
| `session.update` | `SessionUpdate` | Changes to an attached session, at most 30 a second. |
| `term.frame` | `TermFrame` | Changed rows of an open terminal view, at most 25 a second. |
| `job.event` | `Job` | The whole job, each time it changes; progress at most 4 a second. |
| `host.external` | `ExternalRequest` | Another LOW process asked the app to open something or come to the front. |
| `attach.progress` | `{token, phase, done?, total?}` | How far `attach.stage` has got with one file; at most 4 a second a file, none for a file done within 300 ms. |

## 7. Methods

Examples are lines from the fixtures, shortened with `…`.

### 7.1 Host

**`hello`** must come first.

```json
{"id":1,"method":"hello","params":{"protocol":1,"client":{"name":"LOW.app","version":"0.1.0"}}}
{"id":1,"result":{"protocol":1,"version":"0.1.0","has_config":true,"default_model":"local/granite-4.2-3b","auto_allowed":false,"low_memory":false,"total_ram_mb":16384,"paths":{"config":"/Users/demo/.config/low","data":"/Users/demo/.local/share/low","state":"/Users/demo/.local/state/low","cache":"/Users/demo/.cache/low"},"theme":{"name":"low-dark","dark":true,"terminal_default":false,"colors":{"background":"#121218",…}},"show_thinking":false,"commands":[{"name":"/help","args":"","about":"keys and commands"},…],"keymap":[{"action":"app.palette","chord":"cmd+k","chords":["cmd+k","cmd+shift+p"]},{"action":"session.new","chord":"cmd+n"},…]}}
```

| `Hello` field | Type | Meaning |
|---|---|---|
| `protocol` | int | The host's protocol version (1). |
| `version` | string | The host's LOW version. |
| `has_config` | bool | config.toml exists. When false the app starts onboarding. |
| `default_model` | string? | `provider/model` from config.toml. |
| `auto_allowed` | bool | The `auto` permission mode may be chosen. |
| `low_memory` | bool | 8 GB or less: attach with a 100-cell window, no syntax colours (the host still classes code, 9.4), no animations. |
| `total_ram_mb` | int | |
| `paths` | `{config, data, state, cache}` | Where LOW keeps its files (`LOW_HOME` moves all four). |
| `theme` | `Theme` | The theme in effect: `ui.toml`, then config.toml, then `low-dark` (section 12). |
| `show_thinking` | bool | Whether reasoning is shown, as the user last chose. |
| `commands` | `[{name, args, about}]` | Slash commands for help and `/` completion, e.g. `{"name":"/mode","args":"plan\|ask\|accept-edits\|auto\|allow-all","about":"…"}`. `args` is `""` when there are none. |
| `config_problem` | `ConfigProblem`? | config.toml does not read, so the host runs on defaults: the error app banner, "config.toml has an error on line 14: expected a string." with Open config.toml and Reload. `app.event` `config_problem` says when it changes. Left out when it reads. |
| `sandbox` | `SandboxStatus`? | The OS sandbox's status as last checked (section 12); `app.event` `sandbox` says when it changes. Left out by older hosts. |
| `has_releases` | bool? | LOW has a releases address, so `app.check_updates` can ask for the latest version; without it "Check for updates" stays disabled with its reason. Left out when false, and read as false when missing. |
| `update` | `{from, to, error?}`? | How the update put in place before this host started went, for the "Updated to LOW X." toast: `from` the version that ran before, `to` the one that runs now (`from` again when it failed and was put back), `error` why it was not put in place. Sent once, to the first client that says `hello` after an update; left out otherwise, and by older hosts. |
| `keymap` | `[{action, chord, chords?}]` | The keyboard map in effect: every action of the keyboard map ([keys.md](keys.md)) by its name (`app.palette`, `turn.stop`, `view.terminal`), with its macOS chords and the user's `[keys]` over them. `chord` is the one keycaps show, `""` when the action has none; `chords` lists all of them, `chord` first, when there are more than one. A chord is modifiers and a key joined by `+`: modifiers `cmd`, `ctrl`, `alt`, `shift`; keys are one lowercase character or a name (`enter`, `esc`, `tab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`, `page_up`, `page_down`, `f1` to `f35`). |

**`shutdown`** `{}` → `{}`. See section 5; the host exits after the reply.

**`ui.visible`** `{"visible":false}` → `{}`. See section 5.

### 7.2 Projects and saved sessions

A `Project`:

```json
{"id":"5c1e0a9f3b7d","path":"/Users/demo/code/parsekit","name":"parsekit","last_opened":1795770900,"pinned":true,"trusted":true}
```

`last_opened` is Unix seconds. `trusted` means the project's own settings may allow tools
without asking. `trust_pending` (optional, left out when false): nobody has said yet
whether to trust the folder, and it has something to trust (a `.low/settings.toml`, a
`.low/settings.local.toml` or a `.low/commands` folder). The app asks "Trust this folder?"
before its first session opens, and sends the answer as `projects.update` `trusted`, which
records it in `trust.toml` and clears `trust_pending`. Until then the folder's own settings
and commands are not used (`trust.jsonl`). `missing` (optional, left out when false): the
folder is not there any more (moved, deleted, a disk not mounted); its sessions show the
folder-missing banner with Locate… and Remove the project, and the composer is disabled
(`problems.jsonl`).

`broad` (optional, left out otherwise): `"home"` or `"wide"`. The folder is a very broad
one (`"home"`: the user's home folder; `"wide"`: `/`, `/Users`, `/home`, `/root`, a drive's
root or `C:\Users`, or the home folder's own `Desktop`, `Documents` or `Downloads`;
`low_core::project::broad`, docs/trust.md), and the user has not chosen "Work here" in it.
No chat works in it without asking: a new session started without naming a project goes to
a new scratch folder (`projects.scratch`) instead, and one in the project by name asks
first, "This is your home folder." (or "This is a very broad folder.") "LOW can read
everything in it.", with "Use a scratch folder" (the default), "Work here" and "Cancel".
"Work here" is `projects.update` `work_here: true`; the host keeps it in `acks.toml`
(`[work_here]`), so the terminal does not ask either, and lists the project without
`broad` from then on. Resuming a saved session there asks nothing.

**`projects.list`** `{}` → `{"projects":[Project]}`, pinned first, then the most recently
opened.

**`projects.add`** `{"path":"/Users/demo/code/website"}` → `Project`. Adding a folder that
is already listed returns it. `io` when the path does not exist or is not a folder. Sends
`app.event` `projects_changed`.

**`projects.remove`** `{"id":…}` → `{}`. Removing an unknown project is not an error. The
folder and its sessions are left on disk. Sends `projects_changed`.

**`projects.update`** `{"id":…, "name":?, "pinned":?, "trusted":?, "path":?,
"work_here":?}` → the updated `Project`. Fields left out stay as they are; an empty `name`
goes back to the folder's name. `unknown_project`. Sends `projects_changed` when anything
changed. A session reads `trusted` when it opens, so sessions already open keep the trust
they started with. `work_here: true` answers "Work here" for a `broad` project: it is
remembered for the folder and `broad` goes (only `true` is recorded).

`path` moves the project to another folder: "Locate…" on the folder-missing banner, or a
folder the user moved. It is done first, before the other fields. The project keeps
its id, its saved sessions (archived ones stay archived), its pin, and its trust answer
when the new folder has none; a name that was the old folder's becomes the new one's. Its
open sessions stop their engines as when they hibernate and start again in the new folder,
where a folder-missing banner goes. Sends `projects_changed`, then `sessions_changed`.
Errors: `bad_params` when the folder is not there, is another project's, or a session of
the project is working (move it once the session is idle); `locked` when another LOW
process has one of its sessions open (`problems.jsonl`).

A `SessionRow` (a saved session as the sidebar lists it):

```json
{"id":"20261126-1702-p8w2mz","title":"Add a benchmark for many0","model":"anthropic/claude-sonnet-5","turns":5,"updated":1795773480,"cost_usd":0.0812,"status":"running","detail":"Writing"}
```

`turns` counts the user's messages; `updated` is Unix seconds of the last write; `status`
is a `SessionStatus` (section 13), `idle` for sessions that are not open. `detail`
(optional) is an open session's words for its status, as its last `status` event carried
them (section 8).

**`sessions.list`** `{"project":…, "archived":?}` → `{"sessions":[SessionRow]}`, newest
first. `archived: true` lists the archived sessions instead of the others. A session with
nothing said in it (no message, turn or command: a draft, or one an earlier version saved
when it was opened and left) is not listed. `unknown_project`.

**`sessions.rename`** `{"project":…, "id":…, "title":"…"}` → `{}`. The session may be
open or not; an open one's engine takes the title too. The title is kept on one line, at
most 200 characters. Sends `titled`, then `sessions_changed`. Errors: `bad_params` for a
title that is empty or only spaces, `unknown_project`, `unknown_session` (no saved session
with this id in the project), `locked` (open in another LOW process; `data` names it).

**`sessions.archive`** `{"project":…, "id":…, "archived":true}` → `{}`. Archived sessions
leave the normal list; `archived: false` brings one back. The log is kept, and an open
session stays open. Sends `sessions_changed` when that changed anything. Errors:
`unknown_project`, `unknown_session`.

**`projects.scratch`** `{}` → `Project`: a new folder under `<data>/scratch/`, added as a
trusted project with `"scratch": true`, for a session that has no project. The apps list its sessions under "No project".

**`sessions.fork`** `{"project":…, "id":…, "at":4}` → `SessionRow`: copy the saved
session's log up to item `at` (all of it without `at`) into a new session with the same
model, profile and bytes, so the fork's first request reads the parent's cache. The new
row is `idle`, with `forked_from` set; the app opens it with `session.open` `resume`.
Errors: `unknown_project` when the project is not listed; `unknown_session` when it has
no saved log by that id; `bad_params` for an
id that is not a session id or an `at` the log does not have (`sessions.fork: item 9 is
not in session …`); `io` when the log cannot be read or the copy cannot be written (no
half-written fork is left behind). 60 s: it copies the log.

### 7.3 Open sessions

**`session.open`** takes the engine's `OpenSession` (section 13):

```json
{"id":2,"method":"session.open","params":{"new":{"project":"5c1e0a9f3b7d","model":null}}}
{"id":4,"method":"session.open","params":{"resume":{"project":"5c1e0a9f3b7d","id":"20261127-0915-k3f9aq"}}}
```

and returns `{"id":…, "project":…, "model":"local/granite-4.2-3b"}`. `new` uses the default
model unless one is named. Resuming a session that is already open returns it. A local
model's session opens without starting its server (section 7.5). A saved session that
takes more than a moment to open shows as `starting` (`app.event`, detail `Opening`);
`session_opened` follows. Errors: `unknown_project`, `locked`, `open_failed`, `io`.
Timeout 180 s.

**`session.close`** `{"id":…}` → `{}`. Stops the session's engine. Closing a session that is
not open is not an error. Sends `session_closed` and `sessions_changed`.

**`session.attach`** `{"id":…, "window":200}` → `SessionState` (section 9) with the last
`window` cells. Attaching again starts over: a new state and a new run of `seq` numbers.
`unknown_session`.

**`session.detach`** `{"id":…}` → `{}`. Updates stop; the engine keeps running. Detaching a
session that is not attached is not an error.

**`session.visible`** `{"id":…, "visible":false}` → `{}`. Parks an attached session that the
app keeps while another is on screen, or shows it again (`true`). A parked session stays
attached and keeps its view: the host folds its events in as it does while the window is
hidden (section 5, item 5) and sends it no `session.update`; `session.cells` and
`session.cell_text` still answer, and the cells fetched before or during a park stay held.
No update for the session follows the reply to a park. Shown again, one update with what
changed while it was parked follows the reply, with the next `seq`, when anything changed:
no update means nothing did. A park sets the session as not viewed, so its engine may
hibernate; showing it wakes it. Parking again does not push back when a parked view stops: a
view parked for longer than the host keeps an idle engine (10 minutes; 3 in low-memory mode)
is dropped, and `session.visible` and `session.cells` then answer `not_attached`: the app
attaches again. `session.attach` replaces a parked view with a shown one. A session's
requests are answered in the order sent, so a park and a show never cross. Errors:
`not_attached`.

**`session.cells`** `{"id":…, "before":7, "limit":100}` → `{"cells":[Cell]}`: the cells
with an index below `before`, at most `limit`, ascending. Fewer than `limit` (and the first
one at index 0) means the start was reached. `limit` is 1 to 500, else `bad_params`.
`not_attached`.

**`session.cell_text`** `{"id":…, "index":8}` → `{"text":"…"}`: the cell's full text. Tool
output up to the host's 64 KB cap (longer output was saved to the file named in
`summary.spilled`); for assistant cells, the markdown source. `bad_params` for an index
that does not exist. `not_attached`.

**`session.send`** `{"id":…, "text":"…"}` → `{"action":…, "arg":?}`. The host parses what
the user typed. A plain message, `# note` (append a line to the project's `LOW.md`) and the
commands the engine runs (`/plan`, `/mode`, `/model`, `/effort`, `/compact`, `/clear`, `/pin`,
`/unpin`, `/memory`, `/context`, `/stats`) come back as `sent`; their effects arrive as
`session.update`. A message sent while a turn runs waits for it. The other actions are for
the app to carry out:

| `action` | `arg` | The app |
|---|---|---|
| `sent` | | Clears the draft. |
| `help` | | Shows the commands from `Hello.commands` and the keys. |
| `theme` | the name, or left out | Switches theme (`themes.get`, `prefs.set`), or opens the picker. |
| `toggle_thinking` | | Shows or hides reasoning cells. |
| `rewind` | turns, e.g. `"2"` | Finds the user cell that many turns back and sends `Op` `rewind` with its `item`, after confirming. |
| `note` | the text | Shows it, e.g. `unknown command /frob (type /help)`. |
| `quit` | | Closes the session's window or tab. |
| `switch_ui` | | Switches between the rich view and the terminal view (`/tui`, `/app`, `/gui`). |
| `skills` | | Shows the skills the session offers (`/skills`; Settings › Skills, `skills.list`). |
| `fork` | | Forks the session from its last message (`/fork`; `sessions.fork`) and opens the fork. |
| `settings` | what was typed after it, or left out | Opens the app's Settings (`/settings`, `/config`), on the section the words name or searching for them. |
| `models` | `discover` or `activity`, or left out | Opens the model manager on that view (`/models`). |
| `agents` | | Shows the session's sub-agents: the inspector's Agents tab (`/agents`). |

**`session.op`** `{"id":…, "op":Op}` → `{}`. The engine's `Op` (section 13) passed through:
approvals, answers, interrupt, mode, model, reasoning, commands, rewind, and a background
command's Stop (`stop_process`) and Keep running in the background (`background_call`). `suspend` and
`shutdown` are refused with `bad_params` (use `session.close`), and so are `prewarm` (the
host pre-warms by itself) and an op this engine does not know. `set_model` switches the session's model in place: the next request goes to the new
model, an info notice says what it costs (a local model loads on the next message and
re-reads the conversation), and `status.model` follows.

```json
{"id":6,"method":"session.op","params":{"id":"20261127-0931-r7c2xd","op":{"type":"approval","data":{"request":1,"decision":{"type":"allow_once"}}}}}
```

**`session.seen`** `{"id":…}` → `{}`. The user has seen the session: a `finished` status goes
back to `idle` (sent as `app.event`).

**`session.diff`** `{"id":…, "path":"src/parse.rs"}` → `{"path":…, "lines":[DiffLine]}`: the
change from before the session first touched the file to now (section 9.7). `path` is the
file as `changes` lists it; another spelling of the same file (`./src/parse.rs`, an
absolute path) is accepted, and the result names it as `changes` does. The session must be
open; it need not be attached. Errors: `unknown_session`, `bad_params` when the session did
not change that file (or reverted it), `io` when the file's saved copy cannot be read.

**`complete.files`** `{"id":…, "query":"src/pa", "limit":20}` →
`{"items":[{"path":"src/parse.rs","dir":false},{"path":"src/parser/","dir":true}]}`: files
and folders of the session's project for `@` completion. Ignored files are left out,
folders end in `/`, path-prefix matches come before subsequence matches.

**`complete.refs`** `{"id":…, "query":"6", "limit":20}` →
`{"refs":[{"handle":"#6","kind":"turn","title":"Fix the flaky parser test","cell":12},{"handle":"#6.3","kind":"call","title":"bash cargo test -p parser","cell":15}]}`:
turns, attached files and tool calls of an attached session for `#` completion, by
handle (the grammar is `tests/fixtures/ui/refs.json`): `query` is what follows the `#` (a
leading `#` is ignored). `cell` is the cell to scroll to; a file's (`kind` `file`, `title`
its name) is its message's. A turn's files come right after the turn. At most `limit` refs
(1 to 200) come back, in this order:

- An empty query: the newest first, calls and turns as they come (`#12.1`, `#12`, `#11`, …).
- Digits and dots, and an `f` for files: the turn the query names, its files and its calls
  first, in transcript order, then the other handles that start with it (`1` gives `#1`,
  `#1.f1`, `#1.1`, `#1.2`, `#10`, `#11`, …; `1.` gives only turn 1's files and calls;
  `1.f` its files).
- Words: the refs whose title holds them, ignoring case, the newest first.

**`profiles.list`** `{}` → `{"profiles":[ProfileInfo…], "default":"low"}`: the one
built-in profile (`low`) and then the user's own from `<config>/profiles/<id>.toml`.
`ProfileInfo` is `{id, name, about, builtin, default_mode?, tools?}` (`tools` left out:
all of them). The apps no longer offer a choice of profiles and do not call it; it stays,
unchanged in shape, for compatibility. `default` is `[profiles] default` with an earlier
built-in's id (`code`, `general`, `research`) given as `low`.

**`skills.list`** `{"project":…}` → `{"skills":[SkillInfo…]}`, sorted by name: the user's
skills in `<config>/skills`, and a trusted project's `.low/skills` (an untrusted project's
are never listed). Without `project`, only the user's. `SkillInfo` is `{name, description,
source: "user"|"project", path}`.

**`session.send` with images.** `images: [{"path":"/…/paste/20261130-101512.png"}]`
sends files on this computer with the message. The host reads each, checks the PNG or
JPEG signature and the 5 MB cap, and sends them to the model before the text; the app
writes a pasted image to `<cache>/paste/` first. Images cross the pipe as paths, never as
bytes. A file that is missing, too big or of another kind is `bad_params` with the words
for the status line; a model without vision answers with a notice.

**Steering.** `session.op` `{"type":"steer","data":{"text":"Only the 2025 column"}}`
steers the running turn ("Send now"): while tools run, the text goes after the step's tool
results in the same request, and the update shows it as a user cell placed there; while
the model writes its final answer it becomes the next message; idle, it is a plain
message. `"queued": 2` takes that waiting message (`QueuedMessage.id`) out of the queue
and steers with it; `text` may then be empty. Until the engine steers (ENG), a steer
waits like a queued message.

**`session.agent`** `{"id":…, "call":"toolu_02"}` → `{"call":"toolu_02","prompt":"…",
"steps":[AgentStep…],"earlier":0,"missing":false}`: one sub-agent in full, now (section
9.10). For a live sub-agent, the steps the host has; for a finished one, its own log read
(`low_core::subagent::read_trace`): the newest steps, `earlier` counting those before
them. `missing: true` with no steps when its log is gone. `prompt` is the task's prompt
from the parent's `task` call, left out when not known. `unknown_session`, `not_attached`,
and `bad_params` for a call that is no sub-agent of the session. The client calls it when
the user selects or opens a node, then applies `agent_steps` on top (`agents.jsonl`).

**`session.agent_attach`** `{"id":…, "call":"toolu_02", "window":200}` →
`{"call":"toolu_02","session":"20261202-1412-k3f9aq","live":true,"state":{SessionState}}`:
a sub-agent's transcript (the sub-agent sheet, ui-spec 6.18), served as a view of its own,
addressed by the sub-agent's own session id. A running one's view is the host attached to
its engine; a finished one's is its own log read (`low_core::subagent::saved`).

| Field | |
|---|---|
| `session` | The sub-agent's own session id; left out when it has not started. |
| `live` | Its engine runs: `session.update` notifications follow for `state.id`. |
| `state` | A `SessionState` of the sub-agent with its last `window` cells: its task is the first user cell, then its reasoning, text and tool cells. Left out when it has not started, or when `missing`. |
| `missing` | Its log is gone; left out when false. |

From then on the view is addressed by the sub-agent's session id: `session.update` (the
same rules, at most one every 33 ms, none while the window is hidden), `session.cells`,
`session.cell_text` and `session.detach` work for it as for a session. Every other session
method answers `unknown_session` for it: it is read-only, and its requests are answered in
the parent's chat. When the sub-agent ends, a last update says so (`status.busy` false) and
the view stays for paging until it is detached; a finished sub-agent's view sends no
update. Attaching again replaces the view: one sub-agent view of a session exists at a time.
Detaching or closing the parent detaches it too. The node (status, phase, tokens, limits,
time) keeps arriving on the parent's updates (section 9.10). Errors: `unknown_session`,
`not_attached` (the parent), `bad_params` for a call that is no sub-agent of the session.

**`/agents`.** `session.send` with `/agents` answers `{"action":"agents"}`: the app shows
its Agents tab.

**`session.process_output`** `{"id":…, "proc":"b1", "before":5120, "limit":4096}` →
`{"text":"…","start":1024,"end":5120,"total":5120}`: some of what a background command
printed (section 9.11), read by the host from its log (`log`, `<session>/spill/b1.txt`).
The bytes `start..end` of the log's `total`: at most `limit` of them (64 KB, also the most
and the default), ending at `before` (the end of the log when left out, or when past it).
A page that begins inside a line begins at the next line instead, unless that leaves
nothing; `text` is the bytes as UTF-8, a broken sequence as U+FFFD. A log not written yet
is `{"text":"","start":0,"end":0,"total":0}`. The app's Show output asks for the end, and
asks again only when an update changed the command's counters (`lines`, `bytes`); earlier
pages go by `before` = the `start` it has. Errors: `unknown_session`, `not_attached`,
`bad_params` for an id that is no background command of the session, `io` when the log
cannot be read (`processes.jsonl`).

### 7.4 Terminal view

**`term.open`** `{"id":…, "cols":80, "rows":24}` → a full `TermFrame` (section 10).
Opening again replaces the view. `cols` is 1 to 1000 and `rows` 1 to 500, else
`bad_params`. `unknown_session`. `"intro": true` (optional): the client may show the
terminal's launch animation in this view (its reduce motion is off, it is not a scripted
run). The host plays it when `[ui] intro` says it is due, at most once a host run; the
reply's frame is then the launch's first, and frames follow until it ends.

**`term.input`** sends what the user did, as one of five members beside `id`:

```json
{"id":"…","key":{"code":"char","ch":"t","mods":["ctrl"]}}
{"id":"…","text":"é"}
{"id":"…","paste":"fn main() {}"}
{"id":"…","scroll":3}
{"id":"…","click":[3,4]}
```

A click is on a cell; it ends the launch while that plays, and does nothing otherwise.

→ `{}`. Changed rows follow as `term.frame`, after the reply. `bad_params` for a key that
is not one (section 10); `not_attached` when no terminal view is open.

When the input asked for one of the app's pages (`/settings`, `/config`, `/models` or the
keymap's Settings, Model manager and Usage in the terminal program, which has no settings
area of its own here), the reply carries it in `session.send`'s shape instead:
`{"action":"settings","arg":"providers"}`, `{"action":"models"}`,
`{"action":"usage","arg":"week"}`, `{"action":"skills"}`. A client that does not know it
reads the reply as `{}`.

**`term.resize`** `{"id":…, "cols":100, "rows":30}` → `{}`; a full frame follows. The same
limits as `term.open`; `not_attached`.

**`term.close`** `{"id":…}` → `{}`. Closing a view that is not open is not an error.

### 7.5 Jobs, models, settings, keys

See sections 11 and 12 for the types.

**`jobs.start`** `{"spec":JobSpec}` → `{"job":Job}`: `queued` for a download, `running`
for a key check, a model list, a sign-in, a sign-out or a benchmark. Its `job.event`s follow, never
before the reply. Starting a download that is already running returns that job, and so
does starting a sign-in while one is running for the same provider. A sign-in ends by
itself (`failed`) after 10 minutes without an answer from the browser. A `validate_key`
without `key` checks the key saved for the provider. `bad_params` for a spec this host
does not know, or a pull that names nothing.

**`jobs.cancel`** `{"job":2}` → `{}` once the job has stopped (at most 5 s), after its
`cancelled` `job.event`, so starting the spec again resumes the download instead of
finding the job that is stopping. Cancelling a job that has finished, or one this host
does not know, is not an error.

**`jobs.list`** `{}` → `{"jobs":[Job]}`: running jobs, then downloads that stopped and can
be started again: cancelled, failed, or cut off when the app quit (these are kept across
restarts: one from an earlier run is `cancelled` with `Stopped. Starting it again
resumes the download.`, or `failed` with the reason), and those that failed before they
fetched anything, until their spec is started again. Finished key checks and model lists
are not listed.

**`jobs.discard`** `{"job":4}` → `{}`: forget a download that stopped before it finished
(one `jobs.list` lists as `cancelled` or `failed`), and delete what it fetched: the
Downloads tab's Remove. A job this host does not know, or one still running, is not an
error and changes nothing.

**`models.overview`** `{}` → `ModelsOverview`. It reads every model file's header and
may run llama-server to list the GPUs, so only the model manager, onboarding's local step
and "Check again" ask for it.

**`models.list`** `{}` → `{"models":[ModelRow]}`: every model the user can choose, for the
model pickers and the sidebar foot, grouped by where it comes from (section 12). It is
cheap: no program runs, no model file is read and nothing waits on the network, so clients
ask at launch and again after an `app.event` `server` or `models_changed`, a job's end and
`settings.set default_model`. Opening a session, attaching and listing never start a
server; a local model loads when a turn needs it, or on `models.run`.

**`models.run`** `{"model":"granite-4.2-3b"}` → `{}` once the load has started (a model
already running is not an error). `model` is the local id in config.toml. Progress follows
as `app.event` `server`: `loading`, `loading` with the memory projection, then `ready` or
`failed`. `bad_params` for a model config.toml does not have.

**`models.stop`** `{"model":"granite-4.2-3b"}` → `{}` once the server has stopped, after
its `server` `stopped` event. It stops a load under way too. A session answering at that
moment ends its turn with "The model was stopped."; the others load the model again on
their next message. Stopping a model that is not running is not an error.

**`models.delete`** `{"id":"bonsai-2.5-27b","delete_file":true}` → `{}`: the model
manager's Remove. The model's entry leaves config.toml, and with `delete_file` its file is
deleted too. `bad_params` while its server runs or an open session uses it (the message
says which), and for a model config.toml does not have; `io` when the file cannot be
deleted (the entry is gone by then). The next `models.list` and `models.overview` leave it
out.

**`models.add_file`** `{"path":"/Users/demo/Downloads/Qwen3-4B-Q4_K_M.gguf"}` →
`{"id":"qwen3-4b-q4_k_m"}`: "Add a .gguf file…". The file goes into config.toml's
`[[local.models]]`, its comments and layout kept; its id is the file's name without
`.gguf`, in lower case, with `-2`, `-3` when another model has it, and a file configured
before keeps its id. `app.event` `models_changed` follows. `bad_params` for a relative
path or a file whose GGUF header does not read (the message says why); `io` when
config.toml cannot be written (`models_add.jsonl`).

**`models.files`** `{"spec":"ibm-granite/granite-4.2-8b-GGUF"}` → `RepoFiles`
`{repo, files:[{label, size, fit, ctx?, kv?}], recommended?, target_ctx?}`: the files a
repository offers and how each would run here, for the file table of the catalog and of
"Add from Hugging Face…". `spec` is what `jobs.start` `pull` takes. A
`label` is the file's name, or the first part's with "(N parts)"; `size` is in bytes;
`fit` is `fits`, `tight`, `no_fit` or `unknown` (the header did not read); `ctx` the
context it would run with, left out when it does not fit; `kv` the KV cache type when it
is not `f16`; `recommended` an index into `files`; `target_ctx` the context LOW aims for.
It reads the network and each file's header, so it can take seconds. Download sends
`jobs.start` `pull` with the chosen file's name as `file`. `io` when the network or the
repository fails, with the words of the error (`models_add.jsonl`).

**`server.log`** `{"model":"bonsai-2.5-27b","lines":50}` → `{"lines":[string]}`: the last
`lines` lines of the local model's server log, oldest first, at most 500: the inspector's
Model tab and the disclosure of a model that could not be loaded. `[]` when it has no log
yet; `bad_params` for a model config.toml does not have.

**`settings.get`** `{}` → `Settings`.

**`settings.set`** `{"key":"permissions.default_mode","value":"accept-edits"}` → `{}`. Sets
one key of config.toml in place, keeping comments and layout, and reloads the
configuration. `key` is a dotted path of the schema (`default_model`, `ui.theme`,
`context.warn_pct`, `app.notify.sound`; for a provider `providers.<id>.type`, `.base_url`,
`.api_key_env` and `.headers.<name>`); `value` is a string, a number, a boolean or an
array of them (a whole number where the schema has a float is written as one).
`bad_params` for a key that is not a setting or names a table, a value of another kind,
or when the file would not parse afterwards (a wrong type, a value outside the choices, a
provider without `type`); the file stays as it was. `io` when it cannot be written. The
host's edits of its files (`settings.set`, `prefs.set`, `keys.set`, `keys.remove`) take
turns, so edits sent together are all kept.

One `[[local.models]]` entry's own settings take its id as `model`: `key`
`local.models.ctx` (a number of tokens from 512 to 1048576, or `"auto"`) or
`local.models.kv` (a llama.cpp cache type: `f16`, `q8_0`, `q4_0`, …; `q8` is written
`q8_0`), as the not-enough-memory remedies "Use a 32K context" and "Use a q8_0 KV cache" set
them: `{"key":"local.models.ctx","value":32768,"model":"bonsai-2.5-27b"}`. Only that line of
the entry changes, or is added at its end. A running server keeps its settings until it
starts again. `bad_params` for those keys without `model`, a `model` with any other key, a
model config.toml does not have, or a value out of range (`problems.jsonl`).

A custom server's model takes its id as `model` too, for the context window the
server does not report: `{"key":"providers.lab.models.context_window","value":32768,"model":"qwen"}`
→ `{}`. The model's entry in `[providers.lab]`'s `models` gets that `context_window`, or is
added; the provider's other models keep theirs. `bad_params` without `model`, for a
provider config.toml has no `[providers.<id>]` for, or for a window that is not a whole
number from 1024 to 1048576 (`settings.jsonl`).

**`config.reload`** `{}` → `{}` or `{"config_problem":ConfigProblem}`: reads config.toml
again, what the config banner's Reload does. When it reads, the host uses it from now
on (new sessions, the model list, the local models' settings) and, if a problem was shown,
sends `app.event` `config_problem` without one, so the banner goes. When it does not, the
host keeps what it read before, and both the answer and a `config_problem` event say why.
Nothing else is written. The host also reads the file again after each of its own edits,
so this is for edits made elsewhere (`problems.jsonl`).

**`prefs.set`** `{"theme":"low-light"}` or `{"show_thinking":true}` → `{}`. Preferences
shared with the terminal interface (`<state>/ui.toml`). Fields left out stay as they are.
`bad_params` for an unknown theme; an alias (`light`) is saved by the theme's name. A new
`ui.toml` starts from what is in effect, so choosing a theme keeps config.toml's
`show_thinking`.

**`themes.list`** `{}` → `{"names":["low-dark","low-light","high-contrast","mono","sunset"]}`:
built-in themes first, then the custom ones in `<config>/themes/` by name (a file named
like a built-in theme is never loaded, so it is not listed).

**`themes.get`** `{"name":"low-light"}` → `Theme`. `bad_params` for an unknown theme (the
message lists the built-in ones) or a custom one that does not parse (the message says
where).

**`keys.status`** `{}` → `{"keys":[KeyStatus]}`: where each provider's API key comes
from, never the key itself: the built-in providers that take a key (`anthropic`,
`openai`, `openrouter`, `venice`), then those in `[providers]` (all but Ollama's, which take none,
and ChatGPT's, which sign in), then any other with a key in `credentials.toml`. Then the
providers that sign in, with `account`: the built-in `chatgpt` once someone has signed in
to it (its registration is kept after sign-out), then every `[providers]` entry of type
`chatgpt`. For them `source` says where the tokens are (`keychain`, `file`), or `missing`
when there are none.

**`keys.set`** `{"provider":"openrouter","key":"…"}` → `{}`. Stores the key in the keychain
(or `credentials.toml`, mode 0600). The key is never logged, echoed or written to
config.toml. `bad_params` for an empty key, a provider id that is not letters, digits,
`-` and `_`, or a provider that signs in (`chatgpt`: start a `sign_in` job instead); `io`
when it cannot be stored.

**`keys.remove`** `{"provider":"work-proxy"}` → `{}`: from the keychain and
`credentials.toml`. Removing a key that is not there is not an error. `bad_params` for a
provider that signs in (start a `sign_out` job instead).

**`settings.unset`** `{"key":"default_effort"}` → `{}`. Takes one key of config.toml out,
or a whole table (`providers.work-proxy`), keeping comments and layout, and reloads the
configuration: what Settings' "Default" effort, "Automatic" port and removing a custom
server do. `key` is a dotted path as for `settings.set`, or a table of it. Taking out a
key that is not in the file is not an error. `bad_params` for a key that is not a setting
or when the file would not parse afterwards; `io` when it cannot be written. It takes
turns with the other edits. With `model`, `local.models.ctx` or `local.models.kv` of that
`[[local.models]]` entry goes back to its default (`{"key":"local.models.ctx","model":"bonsai-2.5-27b"}`).

**`keymap.set`** `{"action":"app.palette","chords":["cmd+shift+p"]}` → `{}`. Gives an
action of the keyboard map its chords in `[keys]` of config.toml (`"app.palette" =
"cmd+shift+p"`, a list for more than one), first the one keycaps show; `[]` leaves the
action without a key, and without `chords` it gets its default back (its entry leaves
`[keys]`). Chords are written as `Hello.keymap` writes them; another order of modifiers,
or `pageup` for `page_up`, is accepted and saved in that form. The next `hello` lists the
change, and the terminal interface reads it when it starts. `bad_params` for an action that
does not exist or a chord that is not one (`keys.jsonl`); `io` when the file cannot be
written. It takes turns with the other edits.

**`rules.check`** `{"rule":"bash(cargo test*)"}` → `{"ok":true}`, or
``{"ok":false,"error":"missing `)` at the end of `bash(cargo test`"}``. Checks a permission
rule as the engine reads it, without saving it. A rule that names no tool (`(src/**)`,
`cargo test*`) fails too: it would never match.

`settings.set` also takes `mcp.servers.<name>.enabled` (a boolean), the Enabled toggle of
Settings › MCP servers, with `project` (a `ProjectId`) when the page lists that
project's servers. A server config.toml names is turned on or off in config.toml. A server
of the project is turned on or off in the project's own `.low/settings.local.toml`, never in
config.toml, where an entry of that name would be a user server that hides the project's.
`enabled` is not one of the commands trust approves, so the toggle asks for no new trust.
Turning a server off stops it. `bad_params` for a name neither has.

### 7.5a More on models, jobs and keys

- **`models.plan`** `{"model":"bonsai-2.5-27b", "ctx":65536, "kv":"q8_0"}` →
  `MemoryPlan` (`{weights_mib, kv_mib, compute_mib, budget_mib, ctx, kv}`): how a local
  model would fit at that context and KV cache type, read from its header only (no
  server starts). The detail panel asks 150 ms after the context control stops moving.
  `ctx` and `kv` left out are the model's configured ones. `bad_params` for a model
  config.toml does not have. Until LOCAL fills it, `unsupported`.
- **`models.list`** rows may carry `hint`: "$4 / $20", "Plan", "Local · 118 tok/s".
- **`app.event` `server`** `loading` carries the load's stage and, against the last
  recorded load of the same model and server settings, its share and time left:
  `{"type":"loading","data":{"needed_mib":…, "budget_mib":…, "stage":"weights",
  "progress":0.25, "eta_ms":9600, "parts":{"weights_mib":…, "kv_mib":…,
  "compute_mib":…}}}`. Stages: `start`, `read` (`loaded meta data with`), `weights`
  (`loading model tensors`), `setup` (`offloaded N/N layers`), `warm` (`warming up the
  model`). `progress` never passes 0.9 before `ready`; without a record `progress` and
  `eta_ms` are left out and the apps show the stage and the elapsed time. The apps draw
  four stages: `weights` and `setup` are both "Load". At most two a second.
- **`job.event`** of a download carries `rate`, bytes a second, smoothed over the last
  samples, once the host has measured one.
- **`keys.status`** rows carry `checked` `{at_ms, ok, latency_ms?}`: the last key check the
  user ran (Test), for the provider card's state line. Nothing polls.

### 7.6 MCP servers, the sandbox, permissions, updates, diagnostics

**`mcp.list`** `{"project"?: ProjectId}` → `{"servers":[McpServer]}`: the servers
config.toml names and, with `project`, the project's (section 12). Cheap: no server starts.
`unknown_project` for a project that is not listed.

**`mcp.refresh`** `{"name":"files","project"?}` → `McpServer`: starts the server when
needed and lists its tools again (up to 60 s). `bad_params` for a server that is not
configured; `app.event` `mcp_changed` follows a change.

**`mcp.set_key`** `{"name":"tracker","project"?,"key":"…"}` → `{}`: the key goes to the
keychain (or `credentials.toml`), bound to the server's address or command as it is now;
never logged, echoed or written to config.toml. **`mcp.remove_key`** `{"name","project"?}` →
`{}`. Both drop the server's cached tool list. `io` when the key cannot be stored.

**`sandbox.status`** `{}` → `SandboxStatus` (section 12), from the last check; runs
nothing. **`sandbox.check`** `{}` → `SandboxStatus`, after running the probes again (up
to 60 s); `app.event` `sandbox` carries the new status to every window first.

**`permissions.allow_all_info`** `{"project":ProjectId}` →
`{"acked":false,"sandbox":true,"network":false,"ask_rules":["bash(git push*)"],"deny_rules":[]}`:
what the "Allow everything in <project>?" dialog says, every field always
written. `acked`: the user confirmed the mode in this project before (`<state>/acks.toml`),
so choosing it needs no dialog. `sandbox`: commands run inside the OS sandbox (on and
verified), the dialog's shield line; false gives the warning strip. `network`: the sandbox
lets commands use the network. `ask_rules` and `deny_rules`: the user's rules in force in
the project (config.toml's and, when it is trusted, its own), which still ask and still
block. Runs nothing; `unknown_project` for a project that is not listed.

**`permissions.ack_allow_all`** `{"project"}` → `{}`: the dialog's "Allow everything". The
confirmation is kept for the folder, and every session of the project, open ones
included, may now take `set_mode` `allow-all`; it chooses nothing itself, so the app sends
that `set_mode` next. Without it the engine answers `set_mode` `allow-all` with a `warn`
notice and no change. **`permissions.forget_acks`** `{}` → `{}`: Settings › Permissions ›
"Forget confirmations"; every project asks again, and a session in the mode stays in it.
`io` when `acks.toml` cannot be written (`permissions.jsonl`). **`permissions.acks`** `{}` → `{"count":2}`: how many
projects have their confirmation, so "Forget confirmations" can say it and is disabled at 0.

**`app.check_updates`** `{}` → `{"current":"0.1.0","latest"?:"0.2.1","url"?:"https://…","install"?:{…}}`:
one request to LOW's releases page, only when asked (About's "Check for updates"); nothing
asks on its own. `latest` and `url` are left out while LOW has no releases address
(`Hello.has_releases` says whether it has one); `io` when the request fails
(`updates.jsonl`). `install` says whether LOW can update this installation itself; it is
left out when nothing newer was found, and by older hosts (then the app only links to the
release page):

```json
{"how":"own","kind":"mac_app"}
{"how":"own","kind":"deb","asks_password":true}
{"how":"other","kind":"homebrew","why":"Homebrew installed LOW, so Homebrew updates it.","command":"brew upgrade low"}
```

| `install` field | | |
|---|---|---|
| `how` | `own`, `other` | `own`: an `update` job (section 11) downloads the update and gets it ready, and LOW puts it in place when it quits. `other`: something else updates this installation. |
| `kind` | `mac_app`, `archive`, `windows_installer`, `app_image`, `deb`, `homebrew`, `cargo`, `source`, `system`, … | How LOW was installed: LOW.app on macOS; `low` unpacked from a release's archive (install.sh, or a `.tar.gz` or `.zip` by hand); the Windows installer's folder; a Linux AppImage; a Debian package; Homebrew; `cargo install`; built from a checkout; another system package manager's files. `own` comes with the first five; a client reads an unknown kind as unknown. |
| `asks_password` | bool? | `own`: the system asks for an administrator's password on the way. Left out when false. |
| `why` | string | `other`: what updates it instead, in a sentence for people. |
| `command` | string? | `other`: what to run, when there is one (`brew upgrade low`), for a Copy button. |

**`app.update_restart`** `{}` → `{}`: "Restart now", once an `update` job is `done`. The
client quits next, without asking again; once the app has quit, the host puts the update
in place and starts LOW again. Quitting without it still installs, without a relaunch.
`bad_params` "no update is ready" while no `update` job has finished (`updates.jsonl`).
After the restart, `Hello.update` says how it went.

**`app.diagnostics`** `{}` → `{"text":"low 0.1.0\n\nSystem\n…"}`: what `low doctor` prints,
for Settings › Advanced's "Copy diagnostics": the version, the system, the paths,
llama.cpp and the local models, the providers and the sign-ins. Keys are never in it. Only
when asked: it may run llama-server and ask each configured server for its models, so it
can take a while (timeout 90 s). The mock host (`--mock`) looks for no llama-server. An
older host answers `unsupported`, and the button stays disabled with its reason
(`updates.jsonl`).

### 7.7 Usage history

The tokens and cost of every model request, kept on this computer (`<state>/usage/`, one
line per request; docs/usage.md). Nothing here sends anything anywhere, except
`usage.update_prices`, and only when the user asks. Costs are USD estimates from list
prices; a provider's invoice is what is paid. Ranges are local dates, `YYYY-MM-DD`, both
ends included. `usage.jsonl` is the reference conversation, and
`crates/low-bridge/tests/usage.rs` replays it against the host.

Errors: a date that is not a day written `YYYY-MM-DD` (`2026-02-30` is not one), a range
that ends before it starts, a `before` cursor that `usage.records` did not give, and
`reprice` over more than 366 days are `bad_params`. A `usage.export` whose `path` cannot be
written is `io` ("cannot write /Volumes/gone/usage.json: No such file or directory").

**`usage.summary`** `UsageQuery` → `UsageSummary`: totals, rows and the chart's series.

```json
{"id":1,"method":"usage.summary","params":{"range":"week","group":"model"}}
{"id":1,"result":{"from":"2026-11-23","to":"2026-11-29","group":"model","series_unit":"day","imported":true,"prices":{"version":"2026-11-29","currency":"USD","as_of":"2026-11-29"},"total":{"requests":412,"retries":3,"usage":{…},"wall_ms":5220000,"cost_usd":2.445,"api_equiv_usd":0.548,"unpriced":12},"billing":[{"billing":"metered",…},{"billing":"plan",…},{"billing":"local",…}],"rows":[{"key":"anthropic/claude-opus-5-5","label":"claude-opus-5-5","provider":"anthropic","billing":"metered","requests":289,…}],"series":[{"key":"2026-11-23","requests":40,…}]}}
```

| `UsageQuery` field | | |
|---|---|---|
| `range` | `day`, `week`, `month`, `year`, `all`? | Rolls back from today: today, 7, 30 or 365 days, or everything. With neither `range` nor `from`: `week`. |
| `from`, `to` | date? | An explicit range; `to` left out is today. |
| `project` | string? | A project folder's path. |
| `provider` | string? | `ModelRef.provider`. |
| `model` | string? | `provider/model`. |
| `kind` | `UsageKind`? | |
| `session` | `SessionId`? | A root session: its sub-agents' requests are included. |
| `group` | `day`, `week` (ISO, `2026-W48`), `month` (`2026-11`), `project`, `model` (the default), `provider`, `kind`, `session` | What a row is. |
| `reprice` | bool, left out when false | Also price every record of the range with today's prices (`cost_now_usd`, `api_equiv_now_usd`, `unpriced_now`); at most 366 days. |
| `limit` | int? | At most this many rows, the largest first; `more_rows` says how many were left out. |
| `series_by` | `model`, `project`, `kind`? | Stack the chart: `series_groups` names the five largest groups of the range and the rest, and each point's `groups` splits its totals by them. Left out: not stacked. |
| `unit` | `hour`, `day`, `week`, `month`? | The size of a bar instead of the one the range picks: `hour` over at most 2 days, `day` over at most 731 (the calendar of "When you work"); a longer range is `bad_params`. |

`UsageSummary`: `from`, `to`, `group`, `series_unit` (`day` up to 92 days, `week` up to
two years, then `month`, unless `unit` asked; `hour` only when asked, keyed
`2026-11-29T09` in local time), `imported` (older sessions were read in, `usage_import`; until
then they are not counted), `prices` (`{version, currency, as_of?, updated?}`: "prices as
of <date>", `updated` when a fetched table is in use), `total` (`UsageTotals`), `billing`
(`[{billing, …UsageTotals}]`, one per class that has usage), `rows` (`[UsageRow]`),
`more_rows`?, `series` (`[{key, …UsageTotals}]`, every bucket of the range in order, empty
ones included; with `series_by` each also has `groups`, `[UsageTotals]` in the order of
`series_groups`), `skipped`? (ledger lines that did not parse), `series_groups`? (with
`series_by`: `[{key, label, …UsageTotals}]` over the range, the five largest first, by
cost with a plan at its API price, then by tokens, and `{"key":"other","label":"Other"}`
last when there are more) and `cache_misses`? (`[{reason, requests, tokens, cost_usd?}]`:
the requests that read less than 80 % of what they expected from the cache, by
`CacheMiss` reason, most tokens first; `tokens` were read again at the full price).

`UsageTotals`: `requests`, `retries`, `usage`, `wall_ms`; and, each left out when nobody
had it or it is 0: `cost_usd` (float: what the priced metered requests cost), `api_equiv_usd`
(float: ChatGPT plan requests at OpenAI's API price; never part of `cost_usd`), `unpriced`
(metered requests without a price), `approx` (requests counted in `approx` records),
`partial` (requests whose usage was not fully reported), with `reprice`
`cost_now_usd`, `api_equiv_now_usd` and `unpriced_now`, and the cache and speed figures:
`cache_expect` (the prompt tokens the records expected to read from the
cache), `saved_usd` (float: what reading from the cache saved against the full input
price, priced metered records only), `ttft_ms` (the mean time to the first token) and
`out_tps` (float: output tokens per second of writing, after the first token).

`UsageRow`: `key`, `label` (for people: a model id, a project's name, `Mon 23 Nov`,
`Sub-agent`, a session's title), `provider`? and `billing`? (`model` and `provider` rows),
`project`?, `project_id`?, `models`? (`[provider/model]`), `last_ms`? and `has_log`? (bool:
"Open session" works; `session` rows), then the `UsageTotals` fields.

**`usage.records`** `{session?, from?, to?, project?, provider?, model?, kind?, before?,
limit}` → `{records: [UsageRecord], more, next?, session?}`: records newest first, at most
`limit` (100 when 0, at most 1,000). `next`, given while `more`, is an opaque cursor for
`before`: the next page starts after this page's last record. With `session` (a root session: its sub-agents' records
are included), `session` is that session's `UsageRow`.

**`usage.export`** `{query: UsageQuery, what: "rows"|"records", format: "csv"|"json",
path}` → `{path, rows, bytes}` (up to 60 s): writes the query's rows or its records to
`path`, chosen in a save dialog. CSV columns, in order: `key, label, billing, requests,
retries, input, cache_read, cache_write, output, reasoning, wall_ms, cost_usd,
api_equiv_usd, unpriced, approx, partial`.

- Rows as CSV: one line per row of the summary. Money nobody had is an empty cell.
- Rows as JSON: the whole `UsageSummary`, as `usage.summary` answers the query (totals,
  billing classes, rows and series).
- Records as CSV: one line per record in the order they were recorded, with the same
  columns: `key` is the local time it ended (`2026-11-29 09:15:12`), `label` its
  `provider/model`.
- Records as JSON: an array of `UsageRecord`s as the ledger keeps them, in that order.

`rows` counts the rows, or the records. `io` when the file cannot be written.

**`usage.prices`** `{}` → `{version, currency, as_of?, updated?, prices: [PriceRow],
problems: [string], can_update}`: every price row in lookup order (the user's
`[[prices]]`, a fetched table, LOW's own), the reason each user row that is ignored is
ignored, and whether "Check for latest prices" can run. `PriceRow`: `provider` (a type,
or in config.toml a provider's own name), `model` (an exact id, or a prefix ending in
`*`), `origin` (`user`, `fetched`, `shipped`), `source`? (the price page), `rate` (`Rate`).

**`usage.update_prices`** `{}` → `{as_of, changed, added, removed}`: one GET of LOW's own
price table, only when the user clicks "Check for latest prices"; nothing else is sent
(`User-Agent: low`), 15 s, at most 256 KB. The answer must pass the shipped table's checks
(every row with `as_of` and `source`); it is saved and used from then on, while it is
newer than the shipped table. Past costs never change. Errors: `not_configured` (this
build has no prices address: the button is disabled with "Price updates are not set up in
this build."), `offline`, `invalid`.

The Usage screen asks again when it opens, on a change of range, filter or grouping, on
refresh, when a `usage_import` job ends, and when a session's status leaves `running`
while it is shown (at most every 5 s). There is no notification of its own.

### 7.8 Attached files

Any supported file can go with a message ([attachments.md](attachments.md)): an image, a PDF, text or code,
a Word document, a spreadsheet, slides. The app and the host are on one computer, so a file
crosses the pipe as a **path**, never as bytes: `attach.stage` copies it into the host's
store (`<state>/files/`, keyed by the SHA-256 of what is stored), reads it once, and answers
its `blob`; from then on the user's own file is never read again. A pasted image has no
path: the app writes it to `<cache>/paste/` and stages that path with `temp: true`, and the
host moves it into the store. `session.send` then names the files by `blob`
(`FileSend`). `attach.jsonl` is the reference conversation.

The host writes every word the apps show of a file (`facts`, `note`, `short`, an offer's
`label`, the total's `line`), from `low_view::attach`, so the two apps and the terminal
cannot drift. Sizes in those words are in units of 1,024.

**`attach.stage`** (120 s) `{files: [{token, path, name?, temp?}]}` →
`{files: [{token, file?, refused?}]}`. Not tied to a session. `token` is the client's own
number for a file, so `attach.progress` can be matched before a hash exists. One file's
refusal does not fail the others: each entry has either `file` (a `StagedFile`) or
`refused` (the sentence for the status line: "clip.mp4 is a video. LOW does not read audio
or video."; "notes.txt was not found."). The files are read at once (the reader child,
which a PDF, a picture or an Office file needs, runs at most two at a time), and the reply
comes when all are done, after their last `attach.progress`. A `temp` file is removed
whether it was staged or refused.

```json
{"id":1,"method":"attach.stage","params":{"files":[{"token":1,"path":"/Users/demo/Desktop/report.pdf"},{"token":2,"path":"/Users/demo/Library/Caches/low/paste/paste-20261130-101512.png","name":"Pasted image","temp":true},{"token":3,"path":"/Users/demo/Movies/clip.mp4"}]}}
{"method":"attach.progress","params":{"token":1,"phase":"reading","done":37,"total":120}}
{"id":1,"result":{"files":[{"token":1,"file":{"blob":"9f2c…","name":"report.pdf","media_type":"application/pdf","kind":"pdf","bytes":1843200,"facts":{"pages":120,"text_layer":true,"text_bytes":318800}}},{"token":2,"file":{…,"thumb":"/Users/demo/.local/state/low/files/forms/41/41aa…/thumb.jpg"}},{"token":3,"refused":"clip.mp4 is a video. LOW does not read audio or video."}]}}
```

**`attach.plan`** `{id?, model?, files: [FileSend]}` → `{plans: [FilePlan], total:
FileTotal}`: how each file would go to the session's model (`id`), or to `model`
(`provider/model`) before a session is open, and what the tray costs in all. It reads
nothing and is quick: the app calls it after staging, after a choice, and when the
session's model changes. A plan at `level` `warn` waits for a choice (Send waits with it);
`error` cannot go as it is. `offers` are the choice row's buttons: each with the `FileSend`
it would send, or none for `model` (open the model picker) and `remove`. Each file is
planned against the room the session has now, and `total` says whether they fit together.
By `model`, the host goes by the configuration and what LOW knows of the provider, with no
network and no server started; the room is the model's window where LOW knows it, else
128K. A `blob` the store no longer has plans at `error`, with only `remove` on offer;
`bad_params` when the params name neither `id` nor `model`.

**`session.send`** with `files` sends them before the text, in the tray's order. The
engine plans again, with authority: if a file can no longer go as planned (the model
changed in between), nothing is sent and a notice says why. A message with files never
steers a running turn.

**`attach.text`** `{blob, pages?, lines?}` → `{text, from, to, of}`: what the model was
given of those pages or lines (at most 64 KB, cut at a line's end, with `to` where it
stops), for a reference's popover (`#6.f1:p3`). Pages are a PDF's pages, a deck's slides
or a workbook's sheets; `bad_params` for a picture, which has no text.
**`attach.preview`** `{blob, name}` → `{path}`: a link to the stored copy under `name` in
`<cache>/preview/`, for Quick Look and "Open". **`attach.page`** `{blob, page, edge}` →
`{path}`: a PDF page drawn within `edge` px (64 to 16,384), made once and kept;
`unsupported` from a host built without the renderer, `bad_params` for a page the PDF does
not have. **`attach.again`** `{blob}` → `StagedFile` ("Attach again"), and the file's age
starts again so a sweep keeps it while it waits in the composer; `bad_params` ("The file is
no longer on this computer.") when the store no longer has it. **`attach.remove`** `{blob}` → `{}` ("Remove from LOW…"): the
store's copy and its forms go; the cards that show it get `state: "removed"` in the next
update, and the model reads `(removed)` in its place. **`attach.usage`** → `{files, bytes,
unused_files, unused_bytes}` and **`attach.sweep`** → `{removed, bytes}`: Settings ›
General › Attached files.

## 8. Notifications

**`attach.progress`** `{token, phase, done?, total?}`: `phase` is `reading` or
`converting`; `done` and `total` count pages. At most four a second a file, and none for a
file done within 300 ms.

**`app.event`** carries the engine's `AppEvent` (section 13):

```json
{"method":"app.event","params":{"type":"status","data":{"id":"20261127-0915-k3f9aq","status":"finished"}}}
```

It never carries job progress: the host sends that as `job.event`. Status changes of
sessions that are not attached are limited to 4 a second.

A `status` event may carry `detail`: a few words (at most 60 characters) about what the
session is doing, for the second line of its sidebar row, such as `Waiting for the model`,
`Reading 4.1K of 8.1K`, `Thinking`, `Writing`, `Running cargo test`, `Compacting the
conversation`, the pending request's title, the error's first line, or `2 files changed`
after a turn. It is sent whenever the status or its words change, so a `running` session
sends several `status` events per turn; a `/compact` is `running` until it ends, then `idle`.
It is optional; a session row (`sessions.list`) may carry the same `detail`.

A `status` event may also carry `agents`: how many sub-agents of the running turn are live
(working, waiting to retry, waiting for the user or queued), for the sidebar's marker.
Left out when 0; the words for them are in `detail` ("3 sub-agents working", from
`AgentCounts::working_words`) (`agents.jsonl`).

A `queue` event says who has a local model now and who waits for it:
`{"type":"queue","data":{"model":"granite-4.2-3b","holder":"…","waiting":["…"]}}`. One
local model answers one session's turn at a time; the others wait in line, with the status
`queued` (detail `Queued for granite-4.2-3b`) until their turn has it. `holder` and
`waiting` are left out when empty. It is sent whenever either changes (`queue.jsonl`).

**`host.external`** carries a request from another LOW process, which reached the host on
the app's socket (`<state>/app.sock`): `{"kind":"open","project"?,"session"?,
"owned_server"?}` (`low app PATH`, `low app --resume ID`, `/app` in the terminal
interface: open the folder, adding it as a project, and the saved session, and come to
the front; `owned_server` is a local model's server the sender started and hands over), or
`{"kind":"focus"}` (come to the front). A very broad folder (`Project.broad`) that is no
project yet is not added by the host: the app adds it (`projects.add`), asks, and removes
it again unless the answer is "Work here". It is never sent as an `app.event`
(`external.jsonl`).

A `server` event says a local model's llama-server changed state, whichever session or
request caused it: `{"type":"server","data":{"model":"granite-4.2-3b","state":LocalState}}`
(section 13). `loading` events are sent at most twice a second. A `models_changed` event
(no `data`) says the models to choose changed beyond config.toml (a ChatGPT plan's list
arrived, or went with its sign-in): ask `models.list` again.

An `mcp_changed` event (no `data`) says an MCP server's state or tool list changed: ask
`mcp.list` again. A `sandbox` event carries the OS sandbox's new status
(`{"type":"sandbox","data":SandboxStatus}`) when a check starts or ends.

A `config_problem` event says whether config.toml reads, after the host starts and after
each reload: `{"type":"config_problem","data":{"problem":ConfigProblem}}` while it does not
(LOW runs on defaults: the error app banner), and `{"type":"config_problem","data":{}}`
once it reads again (`problems.jsonl`). `hello` carries the problem in effect. When the
host starts with a config.toml that does not read, a `notice` event at level `error`
("… ; using the default settings") comes just before that first `config_problem` event,
for clients without the banner; an app that shows the banner need not also toast it.

**`session.update`**, **`term.frame`** and **`job.event`**: sections 9, 10 and 11.

## 9. The session view

The host runs the same session state as the terminal interface (`low-view`), parses
markdown, and sends what changed. The client keeps a window of cells and applies patches.

### 9.1 State and updates

`session.attach` returns a `SessionState`:

| Field | Type | |
|---|---|---|
| `id` | string | |
| `seq` | int | The last update folded into this state. |
| `title` | string? | |
| `cwd` | string | The project folder. |
| `total_cells` | int | Cells in the whole session; indices run from 0 to `total_cells - 1`. |
| `cells` | `[Cell]` | The last `window` cells, ascending by index. |
| `status` | `Status` | |
| `pending` | `[PendingView]` | Approvals and questions waiting, oldest first. |
| `todos` | `[Todo]` | The model's plan. |
| `changes` | `[ChangedFile]` | Files the session changed. |
| `pins` | `[Pin]` | Notes pinned with `/pin`: `{id, text}`, numbered from 1 in the order pinned. Left out when there are none. |
| `queued` | `[QueuedMessage]` | Messages sent while a turn runs, oldest first: `{id, text}`. `id` stays the same while the message waits; `session.op` `unqueue` takes it back. Left out when there are none. |
| `commands` | `[{name, args, about}]` | The user's own commands this session can run (`<config>/commands/*.md`, and the folder's `.low/commands/*.md` when it is trusted), shaped as `Hello.commands`, for help and `/` completion beside those. `session.send` runs them. Left out when there are none. |
| `agents` | `[AgentView]` | Every sub-agent of the session, in order (section 9.10). Left out when there are none. |
| `processes` | `[ProcessView]` | The session's background commands, running or ended, in the order they started (section 9.11). Left out when there are none. |

Then `session.update` notifications, each a `SessionUpdate`:

```json
{"method":"session.update","params":{"id":"20261127-0915-k3f9aq","seq":5,"cells":[{"op":"meta","index":3,"version":6,"streaming":false,"elapsed_ms":880},{"op":"put","cell":{…}}],"status":{…}}}
```

| Field | Type | |
|---|---|---|
| `id` | string | |
| `seq` | int | One more than the previous update of this attach. |
| `truncate` | int? | Drop every cell whose index is this or more (a rewind). |
| `cells` | `[CellPatch]` | Applied in order. |
| `status` | `Status`? | The whole status, when anything in it changed. |
| `pending` | `[PendingView]`? | The whole list, when it changed. |
| `todos` | `[Todo]`? | The whole list, when it changed. |
| `changes` | `[ChangedFile]`? | The whole list, when it changed. |
| `pins` | `[Pin]`? | The whole list, when it changed. |
| `queued` | `[QueuedMessage]`? | The whole list, when it changed; `[]` when the last one was taken. |
| `agents` | `[AgentView]`? | The sub-agents' nodes that changed, not the whole list: each replaces the node with the same `call`, or is added at the end (section 9.10). |
| `agent_steps` | `[{call, steps: [AgentStep]}]`? | Steps of the running turn's sub-agents that started or changed; each is put by its `id`. |
| `rewind_preview` | `RewindPreview`? | The answer to `Op` `rewind_preview`, once per answer (section 9.7). |
| `processes` | `[ProcessView]`? | The background commands that started or changed, not the whole list: each replaces the one with the same `id`, or is added at the end (section 9.11). |

Rules:

- The attach reply is written before the first update of that attach; updates continue
  from `state.seq + 1`. An update that arrives while the client waits for an attach reply
  is applied after it, if its `seq` is newer.
- Apply `truncate` first (it also drops the sub-agents whose `cell` is at or past it),
  then `cells` in order, then replace whichever of `status`, `pending`, `todos`, `changes`,
  `pins` and `queued` are present, then put `agents`, `agent_steps` and `processes`. A
  `truncate` never drops a background command: its node keeps coming (the engine stops
  those a rewind went past, `why` `rewind`), with `cell` left out once the cell is gone.
- An update with `seq` at or below the current one is stale: drop it. One that skips a
  number, or carries a patch the client does not know, means the client missed something:
  it attaches again.
- An update holds the net change since the previous one. Several events for one cell
  usually arrive as one patch, but clients must accept any sequence of patches.

### 9.2 Cells

| `Cell` field | Type | |
|---|---|---|
| `index` | int | Position in the session, from 0. Stable: only `truncate` removes cells. |
| `version` | int | Changes with every change to the cell; renderers cache by it. |
| `kind` | `user`, `assistant`, `thinking`, `note`, `tool`, `notice`, `report`, `divider` | `note`: a progress note the model wrote between tool calls, which titles the step of the calls after it (`[ui] reasoning = "notes"`). Clients that do not know a kind skip the cell. |
| `level` | `info`, `warn`, `error`? | Notice cells only. |
| `title` | string | Tool cells: e.g. `bash cargo test`. Report cells: e.g. `Context`. Otherwise `""`. |
| `text` | string | See below. |
| `text_len` | int | Length in bytes of the cell's full text on the host. |
| `blocks` | `[Block]` | Assistant cells: the parsed markdown. Otherwise `[]`. |
| `streaming` | bool | The cell is still growing. |
| `item` | int? | User cells: the transcript item, for `Op` `rewind`. |
| `summary` | `ToolSummary`? | Tool cells, once the call finished. A cell replayed from a session log has the summary the call had live, and the same `title`. From a log written before LOW kept summaries it has only `ok` and `title`: `detail` and `spilled` are left out and `tokens` and `elapsed_ms` are 0. |
| `elapsed_ms` | int? | How long the cell streamed ("thought for 4 s"), once it stopped; left out when not known. A cell replayed from a session log has the time the engine recorded (`reasoning_ms`). |
| `lines` | int? | Tool cells: how many lines the whole output has, for "212 lines · last 60 shown" when `text` holds only its tail. Sent only once the call has ended and only when `text` is a tail (the full output is longer than 4096 bytes): left out while the cell streams (the count changes with every line) and when `text` holds the whole output (the app counts its lines itself). |
| `label` | string? | Tool cells: what the call does in the model's words, 5 to 10 words (`bash`'s `description`): the row's words and the approval's question ("Run the parser tests?"), with `title` as the line under it. Left out when the call has none. It comes with the cell's `put` and does not change. |
| `attachments` | `[Attachment]`? | User cells: the files and lines the message's `@` mentions attached, in the order typed, for its file chips (`{"path":"src/lexer.rs","range":[40,52],"lines":13}`). Left out when there are none. |
| `handle` | string? | The cell's reference, `#6` or `#6.3`, always with its `#`; left out when it has none. |
| `images` | int? | User cells: how many images the message carried, for its image chips; left out when 0. |
| `steered` | bool? | User cells: the user steered the running turn with this message ("Send now"): it sits after the step's tool results, has no `handle`, and cannot be rewound to on its own. Left out when false. |
| `search` | `WebSearch`? | Tool cells: a web search the provider ran itself (Anthropic's `web_search` server tool, the ChatGPT plan's built-in `web_search`): `{"id":"srvtoolu_01","query":"rust 2027 edition","results":[{"url":"https://blog.rust-lang.org/…","title":"Announcing Rust 2027"}],"error":"search limit reached"}`. `results` is left out when the provider did not list them (the plan route lists none), `title` when a result has none, and `error` when the search worked (it may be `""`: it failed with no reason given). Additive: `action` (`"open_page"` or `"find_in_page"`, the plan's other web calls; left out for a search), `url` (the page opened or looked in) and `pattern` (the text looked for); `query` stays the page or the pattern for a client that reads only it. While the provider runs it the cell has `streaming: true` and no `summary` (see Web searches below). The cell's `title` is `web_search <query>` and its `text` one line per result (`<title> — <url>`), so a client that does not read `search` still shows a row. For display only: the answer's own blocks go back to the provider unchanged. Left out for other cells. |
| `files` | `[FileCard]`? | User cells: the files attached to the message, in order: the group above its bubble (`images` counts only old inline images). Each `{n, handle, blob, name, kind, facts, thumb?, width?, height?, state?}`: `handle` is `#6.f1`, `facts` the words with the form it was sent in ("PDF · 120 pages · as text"; the form of the request that sent it, which a later model change does not rewrite), `thumb` a 512 px JPEG for an image (and a PDF's first page with the renderer), `width` and `height` the stored picture's, `state` `missing` or `removed` once the store no longer has it; the cell is sent again when that changes. A message of files alone has a cell with `text` `""`. Left out when there are none. |
| `sources` | `[WebSource]`? | Assistant cells: the pages the answer cited (Anthropic's `citations`, OpenAI's `url_citation` annotations), once per URL in the order first cited, each `{"url", "title"?}`: the "Sources" row under the answer. Left out when there are none. |
| `process` | string? | Tool cells: the background command this `bash` call started (`b1`, section 9.11): its row says "Started in the background · b1" with Show output. Left out for other cells; a `put` brings it when the call moves to the background. |
| `call` | string? | Tool cells: the tool call's id (`toolu_07`): what `session.op`'s `background_call` names, so a running `bash` cell can offer Keep running in the background. Left out for other cells. |
| `outside_sandbox` | bool, left out when false | Tool cells: a `bash` call that ran outside the OS sandbox (the model asked to leave it and the user or Allow everything let it; a denied call is not marked). When the session's commands start inside the sandbox (`Status.sandbox`), its row says "outside the sandbox". A `put` brings it once the engine says so. |

What `text` holds:

| Kind | `text` |
|---|---|
| `user` | The message as typed. The model also reads the files its `@` mentions attached, after it; `attachments` lists them, and a notice cell after the message says what was attached. |
| `assistant` | `""`: the content is in `blocks`, the markdown source via `session.cell_text`. |
| `thinking` | The reasoning, growing by `append`. |
| `note` | The progress note, growing by `append`; `meta` stops it as for `thinking`. A note never folds into "Thought for N s": it is narration. |
| `tool` | The last 4096 bytes of output (see `append`); all of it via `session.cell_text`. |
| `notice` | The notice. |
| `report` | Preformatted text (aligned columns): show it in a monospaced font. |
| `divider` | A short label: `rewound`, `context compacted · epoch 2`, `context cleared`, `memory reloaded`. |

A cell whose `text_len` is larger than the length of its `text` was cut.

The cells of an attach (a resumed session, or one attached again) are rebuilt from its
transcript and look as they did live: a tool cell has the title and the summary it had. In a
session attached while an answer's calls run, the call that runs (or waits for its approval)
is a tool cell with `streaming`, and the answer's later calls get their cells when they
start.

**Web searches.** A search comes with the answer that made it, as a finished `tool` cell
just before the answer's text (`search` set, `summary.detail` "5 results" or why it failed),
so it joins the steps like any call: "Searched the web · rust 2027 edition · 5 results",
which opens to the results as links with their domain; a failed one reads "Web search failed
· search limit reached". The answer's text arrives in one cell even when the provider splits
it around searches and citations, and its `sources` come with its `put`. Both fields come
only with `put`.

A search shows live, as the provider runs it (engine `Event::HostedTool`, from Anthropic's
`server_tool_use` start and its streamed query, and from the plan's `web_search_call` item
and its `in_progress`, `searching` and `completed` events). Its cell comes as soon as the
provider starts the search: a `tool` cell with `search` (its `id` at least), `streaming:
true` and no `summary`, put just before the answer's text that streams now, else last.
Each time the provider says more (Anthropic's query as it is typed, at most every 50 ms;
the plan says its query only when the search is done) the same cell is `put` again at the
same `index`. The client draws it in the present tense with the working indicator:
"Searching the web · rust 2027 edition…" ("Searching the web…" until the query comes),
"Opening docs.rs…", "Finding "fn main" on docs.rs…". Once done it is put once more,
finished (`streaming: false`, the `summary`, the `results`), exactly as the committed answer
will give it, so it reads "Searched the web · rust 2027 edition · 5 results", "Opened
docs.rs", "Looked for "fn main" on docs.rs" and the answer's commit changes nothing. Several
searches come one after another as each starts. A live search no answer keeps (the turn was
stopped) is removed (`truncate` and puts of the cells after it). Nothing in it is sent back
to the provider: the answer's own blocks are.

**Handles and images.** `handle` is the cell's reference: `#6` on turn 6's
user cell and its answer, `#6.3` on its third tool call (`tests/fixtures/ui/refs.json` has
the grammar). A cell's `handle` and a ref's `handle` in `complete.refs` always have their
`#`. In prose (an answer's blocks) only the `#n.m` form becomes a reference span: `#6.3`,
or `#6.3:120-140` with lines, its `href` `low:#6.3:120-140`. A bare `#6` stays plain text,
as an issue or a list number would. The model reads a result's handle on the result's first line (`[#6.3]`);
the cell's `text` never shows that line. A user cell's `images` counts the images the
message carried. A message the user steered with shows as a user cell after the step's
tool results, with `steered`; it has no handle of its own.

### 9.3 Patches

Every patch names a cell by `index` and carries its new `version`. A patch for a cell the
client does not hold (older than its window) is ignored.

| `op` | Fields | Effect |
|---|---|---|
| `put` | `cell` | A new cell (its index is the next one) or a replacement of an existing one. |
| `append` | `index, version, text` | Append to `text`; `text_len` grows by the length of `text`. In tool cells, then drop bytes from the front until `text` is at most 4096 bytes, then up to the next UTF-8 character boundary. |
| `blocks` | `index, version, from, blocks, text_len, streaming` | Keep `blocks[0..from]` and replace the rest with `blocks`. Streaming markdown is re-parsed only from the last block boundary outside a code fence, so this is usually the last block or two. |
| `meta` | `index, version, streaming, summary?, elapsed_ms?, lines?` | Set `streaming`; set `summary`, `elapsed_ms` and `lines` when present, keep them when left out. |

A typical turn: `put` of the user cell; `put` of a thinking cell, `append`s, `meta` with
`streaming: false` and `elapsed_ms`; `put` of an assistant cell and `blocks` patches; for
each tool call `put` (streaming, in the same update as its approval when it needs one),
`append`s of output (a command's as it runs, another tool's result when the call ends),
`meta` with its `summary`.

A compaction (`/compact`, or before a message when the context is nearly full): `put` of a
notice (`Compacting 58000 tokens (summary first, then ~40s to re-read the result).`), with
`busy` true and the phase going through `reading`, `thinking` and `writing` as the model
writes the summary. The summary is for the model: no cell shows it. Then `put`s of a divider
(`context compacted · epoch 2`) and a notice (`Compacted 58000 → 2100 tokens.`), and after
`/compact` the session is idle again; one before a message goes on with that message's turn.

### 9.4 Markdown

A `Block` names its kind in `kind`, with that kind's fields beside it:

| `kind` | Fields | |
|---|---|---|
| `p` | | Paragraph. |
| `h` | `level` (1 to 6) | Heading. |
| `code` | `lang` (`""` when the fence names none) | Code. Its spans are the code, lines separated by `\n`, no trailing newline. Without highlighting there is one span. |
| `item` | `depth` (0 at the top), `marker` (`•` or `3.`) | List item; a task list item starts with `[ ] ` or `[x] `. |
| `quote` | | Quoted paragraph. |
| `rule` | | Horizontal rule; `spans` is `[]`. |
| `row` | `header` (bool), `cells` (`[[Span]]`, one list per column) | Table row; `spans` is `[]`. |

and `spans`, a list of `Span`:

```json
{"t":"the parsekit docs","s":8,"href":"https://docs.rs/parsekit"}
```

| `Span` field | | |
|---|---|---|
| `t` | string | The text. |
| `s` | int, left out when 0 | Style bits: 1 bold, 2 italic, 4 code, 8 link, 16 strikethrough, 32 reference (a `path:line` or `#6.3` in prose, drawn as a chip; `href` is `low:#6.3` or `low:file:src/x.rs:40`). |
| `c` | string? | Syntax class in highlighted code: `keyword`, `string`, `comment`, `number`, `type`, `func`, `punct`. The app maps classes to theme colours. |
| `href` | string? | Link target: a URL as written (`https:`, `mailto:`, …), or, for a link to a local file (a relative or absolute path, `~/…`, a `file:` URL of this machine), the file's reference `low:file:<path>[:<line>[-<end>]]`. The path is decoded from the link once and percent-encoded as UTF-8, every byte but ASCII letters, digits, `-`, `.`, `_`, `~` and `/` as `%XX` (so a `:` in it is `%3A`); the line comes from `#L12`, `#L12-L20`, `:12` or `:12-20` in the link. A relative path is in the session's folder. |

The host classes code blocks of up to 400 lines in a known language (`low_view::highlight`);
the app colours a block only once it is complete and not in low-memory mode. Every such
block is classed, an open fence in a streaming reply too, so a block does not change shape
when it closes. A block in a language the highlighter does not know, or past 400 lines, is
one span without `c`. A span of plain text between classed ones has no `c` either.

### 9.5 Status

Sent whole whenever any part changes.

| `Status` field | Type | |
|---|---|---|
| `busy` | bool | A turn is running; a message sent now waits for it. |
| `phase` | `idle`, `reading`, `thinking`, `writing`, `tool`, `waiting` | `waiting`: for an approval or an answer. |
| `phase_label` | string? | `tool`: the tool's title. |
| `phase_since_ms` | int | Unix ms when the phase began. The app counts elapsed time itself; the host sends nothing per second. |
| `reading` | `ReadProgressInfo`? | A local model reading the prompt. |
| `mode` | `PermissionMode` | |
| `model` | string | `provider/model`. |
| `reasoning` | `ReasoningLevel`? | Left out: the provider's default. |
| `reasoning_control` | `{adjustable, levels}`? | What the effort picker offers: `adjustable` false hides it; `levels` are the `ReasoningLevel`s the model accepts, lowest first. Left out when unknown: offer every level. |
| `meter` | `ContextMeter` | The context window, by category. |
| `stats` | `SessionStats` | Totals for the session. |
| `last_turn` | `TurnStats`? | The last finished turn. |
| `server` | `ServerStatus`? | The local server behind the session. |
| `loading` | `{model, needed_mb?, budget_mb?}`? | The session's local model is loading (`model` is its local id): "Loading granite-4.2-3b · needs 2.9 of 4.4 GB" once the server has projected what it needs (`needed_mb`) of the memory a local model may use (`budget_mb`). Left out once it is ready, failed or stopped. |
| `compacting` | bool, left out when false | The model sums up the conversation for a new epoch: the status line says "Compacting" whatever `phase` the summary is in. |
| `problem` | `SessionProblem`? | What keeps the session from going on as it is: its banner or error block, with the facts its words need (section 13). Left out when there is none; a status without it clears the banner (`problems.jsonl`). |
| `auto_allowed` | bool? | Whether this session offers `auto` mode: the OS sandbox is on and verified, or the host runs with `--dangerously-auto`. Mode pickers read it first, then `Hello.auto_allowed`. A change of `[sandbox]` applies to sessions opened afterwards. |
| `modes` | `[PermissionMode]`, left out when empty | The modes this session offers, in ladder order: `plan`, `ask`, `accept-edits`, `auto` (only when `auto_allowed`), `allow-all`. Mode pickers list exactly these (Allow everything last, under a separator, and not in the Shift+Tab cycle). Left out by an older host: offer the first three, and `auto` by `auto_allowed`. |
| `billing` | `metered`, `plan`, `local`? | Who pays for the session's model: per token, a ChatGPT plan, or nobody (a model on this computer, a local server, the mock). The status line and the inspector word the cost by it. Left out by an older host: show the cost as before. Changes with the model. |
| `price` | `Rate`? | The price the session's requests are costed at, when one applies (`metered` with a price): the inspector's "Price" row. |
| `profile` | string? | The session's profile when it is one of the user's own; left out for the built-in (`low`, and the earlier `code`, `general` and `research`) and by an engine that does not say. |
| `vision` | bool? | The model reads images; left out when not known (offer none). |
| `pdf` | bool? | The model reads a PDF itself; left out when not known. |
| `inputs` | `InputLimits`? | What the model takes of attached files (section 13), so the app can say what a file will cost before it asks `attach.plan`; left out by a host that does not say. |
| `agents_off` | string? | Why the session's model is not offered sub-agents, for the Agents tab's empty state: `model` (a model on this computer, with `[agents] local` off) or `off` (`[agents] enabled` is off). Left out when it is offered, or not known. |
| `processes` | int, left out when 0 | The session's background commands that run now, for the status line ("1 background command running") (section 9.11). |
| `sandbox` | `SessionSandbox`? | How this session runs its shell commands (`bash`, `!`, background commands): the sandbox it was opened with, which a later change of `[sandbox]` does not alter, and its check's answer, which may come after it opened. For the chip beside the mode, the Allow everything dialog and the command rows; never what Settings has now (that is `SandboxStatus`, section 12). Left out when the host does not run the session. See below. |

The leaf types are the engine's (section 13).

**`SessionSandbox`** (`Status.sandbox`):

```json
{"state":"verified","kind":"seatbelt","net":"allowlist"}
```

| Field | Type | |
|---|---|---|
| `state` | `off`, `checking`, `verified`, `failed`, `unavailable` | `verified`: commands run inside the sandbox. `checking`: they will once the check passes; the first command waits for it. `failed`: commands are refused. `off` (`[sandbox]` was off when the session opened) and `unavailable` (no mechanism on this computer): they run unsandboxed. |
| `kind` | `seatbelt`, `bwrap`, `landlock`, `none` | The mechanism, when there is one (`SandboxStatus.kind`, section 12). |
| `net` | `off`, `on`, `allowlist` | What sandboxed commands may do on the network; `off` when commands are not sandboxed. |
| `reason` | string? | Why commands do not run inside it, in a sentence: the failing probe, or why there is no mechanism. Left out when there is none. |
| `always_ask_to_leave` | bool, left out when false | `[sandbox] always_ask_to_leave` as the session has it: a command that leaves the sandbox asks, in Allow everything too. |

The host reads it each time it sends the status, so a check that ends after the session
opened shows in the next status sent. A host that does not run the session leaves
`sandbox` out.

Two values changed meaning with the usage history, without a change of shape: a live
session's `stats.requests` no longer counts each turn request twice (it now equals what a
resumed session shows), and `stats.usage` and a turn's `usage` include the summary request
of a compaction. A `/compact` outside a turn updates `stats` at once. The engine tells each
request that joins a turn as it ends (its `Event::Usage`, with the request's cost or that it
had no price): a compaction's summary request and a request cut off partway (`partial`)
included, so a turn's figures grow request by request, and a parent's turn holds exactly
the requests its sub-agents recorded.

`profile` names the session's profile and `vision` says whether its model reads images
(left out when not known: offer none). `loading` carries `stage`, `progress` and `eta_ms`
as the `server` event does (section 7.5a).

### 9.6 Pending approvals and questions

`pending` lists what waits for the user, oldest first. Each entry names its kind in `type`:

```json
{"type":"approval","id":1,"title":"edit src/parse.rs","kind":"edit","preview_kind":"diff","preview":[{"k":"hunk","t":"@@ -41,7 +41,5 @@"},{"k":"del","t":"        return Err(Error::LeadingZero);","o":44},…],"risk":[],"suggested_rule":"edit(src/**)","scopes":["once","rule","tool","project"],"rules":["edit(src/**)"]}
{"type":"ask","id":2,"question":"Run the whole test suite, or only the parser tests?","options":["All tests","Only parser tests"]}
```

| `approval` field | | |
|---|---|---|
| `id` | int | Answer with `Op` `approval` and this `request`. |
| `title` | string | e.g. `edit src/lib.rs`, `bash cargo test`. |
| `label` | string? | What the call does in the model's words (`bash`'s `description`, "Run the parser tests"), as on its tool cell. The card asks "Run the parser tests?" instead of "Allow this command?", the command under it. Left out when the call has none. |
| `kind` | `ToolKind` | `read_only`, `edit`, `execute`, `network`, `meta`, `mcp`. |
| `preview_kind` | `diff`, `command`, `text` | |
| `preview` | `[DiffLine]` | A diff for edits; the command or text as `ctx` lines otherwise. |
| `risk` | `[string]` | Why this call is risky, e.g. `force-pushes git history`. |
| `suggested_rule` | string? | The rule "always" would add, e.g. `bash(cargo test*)` or `mcp(tracker:create_issue)`: the first of `rules`, for older clients. Left out for a risky call. |
| `scopes` | `[ApprovalScope]`, left out when empty | The choices the card offers, in its order: `once` (`allow_once`), `rule` (`allow_session`: the `rules` for this session), `tool` (`allow_tool`: every call of the tool this session), `project` (`allow_project`: the `rules`, saved to `.low/settings.toml`). A risky call offers `once` only; a call without a rule offers no `rule` or `project`. Left out by an older host, and for plan approvals: once, session and project as before. |
| `rules` | `[string]`, left out when empty | The rules `rule` and `project` grant, one per part of a compound command. |
| `why` | string? | Why the choices are few, for the line under the card's header: "Asked every time: runs as administrator", "Your rule `bash(git push*)` asks every time" (only `once`), or "For this session at most: runs outside the sandbox" (`once` and `rule`). |
| `agent` | string? | A sub-agent asks (the `task` tool): its task's description, shown as "From the sub-agent: …" above the title. Left out for the session's own calls. |
| `call` | string? | A sub-agent asks: the parent's `task` call of that sub-agent, so the client marks that row (and that node) as waiting without matching names. Left out for the session's own calls (section 9.10). |

An `ask` has `id` (answer with `Op` `ask_answer`), `question` and `options` (suggested
answers; the user may type another). A question is the model's `ask` tool call, so like
any call that waits for an approval it already has its tool cell, `streaming`.

The answers, as `session.op`:

| Button | `op` |
|---|---|
| Allow once | `{"type":"approval","data":{"request":1,"decision":{"type":"allow_once"}}}` |
| Always, for this session | `{"type":"approval","data":{"request":3,"decision":{"type":"allow_session"}}}` |
| Always, for this project | `{"type":"approval","data":{"request":3,"decision":{"type":"allow_project"}}}` |
| Every call of the tool, this session (`scopes` has `tool`) | `{"type":"approval","data":{"request":3,"decision":{"type":"allow_tool"}}}` |
| Deny | `{"type":"approval","data":{"request":4,"decision":{"type":"deny","data":{}}}}` |
| Deny with feedback | `{"type":"approval","data":{"request":4,"decision":{"type":"deny","data":{"feedback":"Don't commit; I'll review the change first."}}}}` |
| Stop | `{"type":"interrupt"}` |
| Answer | `{"type":"ask_answer","data":{"request":2,"answer":"All tests"}}` |

The answer leaves `pending` in the next update. An allowed call runs from then on: the same
update has the phase `tool`, with the call's title as `phase_label`, and the session's
`status` event goes back to `running` with the call's words (`Running cargo test`), before
the call prints anything. A denied call finishes next, its summary saying `denied`.

### 9.7 Changes and diffs

`changes` lists the files the session changed and has not reverted, in the order it first
changed them, measured from each file's content before the session first changed it:

```json
{"path":"benches/many0.rs","created":true,"added":23,"removed":0,"edits":1,"hunks":1}
```

`created`: the file did not exist before, so reverting it deletes it. `edits`: tool calls
that changed it. These fields are left out at their defaults, and by older hosts:

| Field | Type | Meaning |
|---|---|---|
| `hunks` | int? | The `@@` hunks of the file's diff (`session.op` `file_diff`) from before its first change to now; 0 for a binary file. The Review tab's totals ("2 of 6 kept") come from it, not from the diffs it has loaded. Absent: the app counts the hunks of the diffs it has. |
| `deleted` | bool | The file existed before and is gone now, so reverting it restores it ("Restore this file…"). |
| `binary` | bool | The file is binary before or now (a NUL byte in its first 8000): its diff is one "Binary files … differ" line. |
| `commands` | int | How many `bash` commands changed it, of `edits`, as the command checkpoints found (plan-windows-shell 2.4): Review's "by a command", "2 edits · 1 command". A command's change is a row like an edit's: diff, keep and revert work on it. |
| `unkept` | int? | A command changed it and its content then was too large to keep: its size in bytes. It cannot be reverted ("Changed by a command; too large to keep (14 MB), so it cannot be reverted."). |

The engine's `FileChanged` event carries the same three, so a tool's change keeps them current. Renames are not detected yet; a renamed file is a deleted one and a created one. The attach reply has the list as the engine counts it then; after that the
whole list comes again whenever it changes. A tool's change replaces the file's row (or adds
one at the end), a revert removes it, and a rewind that puts files back replaces the list.
The counts are those of the file's last change: a file edited outside the session is
counted again at the next attach.

**Reverting** is the engine's own `Op`, through `session.op`:
`{"type":"revert_file","data":{"path":"src/parse.rs"}}` → `{}`. The file goes back to its
content before the session first changed it (a file the session created is deleted), the
model is told, the row leaves `changes`, and a notice cell says `reverted src/parse.rs to
its state before this session`. During a turn the revert waits for the turn to end. A file
with nothing to revert gets a notice cell instead (`src/parse.rs has no changes from this
session to revert`).

**Reverting some hunks** (the Review tab's Revert):
`{"type":"revert_hunks","data":{"path":"src/lexer.rs","rev":"5f1c2a9e07b3d468","hunks":[1]}}`
→ `{}`. `hunks` are positions among the `hunk` lines of the `session.diff` answer whose
`rev` is given, from 0. The engine applies the inverse of those hunks, records it as a
change (a rewind undoes it), tells the model ("The user reverted lines 60–62 of
src/lexer.rs"), and the file's row comes again in `changes` with its new counts (or leaves
it when nothing changed is left); a notice cell says `reverted lines 60–62 of
src/lexer.rs`. If the file is no longer at `rev`, nothing is reverted: a warning notice
(`src/lexer.rs changed since its diff was made; nothing was reverted`) and the whole
`changes` list again, so the client asks for the fresh diff. During a turn it waits for the
turn to end, as `revert_file` does.

**Editing the plan** (the Plan tab): `{"type":"edit_todos","data":{"todos":[…]}}` → `{}`,
the whole list as it is to be. Items keep their `id`; a new item has none (0) and is given
the next number. The engine replaces its list, `todos` comes in the next update, and the
model gets a reminder ("The user edited the todo list: …"). During a turn it applies at
the next step boundary.

`session.diff` returns `{path, lines, rev?}`: the change as `DiffLine`s, and `rev`, the
content they were made from (the first 16 hex digits of the file's sha256 now, `absent`
when there is no file; left out by older hosts), which `revert_hunks` names.

| `DiffLine` field | | |
|---|---|---|
| `k` | `ctx`, `add`, `del`, `hunk`, `meta` | `hunk`: the whole `@@ … @@` header. `meta`: file headers and notes such as `\ No newline at end of file`. |
| `t` | string | The line without its `+`, `-` or space prefix. |
| `o` | int? | Line number in the old file (`ctx`, `del`). |
| `n` | int? | Line number in the new file (`ctx`, `add`). |
| `c` | `[[len, class or null]]`? | Syntax classes over the line's UTF-8 bytes (section 9.7, "Syntax classes on diff lines"). |

The lines are a unified diff with three lines of context, as git writes one: first the
`meta` lines `--- a/src/parse.rs` and `+++ b/src/parse.rs`, with `/dev/null` for a side
where the file does not exist (a file the session created, or one deleted since), then the
hunks. A binary file (a NUL byte in its first 8000 bytes) is one `meta` line, `Binary files
a/img.png and b/img.png differ`. A file whose content is back to what it was has no lines.

The rewind dialog asks which files a rewind would put back with `session.op`
`{"type":"rewind_preview","data":{"to":3}}` → `{}`; the answer comes in the next
`session.update` as `"rewind_preview":{"to":3,"files":[ChangedFile],"notes":["…"]}`. `to`
is a user cell's `item`. `files` are what a rewind with `files: true` would put back,
counted from each file's content at that message to now; `created: true`: the rewind
deletes the file. `files` is `[]` when nothing would change, also when `to` is not a
message to rewind to. `notes` (left out when there are none) are the dialog's sentences on
what else the rewind does or cannot do: "Also undoes what 2 commands changed (5 files).",
"Stops 1 background command started after this message.", "Cannot be put back: data.bin
(too large to keep, 14 MB).", "A command in this range made a commit or changed the
branch. Rewind puts the files back but does not change git history." Each answer is sent
once, even when it equals the last; it is not part of `SessionState`. Works during a turn
(`review.jsonl`).

**Syntax classes on diff lines.** A `ctx`, `add` or `del` line may carry `c`, a
run list over the UTF-8 bytes of `t`: `[[4,null],[3,"keyword"],[1,null],[2,"keyword"],…]`,
the lengths summing to the line's length in bytes, the class `null` for plain text. It
covers the whole line. `c` is left out on `hunk` and `meta` lines, for a language the host
does not know, and in the host's low-memory mode (`[app] low_memory`, by default on with
8 GB or less); the apps then colour the line as before. This is
the one place outside the engine's types where the protocol writes `null`.

### 9.8 Windows and paging

The client attaches with a window (200 cells; 100 in low-memory mode) and holds a
contiguous run of cells ending at the newest. It fetches earlier cells by itself, with
`session.cells` and `before` set to the first index held, while the reader is still some
way from the first cell held (150 cells; 75 in low-memory mode): pages of 200 (100), and of
500 while the reader waits at the top. There is no "Show earlier" control. The client may
drop cells from the front of its run at any time, for instance when a session is left at
its end: the host is not told, the patches of cells no longer held are ignored, and fetching
them again makes them held. A `truncate` below the first index held empties the client's
cells; the next cells arrive as `put`s. A session the client keeps but does not show is
parked (`session.visible`), not detached, so the cells it holds and the place read survive.

### 9.9 How often the host sends

- One view task per attached session folds engine events in and sends at most one update
  every 33 ms while something changes, and one every 250 ms when only reading progress
  changed. With no events there is no timer and no update.
- The host reserves a slot in its writer before it builds an update, so a slow client gets
  the latest state once rather than a backlog.
- Sessions that are not attached cost the client nothing: only their status, as
  `app.event`, at most 4 changes a second.
- A parked session (`session.visible {visible:false}`) is sent no update, as every session
  is while the window is hidden; shown again, it gets one update with the net change.
- Nothing is sent per second; the app counts elapsed time from `phase_since_ms`.

### 9.10 Sub-agents

A turn may run several sub-agents at once: adjacent `task` calls of one answer form a
batch (docs/agents.md; the plan for parallel sub-agents). Each sub-agent is a node keyed by
the parent's `task` call id, which exists before it starts (queued), is unique in the
session, is what its approvals carry as `call`, and is its transcript row.

`AgentView` is the engine's `AgentNode`, flat, plus `cell`:

```json
{"call":"toolu_02","cell":2,"turn":6,"title":"Check the lexer tests","status":"waiting","phase":"tool","step":"bash cargo test lexer","steps":2,"actions":3,"tokens_in":12400,"tokens_out":310,"cost_usd":0.0061,"started_ms":1796217125000,"session":"20261202-1412-k3f9aq","log":"/Users/demo/.local/state/low/sessions/…/agents/20261202-1412-k3f9aq.jsonl","pending":[7],"max_steps":25,"max_tokens":300000}
```

| Field | Type | |
|---|---|---|
| `call` | string | The parent's `task` call. |
| `cell` | int? | Its `task` cell: "Show in chat" goes there. Left out when the host has no cell for it. |
| `parent` | string? | The call of the sub-agent that started this one; left out at depth 1 (always, now). |
| `turn` | int | The parent's turn. |
| `title` | string | The task's description, at most 60 characters. |
| `status` | `queued`, `running`, `waiting`, `done`, `failed`, `stopped` | `waiting`: at least one of its requests waits for the user. |
| `phase` | `model`, `thinking`, `writing`, `tool`, `retry`, `turn`, `compacting`? | While running; `turn`: its command waits for another sub-agent's. |
| `step` | string? | Its newest tool call's title. |
| `steps`, `actions` | int | Model steps and tool calls so far. |
| `tokens_in`, `tokens_out` | int | |
| `cost_usd` | number? | Of its requests that had a price. |
| `unpriced` | bool, left out when false | A request had no price. |
| `started_ms`, `ended_ms` | int? | Unix ms; `started_ms` is left out while queued. Clients count time from it, once a second, only while the turn runs: nothing counts time on the wire. |
| `waited_ms` | int, left out when 0 | Spent waiting for the user. |
| `retry_at_ms` | int? | Phase `retry`: when its request goes again. |
| `limit` | `AgentLimit`? | Why it stopped or did not start: `{"type":"steps","data":25}`, `time` (s), `tokens`, `turn_tokens`, `turn_time` (s), `turn_cost` (dollars), `{"type":"user"}`, `turn`, `usage_limit`, `too_many` (n). |
| `error` | string? | Failed: the error's first line. |
| `session`, `log` | string? | Its own session id and log, once started. |
| `pending` | `[int]`, left out when empty | Its requests that wait. |
| `max_steps`, `max_tokens` | int? | Its own limits when it started ("2 of 25"). |

`AgentStep` is one tool call of a sub-agent: `{id, title, label?, state, detail?, at_ms,
elapsed_ms?}`, `state` one of `running`, `waiting`, `done`, `failed`, `denied`, `stopped`.

How a client keeps them: `SessionState.agents` is the whole list; each update's `agents`
puts the nodes that changed and `agent_steps` the steps; a `truncate` drops the nodes whose
`cell` is at or past it. A finished sub-agent's steps are not kept in the parent's log:
`session.agent` reads them from its own (section 7.3). A sub-agent's whole transcript is a
view of its own, by its session id (`session.agent_attach`, section 7.3): the host attaches
to the child's engine while it runs, one more subscriber of the child as the parent is, and
reads the child's log once it ended; nothing is forwarded by the parent and nothing costs
anything while no such view is attached. Approvals from several sub-agents
queue in `pending` in the order asked, each with `agent` and `call`; an answer that allows
for the session also answers the other sub-agents' matching requests, which leave
`pending` in the same update. `session.op` `stop_agent` `{call}` stops one sub-agent; the
others and the turn go on. The engine's `held` event is not sent to clients: a node's
`phase` says it (`agents.jsonl`).

### 9.11 Background commands

`bash` with `background` starts a command that goes on after the call returns, until it
ends, the user or the model stops it, or the session closes (plan-windows-shell 2.3). Each
is a node keyed by its id, `b1`, `b2`, …, never reused in the session.

`ProcessView` is the engine's `ProcessNode`, flat, plus `cell`:

```json
{"id":"b1","call":"toolu_07","command":"npm run dev","label":"Start the dev server","state":"running","started_ms":1797250000000,"lines":42,"bytes":3120,"log":"/Users/demo/.local/state/low/sessions/…/spill/b1.txt","pid":48213,"sandboxed":true,"cell":1}
```

| Field | Type | |
|---|---|---|
| `id` | string | `b1`: what `bash_output`, `bash_kill`, `stop_process` and `session.process_output` take. |
| `call` | string | The `bash` call that started it. |
| `cell` | int? | That call's cell: "Show in chat" goes there. Left out when the host has no cell for it. |
| `command` | string | |
| `label` | string? | The call's label ("Start the dev server"); left out when it had none. |
| `state` | `running`, `exited`, `failed`, `stopped` | `exited`: exit code 0; `failed`: another code, or a signal; `stopped`: LOW stopped it. |
| `why` | `user`, `model`, `closed`, `rewind`, `crashed`? | Stopped: by the user's Stop, the model's `bash_kill`, the session closing (or LOW quitting or handing over), a rewind to before it started, or when the session opened after a crash of LOW. |
| `exit` | int? | Its exit code, once it ended with one. |
| `started_ms`, `ended_ms` | int, int? | Unix ms. Clients count a running one's time from `started_ms` themselves, once a second, only while it is on screen. |
| `lines`, `bytes` | int | What it printed so far. |
| `log` | string? | The file that holds all it printed (up to 32 MB): Open log. |
| `pid` | int? | The shell's process id, while it runs. |
| `sandboxed` | bool, left out when false | It runs in the OS sandbox. |

How a client keeps them: `SessionState.processes` is the whole list; each update's
`processes` puts the ones that changed; `status.processes` counts those that run; the
`bash` cell that started one names it (`Cell.process`). A quiet command sends nothing; a
busy one its counters at most once a second, and never its output: Show output asks
`session.process_output`. `session.op` `{"type":"stop_process","data":{"id":"b1"}}` stops
one and everything it started (answered at once, also while a turn runs; its node comes
back `stopped` with `why` `user`), and `{"type":"background_call","data":{"call":"toolu_09"}}`
moves a running foreground `bash` call to the background ("Keep running in the
background"): the call returns with `[moved to the background as b2 by the user]` and the
process joins the list. Nothing happens for a command that does not run or a call that is
not running. A rewind stops the commands started after its message before it puts files
back; closing the session stops them all (`processes.jsonl`).

## 10. The terminal view

The host draws the terminal interface (`TuiSession`, the same code as `low` in a terminal,
with the theme and preferences in effect) for a session into an off-screen grid and sends
the rows that changed since the last frame. It draws when the session, the grid's size or
the input changed, at most 25 times a second; while a turn runs, the spinner moves at most
8 times a second (4 while a local model reads). With nothing happening it sends nothing. A
slow client gets the latest picture once rather than a backlog, and a hidden window
(`ui.visible`) gets no frames until it shows again, then one.

```json
{"method":"term.frame","params":{"id":"20261127-0915-k3f9aq","seq":5,"cols":80,"rows":24,"cursor":[5,21],"full":false,"lines":[{"y":21,"runs":[{"x":0,"t":"│","fg":"#8f9dff"},{"x":2,"t":"> h"},{"x":5,"t":"漢"},{"x":7,"t":"字"},{"x":79,"t":"│","fg":"#8f9dff"}]}]}}
```

| `TermFrame` field | | |
|---|---|---|
| `id` | string | |
| `seq` | int | One more than the previous frame of this view (`term.open`'s frame is 1). |
| `cols`, `rows` | int | The grid's size in cells. |
| `cursor` | `[x, y]`? | The cursor's cell, from the top left; left out when hidden. |
| `full` | bool | Clear the grid first; rows not listed are blank. `term.open` and the frame after a resize are full. |
| `lines` | `[{y, runs}]` | Changed rows. In a row, runs go left to right without overlapping; columns no run covers are blank. |

A run (`TermRun`) is cells with one style:

| Field | | |
|---|---|---|
| `x` | int | Its first column. |
| `t` | string | Its text. Every grapheme takes one column, except that a two-column grapheme (`漢`) is always a run of its own, so columns cannot drift; so is a grapheme of more than one character (`e` and a combining accent). Blank cells that paint nothing (no background, underline or reverse) are left out, or kept inside a run between its words. |
| `fg`, `bg` | `#rrggbb`? | Left out: the theme's text and background colours (of the theme in effect when the view opened). The host resolves named and indexed colours. |
| `a` | int, left out when 0 | Attribute bits: 1 bold, 2 dim, 4 italic, 8 underline, 16 reverse (and 32, proposed in section 16). |

Input (`term.input`):

| Member | |
|---|---|
| `key` | `{code, ch?, n?, mods}`. `code`: `char`, `enter`, `tab`, `back_tab`, `backspace`, `esc`, `up`, `down`, `left`, `right`, `home`, `end`, `page_up`, `page_down`, `delete`, `insert`, `f`. `ch`: for `char`, exactly one Unicode scalar, not a control character; with `ctrl` a letter counts in lower case, as terminals send it. `n`: for `f`, 1 to 35. `mods`: any of `shift`, `ctrl`, `alt` (Cmd chords belong to the app and are not sent). Shift+Tab is `back_tab` with `shift`; Shift+Enter is sent as `enter` with `alt`, the terminal interface's new-line key. |
| `text` | Text from the input method (dead keys, IME). One character is typed as a key; more is inserted at once, as a paste. |
| `paste` | Text inserted at once. |
| `scroll` | Lines to scroll the transcript: positive up, negative down. The terminal interface scrolls three lines a step (as Ctrl+Up and Ctrl+Down); smaller amounts add up. |

While a session's terminal view is open, its `session.update`s leave out cell patches
(`cells` is `[]`, no `truncate`); the rest (`status`, `pending`, `todos`, `changes`,
`rewind_preview`) keeps coming, so the sidebar and the inspector stay live, and an
approval or question answered in the terminal leaves `pending` at once. After
`term.close`, or when the terminal program ends (`term.exit`, section 16), one update
brings the cells up to date. A session attached while its terminal view is open does the
same. If the session closes, its terminal view ends: the grid keeps its last picture and
`term.input` answers `not_attached`.

## 11. Jobs

Background work: downloads, key checks, model lists, signing in and out. A `JobSpec`
names its kind in `kind`:

```json
{"kind":"pull","spec":"granite-4.2-3b"}
{"kind":"pull","spec":"ibm-granite/granite-4.2-8b-GGUF","file":"Q4_K_M"}
{"kind":"validate_key","provider":"anthropic","key":"…"}
{"kind":"list_models","provider":"ollama"}
{"kind":"sign_in","provider":"chatgpt"}
{"kind":"sign_out","provider":"chatgpt"}
{"kind":"update"}
```

| `kind` | Fields | |
|---|---|---|
| `pull` | `spec`, `file`? | Download a GGUF model and add it to config.toml. `spec`: a catalog id, `owner/repo`, `owner/repo:QUANT` or a huggingface.co link. `file`: one of the repo's files (name, path or quantisation); left out: the one that fits this machine. |
| `validate_key` | `provider`, `key`? | Ask a provider whether an API key works, without spending tokens. The client sends `key`; specs from the host never include it. |
| `list_models` | `provider` | The models a provider offers (`anthropic`, `openai`, `openrouter`, `venice`, `ollama`, `local`, `chatgpt`, one from `[providers]`), or an OpenAI-compatible server at an address. |
| `sign_in` | `provider`, `consent`?, `fresh`? | Sign in to a provider that signs in (`chatgpt`, or a `[providers]` entry of that type) in the system browser. `consent` (bool, left out when false): ask for ChatGPT plan use again. `fresh` (bool, left out when false): register LOW again instead of reusing the saved registration. No secret travels in either direction. |
| `sign_out` | `provider` | Revoke the provider's tokens, then forget them. The registration is kept for the next sign-in. |
| `bench` | `model` | Measure a local model's prompt-reading and generation speeds (`model`: its id in config.toml) with llama-server's own timings for a fixed prompt, twice, and write them to its `[[local.models]]` entry as `read_tps` and `gen_tps`. It waits for the model like a session's turn, and starts its server when it is not running. |
| `usage_import` | | Read the usage of sessions saved before LOW kept each request into the usage history, once (section 7.7). `done` and `total` count session logs; `note` says `136 of 212 sessions`. Cancelling keeps what was read; starting it again goes on. |
| `update` | | Download the latest LOW (for an installation `app.check_updates` answers with `install.how` `own`), check it and get it ready beside this installation, which stays as it is until LOW quits (section 7.6). One at a time. Titled `Update LOW to 0.3.0`. `done` and `total` count the download's bytes; the `note` says `Downloading LOW-0.3.0.dmg`, then `Checking the download`, then `Getting LOW 0.3.0 ready`. `done` with the message `LOW 0.3.0 is ready. Restart LOW to finish.`; `cancelled` with `Cancelled.`; `failed` with the reason, and the installation is untouched. |

`job.event` sends the whole `Job` each time it changes; replace it by `id`. A download's
first event is `running` with the note `finding the file that fits this machine` (the
host lists the repo and reads the model's header), however soon the next one comes; its
log lines and progress follow as the `note`. Progress goes out at most every 250 ms per
job, a new state at once, and a job's last event always. A client that reads slowly gets
the latest state of a job once, not a backlog.

```json
{"method":"job.event","params":{"id":1,"spec":{"kind":"pull","spec":"granite-4.2-3b"},"title":"Download granite-4.2-3b","state":"running","done":536870912,"total":2034219520,"note":"granite-4.2-3b-Q4_K_M.gguf, 18.4 MB/s","started":1795773000,"updated":1795773031}}
```

| `Job` field | | |
|---|---|---|
| `id` | int | From 1. |
| `spec` | `JobSpec` | Without the key. |
| `title` | string | e.g. `Download granite-4.2-3b`. |
| `state` | `queued`, `running`, `done`, `failed`, `cancelled` | A cancelled or failed download resumes when its spec is started again. |
| `done`, `total` | int | Progress in bytes for downloads; `total` is 0 until known. `done` never goes down within a job. |
| `note` | string? | What it is doing now. A download's progress names the file, with its speed once a second of it was measured (`granite-4.2-3b-Q4_K_M.gguf, 18.4 MB/s`). |
| `rate` | int? | Downloads: the transfer rate in bytes a second, smoothed by the host; left out until measured. |
| `open_url` | string? | A sign-in's page for the system browser, opened once per job: an address on this computer (`http://127.0.0.1:<port>/auth/start?a=…`) that forwards to the provider. It never holds a token. Sent as soon as it is known, and left out once the job ends. |
| `message` | string? | How it ended, for people: the host's own words (`the key works`, `2 models`, why it failed), and for a download `Downloaded <file> (<size>) and added it as local/<id>` or `Cancelled. Starting it again resumes the download.` |
| `result` | `JobResult`? | What a `done` job produced. |
| `started`, `updated` | int | Unix seconds. |

A `JobResult` names its kind in `kind`, like the spec:

| `kind` | Fields |
|---|---|
| `pull` | `model`? (`local/<id>`, once in config.toml), `path`, `bytes`, `fetched` (bytes this run fetched; fewer after a resume), `source` (the file's Hugging Face page at its commit) |
| `validate_key` | `provider`, `check` (`works`, `rejected` (HTTP 401 or 403), `unknown` (offline or another answer)), `models` (`[string]`, models the key can use when the check listed them) |
| `list_models` | `provider`, `base_url`? (for an address: the URL that answered), `models` (`[{id, name?, detail?}]`), `default`? (an index into `models`) |
| `sign_in` | `provider`, `account` (`Account`, section 12), `first_time` (bool: the first sign-in that allows plan use; say "You're using your ChatGPT plan" once) |
| `sign_out` | `provider`, `revoked` (bool: the provider confirmed it; when false the tokens are still gone from this computer), `account` (`Account`) |
| `bench` | `model`, `read_tps` (float), `gen_tps` (float): tokens a second, as written to config.toml |
| `usage_import` | `logs` (session logs read), `records` (records added), `approx` (of those, how many were rebuilt from turn totals) |
| `update` | `version` (the version ready to run, `0.3.0`), `command`? (what the user runs to finish when LOW cannot put it in place itself: `sudo apt install ./low_0.3.0_amd64.deb`) |

A key check is `done` whenever the provider answered, `check` saying how (a refused key
too), and `failed` when it could not ask: an unknown provider, no key given or saved, or a
provider that takes none.

A sign-in is `running` while the browser is open, with the note `Waiting for you to finish
signing in in your browser` and `open_url`; it is `done` with its result once the account
is saved, `failed` with the reason for the user (declined, timed out, another account),
and `cancelled` after `jobs.cancel`, which closes the listener.

## 12. Models, settings, themes, keys

**`ModelsOverview`**: `{machine, installed, running, catalog}`.

| `machine` field | | |
|---|---|---|
| `os`, `os_version`, `arch`, `cpu` | string | e.g. `macos`, `macOS 27.0.1`, `aarch64`, `Apple M2`. |
| `cpu_threads` | int | |
| `ram_total_mb`, `ram_available_mb` | int | |
| `apple_silicon` | bool | |
| `gpus` | `[{name, backend, total_mb, free_mb, unified}]` | `backend`: `metal`, `cuda`, `vulkan`, `rocm`, `sycl`, `cpu` or `other`. `unified`: shares memory with the CPU. |
| `budget_mb` | int | Memory a local model may use: the GPU's free memory (llama-server's own device list when a server binary is known), less `local.gpu_headroom_mib`. |
| `server_binary` | string? | The llama-server LOW would start, if one was found. |
| `server_version` | string? | That llama-server's version as the machine line shows it: `b6123` (its build number), else the version it printed. Left out when unknown: no server was found, it did not answer, or the host was given a machine (tests). Swift: `serverVersion`. |

| `installed` entry | | |
|---|---|---|
| `id` | string | The id in config.toml, e.g. `granite-4.2-3b`. |
| `model` | string | The model to choose, e.g. `local/granite-4.2-3b`. |
| `path`, `bytes`, `source`? | | The file, its size, where it came from. |
| `fit` | `fits`, `tight`, `no_fit`, `unknown` | Whether it fits this machine, planned from the file's own header against the budget as starting it would be; `unknown` when the file cannot be read. |
| `ctx` | int? | The context the fit planner would choose; left out when it does not fit or is not known. |
| `plan` | `MemoryPlan`? | What starting it now would take of the budget, by part; left out when the header cannot be read. |

A `MemoryPlan`, in MiB: `{weights_mib, kv_mib, compute_mib, budget_mib, ctx, kv}`; `kv_mib`
includes the sliding-window and recurrent state, `budget_mib` is the budget it was planned
against, and `kv` the KV cache type (`f16`, `q8_0`, `q4_0`).

`running` entries: `{model, pid, port, ctx?, started, owned, memory?, sessions?, holder?,
queued?}`; `owned`: started by this host (the server is its child process), so it stops at
shutdown unless `keep_alive = "always"`. `memory` (`MemoryPlan`): what it was started with,
when known. `sessions`: the open sessions that use it, in the order they opened; `holder`:
the session whose turn has the model now; `queued`: the sessions waiting for it, first in
line first. The three lists are left out when empty.

**`ModelRow`** (`models.list`): `{id, name, provider, group, source, state?, fit?,
read_tps?}`.

| Field | | |
|---|---|---|
| `id` | string | The model to choose, `provider/model`: `local/granite-4.2-3b`, `chatgpt/gpt-6.2-sol`, `anthropic/claude-opus-5-5`. What `session.open` and `Op` `set_model` take. |
| `name` | string | A display name when one is known (`GPT-6.2 Sol`), otherwise the model's id. |
| `provider` | string | The provider id: `local`, `chatgpt` (or another ChatGPT slot), `anthropic`, or one from `[providers]`. |
| `group` | string | The heading it is listed under: `Local models`, `ChatGPT plan · ada@example.com`, `Anthropic`, `OpenAI`, `OpenRouter`, `Venice`, or a `[providers]` id. Rows of a group come together. |
| `source` | `local`, `chatgpt_plan`, `api_key`, `server` | A local model in config.toml; a signed-in ChatGPT account's plan; a cloud provider with an API key; a server config.toml names (OpenAI-compatible, llama-server, Ollama). |
| `state` | `LocalState`? | A local model's server now (section 13). |
| `fit` | `Fit`? | A local model: whether it fits, as last planned from its header. |
| `read_tps` | float? | Prompt-reading speed in tokens a second, for the price of switching to it ("re-reads 18K tokens · about 2.5 min"). |

The groups come in this order: local models; the plan models of each signed-in ChatGPT
account whose sign-in allows plan use (read from OpenAI in the background, after each
sign-in and sign-out); cloud providers that have a key, with the models config.toml names
for them (Anthropic's own table too); then the models config.toml names for servers.

`catalog` entries: `{id, name, about, license, repo, smallest_gb, fit, installed}` for the
official, ungated, permissively licensed models LOW suggests, smallest first. `fit` is the
guess `low setup` makes before any header is read: the smallest file and room for a
modest context against `budget_mb`, `tight` when that would not fit in 95% of it, and
`unknown` when nothing is known of the memory. `installed`: a configured model came from
its repo.

**`Settings`**: `{file, exists, config, error?, local_agents?}`. `config` is the whole
configuration as JSON with the defaults filled in, with the same keys as config.toml (see
`docs/config.md`). When the file does not parse, `error` says why and `config` holds the
defaults. `local_agents` is `{model, agents}`: the local model the host loaded last and
how many sub-agents its server runs at once beside the conversation (its slots less one;
`0` for a server started outside LOW), for Settings' "On this computer" row
(`agents.local_parallel`). Left out when the host has no local model it started or
adopted (none yet, or the last one was stopped).

**`Theme`**: `{name, dark, terminal_default, colors}`; `colors` has `background`,
`surface`, `border`, `text`, `text_muted`, `accent`, `user`, `assistant`, `thinking`,
`tool`, `success`, `warning`, `error`, `selection`, `code`, `diff_add`, `diff_del`,
`meter_ok`, `meter_warn` and `meter_crit`, each `#rrggbb`. `terminal_default` (the `mono`
theme): use the system's own text and background colours. The fields are those of
`low_view::Theme` (`docs/themes.md`); the host also sends the resolved `palette`
(proposed, section 16).

**`McpServer`** (`mcp.list`, `mcp.refresh`):

```json
{"name":"tracker","scope":"user","transport":"http","target":"https://mcp.example.com/mcp","enabled":true,"state":"listed","protocol":"2026-07-28","server":{"name":"tracker-mcp","version":"1.4.0"},"key":"keychain","listed":"2026-11-28 21:40","tools_total":31,"offered":{"full":31,"lean":8},"spec_tokens":{"full":4210,"lean":960},"tools":[{"name":"create_issue","exposed":"mcp__tracker__create_issue","title":"Create issue","description":"…","offered":["full","lean"],"hints":["destructive"]}],"log":["…"]}
```

| Field | Type | |
|---|---|---|
| `name` | string | Its name in `[mcp.servers.<name>]`. |
| `scope` | `user`, `project` | config.toml, or the project's `.low/settings*.toml`. |
| `transport` | `stdio`, `http` | |
| `target` | string | The command line, or the URL. |
| `enabled` | bool | |
| `state` | `never_listed`, `listed`, `starting`, `running`, `failed`, `needs_key`, `needs_oauth`, `disabled`, `shadowed`, `needs_trust` | `shadowed`: a project server named like one of the user's, which is used instead. `needs_trust`: the folder is not trusted, or its commands changed since. |
| `protocol` | string? | The protocol version agreed. |
| `server` | `{name, version?}`? | What the server says it is. |
| `key` | `none`, `env`, `keychain`, `file`, `missing` | Where its key comes from. |
| `listed` | string? | When its tools were listed, local time. |
| `tools_total` | int | |
| `offered` | `{full, lean}` | Tools offered to cloud (`full`) and local (`lean`) models. |
| `spec_tokens` | `{full, lean}` | What those tools cost every prompt. |
| `tools` | `[McpTool]` | `{name, exposed, title?, description?, offered, rejected?, hints}`: `offered` lists the profiles (`full`, `lean`), empty when a cap left it out; `rejected` says why it can never be; `hints` (`read_only`, `destructive`, `idempotent`, `open_world`) are what the server says, shown as "says …" and never used to decide anything. |
| `error` | string? | Why it failed, or what it needs. |
| `log` | `[string]`? | Its last stderr lines, oldest first. |

**`SandboxStatus`** (`Hello.sandbox`, `sandbox.status`, `sandbox.check`, `app.event`
`sandbox`):

```json
{"kind":"seatbelt","state":"verified","enabled":true,"network":false,"auto":true,"detail":"macOS 26.1 · /usr/bin/sandbox-exec","checked":"2026-11-28 22:10","probes":[{"name":"write_outside_refused","ok":true},{"name":"network_refused","ok":true}]}
```

`kind`: `seatbelt`, `bwrap`, `landlock` or `none` (Windows: LOW has no OS sandbox for
commands there, which run in a Job object only). `restricted` is reserved: it named a
write-restricted-token sandbox for Windows that was dropped after the check on real
Windows, and no host reports it; a client reads it as `none`. `state`: `off` (`[sandbox] enabled =
false`: commands run as before), `checking`, `verified` (commands run wrapped), `failed`
(commands are refused; `reason` names the probe) or `unavailable` (no mechanism here:
commands run unsandboxed and the status says so). `auto`: auto mode is offered on the
sandbox's strength. `network` is true only when sandboxed commands reach the network
directly, for older clients; `net` says which of `[sandbox] network`'s modes is in force:
`off`, `on` or `allowlist` (through LOW's proxy, to the domains allowed; plan-windows-shell
2.5), left out by an older host (read `network`). Optional: `reason`, `remedy`, `detail`,
`checked`, a probe's `detail`, and `readers`: how the attached-file readers are held, as
`low doctor` prints it (`appcontainer + job`, `landlock ABI 5 + seccomp`, `no sandbox (the
process boundary only): <why>`), for Settings' "Attached-file readers" (`sandbox.jsonl`).

**`KeyStatus`**: `{provider, source, env?, account?, checked?}`; `source` is `env` (`env` names the
variable), `keychain`, `file` (`credentials.toml`) or `missing`. `account` is there for a
provider that signs in.

**`Account`**: `{state, label?, email?, plan_usage}`, who is signed in, never a token.
`state` is `none` (nobody has signed in), `signed_out` (the registration is kept, the
tokens are gone), `expired` (expired or disconnected: sign in again) or `signed_in`.
`label` is what to call the account (its email, with the provider id when that is not
`chatgpt`); `plan_usage` (bool): the sign-in allows requests on the user's ChatGPT plan.

## 13. Engine types

Passed through from the engine (`low-types`) with their serde shapes: enums are
`{"type": …, "data": {…}}`, and a variant without fields has no `data`.

**`Op`** (for `session.op`):

| `type` | `data` |
|---|---|
| `user_message` | `{text}` (`session.send` is the usual way; this skips slash commands) |
| `interrupt` | |
| `approval` | `{request, decision}`; `decision` is `{"type":"allow_once"}`, `allow_session`, `allow_project`, `allow_tool`, or `{"type":"deny","data":{"feedback"?}}` |
| `ask_answer` | `{request, answer}` |
| `set_mode` | `{mode}` (`PermissionMode`) |
| `set_model` | `{model: {provider, model}}` |
| `set_reasoning` | `{level}`: a `ReasoningLevel`, or `null` for the provider's default |
| `command` | `{command}`: `{"type":"compact"}`, `clear`, `{"type":"pin","data":{"text"}}`, `{"type":"unpin","data":{"id"}}`, `memory_reload`, `{"type":"remember","data":{"text"}}`, `context_report`, `stats`, `{"type":"usage","data":{"range"}}` (`/usage` as a text report: `day`, `week`, `month`, `all`, `session`), `{"type":"run_shell","data":{"command","add_to_context"}}` |
| `rewind` | `{to, conversation, files}`: `to` is a user cell's `item`; rewind the conversation, the files, or both |
| `stop_agent` | `{call}`: stop one sub-agent of the running turn, by its `task` call (section 9.10); nothing happens when it is not live |
| `revert_file`, `revert_hunks`, `edit_todos`, `rewind_preview` | The Review and Plan tabs and the rewind dialog (section 9.7) |
| `stop_process` | `{id}`: stop a background command and everything it started (section 9.11); nothing happens when it does not run |
| `background_call` | `{call}`: the running `bash` call goes on in the background (section 9.11); nothing happens when that call is not running |

**`AppEvent`** (for `app.event`):

| `type` | `data` | |
|---|---|---|
| `session_opened` | `{id, project, model}` | |
| `open_failed` | `{project, error}` | Also the error of the `session.open` that failed. |
| `session_closed` | `{id}` | |
| `status` | `{id, status, detail?, agents?}` | A `SessionStatus`; `agents`: the running turn's live sub-agents, left out when 0 (section 8). |
| `titled` | `{id, title}` | |
| `sessions_changed` | `{project}` | Re-list this project's sessions. |
| `projects_changed` | | Re-list the projects. |
| `notice` | `{level, text}` | Host-wide, for a toast. |
| `server` | `{model, state}` | A local model's server changed state: `model` is the local id, `state` a `LocalState` (section 8). |
| `models_changed` | | Ask `models.list` again (section 8). |
| `queue` | `{model, holder?, waiting?}` | Who has a local model and who waits for it (section 8). |
| `config_problem` | `{problem?}` | config.toml does not read (`ConfigProblem`), or, without `problem`, reads again (section 8). |
| `mcp_changed` | | Ask `mcp.list` again (section 8). |
| `sandbox` | `SandboxStatus` | The OS sandbox's status changed (section 12). |

An engine `AppEvent` `external` (a request from another process) is never sent as an
`app.event`: the host sends it as `host.external` (section 8).

**`LocalState`**: `{"type":"stopped"}` (not running: it starts when a session needs it,
or on `models.run`), `{"type":"loading","data":{"needed_mib"?,"budget_mib"?}}` (starting;
the memory projection once the server has said), `{"type":"ready","data":{"port","ctx",
"owned"}}` (`owned`: this host started it) or `{"type":"failed","data":{"message"}}` (the
last start failed; the next turn or `models.run` tries again).

**`OpenSession`**: `{"new":{"project":…,"model":…|null}}` or
`{"resume":{"project":…,"id":…}}`.

**`SessionProblem`** (for `Status.problem`) names its kind in `kind`, with that kind's
fields beside it, one per kind of session banner or error block:

| `kind` | Fields | The words |
|---|---|---|
| `load_failed` | `model`, `log_tail`? (the server log's last lines, oldest first) | "bonsai-2.5-27b could not be loaded." · Try again · Open the model manager · Use another model |
| `no_memory` | `model`, `needed_mb`, `available_mb`, `remedies`? (`MemoryRemedy`, in the order to offer them) | "Not enough memory for bonsai-2.5-27b. It needs 11.2 GB; 10.6 GB is available." and a row per remedy |
| `model_stopped` | `model`, `exit_code`?, `reread_tokens`, `reread_secs`? | "The model stopped (exit code 137). … It will re-read 18K tokens, about 2.5 min, when it starts again." · Restart the model · Open the model manager |
| `offline` | `provider`, `host` | "No connection to api.anthropic.com." · Try again · Use a local model |
| `key_rejected` | `provider`, `status`? (the HTTP status) | "Anthropic rejected the key (401)." · Open Providers |
| `llama_missing` | | "llama.cpp was not found. Local models need it." · How to install · Locate… |
| `context_full` | | "The context is full. Compact it to continue." · Compact… |
| `folder_missing` | `path` | "The folder ~/code/api-server was not found." · Locate… · Remove the project |

`model` is the local id. A `kind` the client does not know is shown as no banner.

**`MemoryRemedy`**, by `kind`: `context` `{ctx, needed_mb}` ("Use a 32K context (needs 8.9
GB)"), `kv_cache` `{kv, needed_mb}` ("Use a q8_0 KV cache (needs 9.6 GB)"),
`smaller_file` ("Pick a smaller file") and `close_apps` ("Close other applications, then
try again").

Enums:

| Type | Values |
|---|---|
| `SessionStatus` | `idle`, `starting` (resolving the model or starting a server), `running`, `needs_approval`, `asked`, `failed` (the last turn ended with an error), `finished` (a turn finished while the session was not on screen; until `session.seen`), `queued` (waiting for a local model another session's turn holds) |
| `PermissionMode` | `plan`, `ask`, `accept-edits`, `auto`, `allow-all` ("Allow everything": the engine takes `set_mode` to it only in a project whose confirmation `permissions.ack_allow_all` recorded, and answers otherwise with a notice and no change) |
| `ApprovalScope` | `once`, `rule`, `tool`, `project` |
| `ReasoningLevel` | `off`, `low`, `medium`, `high`, `xhigh`, `max` |
| `ToolKind` | `read_only`, `edit`, `execute`, `network`, `meta`, `mcp` (a tool from an MCP server, titled `mcp <server>:<tool>`) |
| `PreviewKind` | `diff`, `command`, `text` |
| `Level` | `info`, `warn`, `error` |
| `TodoStatus` | `pending`, `in_progress`, `done` |
| `UsageKind` | `turn`, `compaction`, `sub_agent`, `prewarm`, `bench` (unknown values decode as `unknown`) |
| `Billing` | `metered` (per token, at a price that may be unknown: "no price"), `plan` (a ChatGPT plan), `local` (no money) |

Structs (optional fields marked `?`):

| Type | Fields |
|---|---|
| `Todo` | `id`? (the item's own number in the session, from 1, kept while its text is kept; left out when 0: an item the user adds with `edit_todos`, or an older engine), `text`, `status` |
| `Attachment` | `path` (as mentioned, relative to the project), `range`? (`[first, last]` line attached, when not the whole file), `lines` (how many were attached) |
| `ToolSummary` | `ok`, `title` (e.g. `read src/lib.rs:1-150`), `detail`? (e.g. `212 lines, 60 shown`), `tokens` (added to the context), `elapsed_ms`, `spilled`? (where the full output was saved when capped), `allowed_by_mode`? (Allow everything let the call through where the default mode would have asked; the row says "allowed by mode" quietly; left out when false), `by_user`? (the user's own `!command`: a failure of it opens its card; left out when false) (`tool_flags.jsonl`) |
| `ContextMeter` | `window`, `used`, `reserved_output`, `free`, `by` (`Categories`), `cached_prefix`, `read_tps` (float), `full_reread_secs` (float: what re-reading the context costs locally), `warn_at`, `compact_at`, `epoch`, `files_bytes`? (what the epoch's attached files add to each request, before base64; left out when 0) |
| `Categories` | `system`, `tools`, `memory`, `pins`, `user`, `assistant`, `thinking`, `tool_results`, `images`, `files`? (attached files, "Attached files"; left out when 0) |
| `SessionStats` | `turns`, `requests`, `usage`, `read_ms` (float), `gen_ms` (float), `tool_ms`, `cost_usd` (float), `unpriced`? (metered requests without a price, left out when 0), `last_read_tps`? (float), `last_gen_tps`? (float) |
| `TurnStats` | `usage`, `timings`?, `read_ms` (float), `gen_ms` (float), `wall_ms`, `tool_ms`, `requests`, `cost_usd`? (float), `unpriced`?, `cached_pct`? (the share of the turn's prompt read from the provider's cache, whole percent rounded down, for the turn's foot "97 % cached"; left out when no prompt was counted) |
| `Usage` | `input` (read fresh: neither from a cache nor written to one), `cache_read`, `cache_write` (written to the provider's cache), `output`, `reasoning`? (the part of `output` spent reasoning), `cache_write_long`? (the part of `cache_write` written with the longer lifetime: Anthropic's hour, OpenAI's 12 hours) |
| `UsageRecord` | `at_ms`, `day` (the local date then), `session`?, `seq`? (the request's number in its session, from 1), `turn`?, `parent`? (a sub-agent's: the session that ran it), `project`?, `provider`, `model`, `served`? (the model that answered, when it differs), `kind` (`UsageKind`), `billing` (`Billing`), `usage`, `cost_usd`? (float), `api_equiv_usd`? (float, `plan` records), `price`? (the `Rate.id` applied, or `legacy`), `wall_ms`, `ttft_ms`?, `retries`?, `requests`? (left out when 1; an `approx` record's request count), `approx`? and `partial`? (bools, left out when false), `cache_expect`? (the prompt tokens it was expected to read from the cache: the previous request's prompt in the same epoch and model; left out when 0), `cache_miss`? (`CacheMiss`: it read less than 80 % of `cache_expect`, and why: `expired`, `effort`, `model`, `tools`, `system`, `epoch`, `rewind`, or `unknown`, the alarm; a newer reason reads as `unknown`). Defaults are left out; a title is never in one. |
| `Rate` | `id` (`<origin>:<as_of>:<8 hex>`), `input`, `output`, `cache_read`?, `cache_write`?, `cache_write_long`?, `reasoning`? (floats, USD per million tokens; left out falls back to input, then cache_write), `as_of`?, `max_prompt`? (above this many prompt tokens there is no price), `tiers`? (`[{above, input, output, cache_read?, cache_write?, cache_write_long?, reasoning?}]`) |
| `Timings` | `prompt_n`, `prompt_ms` (float), `predicted_n`, `predicted_ms` (float), `cache_n`, `ttft_ms`? (float) |
| `ReadProgressInfo` | `processed`, `total`, `cached`, `tok_per_s` (float) |
| `ServerStatus` | `model`, `port`, `ctx`, `ready` |
| `ConfigProblem` | `file` (as the user writes it, `~/.config/low/config.toml`), `line`? (when the parser says), `message` (e.g. `expected a string`) |

Later additions (all optional, so older peers read them unchanged):

| Type | Addition |
|---|---|
| `Op` | `user_message` gains `images: [{media_type, data}]` (left out when none; the apps send paths through `session.send` instead). New `steer {text, queued?}` (section 7.3) |
| `OpenSession` | `new` gains `profile?` (the apps send none; the host still reads it, and an earlier built-in's id is `low`) |
| `Project` | `scratch` (left out when false), `broad?` (`"home"`, `"wide"`) |
| `ProjectUpdate` | `work_here?` (`projects.update`) |
| `SessionMeta`, `SessionRow` | `profile?` (left out for the built-in), `forked_from?` |
| `LocalState` | `loading` gains `stage?`, `progress?` (float), `eta_ms?`, `parts?` `{weights_mib, kv_mib, compute_mib}` |
| `ExternalRequest` | `open` gains `at?`: a handle to scroll to (`low://session/{id}#6.3`) |
| `ModelRow` | `hint?` |
| `CatalogEntry` | `tags` (left out when empty), `ctx?` |
| `Usage` | `cache_write_reported?`: `false` when the route does not report cache writes, so a `cache_write` of 0 is unknown ("—") |
| `UsageTotals` | `turns?`, `cache_write_unreported?` |
| `Op` | `stop_process {id}`, `background_call {call}` (section 9.11) |
| `SandboxStatus` | `kind` reserves `restricted` (never reported); `net?` (`off`, `on`, `allowlist`), `readers?` (section 12) |
| `ChangedFile` | `commands?` (left out when 0), `unkept?` (section 9.7) |
| `RewindPreview` | `notes?` (section 9.7) |
| `Cell`, `Status`, `SessionState`, `SessionUpdate` | `process?`, `processes?` (section 9.11) |

Attachment additions (all optional):

| Type | Fields |
|---|---|
| `Op` | `user_message` gains `files: [FileSend]` (left out when none) |
| `ContentBlock` | `{"type":"file", …FileBlock}`: a file by reference, as a session log and a snapshot hold it. (`media`, its bytes, exists in a request only and never reaches a client.) |
| `FileBlock` | `blob`, `name`, `media_type`, `kind`, `bytes`, `facts`, `n` (its place among the message's files, from 1: the handle's `f<n>`), `form`? (left out when `auto`), `part`?, `edge`? |
| `FileKind` | `image`, `pdf`, `text`, `sheet`, `doc`, `slides` |
| `FileFacts` | `width`?, `height`? (an image's, of the stored copy), `pages`? (a PDF's pages, a deck's slides), `lines`?, `sheets`?, `rows`? (a spreadsheet's longest sheet, before the 1,000-row cut), `text_layer`? (a PDF), `animated`? (left out when false), `text_bytes`? |
| `FileForm` | `auto` (LOW picks per model), `native`, `text`, `pages` (a PDF's pages as images) |
| `FilePart` | `pages`? `[first, last]`, `lines`? `[first, last]`, from 1 |
| `FileSend` | `blob`, `name`?, `form` (`auto` when left out), `part`?, `edge`? (an image's long edge, below the route's) |
| `StagedFile` | `blob`, `name`, `media_type`, `kind`, `bytes`, `facts`, `thumb`? (a path to a JPEG of at most 512 px) |
| `FilePlan` | `sent` (`native`, `text`, `pages`, `none`), `tokens`, `bytes` (each request carries, before base64), `secs`? (float: a local model's reading time), `width`?, `height`? (as sent), `part`? (what is sent, when not all), `facts` (the tile's line), `level` (`info`, `warn`, `error`), `note`? (the tooltip, or the choice row's sentence), `short`? (the tile's short reason), `offers` |
| `Offer` | `id` (`original`, `text`, `pages`, `head`, `tail`, `smaller`, `model`, `remove`), `label`, `send`? (`FileSend`) |
| `FileTotal` | `files`, `tokens`, `bytes`, `secs`? (float), `cost_usd`? (float), `line` (the status line's words), `fits` |
| `FileCard` | section 9.2 |
| `InputLimits` | `route` (`anthropic`, `open_ai`, `chatgpt_plan`, `compatible`, `llama_server`, `other`), `vision`, `pdf`, `image_types`, `image_edge`, `image_max_bytes`, `image_tokens` (`{"rule":"patch","px","max_tokens","times_1000"}`, `{"rule":"tiles","base","tile"}` or `{"rule":"flat","tokens"}`), `max_images`, `pdf_max_pages`, `pdf_max_bytes`, `pdf_page_tokens`, `pdf_detail`, `files_room`? (bytes of files one request may carry: the ChatGPT plan route's) |
| `Snapshot`, `ModelChanged` | `inputs`? (`InputLimits`) |
| `Snapshot`, `ModelChanged` | `agents_off`? (`model` or `off`) |
| `Capabilities` | `pdf`? (left out when false) |
| `CacheMiss` | gains `files`: an attached file was removed or is missing |
| `Handle` | `#6.f1` (file 1 of turn 6), `#6.f1:p3-5` (its pages), `#6.f1:120-140` (lines of its text); `RefItem.kind` gains `file` |

An older LOW that reads a session log with a `file` block skips that line, by the loader's
rule for lines it cannot read: the conversation opens without that message.

## 14. Fixtures

`tests/fixtures/bridge/*.jsonl` are recorded conversations, written by hand to the
canonical encoding the host writes. Every line is one message:

```json
{"dir":"c2h","note":"Allow once: the engine's own Op, passed through unchanged.","msg":{"id":6,"method":"session.op","params":{…}}}
{"dir":"h2c","msg":{"id":6,"result":{}}}
```

- `dir`: `c2h` (client to host: a request) or `h2c` (host to client: a reply or a
  notification).
- `msg`: the message exactly as it goes on the wire.
- `note` (optional): for people; players ignore it.
- `invalid` (optional, `true`): a request the host must reject (an unknown method, params
  of the wrong shape). Tests check that it does not decode.

Ids are numbered per file. Every request gets exactly one reply in the same file; replies
may come out of order (`errors.jsonl` shows it).

| File | Covers |
|---|---|
| `hello.jsonl` | `hello`, `ui.visible`, `shutdown` |
| `sidebar.jsonl` | Projects and saved sessions (list, add, update, remove, rename, archive); a session running in the background (its row's `detail`, its turn failing, the re-list); open and close; the `notice` of a config.toml that does not parse; every `app.event` but `open_failed`, `server`, `models_changed` and `queue` (`server` and `models_changed` are in `models.jsonl`, `queue` in `queue.jsonl`) |
| `chat_basic.jsonl` | The demo: hello, the sidebar, resume and attach, a streamed answer (reading progress, reasoning with `append` and `elapsed_ms`, markdown `blocks` from a tail), status events, `seen`, `detach` |
| `chat_tools_approval.jsonl` | A new session, `@` completion and a mention (the message as typed with its file in `attachments`, then the notice), tool cells with their approvals (an allowed call runs at once, as phase `tool`), a plan (`todo`), an edit approval with a diff, a question (`ask`), an "always" approval and a command's streamed output, a risky command denied with feedback, changes, highlighted code, links, `cell_text`, `diff` |
| `composer.jsonl` | Every `session.send` action and every `Op` and `Command`, with the cells and status they cause: dividers, reports, notices (`set_model` gets a warning), a compaction (busy while it runs, then a divider and a notice), interrupt, rewind |
| `paging.jsonl` | A 3-cell window of 10, three pages of older cells (the last one short), a cut tool output, tool cells replayed from the log with their summaries, a table, `/rewind` and a rewind that truncates and restores files, then the session parked and shown again (`session.visible`) |
| `jobs_pull.jsonl` | Onboarding on an 8 GB machine: `models.overview`, a download with progress, a cancelled and a failed download, a key check, a model list, `jobs.list` |
| `term_basic.jsonl` | The saved session in the terminal view, recorded from the host: `term.open`, wide glyphs from an input method, every input form, changed rows, a frame where only the cursor moved, inputs that change nothing, a full frame after a resize, close |
| `settings.jsonl` | `settings.get` and `.set`, `prefs.set`, themes, keys, `rules.check` |
| `models.jsonl` | The models to choose (`models.list`, before and after a `models_changed`), `models.run` with its `server` events, an overview with a running server's memory, sessions and queue, `models.stop`, then a local session that opens without starting a server and loads the model on its first message (`loading`, then `server`) |
| `models_add.jsonl` | `models.files` answered and failed, `models.add_file` added (with its `models_changed`) and refused |
| `external.jsonl` | `host.external`: `low app PATH`, the `/app` hand-off with the server it started, and a plain focus |
| `keys.jsonl` | `keymap.set` (chords, none, back to the default, errors), `settings.unset` (a key, a table, an error), an attach reply with the user's `commands`, and `keys.status` with each provider's last check (`checked`) |
| `trust.jsonl` | A folder with `trust_pending`, answered "Don't trust" and later trusted with `projects.update` |
| `queue.jsonl` | Two sessions on one local model: `queue` events and a `queued` status, then a `bench` job with its result |
| `problems.jsonl` | `hello` with a `config_problem`, `config_problem` events, a project whose folder is `missing`, every `SessionProblem` in a status and one without, `compacting`, a tool cell's `lines` in `put` and `meta`, `server.log`, `models.delete` refused and done, `jobs.discard`; then the repairs: `config.reload` still broken and fixed, `projects.update` with a `path` and refused, a local model's `ctx` and `kv` by `settings.set` with `model`, and `settings.unset` with `model` |
| `auth_chatgpt.jsonl` | Sign in with ChatGPT: `keys.status` before anyone signed in, a sign-in with its `open_url` cancelled while the browser is open, a sign-in that finishes (`first_time`), `keys.status` with the account, its model list, a consent request the user declines, sign-out, and `keys.status` after it |
| `agents.jsonl` | Sub-agents (section 9.10), written by hand: an attach reply during a batch of four, node puts through every status, `agent_steps`, approvals from two sub-agents with `agent` and `call` and the queue emptied by one "for this session", `session.op` `stop_agent` on a queued one, `session.agent` for a live, a finished and a missing log and a call that is none, `/agents` answering `agents`, `status` events with `agents`; `session.agent_attach` for a running sub-agent (`live`), a finished one from its log with `session.cells` and `session.detach` by its id, a missing log, one never started and a call that is none. Not replayed through the host: two sub-agents' events interleave by the clock (`crates/low-bridge/tests/agents.rs` checks what must hold) |
| `errors.jsonl` | Every error kind (`locked` with its `data`), an unknown method, bad params, a protocol mismatch, `cancelled` at shutdown, out-of-order replies |
| `mcp.jsonl` | `mcp.list` with a listed HTTP server (one tool rejected), a project server never listed, one turned off and one hidden by the user's; `mcp.refresh` of a legacy stdio server with `mcp_changed`; `mcp.set_key`, `mcp.remove_key`; the Enabled toggle by `settings.set` for a user server and, with `project`, a project's; `mcp.list` after; an unknown server. Replayed against the host by `crates/low-bridge/tests/mcp.rs`. |
| `sandbox.jsonl` | `sandbox.status` and `sandbox.check` with the sandbox off, and the `sandbox` event (replayed against the host by the golden test); then, written by hand, `net` and `readers`: macOS with the allowlist, Windows with no command sandbox yet (`none`, unavailable) and its readers in an AppContainer, and Linux's bubblewrap with the network off |
| `review.jsonl` | The Review and Plan tabs: a diff with its `rev` and two hunks, `revert_hunks` of one and the `changes` and new `rev` after it, a revert against a stale `rev` refused with a notice, the `todos` with their `id`s, and `edit_todos` adding and moving a step; a diff with syntax classes (`c`); then, written by hand and not replayed, files a command changed (`commands`, and `unkept` for one too large to keep), and a `rewind_preview` with its `notes`. Written by hand; not replayed by the golden test until the engine reverts hunks |
| `processes.jsonl` | Background commands (section 9.11), written by hand: an attach reply with a running one (`processes`, the `bash` cell's `process`, `status.processes`), its counters in an update, `session.process_output` for the end, for an earlier page with `before` and `limit`, and for an id that is none; a running call moved to the background by `background_call`, `stop_process` with the node `stopped` by the user, and one that ended with exit code 1 |
| `harness.jsonl` | The general harness: `profiles.list`, `skills.list`, `projects.scratch`, a `session.open` with a profile, a `session.send` with images, `steer` with text and with a queued message, an update with handles, an image count, a steered user cell and a reference span, `complete.refs`, `sessions.fork`, and a `host.external` with `at`. Written by hand; `crates/low-bridge/tests/harness.rs` replays it |
| `load_progress.jsonl` | `models.list` with `hint`, `models.plan`, `models.run` with `server` events through the five stages (`progress`, `eta_ms`, `parts`), a status whose `loading` has a stage, and a download's `job.event` with `rate`. Written by hand |
| `usage_cache.jsonl` | The Usage page's stacked chart, cache and speed figures: a week stacked by model (`series_by`, `series_groups`, each point's `groups`), the cache and speed totals and `cache_misses`; today by hour (`unit`); an `hour` unit over a week refused. Written by hand, from `tests/fixtures/ui/usage-summary.json`'s `by_model_stacked`; replayed by `crates/low-bridge/tests/usage.rs` once the host computes them |
| `narration.jsonl` | A progress note cell (`put`, `append`, `meta`), a tool cell with its `label`, and the approval it waits for with the same `label` |
| `tool_flags.jsonl` | A tool summary with `allowed_by_mode` (a command Allow everything let through) and one with `by_user` (the user's own `!command` that failed) |
| `permissions.jsonl` | The Allow everything confirmation: `permissions.allow_all_info` before and after `permissions.ack_allow_all`, `permissions.forget_acks`, and an unknown project. Replayed against the host by the golden test |
| `updates.jsonl` | `app.check_updates` with nothing newer; `app.diagnostics` (the golden test compares the report's section headings only, since the rest describes the machine); `app.update_restart` with no update ready (`bad_params`); a check that finds a newer release with `install`, an `update` job cancelled while it downloads and one from start to finish (download progress, the checking and getting-ready notes, the result), and `app.update_restart` with the update ready. The golden test replays it up to request 3; the rest is written by hand. |
| `attach.jsonl` | Attached files: `attach.stage` of three files with one refusal and `attach.progress`, `attach.plan`, a choice and a second plan, `session.send` with `files`, the update with a user cell's `files`, a status with `pdf` and `inputs` and a meter with `files` and `files_bytes`, `attach.text`, `attach.preview`, `attach.page`, `complete.refs` with file handles, `attach.usage`, `attach.remove` and the update that marks the card `removed`, `attach.again` refused, `attach.sweep`. Written by hand; `crates/low-bridge/tests/attach.rs` replays it |
| `usage.jsonl` | The usage history: `usage.summary` by model (a priced, a plan, a local and an unpriced row) and by day with `reprice`; `usage.records` for a session with a sub-agent, a compaction, a retry, a partial and an approximate record, a cache expectation met and one missed, over two pages; `usage.export` and an `io` failure; `usage.prices` with a user row and a problem; `usage.update_prices` answered `not_configured`, done, `offline` and `invalid`; a `usage_import` job from start to finish; `session.send` answering `usage`; a status with `billing` and `price`. Written by hand; `crates/low-bridge/tests/usage.rs` replays it against the host on a ledger seeded to match, with dates, times, cursors and figures normalised and no difference allowed. |

Who reads them:

- `crates/low-bridge/tests/wire_fixtures.rs`: every line decodes into the Rust types and
  encodes back to the same JSON value; every method and notification appears somewhere.
- `apps/macos/Tests/LowProtocolTests`: the same with the Swift types, compared as JSON
  trees, so a field or value Swift does not model fails.
- `FixturePlayer` (Swift) scripts a `FakeHost` from a fixture for model tests and for
  `LowApp --demo`; `LowFakeHost` replays one on stdio for the transport tests. Both answer
  a request with the first unused reply recorded for its method, preferring one whose
  recorded params equal the request's, and emit the notifications recorded around it.
- The host's golden test (`crates/low-bridge/tests/golden.rs`) runs a scripted mock session through the real host and must
  reproduce the fixtures, with ids and times normalised (`LOW_BLESS=1` rewrites them).
  Jobs run against a fake Hugging Face and fake providers: of each job the first and the
  last event are compared, those between must be `running` with `done` never going down,
  and sizes, speeds, pids and the machine (all but its budget) are normalised. If the host
  cannot, the fixture and this document change together.

Writing fixtures: floats with a fraction (`0.0`), `f32` values with at most six significant
digits, optional fields left out, `params` and `result` always present, no `null` outside
the engine's types and `DiffLine.c`. Run both round-trip tests after any change.

## 15. Rule for change

- The contract is this document, the fixtures, `crates/low-bridge/src/wire.rs` and
  `apps/macos/Sources/LowProtocol/` (with `LowClient.swift`). They change together, in one
  reviewed change.
- Additive changes keep version 1: a new optional field (left out means the old behaviour)
  on both sides, a new method, a new notification, or a new enum value or union variant
  (clients decode unknown ones as unknown and ignore them).
- Anything else raises `PROTOCOL` (`wire::PROTOCOL` in Rust, `protocolVersion` in Swift):
  removing or renaming a field, a value or a method, changing a type or a meaning, making an
  optional field required.
- A change updates the document, the fixtures, the Rust types and the Swift types in one
  commit, and both round-trip tests pass. Something proposed but not built yet is described
  in section 16 first.

## 16. Proposed

Not part of version 1. Listed so the shapes can be agreed before anyone builds on them.

| Proposal | Shape | Why, and status |
|---|---|---|
| Large diffs | `Diff.truncated`? (bool) | Cap `session.diff` for huge files. |
| Resolved palette | `Theme.palette`?: every colour of the theme as `low_view::Palette` serialises it: `base` (the 20 roles of `colors`), the 22 derived roles (`sidebar`, `overlay`, `user_bubble`, `border_subtle`, `border_strong`, `text_strong`, `text_disabled`, `accent_hover`, `accent_pressed`, `on_accent`, `on_error`, `quiet`, `error_quiet`, `warning_quiet`, `success_quiet`, `diff_add_quiet`, `diff_del_quiet`, `primary`, `on_primary`, `raised`, `control` and `ink`), the 16 layers as `{color, alpha}` (`hover`, `pressed`, `selected`, `accent_soft`, `success_soft`, `warning_soft`, `error_soft`, `diff_add_bg`, `diff_del_bg`, `diff_add_word`, `diff_del_word`, `note_bg`, `scrim`, `shadow`, `highlight`, `glow`), `high_contrast` and `dark` | So the Mac app draws a custom theme exactly as the other apps derive it; the generated Swift `Palette` decodes this shape. Sent with `hello` and `themes.get`. The Swift `Theme` decodes it as `ThemePalette` and falls back to a built-in palette without it; a palette without `control`, `ink`, `diff_add_word`, `diff_del_word` and `note_bg` gets them from the built-in profile's rules. Not in the fixtures yet; the golden test leaves it out. A notification when the theme changes is not built. |
| A sandboxed Mac app | `attach.stage` with the file's bytes, or a security-scoped bookmark, in place of `path` | Files cross the pipe as paths because the app and the host share one computer and one user (section 7.8). Should the Mac app ever be sandboxed, `attach.stage` is the one method that changes. |
| Mock model scripts | `low host --stdio --mock FILE`, below | For the self-test and the integration tests (the host reads both forms). |
| The terminal program ends | notification `term.exit` `{"id":"20261127-0915-k3f9aq","reason":"gui"}` | `/gui` or `/tui` in the terminal view (`gui`), or `/quit`, Ctrl+D or Ctrl+C on an empty prompt (`quit`): the app shows the rich view. Before it the host has closed the terminal view and resumed the session's updates, so `term.close` is not needed (and does no harm). Sent by the host, after the reply to the `term.input` that ended it. A client that does not know it keeps the last picture; its next `term.input` answers `not_attached`, and F2 gets it back to the rich view. |
| Crossed-out text | `TermRun.a` bit 32 | The terminal program draws `~~text~~` crossed out. Sent by the host; a client that does not know the bit draws the text plain. |

### Mock model scripts

`low host --stdio --mock FILE` answers with scripted replies instead of real models, from
one of two forms (the reference is `crates/low-bridge/src/mock.rs`):

```json
{"models": [{"model": "local/granite-4.2-3b", "server": {"port": 41231}}], "replies": [{"text": "Hello from the mock model."}]}
```

or JSON lines, where empty lines and lines starting with `#` are skipped, a line with a
`model` member is a model, a string is a text reply, and any other line is a reply:

```
{"model": "local/granite-4.2-3b", "window": 32768, "server": {"port": 41231}}
{"thinking": "Let me look.", "text": ["Hello ", "**there**."], "delay_ms": 100}
{"tools": [{"name": "read", "input": {"path": "src/lib.rs"}}]}
{"echo": true, "repeat": true}
```

A model: `model` (`provider/model`), `window`, `read_tps`, `server` (`{port, ctx?, model?,
ready?}`, what the status bar shows), `open_delay_ms` (`session.open` takes this long; a
saved session shows `starting` meanwhile), `load_ms` (the model loads this long before its
first answer, as a local server starting would, with `loading` meanwhile), `vision`
(`true` or `false`: the mock provider lists the model with that capability, so its
sessions' `vision` says whether they read images; unset, it stays unknown), `pdf` (the same
for reading a PDF itself) and `error`
(`session.open` fails with it, as `open_failed`). A session that names no model gets `default_model` from config.toml, then
the first model listed, then `mock/demo`.

A reply, used in order by every session's model requests: `text` and `thinking` (a string,
or the pieces it streams in), `tools` or `tool` (`{name, input, id?}`; the next reply
answers the results), `echo` (answer with the user's last message), `chunk` (split pieces
into at most this many bytes), `wait_ms` (before the first piece), `delay_ms` (before each
later one), `reading` (`{total, cached?, steps}`: prompt-reading progress first), `error`
(the request fails), `stop` (`end_turn`, `tool_use`, `max_tokens`, `refusal`, `pause_turn`)
and `repeat` (this reply answers every request from here on). When the replies run out, a
request fails with "the mock script has no more replies".

A reply may carry `for`: a string that a request's first user message must contain for
the reply to answer it (a sub-agent's prompt, so several sub-agents running at once each
take their own replies); requests that match no `for` take the replies without one, in
order. (An older host ignores the member.)

## 17. Type names

The JSON is the contract; the type names differ a little per language.

| Wire | Rust (`low_bridge::wire`) | Swift (`LowProtocol`) |
|---|---|---|
| a method | `methods::SessionAttach` (`impl Method`), `Request::SessionAttach(AttachParams)` | `RPC.SessionAttach` (`RPCMethod`) |
| a notification | `Notification` | `HostNotification` (Foundation has `Notification`) |
| an error | `RpcError`, `ErrorKind`, `ErrorData` | `RPCError`, `ErrorKind`, `ErrorData` |
| `config.reload`'s result | `ConfigReloaded` | `ConfigReloaded` |
| `models.files`'s result | `RepoFiles`, `RepoFile` (from `low_types::overview`) | `RepoFiles`, `RepoFile` |
| `models.add_file`'s result | `ModelAdded` | `ModelAdded` |
| the raw line | `Envelope` | `Inbound` (parse), `RequestLine` (write) |
| `{}` | `Empty` | `Empty` |
| `session.visible`'s params | `SessionVisibleParams` (`ui.visible`'s are `VisibleParams`) | `SessionVisibleParams` |
| `session.agent_attach` | `AgentAttach`, `AgentAttached` | `AgentAttachParams`, `AgentAttached` |
| a model to choose | `ModelRow` (from `low_types`), `ModelRowSource` | `ModelChoice`, `ModelChoiceSource` |
| a memory plan | `MemoryPlan` (from `low_types::overview`) | `MemoryParts` |
| a session's problem, a remedy | `SessionProblem`, `MemoryRemedy` (from `low_types`) | `SessionProblem`, `MemoryRemedy` |
| config.toml that does not read | `ConfigProblem` (from `low_types`) | `ConfigProblem` |
| `hello`'s result | `Hello` | `Hello` |
| an MCP server, its tools | `McpServerInfo`, `McpToolInfo`, `McpState`, `McpScope`, `McpTransport`, `McpKeySource`, `McpProfile`, `McpCounts`, `McpPeer` (from `low_types`) | `McpServer`, `McpTool`, `McpState`, `McpScope`, `McpTransport`, `McpKeySource`, `McpProfile`, `McpCounts`, `McpPeer` |
| the sandbox's status | `SandboxStatus`, `SandboxKind`, `SandboxState`, `ProbeResult` (from `low_types`) | `SandboxStatus`, `SandboxKind`, `SandboxState`, `SandboxProbe` |
| Allow everything | `PermissionMode::AllowAll`, `ApprovalScope`, `Decision::AllowTool`, `AllowAllInfo` (from `low_types`), `ProjectParam` | `PermissionMode.allowAll`, `ApprovalScope`, `Decision.allowTool`, `AllowAllInfo`, `ProjectParam` |
| `app.check_updates`' result | `UpdateInfo` (from `low_types`) | `UpdateInfo` |
| updating LOW | `InstallUpdate`, `InstallKind`, `UpdateDone` (an `update` job's result), `UpdateResult` (`Hello.update`) (from `low_types`) | `InstallUpdate`, `InstallKind`, `UpdateDone`, `UpdateOutcome` |
| `app.diagnostics`' result | `Diagnostics` | `Diagnostics` |
| the usage history | `UsageRecord`, `CacheMiss`, `UsageKind`, `Billing`, `Rate`, `RateTier`, `UsageQuery`, `UsageRange`, `UsageGroup`, `SeriesUnit`, `SeriesBy`, `UsageSummary`, `UsageTotals`, `BillingTotals`, `UsageRow`, `UsagePoint`, `SeriesGroup`, `CacheMissRow`, `UsageRecordsQuery`, `UsagePage`, `UsageExportParams`, `UsageExported`, `ExportWhat`, `ExportFormat`, `UsageImportResult` (from `low_types`) | the same names |
| the price book | `PriceList`, `PriceRow`, `PriceOrigin`, `PricesInfo`, `PricesUpdated` (from `low_types`) | the same names |
| a pending entry | `PendingView::Approval { .. }` | `PendingView.approval(PendingView.Approval)` |
| a block | `Block { kind: BlockKind, spans }` | `Block` with `kind: BlockKind` |
| span style, run attributes | `u8` bits (`style::BOLD`, `attr::BOLD`) | `SpanStyle`, `TermAttr` (option sets) |
| the cursor | `Option<[u16; 2]>` | `TermCursor?` |
| term input | `TermInputParams { id, input: TermInput }` (flattened) | `TermInputParams` with `input: TermInput` |
| ids | `SessionId`, `ProjectId`, `ItemId`, `RequestId` (from `low-types`), `JobId` | `SessionID`, `ProjectID`, `ItemID`, `RequestID`, `JobID` |
| `SessionMeta` + `status` | `SessionRow { meta: SessionMeta, status }` (flattened) | `SessionRow` |
| a cell, its patches | `Cell`, `CellPatch` | `Cell`, `CellPatch` (`CellModel` in LowModels is the observable copy) |
| attached files | `StageParams`, `StageFile`, `Staged`, `StageOutcome`, `BlobParams`, `AttachPlanParams`, `AttachPlanned`, `PreviewParams`, `PathResult`, `TextParams`, `AttachTextPart`, `PageParams`, `AttachUsage`, `AttachSwept`, `AttachProgress`; `FileSend`, `StagedFile`, `FilePlan`, `Offer`, `FileTotal`, `FileCard`, `FileKind`, `InputLimits`, `Route` (from `low_types`) | the same names, but `AttachKind` (LowModels has a `FileKind` of the Review tab's) and `InputRoute`; `OfferID` |

In Swift every string enum has an `unknown` case and every tagged union an `unknown`
variant, for values from a newer host. `HostEvent` (in `LowClient.swift`) wraps the
notifications for the app and adds `disconnected(reason:stderrTail:)` and `reconnected`.
