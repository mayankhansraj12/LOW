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
