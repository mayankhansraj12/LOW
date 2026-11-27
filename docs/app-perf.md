# App performance

What the desktop app costs, measured with `low-app --self-test`: a real window running the
app shell (sidebar, header, one session view) against a session host whose sessions talk
to a scripted model, so no network and no model are needed. It opens a session, sends a
message, waits for the reply, then counts what happens in two seconds of doing nothing.
Run it yourself:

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
| `input_frames_2s` | frames caused by input in that time (moving the mouse over the window, and the few frames egui draws within 250 ms of it) |
| `frame_ms_p95` | 95th-percentile time to build a frame |
| `frames` | frames drawn during the whole test |
| `sessions` | session views open at the end |
| `idle_causes` | what requested the idle frames, if any (file:line) |

## Results

Release build on a MacBook Air (Apple M5, 16 GB, macOS 27), 2026-11-27. Binary: 10.9 MB.

| Renderer | First frame | Memory | Idle frames | Frame p95 |
|---|---|---|---|---|
| wgpu (Metal) | 95–132 ms | 117 MB | 0 | 1.6–1.8 ms |
| glow (OpenGL) | 111–129 ms | 129 MB | 0 | 1.7–1.8 ms |

The first run after a build is the slow end, and its p95 can reach 18 ms while shaders
compile. The shell costs about what the single-session window before it did (wgpu:
114–130 ms, 116 MB, 1.9 ms; glow: 108–125 ms, 126 MB, 2.0 ms).

On macOS wgpu is the default: it uses less memory than OpenGL, which Apple emulates on
top of Metal. Elsewhere the default is OpenGL, which runs on the oldest GPUs. Numbers for
Linux, Windows and an 8 GB machine are still to come.

## Rules the code follows

- **No frames when nothing changes.** The window draws only on input, engine events or a
  timer the UI asked for.
- **Only the session on screen draws.** Sessions in the background keep running; their
  events wait in a queue, with consecutive streamed text merged into one event, until the
  session is shown. Their status changes (running, needs approval, finished) reach the
  sidebar at most 4 times a second.
- **Streaming text is drawn at most 30 times a second.** Token deltas schedule a frame
  33 ms ahead instead of drawing each one.
- **Timers are slow.** While a turn runs, the elapsed-time label and the spinner redraw
  8 times a second, and 4 times a second while a local model reads the prompt. While a
  session waits for the user's approval or answer nothing moves at all. egui's built-in
  spinner, which redraws every frame, is not used.
- **Disk writes stay off the UI thread.** `app.toml` (window size, sidebar, open
  sessions) is written by a background thread at most once a second; host calls and
  config writes run on the tokio runtime.

The tests check the frame rules headlessly (`cargo test -p low-app --no-default-features`):
an idle shell schedules no frame, a background session asks for none, a session waiting
for approval asks for none, and streamed text asks for one 33 ms ahead.
