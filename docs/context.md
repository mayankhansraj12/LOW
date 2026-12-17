# The context system

On a low-end machine the slow part of an agent is reading, not writing. A local 27B model
may write 12 tokens a second but read only about 120. Every file the agent opens costs
seconds, and re-reading a long conversation costs minutes. LOW's context system is built
around that cost. The same rules also keep cloud requests cheap: cached input costs a
fraction of fresh input.

## Append-only epochs

A request is always `system prompt + tools + the conversation since the epoch started`.
Inside an epoch nothing that was already sent changes: new messages, tool results and
reminders are only ever added at the end. So:

- llama-server reuses its KV cache and reads only the new tokens. On a real session, 92%
  of prompt tokens came from the cache.
- Anthropic's prompt cache keeps hitting, and its newer models, which reject edited
  history, stay valid.

Each provider caches in its own way, and LOW uses each one's standard mechanism.
llama-server is sent `cache_prompt` and keeps the prefix in its slot's KV cache. Anthropic
requests carry `cache_control` breakpoints on the two parts of the system prompt and the
conversation. OpenAI caches the longest prefix it has seen on its own, through the API key
and the ChatGPT plan alike. LOW sends it `prompt_cache_key`, a hash of the session id that
names no user, so a session's turns reach the same cache. If a route refuses the key, LOW
drops it once and does not send it again. Every route's cached-token count feeds the
context meter's "cache read". [caching.md](caching.md) has the prefix in order, each
provider's markers, and how a miss is named.

The system prompt comes in two parts. The first is the profile's own text, the same for
every project, session and day, so one cache entry serves them all. The second holds the
environment line (working directory, OS, shell, date), extra instructions and memory. What
reasoning shows (`[ui] reasoning`), the cache lifetimes (`[cache]`), the provider's own
tools (web search, below) and the top-level effort are fixed for the epoch too. An effort
change inside it rides as a control message just before the next user message, on the
models that take one; elsewhere it changes the top of the request, and LOW says once that
the conversation will be read again.

Notes for the model, such as a permission-mode change, a new pin, a line added to
`LOW.md`, a warning about repeated tool calls or the reminder to say what it is doing, ride
on the next message instead of being edited into the system prompt.

**Steering.** A message sent with Send now (Enter on a queued message in the terminal)
while a turn runs does not wait for the turn to end. If the model is running tools, the
text rides on that step's results, in the same message as them, and the model reads it
with its next request. If the model is writing its last answer, or the turn is
interrupted, the text becomes the next message. With nothing running it is an ordinary
message. A queued message that is sent now leaves the queue at once; one with images or
files waits for the turn to end.

**Pictures.** A picture is an attached file (below). It goes only to a model that reads
images: LOW knows a Claude model's capabilities from its own table, and asks another
model's provider once, when the first file comes. When the model does not read images,
the picture waits in the tray with "Choose another model" or "Remove", and nothing is
sent. A server's model can be marked as reading pictures with `vision = true` in its
provider's `models` list ([attachments.md](attachments.md#settings)).

**Attached files.** A message's files ([attachments.md](attachments.md)) come first, in
the order they were added, each after a line LOW writes (`[#6.f1] report.pdf (PDF, 12
pages)`), then the text. Logs hold each file by its hash; the bytes are read from LOW's
store just before a request, and the same file goes the same way on every request of the
epoch, so the cached prefix holds. They are sent with every request of the epoch, which
caching makes cheap in tokens; for bytes, a big PDF goes as its text unless you ask for
the original. On Anthropic the newest message with a file carries a fourth cache
breakpoint at the long lifetime, so reading an answer for a while does not make the next
question pay to write the file again. A change of model starts a new epoch, and each file
is sent in the forms the new model takes.

**Web search.** Cloud models that offer their provider's own web search get it, as a
tool the provider runs: Anthropic's `web_search`, and on the ChatGPT plan route OpenAI's
hosted `web_search` once `[providers.<id>] web_search = true` (it is off there until you
set it). It is never offered to local models. `[tools] web_search = false`,
`[providers.<id>] web_search = false`, a profile whose tool list leaves it out, or a
`deny = ["web_search"]` rule turns it off. The search results come back as blocks LOW
does not read and sends back unchanged. When the provider pauses a long search
(`pause_turn`), LOW sends the same conversation again, with no new message, and the
provider carries on. Whether it is offered is fixed for the epoch, since the tool list is
part of the prefix; [web-search.md](web-search.md) has the rest.

A new epoch starts only for an explicit reason: compaction, `/clear`, `/memory reload`
when the files changed, a change of model, or a reasoning change on a local model (its
template reads it). `/rewind` cuts the conversation back to an earlier turn, which leaves
everything before that point cached.

## Budgets sized to the model

Every tool result is capped before it enters the conversation:

- **Local models:** what the model reads in about 15 seconds, measured from llama-server's
  timings, between 600 and 4,000 tokens.
- **Cloud models:** 10,000 tokens.

Either cap is also held to a quarter of the room left in the window (never below 600
tokens), so one result cannot fill what remains.

Output over the cap keeps its first and last lines (mostly the end for shell commands,
where errors land), and the rest is saved to a file in the session folder:

```
… [1,240 lines (~18,600 tokens) omitted to save context. Full output saved to
  …/spill/0003-bash.txt — read it with offset/limit or grep it.]
```

The model can then page through it with ranged reads (`read` with `offset`/`limit`) or
`grep`. Reading the same unchanged lines twice in one epoch returns a one-line stub
instead of the text again.

