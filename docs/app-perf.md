# App performance

What the desktop app costs, measured with `low-app --self-test`: a real window running the
app shell (sidebar, header, one session view) against a session host whose sessions talk
to a scripted model, so no network and no model are needed. It opens a session, sends a
message, watches the reply being read and streamed, counts what happens in two seconds of
doing nothing, then holds each case asked for still (below). Run it yourself:

```sh
cargo build --release -p low-app
LOW_RENDERER=wgpu ./target/release/low-app --self-test --case all
LOW_RENDERER=glow ./target/release/low-app --self-test --case all
```

It prints one line of JSON: the fields of the report below (`ui` to `problem`), then
egui's own:

| Field | Meaning |
|---|---|
| `renderer` | `wgpu` (Metal, Vulkan, DX12) or `glow` (OpenGL) |
| `rss_mb` | resident memory with one session open (the same figure as `memory_mb`) |
| `idle_frames_2s` | frames drawn in two idle seconds of the workspace after the first turn, with no input. Must be 0. |
| `input_frames_2s` | frames caused by input in that time (moving the mouse over the window, and the few frames egui draws within 250 ms of it) |
| `frames` | frames drawn during the whole test |
| `sessions` | session views open at the end |
| `shadows` | shadows the palette and a toast cast with the normal look: more than 0, or `low_memory_shadows` would count nothing |
| `stream_frames` | frames drawn while the scripted reply streamed (`stream_redraws_per_s` is these a second) |
| `read_frames` | frames that showed a new reading value while the scripted prompt was read (`read_updates_per_s` is these a second) |
| `idle_causes` | what requested the idle frames of `idle_frames_2s`, if any (file:line) |
| `history_first_frame_ms` | with `history`: when the frame that first drew the long session at its end came, in ms from the start |

## The self-test cases (both apps)

Both apps' self-tests report the same thing, named in `low_view::selftest`
(`crates/low-view/src/selftest.rs`); `tests/fixtures/ui/selftest-report.json` is an
example that both apps' tests read.

**How to run it.** `--case NAME` after `--self-test`, repeatable, or `--case all`:

```sh
cargo build -p low-app --profile perf
./target/perf/low-app --self-test --case all
./target/perf/low-app --self-test --case workspace --case terminal
dist/LOW.app/Contents/MacOS/LOW --self-test --case all          # the bundled host
dist/LOW.app/Contents/MacOS/LOW --self-test --demo --case all   # FakeHost, without `switch` and `history`
dist/LOW.app/Contents/MacOS/LOW --self-test --case switch --case history   # what CI runs
```

Measure in the `perf` profile: release code without fat LTO, so a build takes minutes
rather than the release profile's link time, and the numbers are close to a release
build's. `cargo test -p low-app --profile perf` runs the performance tests the same way.
The figures in `cargo test`'s default profile are not optimised and say little. Record
figures on a quiet machine: a build running beside the self-test changes every number.

**Method.** Each run first does what the self-test always did (open the window, run one
scripted turn against a scripted model, no network and no model). Then each case asked
for, in the order below, sets up its screen, waits until it is drawn, and holds it still
for two seconds (`IDLE_WINDOW_SECS`) with no input. In that window it counts what nothing
the user did caused: frames drawn (egui) or host updates applied (macOS). Input that
arrives anyway, such as the pointer moving over the window, is counted apart and not held
against the case.

