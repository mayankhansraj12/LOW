# LOW documentation

Every page of LOW's documentation, grouped by what you want to do. New to LOW? Start with
the [README](../README.md), then [installing](install.md) and [providers](providers.md).

## Get started

| Page | What it covers |
|---|---|
| [Installing and updating](install.md) | The one-line installers, `low update`, every download, proxies and mirrors, uninstalling |
| [Providers](providers.md) | Setting up local models, Claude, OpenAI, the ChatGPT plan, OpenRouter, Venice and OpenAI-compatible servers |
| [Local models](local-models.md) | The catalog, downloading GGUF models, how LOW sizes them to your machine, llama-server |
| [Troubleshooting](troubleshooting.md) | Common problems and what to do about them, and how to report a bug |

## Use LOW

| Page | What it covers |
|---|---|
| [The terminal interface](tui.md) | `low`: the transcript, the composer, slash commands, the Settings area |
| [The LOW app](app.md) | `low-app`, the desktop app for Windows, Linux and macOS |
| [The Mac app](mac-app.md) | LOW.app, the native app for macOS 14 and later |
| [Command-line reference](cli.md) | Every `low` and `low-app` command, option and environment variable |
| [Sub-agents](agents.md) | Sub-agents, running them in parallel, and following them in the agents tree; background commands |
| [Attached files](attachments.md) | Images, PDFs, Office files and text: what each model can read |
| [Web search](web-search.md) | Which providers search the web, how to turn it on, and what you see |
| [Usage history](usage.md) | Tokens, cache health and cost of every request, kept on your computer |
| [Profiles](profiles.md) | How LOW works the same for every task, and profiles of your own |
| [Skills](skills.md) | Instructions the model loads when a task needs them |
| [Key bindings and your own commands](keys.md) | One `[keys]` table for every LOW interface, and slash commands of your own |
| [Themes](themes.md) | The built-in themes and making your own |

## Configure

| Page | What it covers |
|---|---|
| [Configuration](config.md) | Every setting in `config.toml`, with its default |
| [Where LOW keeps its files](files.md) | Every file and folder LOW reads and writes, on each system, and how to move or remove them |
| [MCP servers](mcp.md) | Adding tools from Model Context Protocol servers |
| [Hooks](hooks.md) | Running your own programs before and after tool calls |
| [Checking for updates and updating](updates.md) | How the check works, that it runs only when you ask, and how Update installs a new LOW in place |

## Safety and privacy

| Page | What it covers |
|---|---|
| [Privacy](privacy.md) | No telemetry; every connection LOW makes, and when |
| [Permissions](permissions.md) | What asks first, permission rules, approvals, and how commands run in each shell |
| [The OS sandbox](sandbox.md) | Running commands in a sandbox on macOS and Linux, the network allowlist, and the readers' sandbox on every OS |
| [Project settings and workspace trust](trust.md) | Project files, when they apply, and folders as broad as your home folder |
| [Security policy](../SECURITY.md) | How to report a vulnerability privately |

## How LOW works

| Page | What it covers |
|---|---|
| [Architecture](architecture.md) | The crates, the engine, the host, the apps and the tests |
| [The context system](context.md) | How a conversation fits the model's context, compaction and recall |
| [Prompt caching](caching.md) | Keeping requests byte-stable so caches hit |
| [The host protocol](bridge-protocol.md) | The JSON lines between the Mac app and `low host --stdio` |
| [App performance](app-perf.md) | What the desktop app costs, measured by `low-app --self-test` |
| [The UI design](design/ui-spec.md) | The design specification, tokens and mockups the interfaces follow |

## Contribute

| Page | What it covers |
|---|---|
| [Contributing](../CONTRIBUTING.md) | Building, the tests, and what a pull request needs |
| [Code of conduct](../CODE_OF_CONDUCT.md) | How we treat each other |
| [Making a release](../RELEASING.md) | Tagging, the release workflow, signing and Homebrew |
| [Changelog](../CHANGELOG.md) | What changed in each release |
| [Third-party notices](../THIRD-PARTY-NOTICES.md) | What LOW's programs carry under other licences |
