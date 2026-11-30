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
tools (web search, below) and the top-level effort are fixed for the epoch too. An effort change inside it rides as a control message
just before the next user message, on the models that take one; elsewhere it changes the top of
the request, and LOW says once that the conversation will be read again.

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

**Images.** A message's images (PNG or JPEG, at most 5 MB each) go to the model before
its text. They are sent only to a model that takes them: LOW knows a Claude model's
capabilities from its own table, and asks another model's provider once, when images
first come. A model known to take none gets no message, and a notice says why. A model
nobody knows is sent them, and its provider decides.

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
tool the provider runs: Anthropic's `web_search` today. It is never offered to local
models, nor on the ChatGPT plan route for now. `[tools] web_search = false`, a profile
whose tool list leaves it out, or a `deny = ["web_search"]` rule turns it off. The search
results come back as blocks LOW does not read and sends back unchanged. When the provider
pauses a long search (`pause_turn`), LOW sends the same conversation again, with no new
message, and the provider carries on.

A new epoch starts only for an explicit reason: compaction, `/clear`, `/memory reload`,
a change of model, or a reasoning change on a local model (its template reads it). `/rewind` cuts the conversation back to an earlier
turn, which leaves everything before that point cached.

## Budgets sized to the model

Every tool result is capped before it enters the conversation:

- **Local models:** what the model reads in about 15 seconds, measured from llama-server's
  timings, between 600 and 4,000 tokens.
- **Cloud models:** 10,000 tokens.

Output over the cap keeps its first and last lines (mostly the end for shell commands,
where errors land), and the rest is saved to a file in the session folder:

```
… [1,240 lines (~18,600 tokens) omitted to save context. Full output saved to
  …/spill/0003-bash.txt — read it with offset/limit or grep it.]
```

The model can then page through it with ranged reads (`read` with `offset`/`limit`) or
`grep`. Reading the same unchanged lines twice in one epoch returns a one-line stub
instead of the text again.

## Compaction

When the conversation reaches 90% of the window (80% for cloud models), LOW compacts it:

1. The model writes a summary of the conversation so far.
2. A new epoch starts with the summary, your pinned notes and the memory files.

The notice gives the price up front ("Compacting 58,000 tokens (summary first, then ~40s
to re-read the result)"). `/compact` does it on demand; `auto_compact = false` in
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

- **Memory files.** `LOW.md` (or `AGENTS.md`) in the repository, from the root down to the
  current folder, plus a global `LOW.md` and a private `LOW.local.md`, load at the start
  of every epoch. `# some note` in the composer appends a line to the project's `LOW.md`,
  and `/memory reload` re-reads them.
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
item; `/files` lists the attached files with their tokens, and the apps' meter counts them
as "Attached files". For local models it also shows how much is cached on the server, the measured
reading speed and how long re-reading everything would take. The meter in the status bar
turns yellow at 70% and red at the compaction point.

Settings are under `[context]` and `[memory]` in [config.md](config.md).
