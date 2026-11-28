# Key bindings and your own commands

## `[keys]`: one table for every LOW app

Key bindings live in `config.toml`, in a `[keys]` table. The terminal interface, the
desktop app and the macOS app all read it, and Settings › Keybindings in both apps writes
it in place, keeping your comments.

```toml
[keys]
# One chord.
"app.palette" = "cmd+shift+p"
# Several: the first is the one keycaps show.
"session.switcher" = ["ctrl+tab", "ctrl+`"]
# No key at all.
"tool.toggle_last" = []
```

An action you leave out keeps its default. Entries that do not read (an unknown action, a
chord that is not one) are skipped, and the rest still apply.

Chords are modifiers and a key joined by `+`. LOW writes them one way: the modifiers `cmd`,
`ctrl`, `alt`, `shift` in that order, then the key in lowercase — a character, or `enter`,
`esc`, `tab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`,
`page_up`, `page_down`, `f1` to `f35`. It also reads other spellings (`Shift+Cmd+P`,
`return`, `pageup`, `option`), and writes them back in its own.

The actions and their defaults are the keyboard map of `docs/design/ui-spec.md` 7.1, for
example `app.palette`, `session.new`, `view.terminal`, `turn.stop`, `mode.cycle`,
`reasoning.toggle`.

The terminal interface takes its keys for these actions from the table: `turn.stop`,
`mode.cycle`, `reasoning.toggle`, `tool.toggle_last`, `transcript.latest` and
`app.shortcuts`. A terminal does not pass the Command key on, so chords with `cmd` do
nothing there.

## Your own slash commands

A command is a Markdown file. LOW reads them from:

- `<config>/commands/*.md` (for example `~/.config/low/commands/review.md`), in every folder;
- `.low/commands/*.md` in a project, only once you trust that folder.

The file name is the command: `review.md` is `/review`. Front matter is optional:

```markdown
---
description: review a file for bugs
argument-hint: <file>
---
Review $ARGUMENTS for bugs. Say which lines, and why.
```

`/review src/lib.rs` sends the body with `$ARGUMENTS` replaced by `src/lib.rs`. A body
without `$ARGUMENTS` gets what you typed after the name added at the end. A project's
command wins over yours of the same name, and LOW's own commands (`/plan`, `/model`, …) win
over both.

Your commands appear in `/help`, in `/` completion and in the command palette, in the
terminal interface and in both apps. Which folders are trusted, and how to change it, is in
[trust.md](trust.md); every other setting is in [config.md](config.md).
