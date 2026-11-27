# Changelog

All notable changes to LOW are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Cargo workspace with `low-types`, `low-providers`, `low-local`, `low-core` and the `low` binary.
- OpenAI-compatible streaming adapter with llama-server support (reasoning text, timings,
  prompt-reading progress, exact token counting via `/apply-template` + `/tokenize`).
- `low doctor`: system, GPU budget from `llama-server --list-devices`, binary capabilities,
  configured providers.
- `low -p`: one-shot prompts with `text`, `json` and `stream-json` output.
- Local model manager: GGUF metadata reader (tolerates custom quantisation types), model
  shape analysis (full / sliding-window / recurrent / looped layers), memory-fit calculator
  matched to llama-server's own projection, and a detached llama-server manager with early
  abort, adoption across processes and clean stop (`low local inspect|plan|run|stop|ps`).
- Chat-template sniffing: tool support and thinking controls (`reasoning_effort`,
  `enable_thinking`) are detected automatically.
