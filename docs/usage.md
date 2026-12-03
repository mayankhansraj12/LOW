# Usage history

LOW keeps the tokens of every model request on this computer, with its cost when a price
applies. The app's Usage screen, the terminal's Usage page (`/usage`, or `low settings
usage`) and `low usage` read it. Nothing is sent anywhere, and the history is kept until
you delete it ([privacy.md](privacy.md)).

Costs are estimates from list prices. Your provider's invoice is what you pay.

## What is kept

One record per model request:

- when it ended, and the local day it is filed under;
- the session, its request number and turn, and for a sub-agent the session that ran it
  and the sub-agent's task (`agent`), which tells it from the sub-agents that ran beside it;
- the project folder, the provider and model asked for, and the model that answered when
  it was another;
- what it was for: a turn, a compaction, a sub-agent, a pre-warm or a benchmark;
- who pays: `metered` (per token), `plan` (a ChatGPT plan) or `local` (this computer or a
  local server);
- the tokens: fresh input, read from the cache, written to the cache (and the part written
  with the longer lifetime), output (and the part spent reasoning);
- the cost and the id of the price it was costed at; for a ChatGPT plan, what it would
  have cost at OpenAI's API price, kept apart and never added to a cost;
- how long it took, the time to the first token, and the attempts that failed first;
- what it was expected to read from the cache (the previous request's prompt in the same
  context and model), and, when it read less than 80 % of that, why: the cache expired,
  the effort, tools or system prompt changed, a rewind cut the conversation, an attached
  file was removed, or a cause LOW does not know ([caching.md](caching.md#measuring-it)).

A session's title is never kept here: it is the first line of a prompt. The views read
titles from the sessions themselves.

A request that the provider did not fully report (an interrupt, a failure mid-answer, a
server that reports nothing) is kept as `partial`. A request whose attempts all failed to
start is not kept: it was not billed.

## Where

`~/.local/state/low/usage/` (`$XDG_STATE_HOME/low/usage/` when that is set,
`%LOCALAPPDATA%\low\state\usage\` on Windows, `$LOW_HOME/state/usage/` with `LOW_HOME`;
[files.md](files.md)). The ledgers are written readable only by you:

| File | Holds |
|---|---|
| `2026-11.jsonl` | Every request of that month, one JSON line each. The history itself. |
| `2026-11.idx.json` | The month's totals by day, session, project, model, kind and class. Rebuilt from the ledger at any time. |
| `prices.jsonl` | Every price a request was costed at, so an old cost can be explained. |
| `prices-fetched.toml` | The price table "Check for latest prices" saved, if it ran. |
| `import.json` | Older sessions were read in (see below). |

Each session's own log also keeps its requests, so a lost ledger can be recovered from the
logs.

Writing costs two appends of one line per request: no read, no lock, no thread, no timer.
Reading folds only the lines added since the last read into the month's totals: a second
look at the same range reads no ledger at all. On a history of 100,000 requests a year's
totals take about 16 ms once they are in memory, and about 60 ms for a new reader.

Several LOW processes may write the same month's file at once. A line that does not parse
(a torn write, a hand edit) is skipped and counted; `low doctor` says how many.

`[usage] record = false` in config.toml stops the history ([config.md](config.md)). Each
session's log still keeps its requests.

To delete the history, delete the folder. Each session's log still holds its own
requests, so the next `low usage` or Usage screen reads them in again (as it does for
older sessions, below); to forget them for good, delete those sessions too.

## Older sessions

Sessions saved before LOW kept each request have only their turns' totals. The first time
a Usage screen opens (in the app or the terminal), or `low usage` runs, LOW reads them in
once: each such turn becomes one record marked approximate, on the day the session was
started or resumed, with the turn's request count. Its cost is what the session showed.
These rows carry an "Approximate" chip. `low usage` shows a progress line while it reads
them, and then how many sessions and requests it added.

Reading them in again (`low usage rebuild --from-logs`) adds only what is missing, so
nothing is counted twice. It also puts back any request a session's log holds that the
ledger lost. The short `/usage` report (below) never reads older sessions in; until
something has, it says "Older sessions are not counted yet: run `low usage` once."

## `low usage`

```
low usage [--day | --week | --month | --year | --all] [--from DATE] [--to DATE]
          [--by day|week|month|project|model|provider|kind|session]
          [--project PATH] [--model PROVIDER/MODEL] [--provider ID] [--kind KIND] [--session ID]
          [--records] [--reprice] [--format table|json|csv]
low usage prices  [--format table|json|toml] [--update]
low usage rebuild [--from-logs]
```

- Ranges roll back from today: `--day` is today, `--week` the last 7 days (the default),
  `--month` 30, `--year` 365, `--all` everything. `--from` and `--to` (`YYYY-MM-DD`, both
  included; `--to` defaults to today) set the range instead.
- Rows are grouped by model unless `--by` says otherwise. `--by week` groups by ISO week
  (`2026-W48`), `--by month` by calendar month. `--by session` counts a sub-agent's
  requests under the session that ran it.
- `--project .` is the current folder. `--model` (or `-m`) takes `provider/model`.
  `--session` is a session and its sub-agents. `--kind` is one of `turn`, `compaction`,
  `sub-agent`, `prewarm` and `bench`.
- `--records` lists the requests themselves, newest first.
- `--reprice` shows what the same tokens cost at today's prices ("Cost now"), with the
  recorded cost beside it where they differ. It covers at most 366 days.
- `--format json` prints the summary the protocol's `usage.summary` returns (or, with
  `--records`, the records as the ledger keeps them),
  and `--format csv` one line per row (or record) with these columns:
  `key,label,billing,requests,retries,input,cache_read,cache_write,output,reasoning,wall_ms,cost_usd,api_equiv_usd,unpriced,approx,partial`.
  A money cell nobody had is empty.

```
Usage, 23 to 29 Nov 2026 · all projects · prices as of 29 Nov 2026 (shipped with LOW)
Model                      Requests  Input  Cached  Output        Time  Cost
anthropic/claude-opus-5-5       289   3.3M    3.1M     52K      58 min  $2.45
chatgpt/gpt-6.2-sol              64   620K    580K     41K      19 min  Plan · ~$0.548
local/bonsai-2.5-27b             47   1.9M       0     88K       8 min  Local
openai/gpt-x                     12   120K       0      4K       2 min  no price
Total                           412   5.9M    3.7M    185K  1 h 27 min  $2.45 · 12 requests have no price
96 turns · 63K per turn · $0.026 per turn
Cache writes: — for 64 requests whose route does not report them.
12 requests have no price: add a [[prices]] row to config.toml (`low usage prices`).
Included in your ChatGPT plan: 620K input, 41K output · about $0.548 at API prices
Local: 1.9M input, 88K output
62 % of input cached · 6 avoidable misses · $1.08 re-read
Costs are estimates from list prices as of 29 Nov 2026. Your provider's invoice is what you pay. Usage is kept on this computer.
```

A row rebuilt from an older session ends in "(approximate)". When some ledger lines could
not be read, a line says how many. With nothing in the range, the table says "No usage
yet."

"Input" counts every input token (uncached, cached and cache writes); "Cached" is the part
that was cached; "Output" is output, reasoning included.

A turn is one message of yours and everything the model did for it. LOW counts one each
time a session's turn number changes as it reads the ledger, so records from before it
counted turns count too, and the per-turn line divides the range's input and output (and
its cost, when it has one) by them. A sub-agent's or a compaction's requests start no
turn. The ChatGPT plan does not say what it wrote to its cache, so its requests show "—"
for cache writes, not 0.

The cache line is the first line of the Usage screen's Cache health card, in the same
words: the share of the range's input that was cached (cached tokens over all input
tokens, rounded down), the requests that missed it, and what reading their prompt again
cost at the model's input price (in tokens when no price applies, as on a ChatGPT plan).
A range with nothing cached or expected to be (a local model) has no cache line.

`low usage rebuild` folds every ledger again from its first line; it reads only the
ledgers, and `--from-logs` also reads every session log again for what the ledgers lack.
`low doctor` prints the folder, its size, the requests, the skipped lines, the prices' date
and the problems of your price rows, and lists the last ten cache misses LOW could not
explain.

## `/usage` in a session

`/usage [day|week|month|all|session]` (`week` when bare; `today` works for `day`) opens the
Usage page of the terminal's Settings on that range, and the Usage screen in the apps.
`/usage session` opens this session's requests.

Where there is no Usage page to open, `/usage` prints a short report in the transcript
instead: the range's totals, the top five models, this session's line, and the line
"Costs are estimates from list prices. Your provider's invoice is what you pay."

## Prices

Prices are per million tokens in USD, Standard tier. They come from, in this order:

1. a `[[prices]]` row in config.toml naming the provider (its name in `[providers]`);
2. a `[[prices]]` row naming its type (`anthropic`, `openai`, `openai-compatible`, ...);
3. the table "Check for latest prices" saved, when it is newer than LOW's own;
4. LOW's own table (`crates/low-core/src/prices.toml`), each row with the day its official
   page was read and the page.

Within each, the model that answered wins over the one asked for, and an exact id over the
longest `*` prefix. Nothing matching is "no price", never a guess. See
[config.md](config.md) for the row's keys; `low usage prices --format toml` prints every
row in that form, to copy into config.toml.

`low usage prices` lists every row with where it comes from: `yours` (config.toml),
`fetched`, or `LOW` (the shipped table). `--format json` prints the same list as the
protocol's `usage.prices`.

- A ChatGPT plan is "Included in your ChatGPT plan". Its requests also get what they would
  have cost at OpenAI's API price for the model that answered, shown apart ("about $0.31 at
  API prices") and never added to a cost.
- A model on this computer, the mock, or an OpenAI-compatible server on a loopback address
  is "Local": no money.
- An OpenAI request whose prompt is above 272,000 tokens has no price: the long-context
  price could not be confirmed.
- A few ids LOW can select have no confirmed price on the provider's page and are left out
  on purpose (Anthropic's fallback ids `claude-opus-5` and `claude-fable-5-1`, and
  `o4-mini`): they show "no price" until you add a row.
- A recorded cost never changes. "Current prices" (the Usage screen) and `--reprice` show
  what the same tokens cost now.

LOW's prices say "as of" the newest row's date, and past 180 days add "They may have
changed."

### Check for latest prices

"Check for latest prices" (the Usage screen's Prices dialog, the palette, `low usage prices
--update`) is meant to ask LOW's own repository for a newer `prices.toml`. This release has
no address for it yet, so it is disabled everywhere and says "Price updates are not set up
in this build." (`low usage prices --update` exits with status 1); nothing is ever
fetched. To change a price now, add a `[[prices]]` row. Once it has an address, it works
like this:

- only when you ask: never at start, on a timer or in the background;
- one `GET`, with `User-Agent: low` and nothing else of this computer, no redirect
  followed, at most 15 seconds and 256 KB;
- the answer must pass the same checks as LOW's own table, every row dated and with an
  `https` page, and be no older than it; otherwise nothing changes and the reason is shown;
- it is saved as `prices-fetched.toml`, and the result says what changed: "3 prices
  changed, 2 added."

## Protocol

The apps read the history with `usage.summary`, `usage.records`, `usage.export`,
`usage.prices` and `usage.update_prices`, and read older sessions in with the
`usage_import` job ([bridge-protocol.md](bridge-protocol.md)).

A summary also carries the figures of the Usage screen's tiles and Cache health card:

- `cache_expect`, the tokens the requests expected to read from the cache; `saved_usd`,
  what reading from the cache saved against the full input price (priced metered
  requests, at today's price of the model); `ttft_ms`, the mean time to the first token;
  `out_tps`, output tokens per second of writing (after the first token).
- `cache_misses`: the misses by reason, most tokens first, with the tokens read again and
  what that cost.
- With `series_by` (`model`, `project` or `kind`), the chart is stacked: `series_groups`
  names the five largest groups of the range (by cost, a plan at its API price, then by
  tokens) and `other` for the rest, and each bar's `groups` splits it in that order.
- `unit` asks for a bar size: `hour` over at most 2 days (read from the ledger, keyed
  `2026-11-29T09` in local time), `day` over at most 731 (the calendar); a longer range is
  refused.