| Case | The screen held still |
|---|---|
| `workspace` | the workspace with a session on screen and its composer focused |
| `terminal` | the same session in the terminal view |
| `models` | the model manager with a download paused |
| `settings` | the settings page |
| `usage` | the Usage page, on a week by model |
| `background` | the workspace while a session in the background runs a scripted turn; its sidebar row's state changes may be drawn, nothing else |
| `settle` | the workspace after the inspector opened and closed, once `settle_ms` (450) has passed: every transition has ended |
| `review` | the inspector open on Review over a 30-file change, its edge moved by 200 points and back, review mode turned on and off, `settle_ms` later. It also reports the inspector's widths and `review_open_ms` |
| `launch` | the workspace as the launch animation leaves it |
| `attach` | a tray of three attached files and a sent message's gallery |
| `attach_drop` | the chat area after a drag of files entered and left it |
| `agents` | the Agents tab on a finished batch of sub-agents, one of them selected |
| `switch` | macOS only, on the bundled host: four saved sessions, the biggest a long one of 5,005 cells, each shown in turn three times round, as a click in the sidebar shows it (from the second round each is kept, parked; the case keeps five even where the app would keep one, as on a machine with 8 GB or less such as CI's runner). Timed as `switch_ms` and `switch_back_ms` (the 40-turn session, cold and kept), `switch_cold_ms` (the long session, not open in the host, to content at its end) and `switch_kept_ms` (back to the long session while kept, to the first frame that shows it as it was left). Last, the long session is scrolled up by the wheel, left for another and shown again: it must come back within 1 point, by the rows laid out both times (else by the scroll view's offset). Then the self-test's own session, held still. `--demo --case all` leaves it out, since FakeHost saves no sessions |
| `history` | a long session scrolled from its end to its first cell by the wheel, then "Jump to latest", then held still on it (the plan for seamless history). egui: 600 points a frame. macOS: first for 15 seconds at G2's 3,000 points a second, where the reader must never outrun the pages fetched ahead, then 600 points a frame (tens of thousands a second), where it does by design and the top sentinel shows: G3's reader, whose wait for each page is measured. macOS: a session shaped like R5K (715 turns, 5,005 cells) saved on the bundled host and opened as a click opens it, holding the attach window and fetching earlier pages by itself as it is scrolled; `--demo --case all` leaves it out. egui: R10K (`low_view::sample::long_session(1430)`, 10,010 cells) in a session of its own, every cell in the one scroll range. It reports the `history_` fields below |

Each turn of the long session is a question; an answer with reasoning, one sentence and
three tool calls (`read`, `grep`, `bash`); their three results of 60 lines each; and a final
answer of about 1 KB of markdown with a list, a code block and a table: seven cells a turn
(`low_view::sample::long_session`; the Mac's self-test writes the same shape as a saved log,
`SwitchLog.Shape.long`).

Around the cases it measures the redraws and text layouts a second while a scripted reply
streams and the reading updates a second while a scripted prompt is read (from one step into each phase: a reading step, a
streaming frame, so the frames that show the phase beginning are not counted), the shadows drawn in low-memory mode, memory with one
session open, the time to the first frame and the frame build time.

**The report** is one line of JSON. Fields an app does not measure yet are left out; an
app may add its own after these (egui's `renderer`, the macOS host's footprint).

