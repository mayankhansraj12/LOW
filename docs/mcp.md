# MCP servers

LOW can offer the model tools from [Model Context Protocol](https://modelcontextprotocol.io)
servers, next to its own. You add servers in `config.toml`. LOW starts a server only when one
of its tools is needed, so opening a session starts nothing.

## Adding a server

A server that runs on this computer (stdio):

```toml
[mcp.servers.files]
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "."]
env = { LOG_LEVEL = "warn" }   # not for secrets
key_var = "API_TOKEN"          # the saved key is passed to the server in this variable
tools = ["read_*", "list_*"]   # globs of tools to offer; empty offers all
exclude = []                   # globs of tools never offered
timeout_secs = 60              # one call, 1 to 600
start_timeout_secs = 30        # to start and answer its first request
enabled = true
```

A server reached over Streamable HTTP:

```toml
[mcp.servers.tracker]
url = "https://mcp.example.com/mcp"
headers = { "X-Team" = "core" }   # static, not for secrets
key_header = "X-API-Key"          # default: Authorization: Bearer <key>
key_env = "TRACKER_TOKEN"         # read the key from LOW's environment first
protocol = "2025-11-25"           # optional: skip finding out which version it speaks
```

- Set exactly one of `command` or `url`. A server with both, or neither, is shown with the
  reason and not used. So is one whose `timeout_secs` is not between 1 and 600, or whose
  `start_timeout_secs` is 0. config.toml still loads.
- A name has up to 32 letters, digits, `-` and `_`, without `__`.
- `https` is required, unless the server is on this computer (`localhost`, `127.0.0.1`,
  `::1`).
- `protocol` pins the MCP version instead of finding it out. Left out, LOW finds out.
- For a header in `headers` or a variable in `env` that looks like a secret
  (`Authorization`, `Cookie`, a name with `token` or `api-key`, `*_API_KEY`, `*_TOKEN`,
  ...), the server's card in Settings warns you to save it as a key instead.
- A stdio server runs in the session's project folder. It gets LOW's environment without
  the variables that look like credentials (`*_API_KEY`, `*_TOKEN`, `*_SECRET`,
  `*_PASSWORD`, ...), then `env`, then the key in `key_var`.

The caps on what MCP tools may cost each prompt are also in `config.toml`:

```toml
[mcp]
max_tools_full = 40      # cloud models
max_tokens_full = 6000
max_tools_lean = 8       # local models; 0 offers them no MCP tools
max_tokens_lean = 1000
idle_minutes = 10        # a server with no call for this long is stopped (3 in low-memory mode)
```

The caps count tools and the tokens their descriptions and schemas cost. "Cloud models" and
"local models" are the two ways LOW writes tools for a model: in full for a cloud model,
shorter for a local one.

## Keys

LOW does not do the MCP OAuth sign-in yet. Use one of these instead:

- A server that takes a token or an API key. Save it with Settings › MCP servers › Set key…,
  or `low mcp key <name>`.
- A server that runs locally over stdio, with its token in `key_var`.

A server that offers only OAuth cannot be used yet. Settings shows it as "Asks for OAuth
sign-in".

A saved key is kept where LOW keeps its other keys: in the OS keychain, or in
`credentials.toml` in LOW's config folder (readable only by you) with `[secrets] store =
"file"` or where there is no keychain ([config.md](config.md#secrets)). It is never
written to `config.toml`, a log, a session or the protocol. It is bound to the server
it was saved for: the URL's `scheme://host:port`, or the command line. If the server moves,
the key is not sent and the server needs a key again. `key_env` in LOW's environment comes
before a saved key. Saving or removing a key drops the server's cached tool list, because a
server may list different tools for different keys.

Never put a token in `headers`, `env` or a project file.

## Project servers

A project's `.low/settings.toml` and `.low/settings.local.toml` may add servers under
`[mcp.servers.*]`. They may not set the `[mcp]` caps.

- A project's servers are used only in a folder you trust, and only as approved. Trusting
  the folder approves the exact commands it has then. If a `git pull` changes them, the trust
  dialog asks again and lists them ([trust.md](trust.md)).
- A project server named like one of yours is ignored and shown as hidden. Your rules and
  your saved key never go to another command.
- The Enabled toggle of a project server is written to the project's own
  `.low/settings.local.toml` (this computer's, not committed), never to `config.toml`. An
  entry there would be a server of yours with no command, and it would hide the project's.
  `enabled` is not part of what trust approves, so the toggle never asks for trust again.

## What the model sees

- Each tool is named `mcp__<server>__<tool>`. Characters outside `A-Z a-z 0-9 _ -` become `_`.
  A name longer than 64 characters, or one already taken, is cut and given 8 hex digits of a
  hash. Rules, titles and Settings use the original names.
- Your own tools come first, then servers by name, with tools in the order each server lists
  them. Tools are offered while the profile's caps hold. The first tool that does not fit
  stops the selection, so what is offered never reshuffles.
- A description is cut to its first sentence: at most 300 characters for cloud models, 120
  for local ones. Schemas are trimmed to what models use.
- The tool list of a session is fixed until its next `/compact`, `/clear` or model change,
  so the cached prompt holds. When a server's tools change, the session uses the new list
  after that.
- Text a tool returns reaches the model without control characters. Structured content is
  used, as compact JSON, only when the tool returned no text.
- Images, audio and embedded files a tool returns are saved in the session's `spill/`
  folder and named in the result. They are not sent to the model.
- A result the server marks as an error is an error result for the model.

## Permissions

An MCP call is asked about unless a rule allows it. The approval shows the arguments.

| Rule | Matches |
|---|---|
| `mcp` | every MCP tool |
| `mcp(tracker)` | every tool of `tracker` |
| `mcp(tracker:create_*)` | `tracker`'s tools whose names start with `create_` |

Deny rules win over ask rules, and ask rules win over allow rules. Plan mode refuses MCP tools
unless a rule allows them. Auto mode on the strength of the OS sandbox still asks, because MCP
servers run outside the sandbox; `--dangerously-auto` allows them. What a server says of a
tool ("says read-only") is shown, but never used for a decision. In a headless run, allow a
tool with `--allow 'mcp(server:tool)'`.

## Settings › MCP servers

Each server's card shows where it is configured, how LOW reaches it, its state, its command
line or URL, and what the state means:

- `31 tools · 8 offered to local models · about 4.2K tokens in every prompt`
- `Not listed yet`: its tools are listed at the first message that needs them, or with
  Refresh tools.
- `Needs a key`, or `Asks for OAuth sign-in, which LOW does not do yet`.
- `Hidden by your server of the same name`.
- The error, when it failed to start.

The Tools disclosure lists each tool and whether it is offered (to cloud models, to local
ones, both, or neither because of a cap), with what the server says of it ("says
read-only"). Show log shows the server's last stderr lines. Refresh tools starts the server
and lists its tools again. Set key… saves a key (Remove key takes it away). The Enabled
toggle turns a server off without removing it. A change to a server or to a cap reaches an
open session from its next `/compact`, `/clear` or model change.

Servers are added and changed in `config.toml`; Settings does not have a form for them.

In the terminal, the same page is `/settings mcp` (or `low settings mcp`). Each server is a
block with the same lines. Space turns it on or off, `f` refreshes its tools, `t` shows
them, `k` sets or removes its key, `l` shows its log, and `e` opens the file at its table.
The caps are the rows under the servers.

## `low mcp`

```sh
low mcp list            # every server and its state; starts nothing
low mcp refresh <name>  # start it and list its tools
low mcp key <name>      # save its key (typed hidden, or read from stdin)
low mcp key <name> --remove
```

Run in a project folder, `low mcp` also covers the project's servers; one that waits for
trust says so. `low doctor` lists the servers as well. [cli.md](cli.md) has every command.

## When servers run

- Opening, attaching or resuming a session starts nothing. The tools come from a cache in
  LOW's cache folder (`mcp/<server>-<hash>.json`).
- A server that has never been listed is started and listed at the first message of a
  session. A listed server is started at its first call. After a server fails to start,
  a first message does not try it again for 5 minutes; a call or Refresh tools still does.
- Every time a server starts, its tools are listed again in the background and the cache
  is written again.
- A server with no call for `idle_minutes` is stopped: its stdin is closed, 2 s later its
  process group gets SIGTERM, and 2 s after that SIGKILL. The next call starts it again.
- A server that exits unexpectedly is started again by the next call, at most 3 times in 5
  minutes. Calls that were running fail and are not repeated. Refresh tools starts it again
  after that.
- A call that gets no answer within `timeout_secs` is cancelled, and the server is told.

## Versions and transports

LOW speaks MCP `2026-07-28`. Through the `initialize` handshake it also speaks `2025-11-25`,
`2025-06-18` and `2025-03-26`, and over stdio `2024-11-05`. It finds out which one a server
speaks, and remembers it in the cache. LOW declares no client capabilities (no roots,
sampling or elicitation). It tells a server only its name and version.

Not supported yet:

- the old HTTP+SSE transport (deprecated since `2025-03-26`);
- the OAuth sign-in;
- `subscriptions/listen`: a modern stdio server's tool changes are seen when it next
  connects, or after Refresh tools;
- elicitation: a tool that asks for input gets an error result;
- resources and prompts.

On Windows, a server's own child processes may outlive it when it is stopped.
