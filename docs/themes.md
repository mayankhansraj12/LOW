# Themes

The terminal and the window share the same themes. Switch with `/theme <name>` in either
one, or with Settings › Appearance › Theme (`/settings appearance`, `low settings
appearance`). `/theme` alone lists the themes there are and says which one is in use.

The choice is remembered in `ui.toml` in the state folder ([files.md](files.md)), which
the terminal and the apps share, and it wins over `config.toml`. `ui.theme` in
`config.toml` is the theme until you choose one.

| Built-in | Also | |
|---|---|---|
| `low-dark` | `dark` | the default: LOW's ink, lifted into four steps, with paper text |
| `low-light` | `light` | paper, with LOW's ink as its text; for light terminals |
| `high-contrast` | `contrast` | strong colours on black |
| `mono` | `none` | no colour: the terminal draws in its own colours, with bold and dim for structure |

When `NO_COLOR` is set (to anything but an empty value), the terminal uses `mono` whatever
was chosen, and the apps start in `mono`; a theme you choose in an app after that is used.

The apps can also follow the system's light or dark appearance (Settings › Appearance,
apps only):

```toml
[ui]
follow_system = true
theme_light = "low-light"   # the defaults
theme_dark = "low-dark"
```

Terminals without 24-bit colour get the nearest colours from the 256-colour palette. The
built-in values are in [`docs/design/tokens.toml`](design/tokens.toml); every text colour
in them reaches a contrast of 4.5 : 1 on the surfaces it is drawn on.

## Your own theme

Put a file in the themes folder (`~/.config/low/themes/` on macOS and Linux,
`%APPDATA%\low\themes\` on Windows). Its name is the theme's name; a file named like a
built-in theme or one of its short names is never loaded:

```toml
# ~/.config/low/themes/dusk.toml   ->   /theme dusk
base = "low-dark"    # start from a built-in theme; colours you leave out come from it
dark = true          # a dark theme; tells the window which widget style to use
high_contrast = false

[colors]
background = "#1b1d2a"
accent = "#e0af68"
user = "#7aa2f7"
```

`base` names a built-in theme; left out, or naming anything else, it is `low-dark`. `dark`
and `high_contrast` are inherited from `base` when left out. `high_contrast = true`
makes the window derive its extra colours the way the `high-contrast` theme does: stronger
hover and selection, every border in the `border` colour, no shadows.

Every colour is a `#rrggbb` hex value:

| Key | Used for |
|---|---|
| `background`, `surface`, `border` | the screen, panels and dialogs, their borders |
| `text`, `text_muted` | normal and secondary text |
| `accent`, `selection` | the light: focus, links, what is running; selected text |
| `user`, `assistant`, `thinking`, `tool` | each kind of message (`tool` is a tool's verb, best kept neutral) |
| `success`, `warning`, `error` | results and notices |
| `code` | inline code and code blocks |
| `diff_add`, `diff_del` | added and removed lines in edit previews |
| `meter_ok`, `meter_warn`, `meter_crit` | the context meter |

A key that is not in this table, in `[colors]` or in `[app]` below, is an error that names
it, and so is a colour that is not `#rrggbb`; the theme is not loaded. `/theme` shows the
error, and the terminal starts in `low-dark` when the theme it was to start in does not
load.

## The window's extra colours

The window needs more colours than these twenty: the sidebar, menus, the user's message
bubble, finer and stronger borders, button states. It mixes them from the colours above,
so a theme that sets only `[colors]` colours the whole window. To set one yourself, add an
`[app]` table:

```toml
[app]
sidebar = "#14151c"
```

| Key | Used for | Mixed from, in a dark theme |
|---|---|---|
| `sidebar` | the sidebar, the settings navigation | `background`, darker |
| `overlay` | menus, popovers, tooltips, toasts, dialogs, the command palette | `surface`, a little towards `text` |
| `user_bubble` | your message bubbles; only `text` is drawn on it | `surface`, a little towards `user` |
| `border_subtle` | lines between panes and inside cards | between `border` and `background` |
| `border_strong` | outlines that must be seen: checkboxes, toggles, hovered fields, the approval card | `border`, towards `text` |
| `text_strong` | headings, titles, bold text | `text`, brighter |
| `text_disabled` | disabled labels, line numbers in diffs | `text_muted`, towards `background` |
| `accent_hover`, `accent_pressed` | a primary button when hovered and pressed | `accent`, lighter and darker |
| `on_accent`, `on_error` | text and icons on `accent` and `error` fills | a dark shade of the fill, or white when that reads better |
| `quiet` | what the agent did, receding beside its answer: trace rows and reasoning | `text_muted`, a little towards `background`; still 4.5 : 1 on `background` |
| `error_quiet`, `warning_quiet`, `success_quiet` | the marks of failures the agent handled, and other quiet marks | half way from `error`, `warning`, `success` to `text_muted` |
| `diff_add_quiet`, `diff_del_quiet` | line counts at rest (`+18 −4`) | `diff_add`, `diff_del`, towards `text_muted` |
| `primary`, `on_primary` | the primary button and its label: paper on ink, ink on paper | `text_strong`'s mix, and `background` |
| `raised` | the composer, cards, an opened step | `surface`, a little towards `text` (light themes: towards white) |
| `control` | the fill of a soft secondary button | `surface`, a little towards `text` |
| `ink` | marks that are data and not live: chart bars, done steps of a plan | `text`, about half way to `background` |

Light themes have their own mixes, again towards more contrast: there `text_strong` is
darker than `text` and `accent_hover` darker than `accent`. The exact rules are the
`[derive]` tables of `docs/design/tokens.toml`.

Hover, pressed and selected rows, the soft fills of chips and banners, the fills of added
and removed lines, the dimming behind dialogs, the shadow, the 1 pt `highlight` on the top
edge of raised surfaces and the composer's focus `glow` (`accent`, faint) are translucent
layers of your colours. They always follow the colours and cannot be set.

A theme written before these roles existed keeps working: every one of them is mixed from
its twenty colours.

Keep text readable: `text`, `text_muted` and the status colours should reach 4.5 : 1 against
`background`, `surface`, `sidebar` and `overlay`, and `quiet` against `background` and
`surface`. The built-in themes' figures are in the design spec's
[contrast section](design/ui-spec.md#34-contrast).
