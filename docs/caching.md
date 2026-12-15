# Prompt caching

Every provider LOW talks to can skip reading a prompt it has seen before. Cached input
costs a tenth of fresh input on Anthropic, a quarter or less on OpenAI. On a local
server, it saves the seconds spent reading. A prompt is cached as a prefix: from the
first byte that differs, everything is read again. LOW keeps that point as far back as it
can, says when it moves, and tells you why.

[context.md](context.md) covers the epochs this rests on.

## The prefix, in order

Providers read `tools → system → messages`. LOW sends them from the most stable part to
the least:

| # | Part | Changes when | Anthropic marker |
|---|---|---|---|
| 1 | Tools: LOW's own (the built-ins, `task` and `skill`) sorted by name, then MCP tools sorted by server and name | A new epoch | none of its own |
| 2 | System part A: the profile's base prompt | A LOW release, another profile | BP1, `[cache] stable_ttl` (1 hour) |
| 3 | System part B: the environment line, extra instructions, the skills index, memory | The project, the day, `/memory reload` | BP2, `stable_ttl` |
| 4 | The epoch's messages, append-only | Never inside an epoch | BP3, top-level automatic `cache_control`, `[cache] tail_ttl` (5 minutes) |

An MCP server that changes its tools in the middle of an epoch does not change the list
the epoch sends: the session says the server's tools changed, and the new list comes with
the next epoch ([mcp.md](mcp.md)).

Part A is the same for every project, session and day, so all of them read one entry.
The date sits in part B, after BP1: a new day costs only part B. A one-hour entry must come
before five-minute ones, and does. The fourth breakpoint (BP4) goes on the newest user
message that carries an attached file, at `stable_ttl`: a conversation is re-sent with its
files on every request, and someone who reads an answer for ten minutes then pays a cache
read for the PDF, not a second write. It moves to a later message that brings another file
([attachments.md](attachments.md)).

A release that changes the tools or the prompt changes them once, for everyone. The release
with background commands is one: `bash` has a new description and a `background`
property, `bash_output` and `bash_kill` join the list wherever `bash` is (on local models
too; sub-agents never get them), and on Windows the environment line in part B ends with
one sentence on how the session's shell takes commands (none for bash on macOS and Linux).
A conversation started before the update reads its whole prompt again on its first
request after it. That request is the first since LOW started, so it is not counted as a
miss; every request after it reads back as before.

```toml
[cache]
stable_ttl = "1h"   # the tools and system prompt; "5m" for one-shot use
tail_ttl = "5m"     # the conversation; "1h" if you pause long between messages
```

Each takes `"5m"` or `"1h"` (`"short"` and `"long"` work too). Since a one-hour entry
must come first, a `tail_ttl` of `"1h"` makes the stable part one hour too.
A one-hour write costs more than a five-minute one, and both cost more than a read
([usage.md](usage.md) counts the longer writes apart).

Where the lifetimes apply:

| Route | How it caches |
|---|---|
| Anthropic | the breakpoints above, with `[cache]`'s lifetimes |
| OpenRouter, `anthropic/*` models | the same breakpoints as Anthropic's `cache_control` |
| OpenAI's API (Chat Completions) | OpenAI caches prefixes on its own; LOW sends the session's `prompt_cache_key` so its requests reach the same cache |
| The ChatGPT plan (Responses) | the same: implicit caching and `prompt_cache_key` (below) |
| llama-server | its own KV cache, which LOW asks it to keep (`cache_prompt`) |
| Other OpenAI-compatible servers | whatever the server does; LOW sends no cache fields they might refuse |

`[cache]` changes only the first two rows.

On the Responses route (the ChatGPT plan), the system prompt is not sent as top-level
`instructions`. It opens `input` as a developer message, the same bytes on every request
of the epoch. OpenAI's prompt-caching guide says: "In the Responses API, models starting
with GPT-6.2 append top-level instructions after input and bill those tokens at the
uncached input rate, even on a cache hit. Put reusable instructions in the first developer
message in input." The route takes developer messages and refuses only `system` items.
So the system prompt is part of the prefix the route caches, right after the tools.

## What is frozen for an epoch

