# Web search

Some providers can search the web for the model while it answers. The search runs on the
provider's servers, as a tool the provider offers beside LOW's own: LOW does not run a
search engine, and makes no connection of its own for a search. LOW offers the
provider's search where the provider has one and your settings allow it, and shows each
search in the transcript as it happens.

## Which providers search

| Provider | Web search | Default |
|---|---|---|
| Anthropic (Claude models LOW lists) | Anthropic's `web_search` server tool | on |
| Your ChatGPT plan | OpenAI's built-in `web_search` | off until you turn it on |
| OpenAI API (an API key) | none: LOW's OpenAI route has no server tools | |
| OpenRouter | none | |
| Venice | none | |
| Ollama, llama-server and other servers | none | |
| Local models | none: they have `fetch` instead (below) | |

On Anthropic, the four Claude models LOW lists (Opus 5.5, Sonnet 5.5, Haiku 5.5 and
Fable 5.2) take the search tool, and so does a dated id of one of them
(`claude-opus-5-5-20261001`). Haiku 5.5 gets the basic version; the others get the
version with dynamic filtering. A Claude model id LOW does not list gets no search.

## Turning it on and off

Four things decide whether a session's model is offered search. All must allow it:

1. **`[tools] web_search`** in `config.toml`, on by default: "Let cloud models search the
   web" in Settings › General.
2. **The provider's own switch**, `[providers.<id>] web_search`. It is on for every
   provider that has a search, except a ChatGPT plan, which is off until you set it.
3. **The session's profile**: LOW's own profile includes it; a profile of your own that
   lists its tools must name `"web_search"` ([profiles.md](profiles.md)).
4. **Your permission rules**: a `deny = ["web_search"]` rule turns it off everywhere
   ([permissions.md](permissions.md)).

```toml
[tools]
web_search = true          # offer the provider's own search to cloud models

[providers.anthropic]
web_search = false         # but not on Anthropic
```

```sh
low settings set tools.web_search false     # no web search anywhere
```

Search is not asked about call by call. The provider runs it inside its answer, so there
is no step at which LOW could ask: the model either has the tool for the whole
conversation or it does not. To keep searches out of a session, turn search off before
it starts, or deny it.

**When a change applies.** The tools offered are part of the cached start of every
request, so a change applies from a session's next context: a compaction, `/clear`, or a
change of model ([context.md](context.md)). New sessions get it at once.

### The ChatGPT plan

Web search on the plan is opt-in. Turn it on with "Let ChatGPT search the web" in the
apps' Settings › Providers, on the plan's card ("Uses ChatGPT's own web search. Off by
default."), with `w` on the plan in the terminal's Settings › Providers, or in
`config.toml`:

```toml
[providers.chatgpt]
web_search = true
```

Each ChatGPT account is its own provider (`[providers.chatgpt-work]`), with its own
switch. The plan's model list does not say which models take the tool, so the switch
alone decides what LOW offers. If the plan refuses the tool for a model, LOW sends the
same turn again once without it, notes "ChatGPT plan: web search is not available for
this model.", and remembers that for the model in `refusals.toml` in the state folder, so
later sessions leave it out. The plan's card in Settings lists those models. An update of
LOW asks once more.

## Local models: `fetch` only

A model on your computer has no provider behind it to run a search. LOW does not add one,
since that would send your conversation's questions to a search service you did not
choose. Local models (llama-server and Ollama) are never offered web search, whatever the
settings say.

They have LOW's `fetch` tool instead, as cloud models do: it downloads one page the model
names, by its address, and returns it as text. It is a tool LOW runs on your computer, so
it goes through your permissions: in the Ask mode it asks before every page, and a rule
such as `fetch(domain:docs.rs)` allows a site. It refuses addresses on this computer and
on private networks, and stops at 5 MB. [privacy.md](privacy.md) has what it sends.

## What you see

A search is a step of the answer, like a tool call, in every interface. While the provider
runs it the row is live; when it is done, the same row says what happened.

| Moment | The apps | The terminal |
|---|---|---|
| Running | "Searching the web · rust 2027 edition…" with the working indicator | `⌕ searching the web · rust 2027 edition…` |
| Done | "Searched the web · rust 2027 edition · 5 results" | `⌕ searched the web · rust 2027 edition · 5 results` |
| Failed | "Web search failed · search limit reached" | `⌕ web search failed · search limit reached` |
| The answer cited pages | a "Sources" row under the answer, one link per site | `Sources · rust-lang.org · lwn.net` under the answer |

- **The results.** In the apps, a finished search row opens to its results as links,
  each with its title and site. In the terminal, Ctrl+O opens the last tool row, a search
  included, to list them. Links open in your browser; LOW does not load them.
- **Before the query is known**, the row says "Searching the web…": OpenAI says what it
  searched for only once the search is done.
- **Other web actions on the ChatGPT plan.** OpenAI's search can also open a page or look
  for text in one: "Opening docs.rs…" then "Opened docs.rs", and "Finding "fn main" on
  docs.rs…" then "Looked for "fn main" on docs.rs". The plan does not list a search's
  results, so its rows have no count.
- **Why a search failed**, in words: "search limit reached", "too many requests", "the
  query is too long", "the query was not valid", "the search is unavailable". A failed
  search does not stop the answer: the provider tells the model, which carries on
  without it.
- **In `low -p`**, the same lines as the terminal go to stderr in text mode.
- **Steps.** With `[app] tool_steps = "grouped"`, the default, searches fold into the
  answer's titled steps with its other tool calls.

The searches stay in the session's log with the answer, so a resumed or exported session
shows them again. The Usage screen counts them: a session's line ends with "· 3 web
searches", and each request's record has `web_searches` ([usage.md](usage.md)).

## What it costs

- **Anthropic** bills each search, on top of tokens, at its published web search price.
  The results the model reads count as input tokens as well.
- **The ChatGPT plan** uses your plan's usage, like the rest of the conversation.
- **LOW's cost figures cover tokens only.** They count searches but do not price them, so
  a session that searched costs a little more than LOW shows. Your provider's invoice is
  what you pay.

Results stay in the conversation and are sent again with each later request, as all
context is; prompt caching makes that cheap ([caching.md](caching.md#web-search)).

## Privacy

- The model writes each search query from your conversation. The provider sends it to its
  search backend and reads the pages; LOW sends nothing to any search engine or site.
- Search results, and the addresses of the pages an answer cited, come back inside the
  provider's answer and are kept in the session's log on your computer.
- Nothing is loaded from a result page until you click it, and then in your browser.
- The provider's own terms and data policies apply to searches as to the rest of the
  request.
- To be sure no search happens, set `[tools] web_search = false` or add
  `deny = ["web_search"]`, or use a provider without search. [privacy.md](privacy.md)
  lists every connection LOW makes.