**Images in your folder.** When the model reads an image file with `read` (PNG, JPEG, GIF
or WebP), it gets the image itself with a line of its facts (`chart.png: image (245112
bytes, 3000×2000, shown at 1344×896).`), made smaller to what its route takes, as an
attached image is ([attachments.md](attachments.md)); the smaller copy is made in LOW's
store. A model that does not read images gets the facts and a line saying it cannot see
the image; a file over `[attachments] max_file_mb` gets the reason it was not shown. The
image the model was sent stays with its tool result in the conversation log, as an
attached image that `recall` reads back does, so a resumed chat sends it again; a model
that reads no images (after a change of model) is sent a line in its place. Sub-agents
read images the same way. An image in a tool result counts as about 1,500 tokens until
the provider reports the request.

## Compaction

When the conversation reaches 90% of the window (80% for cloud models), LOW compacts it.
The window here is the model's own less the room kept for its answer: the output budget
(32,000 tokens for a Claude model, 8,192 for other cloud models, `--max-tokens` when
given), at most a fifth of the window; a local model keeps at most 8,192. A cloud model's
window is counted as at most 200,000 tokens (`cloud_max_tokens`), whatever the model
allows.

1. The model writes a summary of the conversation so far.
2. A new epoch starts with your pinned notes, the summary, the todo list and the list of
   files attached earlier. The system prompt, with the memory files, stays as it was.

The notice gives the price up front ("Compacting 58000 tokens (summary first, then ~40s
to re-read the result)."). `/compact` does it on demand; `auto_compact = false` in
`[context]` turns the automatic one into a suggestion.

A route that refuses a request for its size (the ChatGPT plan route takes about 1 MiB)
also leads to compaction. The summary request must fit where the conversation did not, so
in that request only, each tool output over 4 KB is cut to its handle (`[#6.3]`) and first
lines, and images and attached files become a line saying one was there. The conversation
itself keeps them, and the model can read a cut output back with `recall`.

Attached files do not carry into the new epoch. The summary ends with a list LOW writes,
not the model ("Files attached earlier are not sent again. Read one with recall:" and a
line per file), and the notice adds "3 files are no longer sent; LOW reads them again when
it needs to." The model reads one back with `recall #3.f1`, a page range
(`#3.f1:p3-5`) or lines (`#3.f1:120-140`); "Attach again" in the Context tab puts one back
in the message box.

## Keeping things in view

- **Memory files.** Your global `LOW.md` (in LOW's config folder: `~/.config/low/LOW.md`
  on macOS and Linux, `%APPDATA%\low\LOW.md` on Windows), then `LOW.md` (or `AGENTS.md`) in each folder from the repository's
  root down to the session's folder, then a private `LOW.local.md` in the session's
  folder, and any files the session's profile names ([profiles.md](profiles.md)). They
  are read when the session starts and sit in the system prompt of every epoch, within a
  budget: 2,000 tokens for a local model, 8,000 for a cloud one; past it, the later files
  are cut. A line `@path` imports another file (three levels deep at most); in a folder
  you have not trusted ([trust.md](trust.md)) only your global file imports.
  `/memory reload` reads them again (a new epoch when they changed), and so does a change
  of model. `# some note` in the composer appends `- some note` to `LOW.md` in the
  session's folder and tells the model with your next message.
- **Pins.** `/pin <text>` keeps a note in front of the model for the rest of the session,
  across compactions. `/unpin <n>` drops one, and the later pins move up a number.
  `/context` lists them by number, and so does the app's Context tab, where each has an
  Unpin button.
- **Mentions.** `@src/main.rs` or `@src/main.rs:10-40` in a message attaches that file or
  range. A mention of a picture, a PDF or an Office file attaches the file itself, as the
  add menu does.

## Seeing it

`/context` shows what fills the window, by category (system prompt, tool definitions,
memory and summary, pins, your messages, replies, reasoning, tool results) and by largest
item; for local models it also shows how much is cached on the server, the measured
reading speed and how long re-reading everything would take. `/files` lists the attached
files with their tokens, and the apps' meter counts them as "Attached files". The meter in the status bar
takes the warning colour at 70% and turns red at the compaction point.

## Settings

Settings › Context, in the apps and in the terminal (`/settings context` or
`low settings context`), has a row for each of these. A trusted project can set them too,
in `.low/settings.toml` or `.low/settings.local.toml`; when you change one for a project
in Settings, LOW writes it to `.low/settings.local.toml` only ([config.md](config.md)).

| Row | Key | Default |
|---|---|---|
| Compact automatically | `[context] auto_compact` | `true` |
| Warn at | `[context] warn_pct` | 70 (%) |
| Compact at, local models | `[context] compact_pct_local` | 90 (%) |
| Compact at, cloud models | `[context] compact_pct_cloud` | 80 (%) |
| Longest tool result, local models | `[context] max_read_secs_per_result` | 15 (s) |
| Longest tool result, cloud models | `[context] cloud_result_cap` | 10000 (tokens) |
| Largest window for cloud models | `[context] cloud_max_tokens` | 200000 (tokens) |
| Memory files | `[memory] files` | `["LOW.md", "AGENTS.md"]`, the first found in each folder |
| Memory budget, local | `[memory] budget_local` | 2000 (tokens) |
| Memory budget, cloud | `[memory] budget_cloud` | 8000 (tokens) |

The context limits apply to an open session at once; the memory settings from its next
epoch. The same page holds the `[cache]` lifetimes ([caching.md](caching.md));
[config.md](config.md) has every key.
