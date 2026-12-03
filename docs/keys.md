# Key bindings and your own commands

## `[keys]`: one table for every LOW app

Key bindings live in `config.toml`, in a `[keys]` table. The terminal interface, the
desktop app and the macOS app all read it, and Settings › Keybindings writes it in place,
keeping your comments: in both apps, and in the terminal's Settings (`/settings keys`, or
`low settings keys`). A change applies at once, in every open window.

```toml
[keys]
# One chord.
"app.palette" = "cmd+shift+p"
# Several: the first is the one keycaps show.
"session.switcher" = ["ctrl+tab", "ctrl+`"]
# No key at all.
"tool.toggle_last" = []
```

An action you leave out keeps its default. An entry that does not read (an unknown action,
or a chord that is not one) is skipped, so that action keeps its default, and the rest
still apply. An older action name still works: `composer.attach_image` is
`composer.attach`.

Chords are modifiers and a key joined by `+`. LOW writes them one way: the modifiers `cmd`,
`ctrl`, `alt`, `shift` in that order, then the key in lowercase: a character, or `enter`,
`esc`, `tab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`,
`page_up`, `page_down`, `f1` to `f35`. It also reads other spellings (`Shift+Cmd+P`,
`command`, `control`, `option`, `opt`, `return`, `escape`, `del`, `pageup`, `pgup`,
`minus`, `plus`, `comma`, `period`, `slash`, `equal`), and writes them back in its own.
`cmd` is the Command key, which only macOS has. Ctrl+Alt with a letter or a digit is AltGr
on many keyboards, so no default uses it.

## The actions

"Mod" is Cmd on a Mac and Ctrl on Windows and Linux. The last column says which actions
the terminal interface reads; the apps read them all.

| Action | Does | Mac | Windows and Linux | Terminal |
|---|---|---|---|---|
| `app.palette` | Command palette | Cmd+K, Cmd+Shift+P | Ctrl+K, Ctrl+Shift+P | |
| `session.new` | New session | Cmd+N | Ctrl+N | |
| `session.new_in` | New session in a chosen project | Cmd+Shift+N | Ctrl+Shift+N | |
| `view.terminal` | Rich or terminal view | F2 | F2 | |
| `view.sidebar` | Show or hide the sidebar | Cmd+B | Ctrl+B | |
| `view.inspector` | Show or hide the inspector | Cmd+Alt+B | Ctrl+Shift+B | |
| `inspector.changes` | Open the Review tab | Cmd+Shift+D | Ctrl+Shift+D | |
| `view.agents` | Show agents: the inspector's Agents tab; again, it closes the inspector | Cmd+Shift+G | Ctrl+Shift+G | the Agents screen |
| `session.switcher` | Most recent sessions | Ctrl+Tab, Ctrl+Shift+Tab | Ctrl+Tab, Ctrl+Shift+Tab | |
| `session.goto_n` | Session 1 to 9 in the sidebar | Cmd+1 … Cmd+9 | Ctrl+1 … Ctrl+9 | |
| `session.prev` | Session above | Cmd+Shift+[ | Ctrl+PgUp | |
| `session.next` | Session below | Cmd+Shift+] | Ctrl+PgDn | |
| `session.next_attention` | Next session that needs you | Cmd+Shift+A | Ctrl+Shift+A | |
| `sidebar.search` | Search sessions | Cmd+Shift+F | Ctrl+Shift+F | |
| `app.models` | Model manager | Cmd+Shift+M | Ctrl+Shift+M | yes |
| `app.usage` | Usage | Cmd+Shift+U | Ctrl+Shift+U | yes |
| `app.settings` | Settings | Cmd+, | Ctrl+, | yes |
| `app.shortcuts` | List of shortcuts | Cmd+/ | Ctrl+/ | yes: the help |
| `app.pane_next` | Next pane | F6 | F6 | |
| `app.pane_prev` | Previous pane | Shift+F6 | Shift+F6 | |
| `app.zoom_in` | Text size: larger | Cmd+= | Ctrl+= | |
| `app.zoom_out` | Text size: smaller | Cmd+- | Ctrl+- | |
| `app.zoom_reset` | Text size: reset | Cmd+0 | Ctrl+0 | |
| `app.quit` | Quit | Cmd+Q | Ctrl+Q | |
| `session.fork` | Fork this session | none | none | |
| `composer.focus` | Go to the composer | Cmd+L | Ctrl+L | |
| `turn.stop` | Stop the turn | Esc | Esc | yes |
| `mode.cycle` | Next permission mode | Shift+Tab | Shift+Tab | yes |
| `reasoning.toggle` | Show or hide reasoning | Ctrl+T | Ctrl+T | yes |
| `tool.toggle_last` | Open or close the last tool | Ctrl+O | Ctrl+O | yes |
| `transcript.latest` | Jump to latest | End, Cmd+↓ | End, Ctrl+End | yes |
| `transcript.prev_user` | Previous message of yours | Alt+↑ | Alt+↑ | |
| `transcript.next_user` | Next message of yours | Alt+↓ | Alt+↓ | |
| `reply.copy` | Copy the last reply | Cmd+Shift+C | Ctrl+Shift+C | |
| `composer.attach` | Attach files | Cmd+Shift+I | Ctrl+Shift+I | |
| `composer.files` | Go to the attached files | none | none | |
| `queued.send_now` | Send the queued message now | none | none | |
| `approval.allow_once` | Allow once | Cmd+Enter | Ctrl+Enter | |
| `approval.allow_always` | Always allow | Cmd+Shift+Enter | Ctrl+Shift+Enter | |
| `approval.deny` | Deny | Cmd+Shift+Backspace | Ctrl+Shift+Backspace | |

The actions from `app.palette` to `session.fork` are the apps' global keys: they work
wherever focus is, in the app's terminal view too, where the app takes them before the
terminal program. The others work in a session's own view.

## In the terminal

The terminal interface takes ten actions from the table: `turn.stop`, `mode.cycle`,
`reasoning.toggle`, `tool.toggle_last`, `transcript.latest`, `app.shortcuts`,
`app.settings`, `app.models`, `app.usage` and `view.agents`. Its other keys (Enter, Tab,
Ctrl+C, the arrows, PgUp and PgDn, …) are fixed; [tui.md](tui.md#keys) lists them all.

A terminal does not pass the Command key on (except under the kitty keyboard protocol), so
chords with `cmd` do nothing there; on a Mac that includes the defaults of `app.settings`,
`app.models`, `app.usage`, `app.shortcuts` and `view.agents`. Most terminals do not pass
Ctrl with punctuation (Ctrl+,) or Ctrl+Shift with a letter (Ctrl+Shift+M) either. Give
these a key your terminal sends, or use their commands:

```toml
[keys]
"app.settings" = ["ctrl+,", "f7"]   # keep the apps' chord, and add one the terminal sends
"app.models" = ["ctrl+shift+m", "f8"]
"app.usage" = ["ctrl+shift+u", "f9"]
```

or `/settings`, `/models`, `/usage` and `/agents`. Pick keys no other action has: F2 and
F6 are the apps' `view.terminal` and `app.pane_next`, which the app takes first, even in
its terminal view.

The terminal opens its Agents screen with Ctrl+G or `/agents`
([tui.md](tui.md#the-agents-screen)); the apps' terminal view passes Ctrl+G on to it.
Ctrl+G is the terminal's own key, not a `[keys]` action, and it gives way when `[keys]`
binds Ctrl+G to another action.

## Changing a key in Settings

Settings › Keybindings lists the actions by group, with a search ("Search shortcuts"
finds an action by what it does, its name or its keys). In the terminal, Show picks This
terminal (the nine rebindable actions the terminal reads in a session) or All.

- **Enter** on a shortcut waits for you to press the new chord. In the terminal, **`t`**
  lets you type it instead (`ctrl+shift+p`, several separated by commas), for chords a
  terminal cannot send.
- A chord another action has says which one ("Used by …"): Enter replaces it, so the other
  action loses the chord, and Esc leaves both as they were.
- **`r`** gives the action its default again; **Reset all…** gives every action its
  default, after asking.
- `session.goto_n` is a family of nine chords and is shown, not changed, there; set it in
  `[keys]` by hand.

The terminal notes a chord with `cmd`, or Ctrl with punctuation, that many terminals do
not send.

## Your own slash commands

A command is a Markdown file. LOW reads them from:

- `<config>/commands/*.md` (for example `~/.config/low/commands/review.md`), in every folder;
- `.low/commands/*.md` in a project, only once you trust that folder
  ([trust.md](trust.md)).

The file name is the command: `review.md` is `/review`. A name is letters, digits, `-`,
`_`, `.` and `:`, and does not start with `-` or `.`; other files are skipped. Front
matter is optional:

```markdown
---
description: review a file for bugs
argument-hint: <file>
---
Review $ARGUMENTS for bugs. Say which lines, and why.
```

`/review src/lib.rs` sends the body with every `$ARGUMENTS` replaced by `src/lib.rs`. A
body without `$ARGUMENTS` gets what you typed after the name added at the end, after a
blank line. The front matter holds `description` and `argument-hint` (quotes around a value
are dropped; other keys are ignored), between two `---` lines at the very top. A project's
command wins over yours of the same name, and LOW's own commands (`/plan`, `/model`, …;
[tui.md](tui.md#commands)) win over both.

Your commands appear in `/help`, in the `/` menu and in the command palette, in the
terminal interface and in both apps, with their description ("your command" without one).
A command with an `argument-hint` shows it in the menu's second stage. LOW reads the files
when a session opens. Which folders are trusted, and how to change it, is in
[trust.md](trust.md); every other setting is in [config.md](config.md).
