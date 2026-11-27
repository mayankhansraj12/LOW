# Themes

The terminal and the window share the same themes. Switch with `/theme <name>` in either
one; the choice is remembered. `ui.theme` in `config.toml` sets the starting theme.

| Built-in | |
|---|---|
| `low-dark` | the default |
| `low-light` | for light terminals |
| `high-contrast` | strong colours on black |
| `mono` | no colour; used automatically when `NO_COLOR` is set |

Terminals without 24-bit colour get the nearest colours from the 256-colour palette.

## Your own theme

Put a file in the themes folder (`~/.config/low/themes/` on macOS and Linux,
`%APPDATA%\low\themes\` on Windows). Its name is the theme's name:

```toml
# ~/.config/low/themes/dusk.toml   ->   /theme dusk
base = "low-dark"    # start from a built-in theme; colours you leave out come from it
dark = true          # tells the window which widget style to use

[colors]
background = "#1b1d2a"
accent = "#e0af68"
user = "#7aa2f7"
```

Every colour is a `#rrggbb` hex value:

| Key | Used for |
|---|---|
| `background`, `surface`, `border` | the screen, panels and dialogs, their borders |
| `text`, `text_muted` | normal and secondary text |
| `accent`, `selection` | highlights, the focused item, selected text |
| `user`, `assistant`, `thinking`, `tool` | each kind of message |
| `success`, `warning`, `error` | results and notices |
| `code` | inline code and code blocks |
| `diff_add`, `diff_del` | added and removed lines in edit previews |
| `meter_ok`, `meter_warn`, `meter_crit` | the context meter |