Inside an epoch no byte already sent changes. Besides the tools and system prompt, these
are fixed when the epoch starts:

- **What reasoning shows** (`[ui] reasoning`): a change applies from the next epoch, as a
  thinking display change may make the provider read everything again.
- **The cache plan** (`[cache]`).
- **The top-level effort**, fixed by the epoch's first request.

Settings you change in the middle of an epoch that touch any of these wait for the next
one. Reminders (a mode change, a pin, the narration nudge) ride on the next user or
tool-results message. A queued message, or one you send while tools run, is a new
message at the end. `/rewind` cuts the end off, and everything before the cut stays
cached.

## Effort changes

Changing the effort at the top of a request makes the provider read the whole
conversation again (Anthropic documents it, and OpenAI's guide says the same of
`reasoning.effort`). So inside an epoch, LOW sends the change as a **control message**
just before your next message, and the top stays as it was. It stays in that place in
every later request, so the conversation is replayed exactly as it was sent:

| Route | Control message | Models |
|---|---|---|
| Anthropic | `{"role": "system", "content": [], "output_config": {"effort": "low"}}`, beta `mid-conversation-output-config-2026-07-01` | Fable 5.2 and 5.1, Mythos 5.2 and 5.1, Opus 5.5 and 5, Sonnet 5.5, Haiku 5.5 |

Elsewhere, and when turning reasoning off or back to the provider's default, the change
goes at the top. That includes the ChatGPT plan route: OpenAI's Responses API has a
`configuration_update` item for this on GPT-6 and later, but plan models refuse it, so
LOW never sends it there. LOW says so once a session: "Effort changed: this model reads
the whole conversation again on the next request (48K tokens at full price, about
$0.19)." The request is recorded as a miss with reason `effort`. On a local model, the
template reads the effort, so a change starts a new epoch ("Reasoning changed: the
conversation will be re-read (~12s)."). If a route refuses the control message, the
adapter folds the change into the top level from then on.

## Measuring it

Each request's usage record ([usage.md](usage.md)) carries:

- `cache_expect`: the prompt of the previous request in the same epoch and model, which the
  provider should now hold. It is 0 for the first request, across epochs and models, and on
  a local server, whose KV cache serves whoever else uses it.
- `cache_miss`, when the request read back less than 80 % of that, with why. LOW checks
  the causes in this order and names the first that applies:

  | Reason | Means |
  |---|---|
  | `tools` | the tool list changed |
  | `system` | the system prompt changed |
  | `rewind` | `/rewind` cut the conversation |
  | `files` | an attached file was removed from LOW or is missing, so the conversation reads differently |
  | `effort` | the effort changed at the top of the request |
  | `expired` | longer than `tail_ttl` since the previous request |
  | `unknown` | none of these |

  Nothing is expected across epochs or models, so those never count as misses.

`unknown` is the alarm: nothing LOW did explains it. Inside a session, the first miss of
each reason is one quiet notice: "Cache missed (effort changed): re-read 48K tok, $0.19"
(the price only on a metered model, when it comes to a tenth of a cent or more). An
`unknown` miss is said in plain words instead: "The provider did not reuse the cached
prompt this time (re-read 48K tokens, $0.19)." A sub-agent's misses are recorded but not
announced. `low doctor` lists the last ten `unknown` misses of the usage history, and the
Usage screen's Cache health card counts the misses by reason. A turn's stats carry its
cached share (`cached_pct`), which the reply's foot and the status lines show as
"input 8.1K · output 412 · 97 % cached".

On the ChatGPT plan, `unknown` misses happen without any change on LOW's side. Captured
bodies are byte-stable; hits reuse entries written one to eleven requests earlier, and
requests seconds apart miss everything. The server is not routing a session's requests to
the machine that holds its entry, and LOW cannot change that, so the plan route shows no
notice for an `unknown` miss (the usage record still names it, and Cache health counts
it). The plan route also reports no cache writes, and LOW sends it no cache options: no
`prompt_cache_options`, explicit breakpoints or `configuration_update` items, which plan
models refuse. It caches on its own (implicit mode, `prompt_cache_key`).

The plan route's usage leaves `cache_write_tokens` out, so its records say the writes are
unreported (`cache_write_reported = false`) and the apps show "—" for them, not 0.

## Web search

Where web search is offered ([web-search.md](web-search.md): `[tools] web_search`,
`[providers.<id>] web_search`, the profile, the permission rules and the model all allow
it), the provider's own search tool goes after LOW's tools, at the same place in every
request of the epoch, so it costs one change of the tool list at an epoch's start and none
after:

| Route | Tool |
|---|---|
| Anthropic | `{"type": "web_search_20260209", "name": "web_search"}` on models with dynamic filtering (Fable, Mythos, Opus 4.6 and later, Sonnet 4.6 and later); the basic `web_search_20250305` on the others, such as Haiku 5.5. Code execution is never declared beside it |
| The ChatGPT plan (Responses) | the built-in `{"type": "web_search"}`, after LOW's tool namespace; off until you set `[providers.<id>] web_search = true` |

The search's blocks (`server_tool_use` and `web_search_tool_result` on Anthropic,
`web_search_call` items on Responses) are kept as they came and sent back byte for byte,
so a conversation that searched stays a prefix of the next request. A search that fails
answers HTTP 200 with an error inside its result; LOW passes it on, and the search's row
reads "Web search failed · search limit reached" (for `max_uses_exceeded`). A turn the
server paused (`pause_turn`) is sent again as it stands, with no extra message. Local
models are never offered it, and neither are OpenAI's API and other OpenAI-compatible
servers, whose route has no hosted search. A plan model that refuses the tool has it
dropped once, remembered (below), with the note "ChatGPT plan: web search is not
available for this model."

