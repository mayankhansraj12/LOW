# App performance

What the desktop app costs, measured with `low-app --self-test`: a real window, a scripted
session (no model), then two seconds of doing nothing. Run it yourself:

```sh
cargo build --release -p low-app
LOW_RENDERER=wgpu ./target/release/low-app --self-test
LOW_RENDERER=glow ./target/release/low-app --self-test
```

It prints one line of JSON:

| Field | Meaning |
|---|---|
| `renderer` | `wgpu` (Metal, Vulkan, DX12) or `glow` (OpenGL) |
| `first_frame_ms` | process start to the first frame drawn |
| `rss_mb` | resident memory with one session open |
| `idle_frames_2s` | frames drawn in two idle seconds with no input. Must be 0. |
| `input_frames_2s` | frames caused by input in that time (moving the mouse over the window) |
| `frame_ms_p95` | 95th-percentile time to build a frame |
| `idle_causes` | what requested the idle frames, if any (file:line) |

## Results

Release build on a MacBook Air (Apple M5, 16 GB, macOS 27), 2026-11-27. Binary: 9.8 MB.

| Renderer | First frame | Memory | Idle frames | Frame p95 |
|---|---|---|---|---|
| wgpu (Metal) | 114–130 ms | 116 MB | 0 | 1.9 ms |
| glow (OpenGL) | 108–125 ms | 126 MB | 0 | 2.0 ms |

On macOS wgpu is the default: it uses less memory than OpenGL, which Apple emulates on
top of Metal. Elsewhere the default is OpenGL, which runs on the oldest GPUs. Numbers for
Linux, Windows and an 8 GB machine are still to come.

## Rules the code follows

- **No frames when nothing changes.** The window draws only on input, engine events or a
  timer the UI asked for.
- **Streaming text is drawn at most 30 times a second.** Token deltas schedule a frame
  33 ms ahead instead of drawing each one.
- **Timers are slow.** While a turn runs, the elapsed-time label and the spinner redraw
  8 times a second, and 4 times a second while a local model reads the prompt. egui's
  built-in spinner, which redraws every frame, is not used.

The UI tests check the first and last rules headlessly (`cargo test -p low-app
--no-default-features`).
