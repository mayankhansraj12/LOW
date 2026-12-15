# Privacy and network

LOW has no telemetry. It sends no analytics, no crash reports, no usage statistics and no
"phone home" of any kind, and it has no account or server of its own. It connects to the
providers you set up, when you use them, and to a short list of other places, each only
when you ask. This page lists every connection LOW can make, what each one sends, what
LOW keeps on your computer, and how your keys are protected.

## Every connection, at a glance

| Connection | To | When |
|---|---|---|
| [Model requests](#model-requests) | your provider: `api.anthropic.com`, `api.openai.com`, `openrouter.ai`, `api.venice.ai`, or a server you configured | when a session's model answers: your messages, compactions, sub-agents |
| [Model lists and key checks](#model-lists-and-key-checks) | the same provider | when LOW needs a model's facts, when you test a key or list models, and in the background for a signed-in ChatGPT plan |
| [ChatGPT sign-in](#chatgpt-sign-in) | `auth.openai.com` | when you sign in or out, and about once an hour while a plan's model is in use |
| [Model downloads](#model-downloads) | `huggingface.co` and its download servers, or `HF_ENDPOINT` | when you download a model or open one to see its files |
| [Checking for updates](#updates) | `api.github.com` | only when you click "Check for updates" or "Check now", or run `low update --check` |
| [Updating](#updates) | `github.com` and GitHub's download servers | only when you click Update after a check, or run `low update` |
| [Price check](#price-check) | none in this build | "Check for latest prices" is disabled and makes no request |
| [Web search](#web-search) | none of LOW's own | the provider searches inside its answer |
| [`fetch`](#the-fetch-tool) | the page the model names | when the model asks for a page and your permissions allow it |
| [MCP servers](#mcp-servers) | the servers you add | when a session uses one of their tools |
| [Commands and hooks](#commands-and-hooks) | wherever they connect | when a command you allowed, or a hook you added, runs |
| [Install scripts](#install-scripts) | `raw.githubusercontent.com`, `api.github.com`, `github.com` | when you run them |

Opening a link (a key page, a search result, "What's new" after an update check, ChatGPT's usage
page) hands it to your browser; LOW does not load it.

LOW's own requests honour your proxy settings: `HTTPS_PROXY` and `NO_PROXY`, and the
system proxy ([install.md](install.md#corporate-proxies-and-mirrors)).

## Model requests

A request goes to the session's provider each time its model works: for each message you
send and each step of tool use that follows, for a compaction (the conversation goes to
the same model to be summarised), and for each sub-agent. Nothing goes before you send a
message.

| Provider | Address |
|---|---|
| Anthropic | `https://api.anthropic.com/v1/messages`, or your `base_url` |
| OpenAI API | `https://api.openai.com/v1/chat/completions` |
| ChatGPT plan | `https://api.openai.com/v1/responses` |
| OpenRouter | `https://openrouter.ai/api/v1/chat/completions` |
| Venice | `https://api.venice.ai/api/v1/chat/completions` |
| Ollama | `http://127.0.0.1:11434/v1/chat/completions`, or your `base_url` |
| Other servers | `<base_url>/chat/completions` |
| Local models | the llama-server LOW started, on `127.0.0.1` |

**What a request contains.** The whole conversation goes with every request, since
providers keep no conversation between requests (on the ChatGPT plan LOW also sends
`store: false`):

- **The system prompt:** LOW's instructions; an environment line with the project
  folder's full path (which usually includes your user name), the operating system, the
  shell, today's date and whether the folder is a git repository; your instruction files
  (the global `LOW.md`, the project's `LOW.md` or `AGENTS.md`, `LOW.local.md`); the list of
  your skills; and any extra instructions you gave. Local models get the same.
- **The tools offered:** LOW's own and those of your MCP servers, as names, descriptions
  and argument schemas.
- **The conversation:** your messages; the model's answers and reasoning; every tool call
  and its result, which means the contents of the files the agent read, the output of
  the commands it ran, and the pages it fetched.
- **Attached files**, inline, with that message and every later request of the
  conversation, until a compaction ([attachments.md](attachments.md#privacy)). LOW never
  uses a provider's file storage.
- **Headers:** your API key or ChatGPT token, `User-Agent: low/<version>`, and the headers
  you put in `[providers.<id>] headers`.
- **A cache key:** a hash of the session's id (`low-` and 16 hex digits), the same for
  every request of a session, so the provider can reuse its cache. OpenAI gets it as
  `prompt_cache_key`, and the ChatGPT plan also as the `session-id`, `thread-id` and
  `x-client-request-id` headers. It holds nothing about you or your computer.

LOW sends no user id, email, account id, machine id, location or usage history in a
request. What the provider does with a request is set by its own terms and data policies.

A request never contains: your other sessions, your settings, keys of other providers,
your usage history, or files the agent did not read.

A local model's requests stay on your computer. LOW starts llama-server on `127.0.0.1`
only, with a random key, so other computers on your network cannot reach it.

## Model lists and key checks

These requests carry your key or token and ask for facts, not answers:

| Request | When |
|---|---|
| `GET https://api.anthropic.com/v1/models` | testing an Anthropic key: Settings › Providers, `low setup` |
| `GET https://api.openai.com/v1/models` | testing an OpenAI key, listing its models in `low setup`, and when a session starts on an OpenAI model, to learn its window |
| `GET https://openrouter.ai/api/v1/models` | listing OpenRouter's models in `low setup` (a public list, asked without your key), and, with your key, when a session starts on an OpenRouter model |
| `GET https://openrouter.ai/api/v1/key` | testing an OpenRouter key |
| `GET https://api.venice.ai/api/v1/models` | listing Venice's models in `low setup` and the apps (a public list, asked without your key), and, with your key, when a session starts on a Venice model |
| `GET https://api.venice.ai/api/v1/api_keys/rate_limits` | testing a Venice key (free; it spends no tokens) |
| `GET <base_url>/models`, and `/props` on a llama-server | adding a server, when a session starts on it, `low doctor` |
| `GET https://api.openai.com/v1/models` with a ChatGPT token | the plan's models: in `low setup`, after each sign-in or sign-out, and in the background when an app or the terminal first lists models while you are signed in |

The plan's model list is the one request LOW makes without a click of yours, and only
while you are signed in to a ChatGPT plan. It goes to OpenAI, with the plan's token, and
LOW keeps the answer in `chatgpt-models.json` in the cache folder.

## ChatGPT sign-in

Signing in with ChatGPT uses OpenAI's documented flow for open-source apps (OAuth with
PKCE, no client secret):

1. LOW starts a one-time page on `127.0.0.1` and opens your browser at it; the page sends
   the browser on to `https://auth.openai.com/api/accounts/authorize`. The address carries
   LOW's client id, the scopes asked for, a random state, nonce and challenge, and this
   computer's sign-in id (`ext_agent_host_id`, a random key's thumbprint, not your email
   or account). On a later sign-in it also carries your email and the last ID token, as a
   hint for OpenAI's page.
2. You sign in and approve LOW on OpenAI's page. The browser comes back to the page on
   `127.0.0.1`, which checks the state.
3. LOW trades the code for tokens at `https://auth.openai.com/api/accounts/oauth/token`,
   and checks the ID token against OpenAI's published keys
   (`https://auth.openai.com/.well-known/jwks.json`).

Afterwards LOW renews the access token at the same token address as it expires, about
every hour, only when a request needs it. Signing out reads
`https://auth.openai.com/.well-known/openid-configuration` for the revocation address,
then asks OpenAI to revoke the tokens there, before forgetting them on this computer.

The tokens go only to OpenAI: for a ChatGPT provider, `base_url`, `headers` and
`api_key_env` are ignored. They never appear in an address, a log, `config.toml`, a
session or the app's protocol.

## Model downloads

Downloading a model (`low local pull`, `low setup`, the app's onboarding, Discover, or
"Add from Hugging Face…") talks to Hugging Face:

- `GET https://huggingface.co/api/models/<owner>/<repo>/revision/<rev>?blobs=true` lists
  the repository's files and their checksums. Opening a model in Discover, or looking up
  a repository in "Add from Hugging Face…", does this too, so the app can show the files
  and how each would run here.
- A ranged `GET` of the start of one file (a few MB) reads the model's header, before
  anything large is downloaded.
- `GET https://huggingface.co/<owner>/<repo>/resolve/<rev>/<file>` downloads the file;
  Hugging Face sends it from its download servers.

`HF_TOKEN` (or `HUGGING_FACE_HUB_TOKEN`), if you set it, goes to `huggingface.co` only:
never to a mirror, and never on to the download servers after a redirect. `HF_ENDPOINT`
sends all of this to a mirror instead.

## Updates

LOW never checks for updates by itself, never downloads one by itself, and there is no
setting to make it.

- **"Check for updates"** (Settings › About, the command palette), **"Check now"**
  (Settings › General) and **`low update --check`** send one request:
  `GET https://api.github.com/repos/mayankhansraj12/LOW/releases/latest`, with
  `User-Agent: low` (no version, no system) and nothing else about your computer. It
  follows no redirect and downloads nothing ([updates.md](updates.md)).
- **Update**, which appears only after a check finds a newer LOW, and **`low update`**
  (after the same request) download the release's `SHA256SUMS` and the one file for this installation from
  `https://github.com/mayankhansraj12/LOW/releases/download/<tag>/`, which GitHub serves
  from its download servers, with `User-Agent: low`. The file's name says which system you
  have (macOS, Windows or Linux, and the processor), as any download from the release page
  would; nothing else is sent ([updates.md](updates.md#updating)).

Restarting into the update, and the "Updated to LOW X." that follows, happen on your
computer only.

`LOW_API_BASE` and `LOW_RELEASES_BASE` point all of these at a mirror, in the apps as in
the terminal.

## Price check

"Check for latest prices" (the Usage screen, `low usage prices --update`) is disabled in
this build: it says "Price updates are not set up in this build." and makes no request.
Once it has an address, it will send one `GET` for LOW's price table, with
`User-Agent: low`, only when you click ([usage.md](usage.md#check-for-latest-prices)).

## Web search

When a cloud model searches the web, the provider runs the search inside its own answer.
LOW makes no connection for it, and never contacts a search engine or a result page. The
query, which the model writes from your conversation, goes to the provider's search
service under the provider's terms. Local models never search ([web-search.md](web-search.md)).

## The `fetch` tool

`fetch` downloads one web page the model names and gives it back as text. It is LOW's own
request, from your computer:

- one `GET` of the address, with `User-Agent: low/<version>` and no cookies or keys,
  following up to 10 of the site's redirects;
- `http` and `https` only; `localhost`, `.local` and `.localhost` names, and addresses
  that are private, loopback, link-local (such as a cloud's metadata address), shared,
  reserved or multicast are refused before connecting. Each redirect is checked the same
  way before it is followed, and LOW connects only to the addresses it checked, so a name
  cannot switch to a private address between the check and the request.
- at most 5 MB, and 20 seconds.

The site sees your IP address, as it would from your browser. `fetch` asks before each
page in the Plan, Ask and Accept edits modes; allow a site with a rule such as
`fetch(domain:docs.rs)`, or refuse all pages with `deny = ["fetch"]`
([permissions.md](permissions.md)). The page's text then goes to the model's provider with
the conversation.

## MCP servers

An MCP server is a program or a service you add ([mcp.md](mcp.md)). A server with a `url`
gets a `POST` for each message LOW sends it (starting it, listing tools, each tool call),
with its `headers` and its key; LOW follows no redirect, and a saved key goes only to the
`scheme://host:port` it was saved for. A server you run as a `command` is a program on
your computer, outside the OS sandbox, and makes whatever connections it makes. LOW starts
a server only when a session needs one of its tools, and each call asks first unless a
rule allows it.

## Commands and hooks

Commands the agent runs (`bash`, with your approval or rules), your own `!` commands and
your hooks run as programs on your computer and can use the network like any program. The
OS sandbox, when on, runs `bash` and `!` commands without network unless you turn it on
with `[sandbox] network = true` ([sandbox.md](sandbox.md)). Hooks and MCP servers are
not sandboxed.

With `[sandbox] network = "allowlist"`, sandboxed commands reach only the domains you
allow, through a proxy inside LOW on `127.0.0.1`
([sandbox.md](sandbox.md#the-network-allowlist)). The proxy connects only to the domains on
the list, or to one you allow when asked, and to no other place of its own: it looks the
name up and connects, nothing more. It does not decrypt or record what passes through. It
connects directly, not through your own proxy settings. A domain you allow "for this
session" is kept in the session's log, so a resumed session allows it again. On Windows
there is no OS sandbox for commands yet, so the allowlist is not offered there.

## Install scripts

`install.sh` and `install.ps1` are downloaded from `raw.githubusercontent.com`. They ask
`api.github.com` for the latest release (or, past GitHub's rate limit, read where
`github.com/…/releases/latest` redirects), and download the archive and `SHA256SUMS` from
`github.com`, with `User-Agent: low-install`. They send nothing else
([install.md](install.md)).

## Connections on this computer only

These stay on `127.0.0.1` or inside your computer:

- the llama-servers LOW starts: their health, settings, model list and loading progress,
  each request with the server's random key; and, while a session is on screen and its
  local model idle, a request that reads the session's instructions into the server's
  cache;
- with no default model configured, a check for a llama-server on `127.0.0.1:8080`;
- Ollama on `127.0.0.1:11434`, when you use it or `low setup` looks for it;
- the page the browser returns to after a ChatGPT sign-in;
- the app's socket (`app.sock`, or a named pipe on Windows), through which `low app` and
  `/app` reach a running app;
- the sandbox check, which tests that a sandboxed command cannot reach a listener LOW
  opened on `127.0.0.1` (and, in allowlist mode, that it reaches one through a proxy of
  its own and is refused another name);
- in allowlist mode, the session's proxy on `127.0.0.1` (and, on Linux, a Unix socket in
  LOW's cache folder), from the first sandboxed command until the session ends.

## What stays on your computer

LOW keeps these on your computer and never uploads them: your settings, the full log of
every session (including tool output and file snapshots), attached files, your usage
history, llama-server's logs, and the caches. [files.md](files.md) lists every file and
how to delete it. On macOS and Linux, session logs, usage ledgers, attached files and
`credentials.toml` are readable only by you.

The Mac app also keeps, in its preferences, the last 50 messages you sent in each project
folder, for ↑ and ↓ in the message box ([files.md](files.md#the-mac-apps-own-files)).

Pictures you attach have their location, camera and time details removed before they are
stored or sent, unless you set `[attachments] strip_metadata = false`.

## How your keys are protected

- **Never in config.** API keys and sign-ins live in an environment variable, the system
  keychain, or `credentials.toml` (readable only by you on macOS and Linux; `[secrets] store`,
  [providers.md](providers.md#how-keys-are-stored)). Never in `config.toml`, a project's
  files, a log, a session or the app's protocol, and LOW never prints them.
- **Not handed to commands.** Variables whose names end in `_API_KEY`, `_TOKEN`,
  `_SECRET` or `_PASSWORD`, `HF_TOKEN` and `AWS_SECRET*` are removed from the environment
  of the commands the agent runs, your hooks, and MCP servers run as programs.
- **Each key goes to its own service.** An API key goes to its provider's address; a
  ChatGPT token only to OpenAI; `HF_TOKEN` only to `huggingface.co`; an MCP key only to the
  server it was saved for. A project's files cannot add or change providers, so a
  repository you clone cannot send your keys elsewhere ([trust.md](trust.md)).
- **Out of the agent's reach.** In every mode, the agent's tools are refused `~/.ssh`,
  `~/.aws`, `~/.gnupg`, `~/.config/gcloud`, `~/.kube`, `~/.docker`, the keychain and
  `~/.netrc` ([permissions.md](permissions.md)).

## What permissions and the sandbox limit

| What | Limited by |
|---|---|
| `fetch` | asks for each page unless a rule allows it; `deny = ["fetch"]` turns it off |
| Web search | the provider's; `[tools] web_search = false` or `deny = ["web_search"]` turns it off |
| MCP tools | ask unless a rule allows them; servers run outside the sandbox |
| Commands (`bash`, `!`) | the permission mode and rules; with the OS sandbox on, no network unless `[sandbox] network = true`, or only the allowed domains with `network = "allowlist"` |
| Reading attached files | on macOS, the readers run in the OS sandbox with no network ([sandbox.md](sandbox.md#the-reader-child)) |
| LOW itself | not sandboxed; it connects only as this page lists |

## Using LOW with no network

To be sure nothing leaves your computer:

1. Use a local model ([local-models.md](local-models.md)), and download it first. Sign out
   of ChatGPT (`low auth logout chatgpt`) if you signed in: LOW reads a signed-in plan's
   model list in the background.
2. Deny the network tools in `config.toml`:

   ```toml
   [permissions]
   deny = ["fetch", "web_search", "mcp"]
   ```

3. Turn on the OS sandbox with its network off (`[sandbox] enabled = true`), so commands
   the agent runs cannot connect either.
4. Do not add hooks or MCP servers that connect, and do not click "Check for updates".

LOW then connects only to `127.0.0.1`. Problems with any of this are covered in
[troubleshooting.md](troubleshooting.md); to report a security problem, see
[SECURITY.md](../SECURITY.md).