## Large requests on the ChatGPT plan

The plan route refuses an uncompressed body over about 1 MiB, and one long session can
pass that (1.4 MB is a real one). So a body over 768 KiB goes out zstd-compressed with
`content-encoding: zstd`; it decodes to the same bytes, so caching is unaffected. Bodies
under 768 KiB are sent exactly as before. If the route ever refuses the encoding, LOW
says so once, remembers it, and sends plain from then on. A body still over 1 MiB as sent
is not sent at all: the engine compacts the conversation, as for a context overflow (an
HTTP 413 is treated the same way).

```toml
[providers.chatgpt]
body_encoding = "none"   # never compress (the default is "auto")
```

The same key works for another ChatGPT account (`[providers.chatgpt-<name>]`). It changes
nothing on other providers.

## Refusals kept

When a route refuses an optional field (`include`, `reasoning.summary`,
`prompt_cache_key`, the cache options, `configuration_update`, the plan's hosted web
search, Anthropic's progress notes or per-message effort, the compressed body), LOW
leaves it out from then on, with one notice. It also writes it to `refusals.toml` in
LOW's state folder (`~/.local/state/low/refusals.toml`; [files.md](files.md)), by
provider, model and field, so the next session and the next process start without it and
spend no failed request. The file carries LOW's version: after an update every field is
asked for once more. Delete the file to have every field asked for again now.

## The standing check

`crates/low-core/tests/cache_prefix.rs` runs one scripted session through tool loops
(parallel calls, reasoning with and without words), a mode-change reminder, an effort
change, a queued message, a rewind, a message with an image, a message sent while tools
run, a skill load, and settings read again in the middle of an epoch. On the Anthropic
route the session also searches the web, and the server pauses that turn. It runs with
the real Responses (ChatGPT plan) and Anthropic adapters against a scripted server on
`127.0.0.1`, and with the Chat Completions builder on the same requests. For each
consecutive pair of request bodies, with cache markers removed, it checks that:

- the body outside its message list is byte-equal (on the plan route, apart from the
  effort at the one effort change);
- the old list is an item-for-item prefix of the new one (the rewind: up to the cut);
- the cache key is present and the same (`prompt_cache_key`; Anthropic's markers);
- the cache writes the server reports reach the usage events.

The server plays an ideal cache: it reports the longest prefix it saw before as read.
The session must read at least 80 % of its prompt tokens back, and the records must show
no `unknown` miss. A feature that rewrites history fails this test. Run it with
`cargo test -p low-core --test cache_prefix`.
