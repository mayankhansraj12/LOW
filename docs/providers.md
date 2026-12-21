# Providers

A provider is where a model runs: on this computer, with a cloud service, or on a server
you run. LOW names every model `provider/model`, for example `local/bonsai-2.5-27b`,
`anthropic/claude-opus-5-5` or `lab/qwen3-32b`. This page sets up each provider, says
where keys are kept, and how to choose and switch models.

| Provider | Id | How you authenticate | Model id, for example |
|---|---|---|---|
| Local models (llama.cpp) | `local` | nothing: LOW starts `llama-server` on `127.0.0.1` with a random key | `local/bonsai-2.5-27b` |
| Anthropic (Claude) | `anthropic` | an API key | `anthropic/claude-opus-5-5`, or just `claude` |
| OpenAI API | `openai` | an API key | `openai/<model>` |
| Your ChatGPT plan | `chatgpt` | Sign in with ChatGPT | `chatgpt/<model>`, or just `chatgpt` |
| OpenRouter | `openrouter` | an API key | `openrouter/<vendor>/<model>` |
| Venice | `venice` | an API key | `venice/<model>` |
| Ollama | `ollama` | nothing, on `127.0.0.1:11434` | `ollama/qwen3:8b` |
| Any OpenAI-compatible server | a name you choose | an optional key | `lab/my-model` |

## The quickest way: `low setup` or the app

`low setup` in a terminal, or onboarding the first time the app opens, asks where models
should run and does the rest: it saves the key, lists the models you can use, and writes
`default_model` to `config.toml`. The app tests a key before it saves it; `low setup`
checks Anthropic and OpenAI keys by listing their models.
Either one is enough; both write the same file ([config.md](config.md)). The app's
Settings › Providers adds or changes a provider later, and `low setup` can be run again
at any time.

The sections below do the same by hand.

## Local models (llama-server)

Local models run with llama.cpp's `llama-server`, which LOW starts, sizes and stops for
you. Nothing leaves your computer.

1. Install llama-server: `brew install llama.cpp` on macOS and Linux, `winget install
   llama.cpp` on Windows, or a release from llama.cpp's GitHub page.
2. Download a model: `low local catalog` lists suggested models and how each fits this
   machine; `low local pull <id>` downloads one from Hugging Face and adds it to
   `config.toml`.
3. Use it: `default_model = "local/<id>"`, or `low -m local/<id>`.

```toml
default_model = "local/bonsai-2.5-27b"
```

A GGUF file you already have works too: `low local run ./model.gguf`, or a
`[[local.models]]` entry. A llama-server you start yourself is an OpenAI-compatible server
(below), or one run away: `low --base-url http://127.0.0.1:8080/v1`. With no default
model at all, LOW looks for a llama-server on `127.0.0.1:8080` and uses it when one
answers.

[local-models.md](local-models.md) covers the catalogue, downloads, how LOW sizes a model
to your memory, models that read pictures, and the `[local]` settings.

## Anthropic (Claude)

Claude takes an API key. LOW does not offer claude.ai sign-in (a Pro or Max
subscription): Anthropic does not allow third-party apps to use it, so LOW only ever
uses an API key from the Anthropic Console.

