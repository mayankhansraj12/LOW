# The terminal interface

`low` with no command (or `low tui`) runs the terminal interface. The same interface runs
inside the apps' terminal view, which draws its cells itself. This page covers how it
launches, its keys and commands, how it scrolls and uses the mouse, what the screen shows,
how the agent's work is drawn as steps, and the full-screen pages: Agents, Settings, the
Model manager and Usage. [cli.md](cli.md) lists the command-line options, and
[keys.md](keys.md) how to change the keys.

## Before the interface starts

Two questions may come first, on the plain terminal:

- In a very broad folder (your home folder, `/`, the top-level Desktop, Documents or
  Downloads), "This is your home folder. LOW can read everything in it." with **Use a
  scratch folder** (the default: the session starts in a new scratch folder, and LOW says
  where), **Work here** (remembered for the folder) and **Cancel**. A resumed session that
  lives there does not ask. See [trust.md](trust.md#very-broad-folders).
- In a folder with its own settings or commands, "Trust this folder?"
  ([trust.md](trust.md#trusting-a-folder)).

`low -p` asks neither; in a very broad folder it says so in one line on stderr. The very
first `low`, with no `config.toml` yet, offers to run `low setup`.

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

- `[ui] intro` in `config.toml` ([config.md](config.md#ui)), or Settings › General ›
  Launch animation: `"always"` (the default, "Every launch") plays it on every start,
  `"once"` once per minor version of LOW, `"never"` not at all. `ui.toml`'s `intro_seen`
  keeps the minor version it last played; a launch that was skipped with a key counts as
  played. A change takes effect the next time `low` starts.
- It never plays with `LOW_INTRO=0`, with `TERM=dumb`, or with reduced motion
  (`[app] reduce_motion = true`, or `[app] motion = "reduced"`). A terminal has no system
  setting for reduced motion, so these are the only ones.
- A resumed session plays it only with `"always"`.
- It plays at most once a run: not again after `/app` comes back.
- The apps' terminal view never plays it; the apps have their own launch.

## The screen

From the top: the header, the transcript, the to-do line, the files and queued messages
waiting to go, the message box, and the status line.

**The header** starts with LOW's mark, two bars drawn in Braille dots, and `low`. The
light after them shows the session's state:

| Light | Means |
|---|---|
| `◦` muted | idle |
| `●` accent | a turn is running |
| `●` warning | an approval or a question is waiting |
| `●` error | the last turn failed (until the next one starts) |

With `LOW_ASCII=1`, or a locale that does not name UTF-8 (`LC_ALL`, `LC_CTYPE` or `LANG`,
the first one set), the mark is `=-o low`. With no locale set at all, LOW assumes UTF-8.

The mode chip sits at the right: the mode's name on the surface colour with a dot in its
state's colour (`●` accent for plan, muted for ask, error for auto; `*` in ASCII); accept-edits
is a setting, not a caution, and has a hollow `○` in the text colour (`o` in ASCII). Only Allow everything is loud: it reads ` ALLOW ALL `, reversed, in
`warning`, and the message box's border turns `warning` too.

**The to-do line** under the transcript shows the model's plan while it has one, and ends
with `…` when its steps do not fit the width.

**The message box** says `Ctrl+V pastes an image` where it fits while it is empty. It
grows with what you type.

**The status line** is described [below](#the-status-line).

## Keys

`F1`, or `?` in an empty message box, shows the keys and every command; any key closes it.
The keys marked "rebindable" come from `[keys]` in `config.toml` ([keys.md](keys.md)), and
the table gives their defaults. On a Mac, the defaults that use Cmd never reach a
terminal, so those actions need a key your terminal sends (`"app.settings" = ["cmd+,", "f7"]`), or
their command.

### Writing a message

| Key | Does |
|---|---|
| Enter | Send. With an empty box: send the files in the tray, or, while a turn runs, send the oldest waiting message now |
| Alt+Enter, Ctrl+J | A new line |
| ← →, Ctrl+← → or Alt+← → | Move by a character, or by a word |
| Home, Ctrl+A / End, Ctrl+E | The start or end of the line |
| Backspace, Delete | Delete a character before or under the cursor |
| Ctrl+W, Alt+Backspace | Delete the word before the cursor |
| Ctrl+U | Delete to the start of the line |
| ↑ ↓ | The lines of a long message, then the messages you sent (below) |
| Tab | Complete a path (`/attach`, `@`), a handle (`#6`) or a command |
| Ctrl+V | Paste from the system clipboard: copied files, an image, or text ([Attached files](#attached-files)) |
| 1 to 9 | While the model asks a question and nothing is typed: pick that option |

### Reading the transcript

| Key | Does |
|---|---|
| PgUp, PgDn | A page, less 2 lines of overlap |
| Ctrl+↑, Ctrl+↓ | 3 lines |
| ↑ ↓ in an empty box, while a turn runs or the view is held | 1 line |
| End, Ctrl+End (in an empty box) | Back to the end, following it; with text in the box, End moves to the end of the line. Rebindable: `transcript.latest` (End and Cmd+↓ on a Mac) |
| Ctrl+O | Open or close the last tool call, wherever it is. Rebindable: `tool.toggle_last` |
| Ctrl+T | Show or hide the model's reasoning. Rebindable: `reasoning.toggle` |
| Ctrl+L | Draw everything again |

### The session

| Key | Does |
|---|---|
| Esc | Stop the turn; with no turn running, clear the message box. Rebindable: `turn.stop` |
| Ctrl+C | Stop the turn; with no turn, clear the box; with an empty box, quit |
| Ctrl+D | Quit, when the box is empty; otherwise delete the character under the cursor |
| Shift+Tab | The next permission mode: ask, accept-edits, plan, then auto when this session offers it, then ask again. Allow everything is never in the cycle, and Shift+Tab leaves it for ask. Rebindable: `mode.cycle` |
| Ctrl+G | The [Agents screen](#the-agents-screen) |

### Full-screen pages

| Key (rebindable) | Opens | Default (Windows, Linux) | Default (Mac) |
|---|---|---|---|
| `app.settings` | Settings | Ctrl+, | Cmd+, |
| `app.models` | the Model manager | Ctrl+Shift+M | Cmd+Shift+M |
| `app.usage` | Usage | Ctrl+Shift+U | Cmd+Shift+U |
| `app.shortcuts` | the help | Ctrl+/ | Cmd+/ |
| `view.agents` | the Agents screen | Ctrl+Shift+G | Cmd+Shift+G |

Most terminals pass on neither Ctrl+, nor Ctrl+Shift with a letter, so give these a key
your terminal sends, or use `/settings`, `/models`, `/usage` and `/agents`. Ctrl+G is the
terminal's own key for the Agents screen, not a `[keys]` action; it gives way when `[keys]`
binds Ctrl+G to another action.

Approvals, the command menu, and each full-screen page have keys of their own, listed in
their sections below.

## Commands

A message that starts with `/` is a command. `/help` (or F1) lists them, with your own
commands after LOW's.

| Command | Does |
|---|---|
| `/help` (`/?`) | The keys and every command |
| `/mode plan\|ask\|accept-edits\|auto\|allow-all` | Switch the permission mode ([permissions.md](permissions.md)). `/plan`, `/ask`, `/edits` and `/auto` are short forms; `bypass` and `yolo` also mean `allow-all`, which asks first ([below](#allow-everything)) |
| `/model <provider/model>` | Switch this session's model, in place |
| `/effort off\|low\|medium\|high\|xhigh\|max\|default` (`/reasoning`) | How hard the model thinks; `default` (or nothing) leaves it to the model |
| `/context` (`/ctx`) | What is in the context window and what it costs |
| `/compact` | Summarise the conversation to free context ([context.md](context.md#compaction)) |
| `/clear` (`/new`) | Start fresh, keeping the session |
| `/stats` | Tokens, speeds and time for this session |
| `/agents` | The [Agents screen](#the-agents-screen) |
| `/usage [day\|week\|month\|all\|session]` | The [Usage](#usage) page, on that range (`week` by default; `today` also means `day`); `session` shows this session's requests. In the apps' terminal view, a text report |
| `/pin <text>` | Keep a note in mind for the rest of the session |
| `/unpin <n>` | Drop pinned note `n` (`/context` numbers them) |
| `/rewind [n]` (`/undo`) | Go back `n` turns (1 by default), restoring the files the agent changed. Your message comes back into the box |
| `/memory reload` | Read `LOW.md` and `AGENTS.md` again |
| `/skills` | Settings › Skills: the skills this session offers ([skills.md](skills.md)). In the apps' terminal view, a list of them |
| `/settings [section or words]` (`/config`) | [Settings](#settings) |
| `/models [discover\|activity]` | The [Model manager](#the-model-manager) |
| `/attach <path>… [--text\|--original\|--pages a-b\|--lines a-b\|--tail n\|--edge px]` | Attach files to the next message ([Attached files](#attached-files)) |
| `/detach <n>\|all` | Take back an attached file |
| `/files` | The files in context and their tokens |
| `/fork` | Copy this session, as saved so far, into a new one. This session goes on here; `low --resume ID` opens the copy |
| `/theme [name]` | Switch the theme, and remember it in `ui.toml`; alone, Settings › Appearance (in the apps' terminal view, the list of themes) ([themes.md](themes.md)) |
| `/thinking` | Show or hide the model's reasoning, as Ctrl+T |
| `/mouse [on\|off]` | Who has the wheel: LOW, or the terminal ([The mouse](#the-mouse)) |
| `/app` (`/gui`, `/tui`) | Hand this session to the LOW app. In the apps' terminal view, back to the app's own view |
| `/quit` (`/exit`, `/q`) | Quit, as Ctrl+D |

Three more forms are not slash commands:

| Typed | Does |
|---|---|
| `# note` | Adds the line to `LOW.md` in the session's folder ([context.md](context.md)) |
| `!command` | Runs a shell command, with the same permission checks and sandbox as the model's `bash`, and shows the model its output with your next message |
| `!!command` | Runs it for you alone: the model does not see the output |
| `//text` | Sends `/text` as a plain message: `//etc/hosts is empty?` sends `/etc/hosts is empty?` |

Your own commands are Markdown files in `<config>/commands/` and a trusted project's
`.low/commands/` ([keys.md](keys.md#your-own-slash-commands)). LOW's own names win over
them.

### The command menu

`/` at the start of the message opens a menu above the message box: each command's name,
arguments and description, the built-in commands first, then your own. The apps'
composers have the same menu, words and order.

| Key | Does |
|---|---|
| typing the name | filters the list: names that start with what is typed, then names that hold its letters in order |
| ↑ / ↓ | move the selection, wrapping |
| Tab | puts the chosen command in place of what is typed; the arguments are typed next |
| Enter | the same, or runs the command when its name is typed in full and it needs no argument |
| Esc | closes the menu until the name changes |

At most eight rows show, then the list scrolls; it fits small terminals, and with the
mouse on the wheel scrolls it and a click picks a row. An alias the menu does not list
(`/ask`) opens no menu. The foot says `↑↓ move · Enter or Tab inserts · Esc closes`.

The command a message starts with is checked as you type. A known one is drawn in the
`accent` colour; a name no command has is drawn in `warning`, with
`No command /xyz · Tab to see them` under the box. Tab then lists every command, and the
one you pick keeps the arguments you typed. Enter on an unknown command sends nothing: the
text stays and the note says `start with // to send it as text`.

### The menu's second stage: choosing an argument

Once a command that takes an argument is in the message, followed by a space, the same
menu lists that argument's choices, filtered by what you type after the space (by start,
then by what a choice holds, then by its letters in order). The value in effect now is
marked `current`.

| Key | Does |
|---|---|
| ↑ / ↓ | move the selection |
| Enter | runs the command with the selected choice. With nothing typed and nothing moved, a command that also runs alone (`/usage`, `/theme`) runs as typed |
| Tab | puts the choice in, followed by a space, and closes the list |
| Esc | closes the list until the command changes |
| a click | runs that choice |

The foot says `↑↓ move · Enter runs · Tab inserts · Esc closes`. Enter on the value
already in effect sends nothing and says so ("the mode is Ask already"). A command that
needs its argument (`/model`, `/mode`, `/effort`, `/pin`, `/unpin`, `/detach`) lists its
choices on Enter instead of running bare.

| Command | Its choices |
|---|---|
| `/model` | the models to choose, below |
| `/mode` | Plan, Ask, Accept edits, Auto (when the session offers it) and Allow everything, each with a line on what it does |
| `/effort` | Default, Off and the levels the model accepts; "This model's effort cannot be set" when it has none |
| `/theme` | the built-in themes and yours, each marked dark, light, high contrast, the terminal's own colours, or your theme |
| `/usage` | day, week (the default), month, all, session |
| `/mouse` | on (the wheel scrolls the chat) and off (the terminal selects text) |
| `/settings` | every page of Settings, then Model manager and Usage |
| `/models` | Library, Discover, Activity |
| `/memory` | reload |
| `/unpin` | the pinned notes ("No notes are pinned") |
| `/rewind` | your messages, newest first: "1 turn back", "2 turns back", … |
| `/detach` | the files in the tray, then all ("No files are attached") |
| `/attach` | the files and folders whose names start with the word being typed; after `--`, the flags. A folder is put in and the list goes on inside it |
| `/pin` and your own commands with an `argument-hint` | no list: the usage line, such as `/pin <text> · keep a note in mind for the rest of the session` |

When nothing listed matches what you typed, the one row says `Nothing listed matches ·
Enter runs it as typed`.

### Choosing a model

`/model ` lists the models you can switch to, the same list as the apps' model picker:

- **Recent**: the three models this run used most recently, first.
- Then a group for each source, under its heading: Local models, Anthropic, OpenAI,
  OpenRouter, "ChatGPT plan · ada@example.com", a server of your own, … Models hidden
  with `[providers.<id>] hide` are left out.
- **Current**: the session's model, when it is in no group.

Each row is the model's name and a short column: its price per million tokens
("$5 / $25"), "reads images", its speed; and for a local model "Fits", its size on disk,
and whether it is loaded ("Running", or "loads on send": choosing it loads it with your
next message, not now). Typing filters on the name, the id, the group and that column.

A signed-in ChatGPT plan whose list is still being read shows "Loading…" under its
heading, for up to 20 seconds. With nothing signed in and no key saved, the one row says
"Sign in to list models" and points at `/settings providers`. A view that cannot list
models (the apps' terminal view) shows the current model and "Type another as
provider/model". Enter switches the session in place; [providers.md](providers.md) covers
setting up each source.

## Steps

What the agent did recedes into titled steps, and its prose stays as it is. A step is a
progress note, or a line of the answer that comes before tool calls, with the calls after
it. Its title is the narration's first sentence, at most 80 characters. Calls with nothing
said before them get a title made from the calls ("Explored 2 files, 1 search", "Ran
cargo test").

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
| `⌕` | a web search the provider ran ("searched the web · rust 2027 edition · 5 results") |

A command the model described (`bash`'s `description`) shows its description instead of
the verb, with the command after it. While it waits, the approval asks in the same words:
"Run the parser tests?" instead of "Allow bash cargo test parser?".

While a to-do is in progress the live step's meta says where the plan is: "live · 2 of
5".

## The status line

While a turn runs, the activity line starts with the working light: the mark's two bars in
the text colour, with a light that glides along the lower bar and back every 1.6 s, a lit
run of `accent` cells with a short trail behind it. While an approval or a question waits
it is a still `◆` in `warning`. With `LOW_ASCII=1` it is a turning bar (`| / - \`). The
mark of each running tool and sub-agent row turns too (`⣾ ⣽ ⣻ ⢿ …`, one step a tick; in
ASCII it stays `~`). It is drawn only while a turn runs, at the 100 ms tick: an idle
terminal draws nothing. With reduced motion (`[app] reduce_motion = true`, or `[app]
motion = "reduced"`) all of it is still: the light rests at the hole, the rows show `◌`,
and no sheen passes over the mark.

A local model loads when you send the first message, not when `low` opens: until then the
activity line says `Not loaded · the model loads when you send a message`, and while it
loads, its stage and the time left (`Loading bonsai-2.5-27b · about 9 s left`). `low -p`
loads it at once, since it sends straight away.

The status bar shows the context in use (`18.2K/65.5K 28%`) and, after a turn, that turn's
tokens and the share of its prompt that was read from the prompt cache: `input 8.1K ·
output 412 · 97 % cached` (rounded down; a local model's reused KV cache counts). Before
the first turn has finished it shows what the server holds instead, `cached 18K`.
[caching.md](caching.md) explains what keeps that number high.

While background commands run, the activity line starts with "1 background command
running" when no turn runs, and the status bar ends with it while a turn runs.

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
| Wheel or trackpad (with the mouse on) | 3 lines a notch |
| PgUp / PgDn | a page, less 2 lines of overlap |
| Ctrl+↑ / Ctrl+↓ | 3 lines |
| ↑ / ↓ in an empty box, while a turn runs or the view is held | 1 line |
| ↑ / ↓ otherwise | the message history (below) |
| End, in an empty box | back to following |

**The message box is never lost to scrolling.** Up starts a walk through the messages you
sent. It keeps what you had typed, and Down past the newest message brings it back. Typing
into a message you recalled makes it your draft, and the walk ends there. This matters in
terminals that turn the wheel into arrow keys ([below](#selecting-text-and-the-wheel-in-your-terminal)).

Text from the model and from tools reaches the screen without escape sequences or control
characters. Tabs are drawn as four spaces.

## The mouse

LOW turns mouse reporting on when it starts, so the wheel scrolls the chat:

- The wheel scrolls the chat, 3 lines a notch. A click on the "lines below" label follows
  the end again, and a click picks a row of the command menu.
- A click on a link in an answer opens it. A link to a file (a path relative to the
  session's folder, an absolute path, `~/…` or a `file:` URL) and a `path:line` reference
  open the file with the system's default application for it; a folder opens in the file
  manager, and a file no application opens is shown there. An `http:`, `https:` or
  `mailto:` address opens in the browser. A file that is gone is said in a note. With
  reporting off, links are only underlined.
- To select text while reporting is on, hold the terminal's bypass modifier. It is Shift
  in most terminals and Option in iTerm2 ([table below](#selecting-text-and-the-wheel-in-your-terminal)).
- `/mouse` switches reporting off and on for the run; `/mouse off` and `/mouse on` set it.
  Off, the terminal selects text and PgUp and PgDn scroll the chat. The first time
  reporting is on, the welcome says so once (a marker file `tui-mouse-note` next to
  `ui.toml`).
- `[ui] mouse = false` in `config.toml` (Settings › General › "The wheel scrolls the
  chat") starts with it off, and `LOW_TUI_MOUSE=0` turns it off for a run
  ([config.md](config.md#ui)).

LOW asks only for button presses and the wheel (`CSI ?1000h`) in SGR coordinates
(`CSI ?1006h`), not for every pointer move, so an idle terminal stays idle. It turns them
off again when it quits, and when it stops with an error.

## The bell

LOW rings the terminal when a turn that took over 5 seconds ends, or when an approval or a
question waits for you, so you hear it from another window. `[ui] bell` in `config.toml`
says how (Settings › General › "Ring when a turn ends or waits"):

| `[ui] bell` | |
|---|---|
| `unfocused` (default) | The terminal's bell (BEL), only while the terminal is not in front. |
| `always` | The bell, in front or not. |
| `notify` | A desktop notification through the terminal instead: OSC 9 (iTerm2, Windows Terminal, WezTerm, Ghostty, kitty), or OSC 777 where `TERM` is foot or rxvt or `VTE_VERSION` is set (GNOME Terminal and other VTE terminals). It says the session's title and what waits ("Needs approval · bash cargo test", "Finished"). Not while the terminal is in front. |
| `off` | Never. |

- For `unfocused` and `notify` LOW asks the terminal to report focus (`CSI ?1004h`) and
  turns that off when it quits or stops with an error. A terminal that never reports focus
  counts as in front: `unfocused` then never rings, so nothing rings unasked, and `notify`
  notifies every time, since you chose it.
- An interrupted turn (Esc, Ctrl+C) is silent. Several requests at once (sub-agents
  asking together) ring once.
- Inside tmux the bell goes through as tmux's own; a notification goes through tmux's
  passthrough, which needs `set -g allow-passthrough on`.
- The bell is written to the terminal, never drawn: the app's terminal view, which shows
  the same interface, never gets it (the app has its own notifications).
- A change in Settings applies when Settings closes.

## Waiting messages, handles and forks

- A message sent while a turn runs waits; the line above the message box shows the oldest
  (`queued keep it short +1  Enter: send now`). Enter in an empty box sends it now: it
  joins the running turn, after the step's tool results, instead of waiting for the turn
  to end.
- `#` after a space, or `#6` or `#6.`, then Tab completes the handles of the conversation's
  turns, tool results and attached files (`#6.f1`); several matches are listed, newest
  first. `# ` at the start of a line still remembers a note.
- `/fork` copies the session as saved so far into a new one, and says its id; `low
  --resume ID` opens it. `low sessions fork ID [--at ITEM]` does the same from the command
  line ([cli.md](cli.md#low-sessions-fork)). While a turn runs, `/fork` asks you to wait for it, or press Esc.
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
| `/attach <path> --text`, `--original`, `--pages 3-5`, `--lines 1-4000`, `--tail 4000`, `--edge 1024` | Chooses how the file goes: its text, the file itself, some pages, some lines, the last lines, or a picture's long edge in pixels. On a file in the tray, it changes that file |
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

When a call needs your approval, a box over the message box asks, and takes the keys:

| Key | Grants |
|---|---|
| `y`, Enter | this call, once |
| `a` | the request's rules for this session (when offered) |
| `t` | the whole tool for this session (when offered): "every bash call", "every edit", "every github call" |
| `n` | denies |
| Tab or `]`, Shift+Tab or `[` | shows the next or previous request without answering this one (when more wait) |
| Esc, Ctrl+C | stops the turn |

The line under the prompt says what `a` grants, for example `[a] allows bash(cargo test*)
for this session`. When only "once" is offered, the line says why instead ("Asked every
time: runs as administrator"). [permissions.md](permissions.md#what-an-approval-grants)
has what each choice grants.

A plan the model asks you to approve (in plan mode) has its own keys: `a` approves and
allows edits, `y` approves and asks for each edit, `n` keeps planning, Esc stops.

A question from the model (`ask`) waits in the message box: type an answer and press Enter,
or press a number to pick an option.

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
  ! Sub-agents stopped: this turn reached its limit of 3M input tokens for
    sub-agents. Change it in Settings › Advanced › Sub-agents.
```

### The Agents screen

Ctrl+G or `/agents` opens the session's sub-agents full screen: every turn that had any,
each sub-agent with what it does now, its time and tokens, and its steps when opened. Esc
or `q` goes back to the chat. `t` on a sub-agent's row (or Enter on its details page in a
narrow terminal) opens its whole conversation as a page: live while it runs, from its log
after, scrolled with the usual keys; `[` and `]` show the turn's other sub-agents, `s`, `c`
and `l` act as on the tree, and Esc, `q` or ← go back to the tree on the same row.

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
| Home, End | the first and last row |
| → or Enter | open a turn or a sub-agent; on an open one, go to its first row. With the tree alone, Enter shows the details as a page (Esc, `q`, ← or Enter close it) |
| ← | close it; on a closed one, go to its parent |
| PgUp, PgDn | scroll the details |
| `s` | stop this sub-agent (only while it is live); the last line says "Stopped {task}." |
| `c` | show in chat: back to the transcript at that sub-agent's row |
| `l` | copy the log's path |
| Esc, `q` | back to the chat |
| Ctrl+C | stop the turn; with no turn running, quit |

The last line lists the keys that work where the cursor is. A request that arrives while
the screen is open is drawn over it and takes its keys first (all but Enter), so you answer
it without leaving the tree. The wheel scrolls the part under the pointer, and a click
selects a row. The screen redraws only when a sub-agent changes, and on the 100 ms tick
while the turn runs; with nothing live it draws nothing. The apps' terminal view shows the
same screen, and passes Ctrl+G on to it.

### Background commands

A command the model starts in the background keeps running after its call
([agents.md](agents.md#background-commands)). The Agents screen (Ctrl+G or `/agents`)
opens with them, above the turns, in a section of their own:

```
 ▾ Background commands · 2 running
▌├─● Start the dev server · npm run dev          running · 3:12 · 42 lines · b1
 ├─● cargo watch -x check                          running · 0:07 · 1 line · b2
 └─✓ npm test                                              exited 0 · 1:12 · b3
```

A row says "running · 3:12 · 42 lines", "exited 0 · 1:12", "exit code 1 · 0:07", "stopped"
or "stopped when the session closed". The details of the selected command are its whole
command, its output's size and its log. The `bash` step that started one says "started ·
b1".

| Key | Does |
|---|---|
| `s` | stop the selected command; on the section's row, stop them all (when two or more run) |
| `o` | its output as a page, following the end; Esc, `q` or ← go back |
| `c` | show in chat: back to the transcript at the `bash` call that started it |
| `y` | copy the command |
| `l` | copy the log's path |

The clock on a running command turns once a second while the screen shows it; a quiet
command draws nothing. Quitting (Ctrl+C or Ctrl+D on an empty box, `/quit`) while one runs
asks first: "This session
has 2 background commands running. Closing it stops them." `y` or Enter closes and stops
them; any other key cancels.

## Allow everything

`/mode allow-all` (or `bypass`, `yolo`) first shows a confirmation the first time in each
project. It says what still stops or asks:

- the sandbox: on, which means commands write only inside the project, may have no
  network, and still ask before leaving the sandbox; or off, as a warning;
- still asked: erasing a disk or your home folder, and your "ask first" rules (counted);
- still blocked: keys and credentials, and your deny rules.

Press `y` to confirm. Any other key cancels, Enter included. The confirmation is kept per
project in `acks.toml` in the state folder ([files.md](files.md)), so later sessions in the
project switch at once; Settings › Permissions › "Forget confirmations" clears them. The
mode lasts until you change it or the session closes, and Shift+Tab leaves it for ask. It
is not in the Shift+Tab cycle. [permissions.md](permissions.md#allow-everything) has what
it allows.

## Settings

The terminal has its own Settings, Model manager and Usage, in one full screen that takes
the whole terminal until you leave it. It uses the apps' rows, words and checks, so a value
changed here is the value the apps show, and it writes the same files.

| How | Opens |
|---|---|
| `/settings` (or `/config`) | Settings, on the section last shown (General the first time) |
| `/settings providers` (`mcp`, `keys`, `local`, `desktop`, …) | that section; the start of a section's name is enough |
| `/settings context.warn_pct` | the row with that key, selected |
| `/settings cache` (words that name no section) | Settings, searching for them |
| `/models`, `/models discover`, `/models activity` | the Model manager |
| `/usage`, `/usage day`, `/usage week`, … | Usage, on that range; `/usage session` on this session's requests |
| `/theme` with no name, `/skills` | Settings › Appearance, Settings › Skills |
| `low settings [SECTION]` | the same screen with no session; Esc quits |

The keymap's `app.settings`, `app.models` and `app.usage` open the same three
([Keys](#full-screen-pages)).

The session goes on while Settings is open: its events are applied as they come, and the
header's mark and light show its state. Settings never closes by itself, and nothing in the
chat (the draft, the attached files, the scroll position) changes. In the apps' terminal
view, `/settings` opens the app's own Settings instead.

### The screen

```
 ⠭⠭⠭⠤⠤◦ low  Settings › General                           your settings   ● ask
────────────────────┬───────────────────────────────────────────────────────────
 / Search settings  │ This terminal
▌ General           │   Plain low opens               The terminal interface ▾
  Appearance        │   The wheel scrolls the chat                      [x] on
  Providers         │   Launch animation                        Every launch ▾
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
  `[x] on`, `[ ] off`, a choice and `▾`, a number with its unit, a button in `( … )`, a
  link to another page with `›`. A provider, an MCP server, a project or a skill is a
  block of lines selected as one. "↑ 6 above" and "↓ 8 more" say what is scrolled away.
- **At 100 columns and more** a third part at the right shows everything about the selected
  row: its help, its value and default, the file and key it is kept in, who set it, when a
  change applies, and its letters. Narrower, the foot holds the same in two lines, and `i`
  shows all of it. Under 72 columns each section is a page of its own. Under 40 × 10:
  "Make the terminal larger for Settings (40 × 10 at least)."
- **The marks** after a value: `●` changed from the default, `·` cannot be changed here
  (the foot says why), `~` being saved, `✗` not saved (the foot says why). A value someone
  else set says who: "this project", "this project, only you", `--model`, `NO_COLOR`,
  `LOW_TUI_MOUSE`, `LOW_INTRO`, `LOW_KEYCHAIN`. Every state has a word or a glyph as well
  as a colour, and `LOW_ASCII=1` draws the glyphs in ASCII.

### Keys

The last line names the keys that work where the cursor is; `?` or F1 lists them all.

| Key | Does |
|---|---|
| ↑ ↓ (or Ctrl+P, Ctrl+N) | move |
| PgUp PgDn, Home End | a page; the first and last row |
| → or Enter, on a section | into its rows |
| ← | back to the sections |
| Tab, Shift+Tab | the other part |
| `[` `]` | the previous and next section |
| Enter | the row's action: switch, choose, change a value, press a button |
| Space | switch a toggle |
| `r` | reset the row to its default: its key leaves the file, so the default (or the layer below) applies again |
| `e` | open the file in the editor, at the row's key |
| `s` | scope: your settings, or this project, only for you |
| `i` | everything about the row |
| `/` | search (Ctrl+U clears it) |
| F5 | read everything again |
| Esc | back: a popup, then the rows, then the sections, then the chat |
| `q`, Ctrl+C, Ctrl+D | close Settings |

A selected block adds its own letters, and the hints list them (a provider's Test, Replace
key, Models; an MCP server's Refresh tools, Set key…, Show log). `x` always removes or
cancels, and anything that deletes asks first: `y` confirms, any other key cancels. A
choice opens a list (type to filter a long one); a number or a text opens a field on its
row, where Enter saves and Esc cancels. A click selects a row, and a second click acts on
it.

Search (`/`) filters as you type, over every row's label, help, choices and
`config.toml` key (`warn_pct` finds "Warn at"), the shortcuts, providers, servers, projects
and skills. Enter goes to the row on its own page.

### The sections

Each row's `config.toml` key is in brackets; [config.md](config.md) describes every key.
Rows without a key are actions or facts.

| Section | Groups and rows |
|---|---|
| General | **This terminal**: Plain low opens [`ui.frontend`], The wheel scrolls the chat [`ui.mouse`], Launch animation [`ui.intro`], Ring when a turn ends or waits [`ui.bell`]. **Tools**: Let cloud models search the web [`tools.web_search`]. **Attached files**: Image detail [`attachments.image_detail`], PDFs [`attachments.pdf`], Remove location and camera details from images [`attachments.strip_metadata`], Largest file [`attachments.max_file_mb`], Remove unused files after [`attachments.keep_days`], Storage (with Clean up…). **Usage history**: Keep the usage history [`usage.record`], Open Usage. **The low command**: where `low` is installed (`c` copies the path). **Updates**: Check now, then Update, then Restart now, each with Enter (`x` cancels the download, `o` opens What's new, `c` copies the command to run when LOW cannot update itself; [updates.md](updates.md#in-the-terminal)) |
| Appearance | **Theme**: the themes, one to choose; Open the themes folder. **Reasoning**: Show reasoning (kept in `ui.toml`), What reasoning shows [`ui.reasoning`]. **Motion**: Reduce motion [`app.reduce_motion`] |
| Providers | A block for each provider: the ChatGPT plan, Anthropic, OpenAI, OpenRouter, Venice and your own, with their letters (Enter Add key; `t` Test, `k` Replace key, `m` Models, `u` Usage this month, `x` Remove…; on Anthropic, `w` lets its models search the web; for the ChatGPT plan, sign in or out, "Let ChatGPT search the web", and its usage page). Add a provider… (ChatGPT plan, Anthropic key, OpenAI key, OpenRouter, Venice, A server I run). **Defaults**: Default model [`default_model`], Default effort [`default_effort`]. **Where keys are kept**: Keep keys and sign-ins in [`secrets.store`]. A key is typed into a field that never shows it, and is saved to the keychain or `credentials.toml`, never to `config.toml` |
| Local models | llama-server program [`local.server_binary`], Keep models loaded [`local.keep_alive`], Stop an idle model after [`local.idle_minutes`], Port [`local.port`], Memory kept free for the system [`local.gpu_headroom_mib`], Models folder (Open, Copy), Hugging Face token (whether `HF_TOKEN` or a saved token is set), Open the model manager |
| Permissions | **This session**: its mode. **Default mode** [`permissions.default_mode`]: Plan, Ask, Accept edits, Allow everything. **Sandbox**: Run commands in the OS sandbox [`sandbox.enabled`], Network for sandboxed commands [`sandbox.network`] (Off, On, Allowlist; Allowlist is "not available here" where the sandbox cannot hold commands to LOW's proxy), Sites commands may reach [`sandbox.allow_sets`] (a switch per set), Other domains [`sandbox.allow_domains`] (Add a domain…), Sandbox status with the allowlist and the attached-file readers (`d` details of each check, Check again). **Rules**: Allow [`permissions.allow`], Ask first [`permissions.ask`], Deny [`permissions.deny`], each a list with Add a rule… and `x` to remove one. **Folders LOW may also write to** [`permissions.add_dirs`]. **Allow everything**: in how many projects it is confirmed, and Forget confirmations. **Always protected**: what no rule can open |
| MCP servers | Whose servers are listed (the project of the session on screen, or yours only), then a block for each server: Space switches it on or off [`mcp.servers.<name>.enabled`], `f` Refresh tools, `t` its tools, `k` Set key…, `l` Show log. **Limits**: Most tools offered to cloud models [`mcp.max_tools_full`], Most tokens for their descriptions, cloud models [`mcp.max_tokens_full`], Most tools offered to local models [`mcp.max_tools_lean`], Most tokens for their descriptions, local models [`mcp.max_tokens_lean`], Stop an idle server after [`mcp.idle_minutes`]. Servers are added in `config.toml` ([mcp.md](mcp.md)) |
| Hooks | Every hook, read-only, from `config.toml` and the project's files; with none, an example to copy (`c`). Open config.toml (`e`) ([hooks.md](hooks.md)) |
| Skills | Every skill, each switched on or off with Space or Enter [`skills.disabled`]; `o` shows its folder. Open the skills folder ([skills.md](skills.md)) |
| Keybindings | Search shortcuts; Show: This terminal (the nine actions the terminal reads) or All; the actions by group; Reset all… (below) |
| Context | Compact automatically [`context.auto_compact`], Warn at [`context.warn_pct`], Compact at, local models [`context.compact_pct_local`], Compact at, cloud models [`context.compact_pct_cloud`], Longest tool result, local models [`context.max_read_secs_per_result`], Longest tool result, cloud models [`context.cloud_result_cap`], Largest window for cloud models [`context.cloud_max_tokens`]. **Memory files**: the file names [`memory.files`] with Add a file name…, Memory budget, local [`memory.budget_local`], Memory budget, cloud [`memory.budget_cloud`]. **Memory files in this folder**: the files LOW would read here. **Prompt cache**: Keep the instructions cached for [`cache.stable_ttl`], Keep the conversation cached for [`cache.tail_ttl`]. Remind the model to say what it is doing [`agent.narrate`], Most steps for one message [`agent.max_steps`] |
| Projects | A block for each project LOW knows: `t` Trusted, `p` Pinned, `n` Rename, `o` Show in the file manager, `c` Copy the path, `l` Locate a moved folder, `x` Remove from LOW…. Add a project… ([trust.md](trust.md)) |
| Desktop app | The LOW app's own settings, kept in the same `config.toml`. **Start**: Default view [`app.default_view`], When LOW starts [`app.on_start`], Send with [`app.send_key`]. **Notifications**: [`app.notify.finished`], [`needs_user`], [`failed`], [`downloads`], [`background_only`], [`sound`]. **Look**: Follow the system's light or dark setting [`ui.follow_system`], Light theme [`ui.theme_light`], Dark theme [`ui.theme_dark`], Density [`app.density`], Text size [`app.text_scale`], Wide transcript [`app.wide_transcript`], Tool steps [`app.tool_steps`], Wrap code [`app.wrap_code`], Motion [`app.motion`], Launch animation [`app.intro`], Low-memory mode [`app.low_memory`]. **Review**: Open files with [`app.editor`]. **Drawing**: Renderer [`app.renderer`] |
| Advanced | **Files**: config.toml (`e` edit), the themes folder, Sessions, Logs (`o` show in the file manager, `c` copy), and where `credentials.toml` is. **Engine**: whether a session's engine runs here; Fall back to another Claude model after a refusal [`anthropic.fallbacks`]. **Sub-agents**: Let the model start sub-agents [`agents.enabled`], Also for local models [`agents.local`], Run at once [`agents.parallel`], On this computer (how many at once on the local model loaded now; shown, not set), Most steps [`agents.max_steps`], Time limit [`agents.timeout_secs`], Most input tokens [`agents.max_tokens`], Most input tokens per turn [`agents.turn_max_tokens`], Time limit per turn [`agents.turn_timeout_secs`], Most cost per turn [`agents.turn_max_cost_usd`], Tools [`agents.tools`]. **Commands**: A command's time limit [`shell.timeout_secs`], The longest a command may ask for [`shell.max_timeout_secs`], Background commands at once [`shell.background_max`], and on Windows Shell on Windows [`shell.windows`] and Where the shell is [`shell.path`]. **Rewind**: Rewind covers commands [`rewind.commands`], with the bounds in effect. **Diagnostics**: View (what `low doctor` prints), Copy diagnostics. **Setup**: Run setup again (`low setup`'s questions) |
| About | The version (`c` copies it), Check for updates (Enter checks, then updates, then restarts; `o` opens What's new), the licence (MIT or Apache-2.0), Documentation, Source, Report a problem, what LOW sends where ([privacy.md](privacy.md)), and the licences of bundled components |

**Settings › Keybindings.** Enter on a shortcut waits for you to press the new chord, and
`t` lets you type it instead (`ctrl+shift+p`, several separated by commas), for chords a
terminal cannot send. A chord another action has says which one ("Used by …"): Enter
replaces it, so the other action loses the chord, and Esc leaves both as they were. `r`
gives the action its default again, and Reset all… gives every action its default. A
chord that uses Cmd, or Ctrl with punctuation, notes that many terminals do not send it.
[keys.md](keys.md) lists the actions.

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
the running models hold. [local-models.md](local-models.md) explains how LOW fits and runs
a model.

| View | What | Keys |
|---|---|---|
| Library | the local models, each with its state ("● Running · 7.7 GB · 64K", "○ Stopped · 6.0 GB · Fits"), and the cloud providers | Enter details, `r` Run, `s` Stop, `b` Benchmark, `d` Make default, `l` Server log, `x` Remove… |
| A model's details | its file, its memory by part, whether it fits at each context size and KV cache, its speeds, the sessions that use it, its server log | ← → try a context size or KV cache, Enter use it (written to the model's `ctx` or `kv`), `l` Server log, `s` Stop, `b` Benchmark, Esc back |
| Discover | the catalogue of models that suit this computer | Enter or Space open a model and its files, Space or Enter on a file picks it, `d` Download, `r` Run, `f` filters, `/` search the catalogue |
| Activity | downloads, loads and benchmarks, with their progress | `p` Pause or Resume, `x` Cancel or Remove, `r` Retry; on a finished download, Enter or `n` uses it in this session and `c` copies `low -m <model>`; elsewhere `c` clears the finished ones |

In every view but Activity, `a` adds a model from Hugging Face by its repository name or
link (`low local pull` does the same), and `g` adds a `.gguf` file already on this
computer. F5 reads the overview again; Esc closes a model's details, then the screen.

At 110 columns and more a model's details sit beside the list; narrower, they are a page
of their own. Downloads go on when you leave the screen.

## Usage

`/usage` opens the apps' Usage page full width, in their words: the range (`1` to `5`:
Today, 7 days, 30 days, Year, All), five tiles (Spend, Tokens, Cache, Speed, Work), what is
not in the total (local models, a ChatGPT plan, requests with no price), the chart, where
it went, when you work (Year and All), cache health, and the table
([usage.md](usage.md)). Its keys are on the foot (the `?` box lists only the keys every
Settings page shares):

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
| `x` | export the rows or the requests, as CSV or JSON, to a path you type |
| `p` | the prices and where each comes from; there `u` checks for the latest prices ("Price updates are not set up in this build." while the build has no address) |
| `O` | show the usage folder in the file manager |
| Esc | undo the last narrowing, then back |

A session's requests show its waterfall, with `c` Copy resume command, `e` Show earlier,
`x` Export… and Esc ‹ Usage. The chart is drawn in block characters, and a stacked series
is a fill (`█ ▓ ▒ ░`), not only a colour.

## Selecting text and the wheel in your terminal

With the mouse on (the default), every terminal below sends the wheel to LOW, which
scrolls the chat, and a modifier held while you drag selects text instead. With
`/mouse off`, the terminal keeps the wheel: some turn it into arrow keys in a full-screen
program, and LOW then scrolls while a turn runs or the view is held, and never loses a
draft; others scroll their own history, which moves LOW's screen out of sight, so turn the
mouse back on.

| Terminal | Hold to select text, with the mouse on | The wheel, with `/mouse off` |
|---|---|---|
| iTerm2 | Option | arrow keys, with "alternate mouse scroll" on (Profiles › Terminal) |
| Ghostty | Shift | arrow keys, when its alternate scroll is on |
| WezTerm | Shift (`bypass_mouse_reporting_modifiers`) | 3 arrow presses a notch (`alternate_buffer_wheel_scroll_speed`) |
| Alacritty | Shift | arrow keys, by default |
| VS Code's terminal | Alt on Windows and Linux | no arrow keys |
| Windows Terminal | Shift | arrow keys, in alternate-scroll mode |
| Warp | Shift | not documented |
| Terminal.app, kitty, tmux, GNOME Terminal, Konsole | not documented: try Shift, then Option or Alt | not documented |

Inside tmux, its own `mouse` setting decides whether the wheel reaches LOW. If you check a
terminal that this table does not cover, a pull request with what you saw is welcome.

## For contributors

`scripts/repro-t1.sh` checks scrolling by hand in a real terminal. It starts `low` in a
temporary home and project, on a paced scripted model, with no network and no setup
(`--no-build`, `--no-mouse`, `--pace MS`, `--lines N`). Send any message, type half a
message, scroll up while the answer streams, then scroll back down or press End: the lines
being read should hold still, the "lines below" label should count up, and the draft should
stay. `--no-mouse` runs with `LOW_TUI_MOUSE=0`, to see what the terminal does with the
wheel itself.

In CI, `cargo test -p low-tui scroll` is a seeded fuzz over 2,000 steps per seed. It checks
that the body is never empty, that a held view does not move, that the label counts what
arrived, and that scrolling never changes the draft.

Only the lines in view are copied each frame. Each cell is wrapped once per change, and
the line counts are kept as prefix sums. While an answer streams, only the part after its
last finished block is parsed again.

A program that embeds the interface supplies the Allow everything confirmation through
`low_tui::AllowAll` (`info`, `confirm`) and `TuiSession::set_allow_all`. Without one, the
confirmation shows general wording, and `y` asks the engine, which refuses with a notice
when the project is not confirmed.
