# The terminal interface

`low` with no command runs the terminal interface (`crates/low-tui`). The same interface
runs inside the apps' terminal view, which draws its cells itself. This page covers how it
launches, how it scrolls and uses the mouse, what its header shows, how the agent's work
is drawn as steps, the status line, Settings, the Model manager and Usage, and the checks
for T1 ("scrolling up while a chat runs
makes it vanish") in real terminals.

## Before the interface starts

Two questions may come first, on the plain terminal:

- In a very broad folder (your home folder, `/`, the top-level Desktop, Documents or
  Downloads), "This is your home folder. LOW can read everything in it." with **Use a
  scratch folder** (the default: the session starts in a new scratch folder, and LOW says
  where), **Work here** (remembered for the folder) and **Cancel**. A resumed session that
  lives there does not ask. See [trust.md](trust.md#very-broad-folders).
- In a folder with its own settings or commands, "Trust this folder?"
  ([trust.md](trust.md#trusting-a-folder)).

`low -p` asks neither; in a very broad folder it says so in one line on stderr.

## The launch

When LOW starts, its mark assembles from dots and docks into the header. It lasts 2.0
seconds, and any key, paste or click ends it at once. The key is not lost: it goes to the
message box.

| Phase | Time | What |
|---|---|---|
| Assemble | 0 to 1.20 s | The mark's 219 dots leave the four corners and spiral in, growing from `·` through `•` to `●`, from dim to full colour |
| Lock | 1.20 to 1.45 s | Every dot is `●` and brightens; the ring of the hole lights in `accent` |
| Dock | 1.45 to 1.90 s | Each dot glides into its place in the header's mark, the ring into the light, and "low" types in beside it |
| Reveal | 1.90 to 2.00 s | The interface appears, dim, then normal |

It draws 30 frames a second, or 15 over SSH (`SSH_TTY` or `SSH_CONNECTION` set).

The size of the terminal picks the form:

| Size | Form |
|---|---|
| 64 x 20 or larger | the whole launch above |
| 40 x 12 or larger | the mini form: the header's mark types in over 6 frames, over the interface |
| smaller | none |

With `NO_COLOR` it plays in the terminal's own colour, with dim, normal and bold. With
`LOW_ASCII=1` the dots are `.`, `o` and `#`.

When it plays:

- `[ui] intro` in `config.toml`: `"always"` (the default) plays it on every start,
  `"once"` once per minor version of LOW, `"never"` not at all. `ui.toml`'s `intro_seen` keeps
  the minor version it last played; a launch that was skipped with a key counts as played.
- It never plays with `LOW_INTRO=0`, with `TERM=dumb`, or with reduced motion
  (`[app] reduce_motion = true`, or `[app] motion = "reduced"`). A terminal has no system
  setting for reduced motion, so these are the only ones.
- A resumed session plays it only with `"always"`.
- The apps' terminal view never plays it; the apps have their own launch.

## Steps

What the agent did recedes into titled steps (ui-spec.md 5.20), and its prose stays as it
is. A step is a progress note, or a line of the answer that comes before tool calls, with
the calls after it. Its title is the narration's first sentence, at most 80 characters.
Calls with nothing said before them get a title made from the calls ("Explored 2 files,
1 search", "Ran cargo test").

```
  ○ Checking how the lexer handles comments            3 actions · 0:08
  ● Fixing the token order                             live · 2 of 5
  │ ✓ edit src/lexer.rs · +2 −2
  │ ◌ Run the parser tests  cargo test parser
```

A finished step is one line. The live one shows its last 3 trace rows. A sub-agent is a
step of its own, and adjacent ones are one step ([Sub-agents](#sub-agents)). Ctrl+O opens
the last call wherever it is.

| Step node | Means |
|---|---|
| `●` `accent` | live: the turn is in this step, or it waits for approval |
| `○` muted | done |
| `✗` `error_quiet` | its last call failed |

| Trace glyph | Means |
|---|---|
| `◌` `accent` | running |
| `◆` `warning` | waiting for approval |
| `✓` `success_quiet` | done |
| `✗` `error_quiet` | failed |
| `–` muted | denied or stopped |

A command the model described (`bash`'s `description`) shows its description instead of
the verb, with the command after it. While it waits, the approval asks in the same words:
"Run the parser tests?" instead of "Allow bash cargo test parser?".

While a to-do is in progress the live step's meta says where the plan is: "live · 2 of
5".

## The status line

While a turn runs, the activity line starts with the working light: the mark's two bars,
with a dot that glides along the lower bar and back every 1.6 s, in `accent`. While an
approval or a question waits it is a still `◆` in `warning`. With `LOW_ASCII=1` it is a
turning bar (`| / - \`). It is drawn only while a turn runs, at the 100 ms tick: an idle
terminal draws nothing.

A local model loads when you send the first message, not when `low` opens: until then the
activity line says `Not loaded · the model loads when you send a message`, and while it
loads, its stage and the time left (`Loading bonsai-2.5-27b · about 9 s left`). `low -p`
loads it at once, since it sends straight away.

After a turn, the status bar gives the share of that turn's prompt that was read from the
prompt cache: `97 % cached` (rounded down; a local model's reused KV cache counts). Before
the first turn has finished it shows what the server holds instead, `cached 18K`.
[caching.md](caching.md) explains what keeps that number high.

## Scrolling

The transcript either follows its end or holds still:

- **Following.** New lines appear at the bottom and the view moves with them.
- **Held.** Any scroll up holds the view at the line at its top (a cell and a line inside
  it). Lines that arrive below do not move it. A label over the last row counts the lines
  under the view: `↓ 42 lines below · End`. If the cell at the top gets shorter, the view
  moves to the cell's last line. If the view would show past the end, for example after the
  window grows, it follows again.
- **Back to following.** Scroll back to the end, press End (with an empty message box),
  click the label, or send a message.

| Input | Scrolls |
|---|---|
| Wheel or trackpad (with mouse reporting on) | 3 lines a notch |
| PgUp / PgDn | a page, less 2 lines of overlap |
| Ctrl+↑ / Ctrl+↓ | 3 lines |
| ↑ / ↓ in an empty box, while a turn runs or the view is held | 1 line |
| ↑ / ↓ otherwise | the message history (below) |
| End, in an empty box | back to following |

**The message box is never lost to scrolling.** Up starts a walk through the messages you
sent. It keeps what you had typed, and Down past the newest message brings it back. Typing
into a message you recalled makes it your draft, and the walk ends there. This matters in
terminals that turn the wheel into arrow keys (below): before this fix, Up replaced a
typed draft and Down cleared it.

Only the lines in view are copied each frame. Each cell is wrapped once per change, and
the line counts are kept as prefix sums. While an answer streams, only the part after its
last finished block is parsed again.

Text from the model and from tools reaches the screen without escape sequences or control
characters. Tabs are drawn as four spaces.

## The mouse

LOW turns mouse reporting on when it starts. It writes `CSI ?1000h` (button presses and
the wheel) and `CSI ?1006h` (SGR coordinates), and not crossterm's `EnableMouseCapture`.
That call would also turn on any-motion tracking (1003) and wake the program on every
pointer move. On exit, and in the panic hook, LOW writes the `l` forms, because
`ratatui::restore()` does not. Alternate scroll (1007) is left alone.

- The wheel scrolls the chat, 3 lines a notch. A click on the "lines below" label follows
  the end again.
- To select text while reporting is on, hold the terminal's bypass modifier. It is Shift
  in most terminals and Option in iTerm2 (table below).
- `/mouse` switches reporting off and on for the session; `/mouse off` and `/mouse on`
  set it. `LOW_TUI_MOUSE=0` starts with it off. The first time reporting is on, the
  welcome says so once (a marker file `tui-mouse-note` next to `ui.toml`).
- `[ui] mouse = false` in `config.toml` starts with it off ([config.md](config.md)).

## The header

`⠭⠭⠭⠤⠤◦ low` replaces the old ` LOW ` block. The two bars are LOW's mark drawn as Braille
dots, from the brand's geometry (`low_view::brand::MARK`). The light after them shows the
session's state:

| Light | Means |
|---|---|
| `◦` muted | idle |
| `●` accent | a turn is running |
| `●` warning | an approval or a question is waiting |
| `●` error | the last turn failed (until the next one starts) |

With `LOW_ASCII=1`, or a locale that does not name UTF-8 (`LC_ALL`, `LC_CTYPE` or `LANG`,
the first one set), the mark is `=-o low`. With no locale set at all, LOW assumes UTF-8.

The mode chip sits at the right: the mode's name on the surface colour with a dot in its
state's colour (`●` accent for plan, muted for ask, warning for accept-edits, error for
auto; `*` in ASCII). Only Allow everything is loud: it reads ` ALLOW ALL `, reversed, in
`warning`, and the message box's border turns `warning` too.

The to-do line under the transcript ends with `…` when its steps do not fit the width.

## The command menu

`/` at the start of the message opens a menu above the message box: each command's name,
arguments and description, the built-in commands first, then your own
(`<config>/commands/`). The apps' composers have the same menu, words and order
(`low_view::slash`).

| Key | Does |
|---|---|
| typing the name | filters the list: names that start with what is typed, then names that hold its letters in order |
| ↑ / ↓ | move the selection, wrapping |
| Tab | puts the chosen command in place of what is typed; the arguments are typed next |
| Enter | the same, or runs the command when its name is typed in full |
| Esc | closes the menu until the name changes |

At most eight rows show, then the list scrolls; it fits small terminals, and with the
mouse on (`/mouse on`) the wheel scrolls it and a click picks a row. An alias the menu does
not list (`/ask`) opens no menu.

The command a message starts with is checked as you type. A known one is drawn in the
`accent` colour; a name no command has is drawn in `warning`, with
`No command /xyz · Tab to see them` under the box. Tab then lists every command, and the
one you pick keeps the arguments you typed. Enter on an unknown command sends nothing: the
text stays and the note says `start with // to send it as text`. `//` at the start sends
the message as text with one slash: `//etc/hosts is empty?` sends `/etc/hosts is empty?`.

## Waiting messages, handles, skills and forks

- A message sent while a turn runs waits; the line above the message box shows the oldest
  (`queued keep it short +1  Enter: send now`). Enter in an empty box sends it now: it
  joins the running turn, after the step's tool results, instead of waiting for the turn
  to end.
- `#` after a space, or `#6` or `#6.`, then Tab completes the handles of the conversation's
  turns, tool results and attached files (`#6.f1`); several matches are listed, newest
  first. `# ` at the start of a line still remembers a note.
- `/skills` lists the skills the session offers ([skills.md](skills.md)).
- `/fork` copies the session as saved so far into a new one; `low --resume ID` opens it.
  `low sessions fork ID [--at ITEM]` does the same from the command line.
- `low --profile <id>` starts a session as a profile of your own, an advanced option
  ([profiles.md](profiles.md)); LOW's own works for every task.

## Attached files

Files go with the next message from a tray of lines above the message box
([attachments.md](attachments.md) has what each kind becomes):

```
 files  1  screenshot.png   1456 × 819 · ~1.6K tok
        2  report.pdf       PDF · 12 pages · as text · ~9.1K tok
     !  3  scan.pdf         no text; this model does not read images    /detach 3
> What changed between these two?
```

| Command | Does |
|---|---|
| `/attach <path>…` | Attaches each path; Tab completes paths, `~` works and quotes hold spaces. Alone, it lists the tray |
| `/attach <path> --text`, `--original`, `--pages 3-5`, `--lines 1-4000`, `--tail 4000`, `--edge 1024` | Chooses how the file goes: its text, the file itself, some pages, some lines, the last lines, or a picture's long edge. On a file in the tray, it changes that file |
| `/detach <n>`, `/detach all` | Takes files back |
| `/files` | The files in context with their tokens, then those of earlier epochs, which are no longer sent |

- `@report.pdf` in the message attaches a picture, a PDF or an Office file whole. A pasted
  path to such a file (a file dragged onto the terminal) becomes `@path` inside the
  project, and goes to the tray outside it.
- **Ctrl+V** pastes from the system clipboard, which a terminal's own paste cannot carry
  anything but text from (a bracketed paste that comes empty reads it too). Files copied
  in the Finder or a file manager attach as a drop does; an image with no text, such as a
  screenshot, is kept as a PNG under `<cache>/paste` and goes to the tray as "Pasted
  image"; text is typed in. A pasted name or path of a file copied in the Finder attaches
  that file. The empty message box says `Ctrl+V pastes an image` where it fits, and the
  help (F1) lists it. On macOS the clipboard is read through AppKit (PNG, JPEG, and TIFF
  made PNG); elsewhere image data only, on X11 under Linux (not Wayland). The apps'
  terminal view does not read the clipboard itself: there Ctrl+V says so, and the app's
  own paste keys paste text.
- A file marked `!` needs a choice, and Enter does not send while it is there: the status
  line names the ways out ("Choose how to send scan.pdf: /attach scan.pdf --pages 1-8, or
  /detach 3").
- The tray and the status line write `~` where the apps write `≈`.
- A sent message lists its files under it with their handles (`#6.f1`). No pictures are
  drawn.
- The app's terminal view attaches the same way, into the same store as the app.

`low -p "…" --attach report.pdf` attaches to a one-shot prompt; `--attach report.pdf:3-5`
sends pages 3 to 5. A file that cannot go stops the run before any request, with the
reason on stderr and exit code 2.

## Approvals

| Key | Grants |
|---|---|
| `y`, Enter | this call, once |
| `a` | the request's rules for this session (when offered) |
| `t` | the whole tool for this session (when offered): "every bash call", "every edit", "every github call" |
| `n` | denies |
| Tab | shows the next request without answering this one (when more wait) |
| Esc, Ctrl+C | stops the turn |

The line under the prompt says what `a` grants, for example `[a] allows bash(cargo test*)
for this session`. When only "once" is offered, the line says why instead ("Asked every
time: runs as administrator"). Requests from an older engine carry no scopes. For those,
`a` works as before and `t` is not offered.

## Sub-agents

When the model hands work to sub-agents ([agents.md](agents.md)), the terminal shows them
in the activity line, in the transcript, and on a full screen of their own.

**The activity line** counts them while they are live, and ends with the key to the
screen:

```
 ⠭⠤ 3 sub-agents working · 42s   esc to stop · ctrl+g agents
 ⠭⠤ 4 sub-agents working · 2 queued · 42s   esc to stop · ctrl+g agents
 ⠭⠤ 1 sub-agent working · grep parse src · 12s   esc to stop · ctrl+g agents
 ◆ 3 sub-agents working · 1 waiting for you   ctrl+g agents
 ◆ 2 sub-agents waiting for you   ctrl+g agents
 ⠭⠤ 2 sub-agents working · 2 waiting to retry · 65s   esc to stop · ctrl+g agents
```

"working" counts those that run and wait for nothing. The hint `ctrl+g agents` is the
first thing dropped when the line does not fit.

**The transcript.** One sub-agent is a step titled "Sub-agent · {task}" with its own
newest calls under it while it works; Ctrl+O opens a finished one on its report and the
log's path. Adjacent sub-agents are one step with a line each:

```
  ● 3 sub-agents                                                     waiting
  │ ◌ Find where tokens are made · grep Token:: src · 0:42
  │ ◆ Check the lexer tests · waiting for approval
  │ ◷ Read the parser docs · queued

  ✗ 3 sub-agents                        1 done · 1 failed · 1 stopped · 1:12
  │ ✓ Find where tokens are made · 12 steps · 48K tok · 32.0 s
  │ ✗ Check the lexer tests · failed · the provider limited requests
  │ – Read the parser docs · stopped · step limit of 25
```

A finished batch folds to one line, "3 sub-agents  36 steps · 142K tok · 1:12". The time
is the batch's own, not the sum.

**A request from a sub-agent** says "From the sub-agent: {task}" under its title. When
more requests wait, a line above the keys says `1 more waiting · tab shows the next`, and
Tab shows it without answering this one.

**Notices**, as any notice in the transcript:

```
  ! The provider is limiting requests. Sub-agents now run 2 at a time and wait
    before they retry.
  ! Sub-agents stopped: this turn reached its limit of 1M input tokens for
    sub-agents. Change it in Settings › Advanced › Sub-agents.
```

### The Agents screen

Ctrl+G or `/agents` opens the session's sub-agents full screen: every turn that had any,
each sub-agent with what it does now, its time and tokens, and its steps when opened. Esc
or `q` goes back to the chat.

```
 Agents · Fix flaky parser test                                     2 working · 1 waiting · 1 queued
────────────────────────────────────────────────────────────┬───────────────────────────────────────
 ▾ Turn 6                                              0:42 │ ◆ Check the lexer tests
 ├─● Find where tokens are made · grep To… 0:42 · 18.2K tok │   waiting for your approval · just
▌├─◆ Check the lexer tests · waiting for … 0:40 · 12.4K tok │   now
 │  ├ ✓ glob tests/**/*.rs                          6 files │
 │  ├ ✓ read tests/lexer.rs:1-150                  1.4K tok │ Task
 │  └ ◆ bash cargo test lexer          waiting for approval │   Run the lexer tests under
 ├─● Read the parser docs · thinking        0:38 · 9.6K tok │   tests/lexer.rs and say which fail
 └─◷ Summarise the open issues · queued                     │   and why. Name the failing
 ▸ Turn 4                               2 sub-agents · 0:54 │   assertions with file and line.
```

- **Layout.** At 100 columns or more the tree and the selected row's details sit side by
  side; from 60 to 99 the details go under the tree; narrower than 60 columns or 16 rows
  the tree is alone, and Enter shows the selected row's details as a page. Below 40 × 10 it
  says "Make the terminal larger for Agents (40 × 10 at least)."
- **The details** of a sub-agent: a request that waits for you, its task, its report once
  it ended, its steps, tokens and cost "so far" or "in all", and its log. A finished
  sub-agent's steps are read from its log when you open it ("Reading its steps…").
- **Glyphs**: `●` running, `◆` waiting for you, `◷` queued, `✓` done, `✗` failed, `–`
  stopped; a turn is `▾` open or `▸` closed, and `▌` marks the selected row. With
  `LOW_ASCII=1` they are `*`, `!`, `.`, `v`, `x`, `-`, with `|-`, `` `- `` and `>` for the
  lines. Every state is also a word, so `NO_COLOR` loses nothing.
- **Nothing yet**: "No sub-agents yet" and "When LOW hands part of a task to sub-agents,
  they appear here." When the session's model is not offered sub-agents it says why, in
  the apps' words: "Sub-agents are turned off" (`[agents] enabled = false`, with "Turn them
  on in Settings › Advanced › Sub-agents.") or "Sub-agents are off for this model" (a local
  model, with `[agents] local = false`).

| Key | Does |
|---|---|
| ↑ ↓, `k` `j` | move |
| → or Enter | open a turn or a sub-agent; on an open one, go to its first row |
| ← | close it; on a closed one, go to its parent |
| PgUp, PgDn | scroll the details |
| `s` | stop this sub-agent (only while it is live); the last line says "Stopped {task}." |
| `c` | show in chat: back to the transcript at that sub-agent's row |
| `l` | copy the log's path |
| Esc, `q` | back to the chat |

The last line lists the keys that work where the cursor is. A request that arrives while
the screen is open is drawn over it and takes its keys first, so you answer it without
leaving the tree. The wheel scrolls the part under the pointer, and a click selects a row
in a real terminal. The screen redraws only when a sub-agent changes, and on the 100 ms
tick while the turn runs; with nothing live it draws nothing. The apps' terminal view shows
the same screen.

Ctrl+G is the terminal's own key for the screen, not a `[keys]` action; it gives way when
`[keys]` binds Ctrl+G to another action. Show agents (`view.agents`, Ctrl+Shift+G or what
`[keys]` gives it) opens the screen too, and `?` lists Ctrl+G with the other keys.

## Allow everything

`/mode allow-all` (or `bypass`, `yolo`) first shows a confirmation the first time in each
project. It says what still stops or asks:

- the sandbox: on, which means commands write only inside the project, may have no
  network, and still ask before leaving the sandbox; or off, as a warning;
- still asked: erasing a disk or your home folder, and your "ask first" rules (counted);
- still blocked: keys and credentials, and your deny rules.

Press `y` to confirm. Any other key cancels, Enter included. The confirmation is kept per
project in `<state>/acks.toml`, and the engine's shared flag is set, so the mode applies
at once. In `low` this is done by `crates/low/src/interactive.rs`. In the apps' terminal
view it goes through the host (`Host::ack_allow_all`). Shift+Tab leaves the mode for Ask.
It is not in the Shift+Tab cycle.

An embedder supplies this through `low_tui::AllowAll` (`info`, `confirm`) and
`TuiSession::set_allow_all`. Without one, the confirmation shows general wording, and
`y` asks the engine, which refuses with a notice when the project is not confirmed.

## Settings

The terminal has its own Settings, Model manager and Usage, in one full screen that takes
the whole terminal until you leave it. It uses the apps' rows, words and checks, so a value
changed here is the value the apps show, and it writes the same files.

| How | Opens |
|---|---|
| `/settings` (or `/config`) | Settings, on the section last shown (General the first time) |
| `/settings providers` (`mcp`, `keys`, `local`, …) | that section |
| `/settings context.warn_pct` | the row with that key, selected |
| `/settings cache` (words that name no section) | Settings, searching for them |
| `/models`, `/models discover`, `/models activity` | the Model manager |
| `/usage`, `/usage day`, `/usage week`, … | Usage, on that range; `/usage session` on this session's requests |
| `/theme` with no name | Settings › Appearance |
| `low settings [SECTION]` | the same screen with no session; Esc quits |

The keymap's `app.settings`, `app.models` and `app.usage` open the same three. Their
default chords use Ctrl+, and Ctrl+Shift, which most terminals do not pass on, so give them
a key your terminal sends (`"app.settings" = "f2"` in `[keys]`, [keys.md](keys.md)).

The session goes on while Settings is open: its events are applied as they come, and the
header's mark and light show its state. Settings never closes by itself, and nothing in the
chat (the draft, the attached files, the scroll position) changes.

### The screen

```
 ⠭⠭⠭⠤⠤◦ low  Settings › General                           your settings   ● ask
────────────────────┬───────────────────────────────────────────────────────────
 / Search settings  │ This terminal
▌ General           │   Plain low opens               The terminal interface ▾
  Appearance        │   The wheel scrolls the chat                      [x] on
  Providers         │   Launch animation                                Once ▾
  …                 │ …
 ────────────────── │
  Model manager     │
  Usage             │   ↓ 8 more
────────────────────┴───────────────────────────────────────────────────────────
 Automatic sends up to what the model reads, 2576 px on newer Claude mo… i more
 ● Default Automatic · config.toml [attachments] image_detail · new sessions
 ↑↓ move  Enter choose  r reset  s scope  e open config.toml  ? keys  Esc back
```

- **The header**: the mark, `low`, where you are ("Settings › General", "Model manager",
  "Usage"), the scope ("your settings") and the session's mode. `low settings` has no
  mode chip.
- **The sections** at the left: General, Appearance, Providers, Local models, Permissions,
  MCP servers, Hooks, Skills, Keybindings, Context, Projects, Desktop app, Advanced and
  About, then the Model manager and Usage.
- **The rows**: a group's heading, then its rows, each a label and its value in words:
  `[x] on`, `[ ] off`, a choice and `▾`, a number with its unit. A provider, an MCP server,
  a project or a skill is a block of lines selected as one. "↑ 6 above" and "↓ 8 more" say
  what is scrolled away.
- **At 100 columns and more** a third part at the right shows everything about the selected
  row: its help, its value and default, the file and key it is kept in, who set it, when a
  change applies, and its letters. Narrower, the foot holds the same in two lines, and `i`
  shows all of it. Under 72 columns each section is a page of its own. Under 40 × 10:
  "Make the terminal larger for Settings (40 × 10 at least)."
- **The marks** after a value: `●` changed from the default, `~` being saved, `✗` not
  saved. A value someone else set says who: "this project", "this project, only you",
  `--model`, `NO_COLOR`. Every state has a word or a glyph as well as a colour, and
  `LOW_ASCII=1` draws the glyphs in ASCII.

### Keys

The last line names the keys that work where the cursor is; `?` lists them all.

| Key | Does |
|---|---|
| ↑ ↓ | move |
| PgUp PgDn, Home End | a page; the first and last row |
| → or Enter, on a section | into its rows |
| ← | back to the sections |
| Tab | the other part |
| `[` `]` | the previous and next section |
| Enter | the row's action: switch, choose, change a value, press a button |
| Space | switch a toggle |
| `r` | reset the row to its default: its key leaves the file, so the default (or the layer below) applies again |
| `e` | open the file in the editor, at the row's key |
| `s` | scope: your settings, or this project, only for you |
| `i` | everything about the row |
| `/` | search |
| F5 | read everything again |
| Esc | back: a popup, then the rows, then the sections, then the chat |
| `q` | close Settings |

A selected block adds its own letters, and the hints list them (a provider's Test, Replace
key, Models; an MCP server's Refresh tools, Set key…, Show log). `x` always removes or
cancels, and anything that deletes asks first.

Search (`/`) filters as you type, over every row's label, help, choices and
`config.toml` key (`warn_pct` finds "Warn at"), the shortcuts, providers, servers, projects
and skills. Enter goes to the row on its own page.

### The editor

`e` opens the file in scope at the line of the row's key: `$VISUAL`, else `$EDITOR`, else
`[app] editor`, else `vi` (`notepad` on Windows). LOW leaves the screen while the editor
runs and reads the files again when it closes, so the screen shows what you saved; a file
that no longer reads is shown in a banner with the reason. The line is passed as each
editor takes it: `+N file` for vi, vim, nvim, nano, emacs, hx, micro and kak; `--wait -g
file:N` for VS Code; `--wait file:N` for Zed and Sublime Text; the file alone for any
other. `[app] editor` with `{path}` and `{line}` is filled in as written. Advanced ›
Setup runs `low setup`'s questions the same way.

### Scope

What the screen shows is the value in effect for a session in this folder, and who set it
(LOW's defaults, `config.toml`, the project's `.low/settings.toml`, the project's
`.low/settings.local.toml`, the command line; [trust.md](trust.md#which-setting-wins)).
What it writes to is the scope in the header, changed with `s`:

| Scope | File |
|---|---|
| your settings | `config.toml` (and `ui.toml` for the theme and "Show reasoning") |
| this project, only you | the project's `.low/settings.local.toml`, this computer's own, not for committing |

In "this project, only you" a banner says "Writing to this project, only for you: …. Rows
a project cannot hold are dimmed.", a row the file leaves out shows "not set · yours: …",
and the first write asks "Create .low/settings.local.toml in api?". LOW never writes a
project's shared `.low/settings.toml`: its rows show "this project", and `e` opens it.
Outside a project, `s` says "This folder is not a project."

### When a change applies

Every row says when a change reaches a session, in the third part, in the foot and after a
save:

| Says | After a save |
|---|---|
| now | nothing more: the open session takes it at once |
| from a session's next context | "Saved. It applies from this session's next context: a compaction, /clear or a change of model." |
| to sessions opened afterwards | "Saved. It applies to sessions opened afterwards, not to this one." |
| the next time a model loads | "Saved. It applies the next time a model loads." |
| when LOW restarts | "Saved. It takes effect when LOW restarts." |
| in the LOW app | a setting of the app, shown on Desktop app |

[config.md](config.md#when-a-change-applies) lists the keys of each.

### `low settings`

`low settings [SECTION]` opens the same screen with no session. Four plain commands do
the same without a full screen, for scripts and screen readers:

```sh
low settings list [--changed] [--section SECTION] [--json]
low settings get KEY
low settings set KEY VALUE [--local]
low settings unset KEY [--local]
```

[config.md](config.md#low-settings) describes them.

## The model manager

`/models` opens the apps' model manager full width, in three views: Library (`1`),
Discover (`2`) and Activity (`3`). The top lines are this computer ("This computer · Apple
M5 · 16 GB memory · 10.6 GB usable for models · llama.cpp b6123") and a memory bar of what
the running models hold.

| View | What | Keys |
|---|---|---|
| Library | the local models, each with its state ("● Running · 7.7 GB · 64K", "○ Stopped · 6.0 GB · Fits"), and the cloud providers | Enter details, `s` Stop, `b` Benchmark, `d` Make default, `a` Add a model… |
| A model's details | its file, its memory by part, whether it fits at each context size and KV cache, its speeds, the sessions that use it, its server log | ←→ try a size, Enter use it, `l` Server log |
| Discover | the catalogue of models that suit this computer, and a search of Hugging Face | Enter open or download, Space pick a file, `f` filters, `/` search, `g` Add a .gguf file… |
| Activity | downloads and benchmarks, with their progress | `p` Resume, `x` Cancel, `c` Clear finished |

At 110 columns and more a model's details sit beside the list; narrower, they are a page
of their own. Downloads go on when you leave the screen.

## Usage

`/usage` opens the apps' Usage page full width, in their words: the range (`1` to `5`:
Today, 7 days, 30 days, Year, All), five tiles (Spend, Tokens, Cache, Speed, Work), what is
not in the total (local models, a ChatGPT plan, requests with no price), the chart, where
it went, when you work (Year and All), cache health, and the table. Its keys are on the
foot (the `?` box lists only the keys every Settings page shares):

| Key | What it does |
|---|---|
| `Tab`, `Shift+Tab` | the next and previous part of the page |
| `1` to `5` | the range |
| `m` | the chart's metric: cost, tokens, cache, requests |
| `k` | stack the chart by nothing, model, project or kind; `l` shows or hides a stacked series |
| `←` `→`, `v`, Enter | on the chart: move along the bars, start a span, narrow to the bar or the span |
| `g` | group the table by model, project, provider, day or session |
| `f` | filters; `o` sorts the table |
| Enter | on a table row: filter to it, narrow the range to a day, or open a session's requests |
| `h` | on cache health: what it means |
| `x` | export the rows (or a session's requests) as CSV or JSON to a path you type |
| `p` | the prices and where each comes from; there `u` checks for the latest prices ("Price updates are not set up in this build." while the build has no address) |
| Esc | undo the last narrowing, then back |

A session's requests show its waterfall, with `c` Copy resume command, `e` Show earlier,
`x` Export… and Esc ‹ Usage. The chart is drawn in block characters, and a stacked series
is a fill (`█ ▓ ▒ ░`), not only a colour.

## T1 in real terminals

`scripts/repro-t1.sh` starts `low` in a temporary home and project, on a paced scripted
model (`LOW_MOCK_SCRIPT=<file>`, hidden; `LOW_MOCK_PACE_MS`, 40 by default). It needs no
network and no setup. Send any message, type half a message, scroll up while the answer
streams, then scroll back down or press End. `--no-mouse` runs with `LOW_TUI_MOUSE=0`,
which shows the "before" picture in terminals that keep the wheel.

The model layer runs in CI: `cargo test -p low-tui scroll` is a seeded fuzz over 2,000
steps per seed. It checks that the body is never empty, that a held view does not move,
that the label counts what arrived, and that scrolling never changes the draft.

### What each terminal does with the wheel

The facts come from research R4, from the terminals' documentation or source. Each cell
says where its fact came from. **UNCONFIRMED** means no source was found, and the row
must be checked by hand.

| Terminal | Wheel in the alternate screen, reporting off | Bypass modifier to select, reporting on |
|---|---|---|
| Terminal.app | UNCONFIRMED | UNCONFIRMED |
| iTerm2 | arrows with "alternate mouse scroll" (Profiles › Terminal); default UNCONFIRMED (docs) | Option (docs) |
| Ghostty | arrows when `mouse_alternate_scroll` is on; default UNCONFIRMED (source) | Shift, `mouse-shift-capture = false` default (docs, source) |
| WezTerm | 3 arrow presses a tick, `alternate_buffer_wheel_scroll_speed` (docs) | Shift, `bypass_mouse_reporting_modifiers` (docs) |
| Alacritty | arrows, on by default (source) | Shift (docs) |
| kitty | UNCONFIRMED | UNCONFIRMED (Shift in an example only) |
| VS Code (xterm.js) | no conversion seen in the source; UNCONFIRMED | Alt on Windows and Linux (docs); macOS UNCONFIRMED |
| tmux | UNCONFIRMED (depends on `mouse`) | UNCONFIRMED |
| Windows Terminal | arrows in alternate-scroll mode; default UNCONFIRMED (source) | Shift for clicks (source); wheel UNCONFIRMED |
| Warp | UNCONFIRMED | Shift (docs) |
| GNOME Terminal (VTE), Konsole | UNCONFIRMED | UNCONFIRMED |

Where the wheel becomes arrows and reporting is off, the old interface walked the history
or cleared the draft (C3). Where the terminal scrolls its own history instead, LOW's
screen scrolled out of sight (C1). Both are now handled. With reporting on, every terminal
sends wheel reports, which LOW scrolls by itself. With reporting off (`/mouse off`), arrows
in an empty box scroll while a turn runs, and arrows over a draft never lose it.

### The matrix

What each terminal is expected to do, from the facts above (R4). "Before" is the old
`low`, with no mouse reporting; "after, mouse on" is reporting on (`CSI ?1000h`,
`CSI ?1006h`); "after, `--no-mouse`" is reporting off with today's arrow and draft
handling. A cell names its source. **UNCONFIRMED** means R4 found no source for that
terminal, and the cell waits for a check by hand with `scripts/repro-t1.sh`. No cell has
been checked by hand yet; a hand check should replace the cell's words with what it saw.

The goal for every "after" cell is "scrolls, chat stays, draft kept".

| Terminal | Before (old `low`) | After, mouse on | After, `--no-mouse` |
|---|---|---|---|
| Terminal.app | UNCONFIRMED | UNCONFIRMED (reporting is not described in Apple's guide) | UNCONFIRMED |
| iTerm2 | with "alternate mouse scroll" on, the wheel sent arrows: it walked the history and could clear the draft (C3); default UNCONFIRMED (docs) | scrolls, chat stays, draft kept: the wheel is reported; Option selects (docs) | with alternate scroll on, arrows scroll 1 line while a turn runs or the view is held, draft kept; otherwise UNCONFIRMED |
| Ghostty | with `mouse_alternate_scroll` on, arrows: history walk, draft lost (C3); default UNCONFIRMED (source) | scrolls, chat stays, draft kept: the wheel is reported unless the app has none (source); Shift selects (docs) | with alternate scroll on, arrows scroll while a turn runs, draft kept (source); otherwise UNCONFIRMED |
| kitty | UNCONFIRMED | scrolls, chat stays, draft kept: kitty sends events when the program asks for them (docs); bypass modifier UNCONFIRMED | UNCONFIRMED |
| WezTerm | 3 arrow presses a tick: history walk, draft lost (C3) (docs) | scrolls, chat stays, draft kept: the wheel is reported; Shift selects (docs) | 3 arrows a tick scroll 3 lines while a turn runs or the view is held, draft kept (docs) |
| Alacritty (not in the plan's list) | arrows, on by default: history walk, draft lost (C3) (source) | scrolls, chat stays, draft kept; Shift selects (docs, source) | arrows scroll while a turn runs or the view is held, draft kept (source) |
| VS Code terminal | no arrow conversion seen in xterm.js (source); what showed: UNCONFIRMED | scrolls, chat stays, draft kept: xterm.js reports the wheel under 1000 and 1006 (source); Alt selects on Windows and Linux (docs), macOS UNCONFIRMED | UNCONFIRMED (no conversion seen, so likely no scrolling at all) |
| tmux, `mouse on` | UNCONFIRMED | UNCONFIRMED (tmux captures the mouse; whether it passes the wheel to a program that asked for reports was not in the part of the man page read) | UNCONFIRMED |
| tmux, `mouse off` | UNCONFIRMED (the outer terminal's behaviour, through tmux) | UNCONFIRMED | UNCONFIRMED |