1. Create a key at [console.anthropic.com/settings/keys](https://console.anthropic.com/settings/keys).
2. Give it to LOW, one of:
   - `low auth set anthropic` (reads the key without showing it, or from stdin);
   - the app's Settings › Providers, "Anthropic key", which tests the key before saving it;
   - `ANTHROPIC_API_KEY` in your environment.
3. Choose a model:

```toml
default_model = "anthropic/claude-opus-5-5"   # "claude" or "anthropic" alone mean this one
```

The models LOW lists are Claude Opus 5.5 (the default), Claude Sonnet 5.5, Claude Haiku
5.5 and Claude Fable 5.2, each with a 1,000,000-token window and up to 128,000 output
tokens. Another Claude model id works too (`anthropic/claude-sonnet-4-6`); LOW gives it a
200,000-token window.

`low setup` checks a key by listing your models (`GET /v1/models`), which costs nothing.
Requests go to `https://api.anthropic.com/v1/messages`. To go through a gateway or proxy
that speaks Anthropic's API, set its address (the root, without `/v1`):

```toml
[providers.anthropic]
base_url = "https://llm-gateway.example.com"
```

`[anthropic] fallbacks = "off"` stops Anthropic's server-side fallback to another model
after a refusal ([config.md](config.md#anthropic)).

## OpenAI API

1. Create a key at [platform.openai.com/api-keys](https://platform.openai.com/api-keys).
2. `low auth set openai`, the app's Settings › Providers, "OpenAI key", or `OPENAI_API_KEY`.
3. `default_model = "openai/<model>"`. `low setup` lists the chat models your key can use
   (`GET /v1/models`, newest names first).

Requests go to `https://api.openai.com/v1/chat/completions`. Know these before choosing a
model:

- Pictures and PDFs go to the models that read images: GPT-4o, GPT-4.1 and later GPT
  models, o3 and o4 ([attachments.md](attachments.md)).
- The OpenAI API route has no web search in LOW ([web-search.md](web-search.md)).
- LOW sends the reasoning effort only in a request without tools (`low -p --no-tools`).
  OpenAI's Chat Completions API does not take tools and reasoning effort together on
  current models, so in an ordinary session the model uses its own default effort.
- Caching is automatic on OpenAI's side; LOW adds a per-session `prompt_cache_key` so a
  session's requests reach the same cache ([caching.md](caching.md)).

A ChatGPT subscription is not an API key. To use your plan, see the next section.

## Your ChatGPT plan

With a ChatGPT Plus or Pro plan, eligible requests in LOW can use the usage included in
your plan or your credits balance. LOW is free and adds no charge. It uses OpenAI's
documented sign-in for open-source apps: your browser opens OpenAI's own page, you
approve LOW there, and requests go straight from your computer to OpenAI.

1. Sign in, one of:
   - `low auth login chatgpt` in a terminal (`--no-browser` prints the address instead of
     opening it);
   - **Continue with ChatGPT** in the app's onboarding or Settings › Providers.
2. On OpenAI's consent page, keep "use your ChatGPT plan" on. With it off, LOW keeps the
   sign-in but makes no requests with it; `low auth login chatgpt --consent` asks again.
3. Choose a model: `default_model = "chatgpt/<model>"`, or `"chatgpt"` alone for the
   first model your plan lists.

```sh
low auth login chatgpt          # opens the browser
low auth status                 # who is signed in, and whether plan use is on
low auth logout chatgpt         # asks OpenAI to end the session, then forgets the tokens
```

The browser comes back to a page LOW serves on `127.0.0.1` on this computer, so it must
be a browser on the same computer. The sign-in waits ten minutes. `LOW_AUTH_PORT` fixes
the port of that page, for a firewall that needs one.

**What the plan can use.**

- The models are your account's own: LOW asks OpenAI for the list, so none is built in.
- The effort levels each model takes, as OpenAI's list of your models names them (`Off`,
  `Extra high` and `Max` among them); the picker offers those. A model the list does not
  name takes low, medium and high, and a higher level sends high.
- LOW's tools; pictures, at most 1,568 pixels on the long side and 250 KB each; and PDFs
  when they fit the route's request size, which is about 1 MB in all
  ([attachments.md](attachments.md)).
- OpenAI's web search, once you turn it on ([web-search.md](web-search.md)).
- Not: an output cap, sampling settings, exact token counts (context use is an estimate),
  OpenAI's hosted tools other than web search, audio or video, and cost figures: usage
  shows "Included in your ChatGPT plan", with what the same tokens would cost at API
  prices beside it ([usage.md](usage.md)).

**Usage limits.** Your plan has its own limits, and you can set a limit for LOW. Review
both at [ChatGPT settings, Usage](https://chatgpt.com/settings/usage). When a limit is
reached, LOW stops the turn with "Usage limit reached. Review your plan or app limit in
ChatGPT settings", and links there. It does not retry, and it never switches to another
account or to an API key by itself.

**A second account or workspace** is another provider of the same type:
`low auth login chatgpt --as work` adds `[providers.chatgpt-work]` and signs in to it;
then use `chatgpt-work/<model>`. You choose the account by choosing its model.

The sign-in and its tokens are kept like an API key (below) and renewed about every hour.
[config.md](config.md#chatgpt-plan) has every detail: what is kept where, the options a
ChatGPT provider ignores, large requests, and signing in again.

## OpenRouter

1. Create a key at [openrouter.ai/settings/keys](https://openrouter.ai/settings/keys).
2. `low auth set openrouter`, the app's Settings › Providers, "OpenRouter", or
   `OPENROUTER_API_KEY`.
3. `default_model = "openrouter/<vendor>/<model>"`, for example
   `openrouter/anthropic/claude-sonnet-4-6`. `low setup` lists every model OpenRouter
   offers.

Requests go to `https://openrouter.ai/api/v1`. Which models read pictures comes from
OpenRouter's model list. Claude models on OpenRouter get Anthropic's cache markers, as on
Anthropic. LOW ships no OpenRouter prices: add a `[[prices]]` row to see costs
([config.md](config.md#usage-and-prices)).

## Venice

1. Create a key at [venice.ai/settings/api](https://venice.ai/settings/api).
2. `low auth set venice`, the app's Settings › Providers, "Venice", or `VENICE_API_KEY`.
3. `default_model = "venice/<model>"`, for example `venice/zai-org-glm-5`. `low setup`
   and the apps list Venice's models that call tools (LOW's tools need them), with their
   names.

Requests go to `https://api.venice.ai/api/v1`. LOW asks Venice to leave out its own system
prompt (`venice_parameters.include_venice_system_prompt = false`), so a model gets LOW's
instructions only. Which models read pictures and how much context each has come from
Venice's model list. Venice caches prompts by itself, and LOW sends a cache key so a
session's requests reach the same cache. Each model's effort picker offers the levels
Venice's model list names for it (Off where it takes `none`); a model whose effort cannot be
set has no picker and reasons at its own default. A key is tested with Venice's free rate-limits
endpoint, never by spending tokens. LOW ships no Venice prices: add a `[[prices]]` row to
see costs ([config.md](config.md#usage-and-prices)).

## Ollama

The built-in `ollama` provider talks to Ollama's OpenAI-compatible endpoint at
`http://127.0.0.1:11434/v1`, with no key:

```sh
ollama pull qwen3:8b
low -m ollama/qwen3:8b
```

For Ollama on another computer, give its address:

```toml
[providers.ollama]
base_url = "http://gpu-box.local:11434/v1"
```

Ollama's model list does not say which models read pictures. Mark one that does in
`models`: `models = [{ id = "qwen2.5vl:7b", vision = true }]`.

## Other OpenAI-compatible servers

Anything that speaks OpenAI's Chat Completions API works: LM Studio, vLLM, a
llama-server you run yourself or on another machine, and hosted APIs. Give it a name of
your own (letters, digits, `-` and `_`, not a built-in id or `local`):

```toml
[providers.lab]
type = "openai-compatible"        # or "llama-server" for llama.cpp's own server
base_url = "http://10.0.0.5:8000/v1"
api_key_env = "LAB_API_KEY"       # or save one with: low auth set lab
headers = { "X-Team" = "research" }   # sent with every request; not for secrets
models = [{ id = "qwen3-32b", context_window = 32768, vision = false, pdf = false }]
hide = []                         # model ids to leave out of the pickers
parallel = 2                      # sub-agents at once on this server, 1 to 24
```

Then `default_model = "lab/qwen3-32b"`. The app's Settings › Providers, "A server I run",
and the last choice of `low setup` write this for you, save the key, and list the server's
models to choose from.

| Field | What it does |
|---|---|
| `type` | `openai-compatible`, or `llama-server` so LOW reads the server's context size and picture support from its `/props` |
| `base_url` | the address, ending in `/v1`; an address with no path gets `/v1` added |
| `api_key_env` | the environment variable that holds the key. A key saved with `low auth set <name>` works too |
| `headers` | extra HTTP headers. The key itself goes as `Authorization: Bearer <key>` |
| `models` | facts the server does not report: `context_window`, `vision` (reads pictures), `pdf` (reads a PDF itself) |
| `hide` | model ids left out of every model picker |
| `parallel` | sub-agents at once; without it, a server on this computer or a private network runs one at a time ([agents.md](agents.md)) |

LOW learns a model's window from llama-server's `/props`, else from the server's model
list, else from `models`, else it assumes 128,000 tokens (8,192 for llama-server and
Ollama).

Common addresses:

| Server | `base_url` | Key |
|---|---|---|
| LM Studio | `http://127.0.0.1:1234/v1` | none |
| vLLM | `http://127.0.0.1:8000/v1` | the `--api-key` you started it with, if any |
| llama-server | `http://127.0.0.1:8080/v1` | its `--api-key`, if any |
| Groq | `https://api.groq.com/openai/v1` | `GROQ_API_KEY` when the provider is named `groq` |
| Together | `https://api.together.xyz/v1` | `TOGETHER_API_KEY` when named `together` |
| DeepSeek | `https://api.deepseek.com/v1` | `DEEPSEEK_API_KEY` when named `deepseek` |
| Mistral | `https://api.mistral.ai/v1` | `MISTRAL_API_KEY` when named `mistral` |

For one run, without any configuration:

```sh
low --base-url http://127.0.0.1:1234/v1 -m my-model
low --base-url https://api.example.com/v1 --api-key-env EXAMPLE_KEY -m some-model
```

`--base-url` works out which kind of server it is: llama-server, Ollama, OpenAI, OpenRouter
or Venice by their address or answers, and a plain OpenAI-compatible server otherwise.

## How keys are stored

API keys never go in `config.toml`, a project's files, a log, a session or the app's
protocol. When LOW needs a provider's key it looks, in order, at:

1. the provider's environment variable (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`,
   `OPENROUTER_API_KEY`, `VENICE_API_KEY`, or the provider's `api_key_env`);
2. the system keychain, under the service `low` and the provider's id: the macOS
   Keychain, Windows Credential Manager, or the Secret Service on Linux (GNOME Keyring,
   KWallet);
3. `credentials.toml` in the config folder, created readable only by you on macOS and
   Linux (on Windows it relies on your user profile's permissions).

A variable that is set wins over a saved key until you unset it. `low auth set`, `low
setup` and the apps save keys to the keychain, or to `credentials.toml` when there is no
keychain or it refuses (a locked one, say), and say which. ChatGPT sign-ins are kept the
same way.

`[secrets] store` chooses where saved keys go:

```toml
[secrets]                 # config.toml only
store = "keychain"        # the default: the OS keychain; macOS may ask for your password
# store = "file"          # credentials.toml; the keychain is never touched
```

With `"file"`, LOW never reads or writes the keychain, so it never asks for a password.
Keys saved in the keychain before are not read any more: add them again and sign in to
ChatGPT again. `LOW_KEYCHAIN=off` does the same for one run. The setting is on Settings ›
Providers and applies when LOW restarts.

```sh
low auth status            # every provider: a key or a sign-in, and where it comes from
low auth set openrouter    # save a key; `echo "$KEY" | low auth set openrouter` from a script
low auth rm openrouter     # remove a saved key from the keychain and credentials.toml
```

An app opened from the Finder, the Dock or a desktop launcher does not read your shell's
startup files, so a key you export in `~/.zshrc` reaches the terminal but not the app.
Save the key with Settings › Providers or `low auth set` instead.

Where each file lives, and how to remove them, is in [files.md](files.md); how keys are
kept away from commands and other servers is in [privacy.md](privacy.md).

## Choosing and switching models

| To change | How |
|---|---|
| The default for new sessions | `default_model` in `config.toml`; `low settings set default_model anthropic/claude-opus-5-5`; the default model row in Settings › Providers; or "Make default" on a local model in the Model manager |
| The default for one project | `default_model` in the project's `.low/settings.toml` or `.low/settings.local.toml`, used once you trust the folder ([trust.md](trust.md)) |
| One run | `low -m openai/<model>`, `low -p "…" -m claude` |
| One session, in the terminal | `/model provider/model`; type `/model ` and choose from the list |
| One session, in the apps | the model picker under the message box, `/model` in the message box, or Session › Model… in the Mac app |
| How hard it thinks | `default_effort`, `--effort`, `/effort` (Session › Effort… in the Mac app) |
| Which models the pickers list | `hide` in `[providers.<id>]`, or the Models toggles in Settings › Providers |

A model you choose in a session wins over a project's default, which wins over
`config.toml`'s. Switching a session to another model starts a new context, so the new
model reads the conversation once at full price, and attached files are sent in the forms
the new model takes ([attachments.md](attachments.md#attaching)). The picker says what will
change before you click, such as "Can't read 2 images in this chat".

Each picker row says where the model runs and what it costs: "Local · 118 tok/s", a cloud
model's price per million tokens in and out ("$4 / $20"), or "Plan". The Model manager,
for local models and downloads, is `/models` in the terminal and ⇧⌘M (Ctrl+Shift+M on
Windows and Linux) in the apps.
Every command and flag is in [cli.md](cli.md).

## What each provider can do

| | Anthropic | OpenAI API | ChatGPT plan | OpenRouter | Venice | Ollama | Other servers | Local (llama-server) |
|---|---|---|---|---|---|---|---|---|
| LOW's tools | yes | yes | yes | yes, if the model calls tools | yes; only models that call tools are listed | yes, a shorter set | yes, if the model calls tools | yes, a shorter set |
| Pictures | yes | models that read images | yes | when OpenRouter lists images | when Venice lists vision | with `vision = true` | with `vision = true` | with an image projector |
| PDFs | the PDF, or its text when large | the PDF on models that read images | the PDF when it fits | its text | its text | its text | its text, or the PDF with `pdf = true` | its text |
| Web search | yes, on by default | no | when you turn it on | no | no | no | no | no |
| Prompt caching | LOW's markers, `[cache]` lifetimes | automatic, with a cache key | automatic | Claude models: LOW's markers | automatic, with a cache key | none from LOW | none from LOW | the server's KV cache |
| Reasoning effort | low to max | only without tools | the levels each model takes | yes | the levels each model takes | no control | no control | through the chat template |
| Cost shown | LOW's prices | LOW's prices for listed models | "Included in your plan" | your `[[prices]]` | your `[[prices]]` | "Local" | your `[[prices]]`; "Local" on `127.0.0.1` | "Local" |

- **Tools.** Every route gets LOW's tools. llama-server and Ollama models get shorter
  tool descriptions, which suit smaller models. A model on OpenRouter, Venice or another
  server must support tool calls itself.
- **Pictures and PDFs.** [attachments.md](attachments.md) has the sizes and limits of each
  route, and what LOW does when a model cannot read a file.
- **Web search.** [web-search.md](web-search.md).
- **Caching.** [caching.md](caching.md).
- **Reasoning.** What the model's reasoning shows is `[ui] reasoning`
  ([config.md](config.md#ui)). A level a model lacks becomes the nearest one below it.
- **Costs.** Costs are estimates from list prices; your provider's invoice is what you
  pay ([usage.md](usage.md)).

If a provider will not answer, or a key is refused, see [troubleshooting.md](troubleshooting.md).