| Field | Meaning |
|---|---|
| `ui` | `egui` or `swiftui` |
| `ok` | every case and every measurement passed; the exit code is 1 otherwise |
| `debug` | `true` for a debug build, left out otherwise: its times are reported and not held to their limits (the switches, Review's opening, the history's longest frame); its counts are. egui: a build with debug assertions. macOS: an app built for debugging, or `LOW_SELF_TEST_DEBUG=1`, which says the bundle's helper is a debug build: `cargo xtask bundle-mac` always builds the app for release and builds `low` for debugging without `--release`, as CI's bundle is |
| `first_frame_ms` | from the process starting to the first frame on screen |
| `memory_mb` | the app's memory with one session open (egui: resident set; macOS: physical footprint) |
| `stream_redraws_per_s` | redraws a second while the scripted reply streamed (text, follow glide and working indicator); reported, no limit, since motion may draw at the display's rate |
| `stream_layouts_per_s` | text layouts a second while the scripted reply streamed; at most 30 (`stream_fps`). The macOS app does not report it yet |
| `read_updates_per_s` | new reading values shown a second while the scripted prompt was read; at most 4 (`spinner_fps_reading`); the indicator's frames between them are not counted |
| `low_memory_shadows` | shadows drawn in low-memory mode; must be 0 |
| `frame_ms_p95` | the 95th percentile of the time to lay out and draw a frame, in ms |
| `launch_ms` | how long the launch animation ran, in ms; at most 2200 (`intro_max_ms`). 0 when there is none |
| `launch_live` | animations still live when it ended (`Motion::live()`); must be 0 |
| `switch_ms` | macOS, case `switch`: from a click in the sessions list to the frame that draws the biggest saved session at its end; at most 150 |
| `switch_back_ms` | macOS, case `switch`: the same for a session whose screen was kept (the last five); at most 150, target 60 |
| `switch_cold_ms` | macOS, case `switch`: from a click in the sessions list to content at the end of the long session (5,005 cells) when the host did not have it open; at most 250, target 150 |
| `switch_kept_ms` | macOS, case `switch`: from a click in the sessions list to the first frame that shows the long session as it was left, while it was kept (the median, the return after it was left scrolled up among them); at most 50, target 33 |
| `history_cells` | case `history`: the cells of the session it scrolled through |
| `history_drift_pt` | case `history`: the most the row read at the top of the view moved from one frame to the next beyond what the wheel moved it, in a frame where the view moved and something above the row changed height; at most 1. macOS: only where a page or a piece of one went in or its hold could still be running (one began or went in within the tracker's longest hold, 1 s, or cells waited to go in); a frame in which the view did not move, the view moved by other than the step with nothing changed above, or the row stayed put while the page went in, is counted apart (below) and is no drift |
| `history_estimate_drift_pt` | case `history`, macOS: the same in frames with no page going in, where it is the lazy stack re-estimating the rows above as they are first laid out (rows near the top of the session meeting the view, say). The plan for seamless history leaves those estimates alone this round (8.1, U4): reported, no limit |
| `history_gap_frames` | case `history`: frames in which the first cell held was in view while earlier cells existed, so the reader had outrun what was loaded; must be 0. macOS: counted while the wheel turns at G2's 3,000 points a second; the faster part's are reported apart (`history_fast_gap_frames`, `history_sentinel_ms_max`). egui holds every cell, so 0 |
| `history_page_ms_p95` | case `history`: the 95th percentile of a page's time. macOS: from its request to its rows in the model (the mounted view puts it in); egui, which has no pages: a frame's time while scrolling. Reported, no limit (macOS target: 40) |
| `history_hitch_ms` | case `history`: the longest frame while the wheel turned (macOS: from one display frame to the next; egui: the frame's build time); at most 50 |
| `history_cuts_main` | case `history`, macOS: fetched messages whose markdown was cut into segments on the main thread rather than off it as the page was fetched; must be 0 |
| `thumb_textures` | egui, case `attach`: thumbnail textures alive afterwards; at most 24, and 0 in low-memory mode |
| `cases` | the cases that ran, in order (below) |
| `problem` | why the self-test stopped before it finished |

Each entry of `cases`:

| Field | Meaning |
|---|---|
| `case` | its name, as `--case` takes it |
| `idle_2s` | frames (egui) or host updates (macOS) in the idle window that nothing the user did caused; must be 0 |
| `input_2s` | what the user did cause in that window; not counted |
| `idle_causes` | what asked for each counted one: `file:line reason` (egui) or an event's kind (macOS), with `xN` when it came N times; left out when empty |
| `problem` | why the case could not be measured, e.g. the screen did not appear in time; left out when it was |
| `inspector_min`, `inspector_max`, `inspector_w`, `inspector_moved` | case `review`: the inspector's narrowest and widest width (300 and 640 to pass), its width at the end, and how far moving its edge changed it |
| `review_open_ms` | case `review`: from opening Review on the 30-file change to its first frame; at most 150 |

A case asked for and not built yet is reported with `"problem":"not measured yet"`, and
the run fails.

The macOS app adds `switch_reparsed`, `switch_kept_moved_pt`, `switch_kept_at`,
`switch_not_shown`, `history_frames`, `history_pages`, `history_moving_frames`,
`history_stalled_frames`, `history_irregular_frames`, `history_held_frames`,
`history_pace_frames`, `history_pace_pages`, `history_fast_gap_frames`,
`history_sentinels`, `history_sentinel_ms_max` (at most 250 in a release build: G3, each
page in at most 250 ms once the reader outran them), `history_drift_at`,
`history_estimate_drift_at` and `low_memory`
after these ([mac-app.md](mac-app.md#the-self-test)). A switch no frame showed in time
makes the median it belongs to null; `switch_not_shown` says which and why.

**On CI.** The macOS job bundles LOW.app (`cargo xtask bundle-mac --sign -`: the app for
release, `low` for debugging) and runs `--self-test --demo`, then `--self-test --case switch
--case history` on the bundled host with `LOW_SELF_TEST_DEBUG=1`. The runner's windows do
not draw as a laptop's do, and the helper is a debug build, so that run reports its times and
is held to the counts only: no idle update, every switch shown, the long session back within
1 point, no drift over 1 point, no gap frame, no message cut on the main thread. The times
are held by a release bundle (`cargo xtask bundle-mac --release`) on a laptop.

### Figures for seamless history and switching (the close of the plan)

To be measured at the close of the plan for seamless history, on the reference laptop with
release builds: before, `main` at 0.1.0 with the `switch` case and `LOW_SELF_TEST_SESSIONS`
naming a folder that holds an R5K log (`LOW_SELF_TEST_SWITCH_LOG=1`); after, `--self-test
--case switch --case history` on a release bundle, and the egui app's `history` case. CI's
debug runs give the counts only.

| Figure | Limit | Before | After, macOS | After, egui |
|---|---|---|---|---|
| `switch_ms` (40 turns) | 150 ms | at the close | at the close | n/a |
| `switch_back_ms` (40 turns, kept) | 150 ms | at the close | at the close | n/a |
| `switch_cold_ms` (R5K, not open) | 250 ms, target 150 | at the close | at the close | n/a |
| `switch_kept_ms` (R5K, kept) | 50 ms, target 33 | at the close | at the close | n/a |
| `switch_kept_moved_pt` (R5K left scrolled up) | 1 pt | n/a | at the close | n/a |
| `history_cells` | at least 5,000 | n/a | at the close | at the close |
| `history_drift_pt` | 1 pt | n/a | at the close | at the close |
| `history_estimate_drift_pt` (macOS) | none | n/a | at the close | n/a |
| `history_gap_frames` (macOS: at 3,000 pt/s) | 0 | n/a | at the close | at the close |
| `history_sentinel_ms_max` (macOS: 600 pt a frame) | 250 ms | n/a | at the close | n/a |
| `history_page_ms_p95` | none (macOS target 40 ms) | n/a | at the close | at the close |
| `history_hitch_ms` | 50 ms | n/a | at the close | at the close |
| `history_cuts_main` | 0 | n/a | at the close | n/a |

### Figures, 28 November 2026

Measured on 2026-11-28, on an Apple silicon laptop with 16 GB of memory and
macOS 27: release builds (`cargo build --release -p low-app`; `cargo xtask bundle-mac
--release --sign -`, on its bundled host), `--self-test --case all` three times each with
a temporary `LOW_HOME` and `LOW_KEYCHAIN=off`, the median of the three. Every run of both
apps reported `ok: true`. A dash: the app does not measure it yet.

| Figure | Limit | egui (wgpu) | macOS |
|---|---|---|---|
| `workspace` idle | 0 | 0 | 0 |
| `terminal` idle | 0 | 0 | 0 |
| `models` idle | 0 | 0 | 0 |
| `settings` idle | 0 | 0 | 0 |
| `background` idle | 0 | 0 | 0 |
| Stream redraws a second | at most 30 at the time; no limit now | 28.2 | — |
| Reading updates a second (then reported as `read_redraws_per_s`) | at most 4 | 4.0 | — |
| Low-memory shadows | 0 | 0 | — |
| Memory, one session | | 110.5 MB | 49.3 MB (the host 4.5 MB more) |
| First frame | | 118 ms | 218 ms |
| Frame build p95 in the self-test | | 2.05 ms | — |
| Frame build p95 in a 10,000-cell session (`crates/low-app/tests/perf.rs`, perf profile) | 4 ms | 0.57 ms | n/a |

The 10,000-cell figure is headless (no renderer), measured on 2026-11-29 on the same
laptop: the median of three runs' p95 over 80 pages (0.54 to 0.62 ms; worst page 0.84 ms).

The macOS runs also had 0 host updates in the idle window after the turn and in the
terminal view, 23 to 28 main-thread wakeups and 4.8 to 7.1 ms of CPU in those two
seconds, and a jump to the end that landed on it.

Earlier figures, from the single-turn self-test before the cases existed: egui in
[the first figures](#the-first-figures-27-november-2026) below; the macOS bundle on the
real host: first frame 1171 ms, 51.1 MB, 0 idle updates, 46 idle wakeups. The macOS
self-test's own fields are described in [mac-app.md](mac-app.md#the-self-test).

### Figures, 30 November 2026

Measured on 2026-11-30 on the same laptop, with no build running, a
temporary `LOW_HOME` and `LOW_KEYCHAIN=off`. egui: `--profile perf` with `wgpu` (two
runs) and `glow`, and the release build with `wgpu`. macOS: the release bundle
(`cargo xtask bundle-mac --release --sign -`), on its bundled host through `LOW_HOST_BIN`
(three runs, the median) and with `--demo` (FakeHost, without `switch`, which needs the
real host to list the sessions it saves). Every run reported `ok: true` and `idle_2s` 0 in
every case (`workspace`, `terminal`, `models`, `settings`, `usage`, `background`, `settle`,
`review`, `launch`, and on the Mac `switch`).

| Figure | Limit | egui perf wgpu | egui perf glow | egui release wgpu | macOS, real host | macOS `--demo` |
|---|---|---|---|---|---|---|
| First frame | | 95 ms (409 ms on the first run after the build) | 148 ms | 95 ms | 710 ms (247–771) | 265–766 ms |
| Memory, one session | | 115.3 MB | 126.3 MB | 111.6 MB | 54.2 MB, the host 5.0 MB more | 57.9 MB |
| Frame build p95 | | 1.51 ms | 0.80 ms | 1.26 ms | — | — |
| Stream layouts a second | at most 30 | 23.5 | 25.0 | 23.0 | — | — |
| Stream redraws a second | | 60.0 | 103.8 | — | — | — |
| Reading updates a second | at most 4 | 3.9 | 3.9 | 4.0 | — | — |
| Launch animation | at most 2,200 ms | 2,033 ms | 2,003 ms | 2,033 ms | 1,906 ms | 1,906 ms |
| `settle` idle | 0 | 0 | 0 | 0 | 0 | 0 |
| `review_open_ms` (Review opened cold, to its first frame) | at most 150 | — | — | — | 64 | 61–63 |
| `switch_ms` (to the biggest session) | at most 150 | — | — | — | 62 (55–68) | — |
| `switch_back_ms` (back to a kept session) | target 60 | — | — | — | 62 (55–68) | — |
| Idle wakeups, two seconds | | — | — | — | 23–58 | 48–50 |

`switch_back_ms` is at its 60 ms target in one run of three and 2 to 8 ms over it in the
others; the limit of both switches is 150 ms. The macOS first frame varies most between
runs: the first runs after a bundle start a new binary cold.

### Figures with attached files, 30 November 2026

Measured on 2026-11-30 on the same laptop, with no build running, a
temporary `LOW_HOME` and `LOW_KEYCHAIN=off`: egui in the `perf` profile (`wgpu` and
`glow`) and the release build in `dist/low-app` (`wgpu`); macOS, the release bundle on
its bundled host through `LOW_HOST_BIN` and with `--demo`. One run each. Every run
reported `ok: true` and `idle_2s` 0 in every case, the two new ones included: `attach` (a
tray of three files and a message's gallery on screen) and `attach_drop` (a drag enters
and leaves). The reader children ran in their sandbox ([sandbox.md](sandbox.md)) in every run:
`low-app` and the bundled `low` read the attached pictures in a child of themselves.

| Figure | Limit | egui perf wgpu | egui perf glow | egui release wgpu | macOS, real host | macOS `--demo` |
|---|---|---|---|---|---|---|
| First frame | | 162 ms | 164 ms | 107 ms | 246 ms | 1,058 ms (first launch of the new bundle) |
| Memory, one session | | 116.9 MB | 127.8 MB | 114.9 MB | 54.7 MB, the host 5.9 MB more | 55.3 MB |
| `thumb_textures` | at most 24 | 5 | 5 | 5 | — | — |
| Frame build p95 | | 1.38 ms | 0.84 ms | 1.21 ms | — | — |
| Launch animation | at most 2,200 ms | 2,033 ms | 2,016 ms | 2,033 ms | 1,905 ms | 1,907 ms |
| `review_open_ms` | at most 150 | — | — | — | 51 | 64 |
| `switch_ms`, `switch_back_ms` | at most 150 | — | — | — | 68, 68 | — |
| Idle wakeups, two seconds | | — | — | — | 55 | 25 |

Sizes of the release builds (arm64, macOS):

| Program | Size |
|---|---|
| `low` with the PDF renderer (`pdf-render`, the default) | 14.91 MB |
| `low` without it (`--no-default-features`) | 12.24 MB |
| `low-app` (with the renderer) | 21.69 MB |
| `LOW.app` | 31.9 MB: the app 17.1 MB, the helper `low` 14.8 MB |

The renderer adds 2.67 MB to `low`; before attachments `low` was 9.96 MB.

## The first figures, 27 November 2026

From the single-turn self-test, before the cases existed. Release build on a MacBook Air
(Apple M5, 16 GB, macOS 27). Binary: 10.9 MB.

| Renderer | First frame | Memory | Idle frames | Frame p95 |
|---|---|---|---|---|
| wgpu (Metal) | 95–132 ms | 117 MB | 0 | 1.6–1.8 ms |
| glow (OpenGL) | 111–129 ms | 129 MB | 0 | 1.7–1.8 ms |

The first run after a build is the slow end, and its p95 can reach 18 ms while shaders
compile. The shell costs about what the single-session window before it did (wgpu:
114–130 ms, 116 MB, 1.9 ms; glow: 108–125 ms, 126 MB, 2.0 ms).

On macOS wgpu is the default: it uses less memory than OpenGL, which Apple emulates on
top of Metal. Elsewhere the default is OpenGL, which runs on the oldest GPUs; the Windows
build can also draw with wgpu (`LOW_RENDERER=wgpu`, or Settings › Advanced › Renderer),
and the Linux build draws with OpenGL only. There are no figures yet for Linux, Windows or
an 8 GB machine.

## Rules the code follows

- **No frames when nothing changes.** The window draws only on input, engine events or a
  timer the UI asked for.
- **Only the session on screen draws.** Sessions in the background keep running; their
  events wait in a queue, with consecutive streamed text merged into one event, until the
  session is shown. Their status changes (running, needs approval, finished) reach the
  sidebar at most 4 times a second.
- **Streaming text is laid out at most 30 times a second.** Token deltas schedule a frame
  33 ms ahead instead of drawing each one. The follow glide and the working indicator may
  draw between those frames.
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

## OS sandbox

Measured on an Apple silicon Mac running macOS 27.2.1, with Seatbelt:

- **Per command:** about 4.5 ms more than unsandboxed. `bash -c true` takes 1.7 ms plain and 6.2 ms sandboxed.
- **The check (probe battery):** about 1 s. It runs when the sandbox is on and nothing is cached, or when the cached answer is older than 7 days. The apps run it in the background at start, and the terminal interface runs it before its first session.
- **A cached answer starts no process.** A counted test checks this.

## Usage history

Release build on the same Mac (Apple M5, 16 GB, macOS 27.2.1), 2026-11-29. The ledger is
written as requests end and read only by the Usage screen, `low usage` and `/usage`
([usage.md](usage.md)).

**Recording one request** is two appends of one line, with no fsync, no read, no lock
between processes and no thread: its `usage` record to the session log, and the same
record (about 365 bytes) to the month's ledger. The price journal is checked in memory and
written only for a price it has not seen.

| Case | Time |
|---|---|
| The first request of a process (opens the ledger, reads the price journal) | 0.18–0.20 ms |
| Each one after (20,000 in a row) | 4.0 µs mean, 3.6 µs median, 7–8 µs at the 99th percentile |

**Reading it back.** `usage.summary` by model on a ledger of 100,000 records over 365 days
(34 MB of ledger). Cold is the first read of a process, which brings the month indexes up
to date; warm is a later one; the new reader starts from the indexes already saved.

| Case | Time |
|---|---|
| 30 days, cold | 24.7 ms |
| The rest of the year, cold | 131.8 ms |
| 30 days, warm | 1.3 ms |
| A year, warm | 16.3 ms |
| A year by session, warm | 18.5 ms |
| A year, a new reader from the saved indexes | 58.8 ms |
| Rebuild (`low usage rebuild`) | 140 ms |

Rerun both (release, the timings only, which the usual test run skips):

```sh
cargo test --release -p low-core --test usage_store -- --ignored --nocapture timing
```

Run alone, with `--test-threads=1`, the recording figure is not disturbed by the
summary's test running beside it.
