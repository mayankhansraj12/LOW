# Local models

LOW runs GGUF models with llama.cpp's `llama-server`, which it starts, sizes and stops for
you. Nothing leaves your machine. LOW never downloads `llama-server` itself; you install
it once.

You can also talk to a server you run yourself (Ollama, LM Studio, a `llama-server` you
started): `low --base-url http://127.0.0.1:8080/v1`, or an `openai-compatible` provider in
config.toml ([providers.md](providers.md)). LOW then sizes and starts nothing, and counts
the requests as "Local" when the address is on this computer.

## 1. Install llama-server

| | |
|---|---|
| macOS | `brew install llama.cpp` |
| Windows | `winget install llama.cpp` |
| Linux | `brew install llama.cpp`, your package manager, or a release from [github.com/ggml-org/llama.cpp/releases](https://github.com/ggml-org/llama.cpp/releases) |

Forks work too (some quantisations, such as ternary `PTQ1_0`, need one). LOW looks for
the binary in this order: the model's own `binary = ...` in `[[local.models]]`, then
`[local] server_binary`, then `$LLAMA_SERVER`, then `llama-server` on your `PATH`. It
reads the binary's `--version`, `--list-devices` and `--help` to learn its build, the
GPUs it sees and which options it supports, and leaves out any option the build lacks.
When none is found, LOW says "llama-server not found" and how to point it at one.

## 2. Get a model

```sh
low local catalog                   # suggested models and which fit this machine
low local pull bonsai-2.5-27b       # a catalog model
low local pull owner/Some-Model-GGUF            # any GGUF repo on Hugging Face
low local pull owner/Some-Model-GGUF:Q4_K_M     # one quantisation
low local pull owner/Some-Model-GGUF:file.gguf  # one file
low local pull https://huggingface.co/owner/Some-Model-GGUF/blob/main/file.gguf
```

The catalog lists official releases that are not gated and make tool calls, each with the
smallest download and whether it likely fits ("likely fits" or "too big here").

| `pull` option | What it does |
|---|---|
| `--list` | only show the files and how each would run here; download nothing |
| `-y`, `--yes` | take the recommended file without asking |
| `--rev REV` | a branch, tag or commit instead of `main` |
| `--id ID` | the id to register the model under (default: from the file name) |
| `--no-register` | download only; leave config.toml alone |

Before downloading anything large, `pull`:

1. lists the repo at a fixed commit, so every file comes from the same version;
2. reads only the GGUF header of one file, a few MB fetched with a ranged request, to
   learn the architecture (layers, attention layout, KV size per token, chat template);
3. works out how each file would run here, and marks the one it recommends:

```
prism-ml/Ternary-Bonsai-2.5-27B-GGUF @ 28a7093
  model           Ternary-Bonsai-2.5-27B · 64 layers, 16 full attention, 48 recurrent
  chat template   tool calls · reasoning_effort (low, medium, xhigh) · enable_thinking
  this machine    12123 MiB free on Apple M5 (1024 MiB kept free)

      file                                         size  on this machine
    1 Ternary-Bonsai-2.5-27B-PTQ1_0.gguf         6.0 GB  fits · 64K context
    2 Ternary-Bonsai-2.5-27B-PTQ1_0-mtp.gguf     6.2 GB  fits · 64K context
    3 Ternary-Bonsai-2.5-27B-PQ2_0.gguf          7.3 GB  fits · 64K context · q8_0 KV
    4 Ternary-Bonsai-2.5-27B-PQ2_0-mtp.gguf      7.5 GB  fits · 64K context · q8_0 KV
  * 5 Ternary-Bonsai-2.5-27B-Q2_0.gguf           7.7 GB  fits · 64K context · q8_0 KV
    6 Ternary-Bonsai-2.5-27B-Q2_0-mtp.gguf       7.9 GB  fits · 64K context · q8_0 KV
  (* recommended for this machine)
```

The recommendation is the largest file that still runs with the full default context and
an 8-bit or better KV cache. An agent re-reads its context every turn, so more context
beats slightly bigger weights. When memory is tight, it takes the file with the most
margin instead. It passes over unquantised files (F16, BF16) and files with MTP layers,
whose extra weights LOW does not use yet. Draft models for speculative decoding
(`mtp-…`, `dflash-…`, `eagle3-…`) are not listed at all.

Downloads resume: run the same command again after an interruption. Each file is checked
against the SHA-256 the repo publishes, then moved into place under
`~/.local/share/low/models/<owner>/<repo>/`, and the model is added to `config.toml` as
`local/<id>`. `low local ls` lists configured and downloaded models, including partial
downloads.

- `HF_TOKEN` is needed for gated or private repos. It is sent to huggingface.co only, and
  never to the download CDN after a redirect.
- `HF_ENDPOINT` points LOW at a Hugging Face mirror. Your token is not sent to mirrors.

You can also use a GGUF you already have: `low local run ./model.gguf` (or `plan`,
`inspect`), or add it with `low setup` or a `[[local.models]]` entry
([config.md](config.md)):

```toml
[[local.models]]
id = "my-model"
path = "/path/to/My-Model-Q4_K_M.gguf"   # a full path: `~` is not expanded
ctx = "auto"        # or a number of tokens, such as 32768
kv = "q8_0"         # f16, q8_0 or q4_0; left out, LOW chooses
```

The other keys of an entry (`binary`, `mmproj`, `thinking`, `sampling`, `extra_args`, and
the `read_tps`, `gen_tps` and `source` LOW writes) are in [config.md](config.md).

### Models that read pictures

A local model reads pictures, and the pages of a scanned PDF, when llama-server is started
with its image projector (a second, smaller GGUF file, `mmproj`). Three catalog models
have one: `internvl3-2b` (InternVL3 2B, 1.1 GB and a 0.34 GB projector), `qwen3-vl-4b`
(Qwen3-VL 4B, 2.5 GB and 0.45 GB) and `qwen3-vl-8b` (Qwen3-VL 8B, 5.0 GB and 0.75 GB).
`low local catalog` says "reads images" of each, and the app's Discover page has a
`vision` filter; `low setup` offers them but never suggests one as the default.

Pulling a model whose repository has a projector downloads it too: the one beside the
model file, in the model's own quantisation where there is one, else `Q8_0`. The fit plan
counts its size, and the projector is recorded in the model's entry:

```toml
[[local.models]]
id = "qwen3-vl-4b"
path = "/models/Qwen/Qwen3-VL-4B-Instruct-GGUF/Qwen3VL-4B-Instruct-Q4_K_M.gguf"
mmproj = "/models/Qwen/Qwen3-VL-4B-Instruct-GGUF/mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf"
```

LOW then starts the server with `--mmproj <path>`. For a GGUF you already have, add
`mmproj = "<path>"` to its entry yourself. Removing a model and its file in the app's
model list removes its projector too when LOW downloaded it into its models folder; a
projector kept elsewhere is yours and stays.

With a projector, a local model takes PNG and JPEG pictures at up to 1,024 px, and at most
8 pictures in a request, a scanned PDF's pages included. Without one, a picture waits for
a choice ("Choose another model" or "Remove") and a PDF goes as its text
([attachments.md](attachments.md)).

## 3. Run it

```sh
low -m local/bonsai-2.5-27b          # or set default_model and just run: low
low local inspect bonsai-2.5-27b     # what the model needs in memory (reads its header only)
low local plan bonsai-2.5-27b        # what LOW would start, and why
low local run bonsai-2.5-27b         # start it in the background now
low local ps                         # running models: pid, address, context, log
low local stop bonsai-2.5-27b        # or: low local stop --all
low local ls                         # configured and downloaded models
```

`plan` and `run` take `--ctx N` and `--kv f16|q8_0|q4_0` to try another context or KV
cache type; `run` also takes `--port N` (default: a free port, or `[local] port`). `plan`
exits with status 2 when the model does not fit. In the terminal, `/models` (or
`low settings models`) opens the model manager, which does the same with a screen
([tui.md](tui.md)). Every `low local` command is in [cli.md](cli.md).

### How LOW sizes a model

Memory on the GPU is the sum of:

- **weights** (from the tensor list);
- **KV cache**: per token, for each full-attention layer (counting repeated passes of
  looped layers), the key and value heads times their size. Sliding-window layers only
  keep their window, and recurrent layers keep a fixed state instead;
- **compute buffers**: a few hundred MiB, more without flash attention.

LOW aims for a default context of up to 64K tokens: less if the model was trained on
less, or if your measured reading speed would need more than ten minutes to fill it. It
then walks down a ladder of context sizes (to 8K at the least) and KV cache types (f16,
q8_0, q4_0) until the total fits the GPU budget, which is the free GPU memory reported by
llama-server minus `[local] gpu_headroom_mib` (1024 MiB by default). Without a GPU, the
budget is free system memory. A model's own `ctx` or `kv` fixes that part of the ladder,
and a projector (below) counts against the budget too.

| Verdict | Meaning |
|---|---|
| fits | within budget with room to spare |
| tight | within 5 % of the budget: it runs, but other apps may push it out |
| does not fit | LOW refuses to start it and says how much memory it needs |

While llama-server loads, LOW watches its log. If the server's own projection exceeds the
budget, LOW stops it before it starts swapping.

The model manager's context control asks for a plan as you move it: the same sizing for
the context and KV cache type you pick, from the model's header alone, so it runs no
program and loads nothing.

### Watching a model load

llama-server prints no progress while it loads, only where each stage begins. LOW reads
those lines and shows the stage: Start (the process), Read (`loaded meta data`), Load
(`loading model tensors`, then device setup after `offloaded N/N layers`) and Warm
(`warming up the model`), until `model loaded`.

How long each stage took is kept in `~/.local/state/low/models.toml`, by model and server
settings. The next load of the same model shows a bar against that record and the time
left: "Loading bonsai-2.5-27b · about 9 s left". The bar never runs ahead of a stage whose
line has not come yet, and stops at 90 % until the server answers. The first load of a
model, or one with new settings, shows the stage and the seconds so far instead: there is
no false percentage.

A newer llama-server reports the weights' own progress on `/models/sse`. LOW tries it once
per llama-server build and remembers the answer in the same file; where it works, that
fraction places the bar while the weights load. Build 12232 does not report it, and LOW
goes on without it.

### Thinking and sampling

LOW reads the chat template for tool-call support and thinking controls
(`reasoning_effort` levels, `enable_thinking`). `/effort` in a session, or `--effort` on
the command line, then maps to what the template understands. The template reads the
effort at the top of the conversation, so a change starts a new context epoch and the
model reads the conversation again ([caching.md](caching.md#effort-changes)). Per-model
overrides (`thinking`) and sampling settings (`sampling`) are described in
[config.md](config.md).

### Servers between sessions

A local model loads when you send the first message, in the terminal (`low`, `low --resume`)
as in the app; opening a session never starts it, and a server already running for it is
used as it is. `low -p` loads it at once, since it sends straight away.

A saved chat whose local model is no longer configured opens on another one, and a note
says so: `default_model` when it is a local model, else the first of `[[local.models]]`,
else `default_model`. Nothing is sent until your next message, so you can pick a model
first.

A started server keeps running while you use it and is reused by later runs with the same
settings (it shows in `low local ps`). With `[local] keep_alive = "session"` (the
default), LOW stops the servers it started when you quit, and a server it started stops
after `[local] idle_minutes` (15) without a turn; `0` never stops it for being idle.
`"always"` leaves them running, so the next start is instant. Server logs are in
`~/.local/state/low/logs/`, and the record of each running server in
`~/.local/state/low/servers/` ([files.md](files.md)).

### Several sessions on one model

llama-server keeps one conversation in its cache (its other slots, with `[agents] local`,
are that conversation's sub-agents'), so sessions that share a local model take turns: a session's turn has the model until it ends, and a session that sends
meanwhile waits in line. Its row and status line say "Queued for granite-4.2-3b", behind
the session that has the model, and how much it will read again (the server's cache then
holds the other conversation). When the session that has the model waits for your
approval or answer for more than 20 seconds, the model serves the next session in line;
the first one carries on once that turn ends. Cloud models are not queued.

Before you send, the status line says when the model's cache holds another session:
"This session is not in the model's cache: about 2.5 min to re-read 18K tokens."

When a session comes on screen and its model is running and free, LOW reads the
session's system prompt and tools into the cache while you type (once per conversation
epoch; it never starts a server for this).

In the app, a session you are not looking at that stays idle for 10 minutes (3 in
low-memory mode) has its engine shut down; it resumes from its log as soon as you look at
it again, with nothing re-read when the server's cache still holds it. In low-memory mode
(`[app] low_memory`: `"on"`, or `"auto"`, the default, on a computer with 8 GB of memory
or less) a server LOW started also stops after 5 idle minutes instead of 15, unless you
set `[local] idle_minutes` to something other than 15.

### Sub-agents on this computer

Sub-agents are offered to a local model only with `[agents] local = true`
([agents.md](agents.md#local-models)). Then, when LOW starts the model, it works out how
many sub-agents this computer can run beside the conversation, and starts llama-server
with one slot for the conversation and one for each of them (`-np`). Nothing about the
start changes while `local` is off: one slot, the same arguments as before.

Every slot keeps the context window the conversation would have alone, with the same KV
cache type. llama-server splits its context (`-c`) evenly between its slots, so LOW asks
for the window times the number of slots. The number of sub-agents is the largest `k`
for which all of these hold:

- the plan with `k + 1` slots stays out of the "tight" band of the GPU budget: the
  weights, the projector and the compute buffers once, and the KV cache, the
  sliding-window cache and the recurrent state once per slot (the context checkpoints in
  host memory are kept per slot too);
- `k` is at most half the CPU threads (at least 1);
- `k` is at most 24.

When the one-slot plan is already tight, or a second slot does not fit, the server keeps
one slot and sub-agents run one at a time in it, pushing the conversation out of the
cache. LOW never makes the conversation's window smaller to fit more slots. Some
examples, with a dense 8B model at 4.6 GB (Q4_K_M) and a 3B one at 1.8 GB, at their
default 64K context and at 32K:

| Computer | 8B, 64K | 8B, 32K | 3B, 64K | 3B, 32K |
|---|---|---|---|---|
| Mac, 8 GB, 8 threads | does not fit | does not fit | 0 | 1 |
| Mac, 16 GB, 10 threads | 0 | 0 | 2 | 5 |
| Mac, 36 GB, 12 threads | 1 | 3 | 6 | 6 |
| Mac, 128 GB, 16 threads | 8 | 8 | 8 | 8 |
| 24 GB GPU (23.5 GB free), 32 threads | 1 | 3 | 7 | 15 |
| No GPU, 48 GB of 64 free, 16 threads | 3 | 8 | 8 | 8 |

A Mac's GPU budget here is three quarters of its memory, less the 1024 MiB of headroom.
Each request names its slot (llama-server's `id_slot`): the conversation keeps slot 0,
and each sub-agent a slot of its own while it runs, so the conversation's prompt cache
stays and is not read again after the batch. On such a server the model may ask for
several tools in one answer. The number is decided when the model loads: turning
`[agents] local` on or off applies the next time it loads. Settings › Advanced ›
Sub-agents › On this computer shows it for the model loaded now.

### In the model picker

Each local model's row says "Local", with its reading speed once measured ("Local · 118
tok/s"). A cloud model's row gives its price per million tokens in and out ("$4 / $20"),
and a ChatGPT plan model says "Plan". A model that reads pictures adds "reads images". To
keep a provider's models out of the pickers (the Providers page's "Models" toggles do the
same):

```toml
[providers.anthropic]
type = "anthropic"
hide = ["claude-haiku-5-5"]
```

The default model is always listed. A download shows its rate, averaged over the last few
seconds.

### Measuring a model

`low local bench <model>`, or Benchmark in the model manager, reads a fixed prompt and
writes 64 tokens twice and keeps the second run's speeds as `read_tps` and `gen_tps` in
the model's `[[local.models]]` entry. LOW uses them to price a context re-read and a model
switch, to cap the default context (above), and in the pickers. The benchmark waits for a
session's turn to end, and starts the model if it is not running (`low local bench` stops
it again afterwards). Both runs are one `bench` record in the usage history
([usage.md](usage.md)).

## When memory is short

- Pick a smaller file: `low local pull <repo> --list` shows what fits.
- Use a q8_0 KV cache (`kv = "q8_0"` in the model's entry, or `--kv q8_0`): half the
  memory of f16 at a quality cost that is hard to notice. q4_0 costs more quality.
- Use a shorter context: `ctx = 32768` (or `--ctx 32768`).
- Keep less memory free for other apps: lower `[local] gpu_headroom_mib`, at the risk of
  the system swapping.
- Close memory-hungry apps. Browsers count.
- On Apple Silicon, macOS lets the GPU use about 65–75% of RAM by default. Raising it
  with `sudo sysctl iogpu.wired_limit_mb=<MiB>` (it resets at reboot) helps, but leave
  macOS several GB. LOW never runs `sudo` for you.

More help when a model does not start or runs slowly: [troubleshooting.md](troubleshooting.md).
