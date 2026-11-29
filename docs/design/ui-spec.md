# LOW: user interface specification

Version 1. This document defines the whole interface of the LOW desktop app: what is on
screen, how big it is, what colour it is, how it behaves, and who builds which file. It
applies to both apps:

- the macOS app in SwiftUI (`apps/macos`, macOS 14 and later), and
- the egui app (`crates/low-app`, Windows, Linux and older macOS).

The terminal program `low` is not changed by this document. Inside the apps, the optional
**terminal view** shows that program's real screen in place of the chat area only
(section 6.2).

Companion files, all under `docs/design/`:

| File | What it is |
|---|---|
| `tokens.toml` | Every visual constant in machine-readable form. Both apps load it. Section 3 describes it. |
| `mockups/index.html` | Static pictures of the key screens in all four themes. Where a mockup and this text disagree, this text wins and the mockup is corrected. |

Conventions used below:

- Lengths are points (logical pixels). Durations are milliseconds.
- **Mod** means Cmd on macOS and Ctrl on Windows and Linux.
- `role` in code type is a colour role from section 3; `sp8`, `r.md` and the like are
  tokens from `tokens.toml`.
- "Must" is a requirement that an acceptance check in section 12 tests. "Should" is the
  default that may be dropped with a stated reason.
- Sizes are given for the comfortable density; the compact value follows in square
  brackets, as in 28 [24].
- Wire types (`SessionState`, `Cell`, `Status`, `PendingView`) are those of the bridge
  protocol the macOS app uses; the egui app reads the same facts from
  `low_view::AppState` and `low_types`. Section 11 maps every screen to its data.

Contents: 1 Principles · 2 What users of other agent apps expect · 3 Design tokens ·
4 Structure and layout · 5 Components · 6 Screens · 7 Interaction · 8 Accessibility ·
9 Platform adaptation · 10 Low-end rendering · 11 Implementation map · 12 Work packages ·
13 Open questions · Appendix A Sources

## 1. Principles

1. **The conversation is the product.** The chat column is the widest, calmest region.
   Everything else (sessions, changes, plan, model) sits beside it and can be closed.
2. **Familiar anatomy, own face.** A sidebar of sessions, a chat in the middle, a composer
   at the bottom with model and mode pickers, tool activity inline, changes at the right:
   people who know other agent apps find everything where they expect it. Colours, icons
   and wording are LOW's own.
3. **Still when idle.** Nothing moves, blinks or repaints unless the user or a session did
   something. Motion is short, and only one thing spins at a time.
4. **Time is the unit.** On a slow machine the cost of an action is seconds of reading.
   The context meter, compaction, switching sessions on a shared local model and model
   loading all state their cost in time before the user commits.
5. **Colour means state.** One accent colour for focus and action; green, amber and red
   only for results and warnings. Every state also has a shape or a word, so the `mono`
   theme and colour-blind users lose nothing.
6. **Flat and cheap.** Opaque fills, one-pixel lines, one small shadow under floating
   surfaces. No blur, no translucency behind content, no gradients, no pictures.
7. **Keyboard complete.** Every action has a key, a palette entry or both. The mouse is
   never required.
8. **The terminal view is a view, not a mode of the app.** It replaces the chat area of
   one session. The sidebar, header, inspector and every other screen stay as they are.

## 2. What users of other agent apps expect

A survey of the documentation of current coding-agent apps, read in November 2026. The
findings come from product documentation and release notes, not from running the apps;
visual style is rarely documented and is not copied here. Sources are in Appendix A.
"(unverified)" marks a claim that rests on a secondary source or could not be confirmed.

| Pattern | Seen in | What LOW does |
|---|---|---|
| A left sidebar of sessions grouped by project, with a New button, search, and archive in place of delete | Claude Code desktop [A1], the Codex view of the ChatGPT desktop app [O4], Cursor's Agents Window [R3], Zed's Threads Sidebar [Z5], VS Code's Agents window [C2] | Same: section 6.1.1 |
| A state per session in the list: running, needs input, unread, failed | Cursor "Needs Attention" group [R11], Codex Activity view [O10], VS Code Inbox [C6], Warp agent states [P4]; Claude Code's row indicators only from user reports (unverified) [A7] | Nine states, each with a glyph and a line of text: section 5.9 |
| One chat column with the composer at the bottom, and a row of controls in or under it: model, effort, permission mode | Claude Code desktop [A1], Codex [O14][O9], Cursor [R3], Zed [Z1], VS Code [C2] | Same; the row holds mode, model and effort: section 5.17 |
| `/` commands and `@` file mentions with a completion list | All of the above [A1][O13][R3][Z1][C5] | Same, plus `#` to remember a note |
| Shift+Tab cycles the permission mode | Cursor [R3], Zed profiles [Z3], OpenCode agents [N2]; Claude Code desktop does not [A1] | Shift+Tab cycles, as in LOW's terminal program |
| Tool activity folded into summary rows that expand; a setting for how much is shown | Claude Code view modes [A1], Cursor "Explored N tools" and density setting [R12], VS Code "Completed N steps" [C5] | Read-only steps fold into one row; edits and commands get their own: section 5.20 |
| Approval inline in the chat, on the tool that asked, with once / always / deny | Zed [Z2], VS Code [C3], Devin Desktop [W3], Cursor [R3], Codex (Enter approves, Esc declines) [O3] | An inline card with the diff or command, four choices and keys: section 5.21 |
| A count of changed lines that opens a review surface at the side, with per-file revert | Claude Code Changes pane [A1][A5], Codex Review tab [O8], Cursor Changes tab [R13], Zed Review Changes [Z1], Warp Code Review pane [P2] | Header chip opens the inspector's Changes tab: section 6.9 |
| A to-do list shown as a compact strip near the composer and in full at the side | OpenCode to-do pill [N3], Warp task chip [P6], Cursor plan pill [R3], VS Code to-do list (unverified) [C12] | Plan strip above the composer and a Plan tab: sections 5.17, 5.24 |
| A context indicator near the composer with a breakdown on demand | Claude Code Context card [A1], Cursor usage ring [R3], Zed token count [Z1], Warp Context Usage [P1] | A meter that also gives the re-read time: section 5.18 |
| Messages typed during a turn are queued | Zed [Z1], VS Code [C5], Cursor [R6], OpenCode [N3], Claude Code [A1] | Queued and shown above the composer; no "steer" in version 1 |
| Rewind or checkpoints on user messages | Cursor [R6], VS Code [C4], OpenCode `/undo` [N1], Cline [L1]; Zed removed its checkpoints in 1.27 [Z6] | "Rewind to here" on every user message, with a file preview: section 6.10 |
| A command palette on Mod+K | Codex [O3], Cursor [R3]; Mod+Shift+P in VS Code and Zed | Mod+K, with Mod+Shift+P as a second binding: section 6.6 |
| An OS notification when a background session finishes or needs the user | Claude Code [A1], Codex [O10], Zed [Z1], Warp [P7], Devin Desktop [W4] | Same, never for the session in front: section 6.7 |
| Local model catalog with a "fits this computer" label per model or file, and download progress | Jan ("Fits" / "May be slow" / "Won't fit") [J1], LM Studio offload labels (unverified, third-party guide) [M7] | A verdict per file and a memory bar by part: section 6.5 |
| An embedded terminal as a pane or tab | Claude Code [A1], Codex [O12], Zed Terminal Threads [Z1], OpenCode [N3], Warp (terminal first) [P1] | Different on purpose: LOW's terminal view is its own terminal interface for the same session, not a shell |

What LOW leaves out, because it is heavy or out of scope for a low-end machine: a built-in
browser, cloud sessions and hand-off, worktree per session (planned later), commit and
pull-request actions (later), voice input, pets.

What nobody else shows, and LOW puts in front: the memory a local model takes, split into
weights, KV cache and compute buffers against this machine's budget; the reading time of
the context; and the queue when several sessions share one local model.

## 3. Design tokens

### 3.1 The token file

`docs/design/tokens.toml` is the one source of visual constants. Nothing in either app may
hard-code a colour, a font size, a radius, a duration or a layout width that the file
defines.

| Table in the file | Holds |
|---|---|
| `[themes.<name>.colors]` | The 20 base colour roles of each built-in theme. These are the fields of `low_view::Theme` and the keys of custom theme files (`docs/themes.md`). |
| `[themes.<name>.derived]` | The opaque extended roles of each built-in theme. They are test vectors: they must equal what the derivation produces from the base roles. |
| `[derive.dark]`, `[derive.light]`, `[derive.high_contrast]`, `[derive.on]` | The derivation: how extended roles and translucent layers come from base roles (3.3). |
| `[syntax]`, `[status]` | Which base role colours each syntax class and each session status. |
| `[font.*]`, `[type]`, `[text_scale]` | Families per platform, the type scale, the text-size steps. |
| `[space]`, `[radius]`, `[stroke]`, `[size.comfortable]`, `[size.compact]`, `[size.fixed]`, `[layout]` | Lengths. |
| `[elevation.*]`, `[motion]`, `[motion.easing]` | Shadows, durations and rates. |
| `[limits]`, `[low_memory]` | How much of long content is shown (7.7), and what low-memory mode changes (10.3). |
| `[icons.<name>]`, `[glyphs.<name>]` | Path data of the icon set (16 x 16) and of the status and to-do glyphs (12 x 12). |

How each side reads it:

- **Rust.** `crates/low-view/src/tokens.rs` embeds the file with
  `include_str!("../../../docs/design/tokens.toml")`, parses it once into a
  `pub struct Tokens` behind a `OnceLock`, and offers `Tokens::get()` and
  `Palette::resolve(&Theme) -> Palette` (base roles, derived roles and layers of any theme,
  built-in or custom). The egui app uses these directly. The bridge sends the resolved
  `Palette` to the macOS app in `Hello.theme` and again whenever the theme changes, so the
  derivation exists once.
- **Swift.** `apps/macos/Sources/LowUI/Design/Tokens.generated.swift` is written by
  `cargo run -p low-view --example design_tokens -- swift`. It holds the non-colour tokens
  as static constants, the icon and glyph paths, and the built-in palettes (for previews,
  `--demo` and tests). A Rust test fails when the checked-in file differs from the
  generator's output.
- **Mockups.** `mockups/tokens.css` is written by the same example with `-- css`.

The file has `version = 1`. Adding a key is not a version change; removing or renaming one
is.

### 3.2 Colour: base roles

The 20 roles that exist today keep their names and meaning. A custom theme that sets only
these keeps working and colours the whole app.

| Role | Used in the app for |
|---|---|
| `background` | The chat area, the inspector, pages, the terminal grid. |
| `surface` | Raised blocks inside those: the composer, cards, code blocks, tool cards, text fields, the diff body. |
| `border` | Outlines of controls and cards; tracks of progress bars and meters. |
| `text` | Body text, labels, icons of active controls. |
| `text_muted` | Secondary text, placeholder text, icons at rest. |
| `accent` | The light: the focus ring, links, the selected tab's underline, toggles that are on, running and unread glyphs, the composer's glow. Not a button fill (the primary button is `primary`, 3.3). |
| `selection` | Selected text, and the selection in the terminal grid. |
| `user` | The tint of the user's message bubble (through `user_bubble`); the function syntax class. |
| `assistant` | The assistant's prose. |
| `thinking` | Reasoning text and its row label; comments in code. |
| `tool` | The verb of a tool row (`read`, `edit`, `bash`), a neutral; the type syntax class. |
| `success`, `warning`, `error` | Results and notices: glyphs, short status words, and (through the `*_soft` layers) the fill of banners and chips. |
| `code` | Inline code and the plain text of code blocks and diffs. |
| `diff_add`, `diff_del` | The `+` and `−` markers and the line-count numbers; through layers, the fill of added and removed lines. |
| `meter_ok`, `meter_warn`, `meter_crit` | The fill of the context meter below the warning mark, between the marks, and at or above the compaction mark. |

Values of the built-in themes:

| Role | `low-dark` | `low-light` | `high-contrast` | `mono` |
|---|---|---|---|---|
| `background` | `#121218` | `#ffffff` | `#000000` | `#000000` |
| `surface` | `#1a1a24` | `#f4f4f7` | `#101010` | `#111111` |
| `border` | `#30303f` | `#d9d9e2` | `#ffffff` | `#808080` |
| `text` | `#e4e4ec` | `#15151f` | `#ffffff` | `#ffffff` |
| `text_muted` | `#9c9cb0` | `#5c5c70` | `#d2d2d2` | `#a0a0a0` |
| `accent` | `#8f9dff` | `#3340c2` | `#00e5ff` | `#ffffff` |
| `user` | `#a9b4ff` | `#3340c2` | `#ffff00` | `#ffffff` |
| `assistant` | `#e4e4ec` | `#15151f` | `#ffffff` | `#ffffff` |
| `thinking` | `#8d8da1` | `#6a6a7e` | `#bdbdbd` | `#a0a0a0` |
| `tool` | `#a8a8bc` | `#55556a` | `#ffb000` | `#ffffff` |
| `success` | `#7cc39a` | `#1f7a4a` | `#00ff6a` | `#ffffff` |
| `warning` | `#d6b06c` | `#8a5a0a` | `#ffd000` | `#ffffff` |
| `error` | `#e58f95` | `#b83a44` | `#ff9090` | `#ffffff` |
| `selection` | `#2a2d4a` | `#dfe3ff` | `#303060` | `#404040` |
| `code` | `#c3c6d8` | `#33384d` | `#e0e0ff` | `#ffffff` |
| `diff_add` | `#7cc39a` | `#1f7a4a` | `#00ff6a` | `#ffffff` |
| `diff_del` | `#e58f95` | `#b83a44` | `#ff9090` | `#a0a0a0` |
| `meter_ok` | `#8f9dff` | `#3340c2` | `#00e5ff` | `#ffffff` |
| `meter_warn` | `#d6b06c` | `#8a5a0a` | `#ffd000` | `#ffffff` |
| `meter_crit` | `#e58f95` | `#b83a44` | `#ff9090` | `#ffffff` |

**Ink, paper and one light.** `low-dark` and `low-light` come from the brand's ink
`#15151f` (`docs/design/brand/mark.toml`). The dark theme lifts the ink into four steps
(`sidebar`, `background`, `surface`, `overlay`); the light theme is paper with the ink as its
text. `accent` is the ink's own hue, lit: the one colour of what is alive (focus, links, a
running session). Status colours are lower in chroma and drawn small (rules of use, below).
`tool` is a neutral: a tool's verb is not a warning. Every text role reaches 4.5 : 1 on
every surface it may sit on (3.4). `high-contrast` and `mono` are unchanged.

`mono` is the theme for `NO_COLOR`. In the app it is a true black-and-white theme with
these values; `terminal_default` only matters to the terminal program.

### 3.3 Colour: derived roles

The app needs more surfaces and states than 20 colours. It derives them, so a custom theme
never has to name them.

**Profiles.** A theme uses the `high_contrast` profile when its `high_contrast` flag is
set, else `dark` or `light` by its `dark` flag. `Theme` gains
`#[serde(default)] pub high_contrast: bool`; the built-in `high-contrast` theme sets it,
and a custom theme inherits it from its `base` or sets `high_contrast = true|false` next
to `dark` in its file.

**Opaque roles** come from `[derive.<profile>.mix]`. An entry `role = [a, b, t]` means
`mix(a, b, t)`, where `a` and `b` are base roles or `#rrggbb` literals and, for each of the
three sRGB channels in 0..255, computed in `f64`:

```
channel = floor(a + (b - a) * t + 0.5)
```

| Role | dark | light | high_contrast |
|---|---|---|---|
| `sidebar` | mix(`background`, `#000000`, 0.22) | mix(`background`, `#000000`, 0.035) | mix(`background`, `#000000`, 0) |
| `overlay` | mix(`surface`, `text`, 0.06) | mix(`background`, `#ffffff`, 0.7) | mix(`surface`, `text`, 0.06) |
| `user_bubble` | mix(`surface`, `user`, 0.12) | mix(`surface`, `user`, 0.1) | mix(`surface`, `user`, 0.12) |
| `border_subtle` | mix(`border`, `background`, 0.5) | mix(`border`, `background`, 0.5) | mix(`border`, `background`, 0) |
| `border_strong` | mix(`border`, `text`, 0.32) | mix(`border`, `text`, 0.43) | mix(`border`, `text`, 0) |
| `text_strong` | mix(`text`, `#ffffff`, 0.6) | mix(`text`, `#000000`, 0.6) | mix(`text`, `#ffffff`, 0.6) |
| `text_disabled` | mix(`text_muted`, `background`, 0.45) | mix(`text_muted`, `background`, 0.45) | mix(`text_muted`, `background`, 0.3) |
| `accent_hover` | mix(`accent`, `#ffffff`, 0.14) | mix(`accent`, `#000000`, 0.14) | mix(`accent`, `#ffffff`, 0.14) |
| `accent_pressed` | mix(`accent`, `#000000`, 0.14) | mix(`accent`, `#000000`, 0.26) | mix(`accent`, `#000000`, 0.14) |
| `quiet` | mix(`text_muted`, `background`, 0.17) | mix(`text_muted`, `background`, 0.1) | mix(`text_muted`, `background`, 0) |
| `error_quiet` | mix(`error`, `text_muted`, 0.5) | mix(`error`, `text_muted`, 0.5) | mix(`error`, `text_muted`, 0) |
| `warning_quiet` | mix(`warning`, `text_muted`, 0.5) | mix(`warning`, `text_muted`, 0.5) | mix(`warning`, `text_muted`, 0) |
| `success_quiet` | mix(`success`, `text_muted`, 0.5) | mix(`success`, `text_muted`, 0.5) | mix(`success`, `text_muted`, 0) |
| `diff_add_quiet` | mix(`diff_add`, `text_muted`, 0.45) | mix(`diff_add`, `text_muted`, 0.45) | mix(`diff_add`, `text_muted`, 0) |
| `diff_del_quiet` | mix(`diff_del`, `text_muted`, 0.45) | mix(`diff_del`, `text_muted`, 0.45) | mix(`diff_del`, `text_muted`, 0) |
| `primary` | mix(`text`, `#ffffff`, 0.6) | mix(`text`, `#000000`, 0.6) | mix(`text`, `#ffffff`, 0.6) |
| `on_primary` | mix(`background`, `#000000`, 0) | mix(`background`, `#000000`, 0) | mix(`background`, `#000000`, 0) |
| `raised` | mix(`surface`, `text`, 0.03) | mix(`background`, `#ffffff`, 0.5) | mix(`surface`, `text`, 0) |

`on_accent` and `on_error` (text and icons on a fill of `accent` or `error`) come from
`[derive.on]`: take `d = mix(source, #000000, 0.86)`; the result is `d` when
`contrast(source, d) >= contrast(source, #ffffff)`, else `#ffffff`. `contrast` is the
WCAG 2 contrast ratio from relative luminance.

Resulting values of the built-in themes (the `derived` tables of the token file):

| Role | `low-dark` | `low-light` | `high-contrast` | `mono` |
|---|---|---|---|---|
| `sidebar` | `#0e0e13` | `#f6f6f6` | `#000000` | `#000000` |
| `overlay` | `#262630` | `#ffffff` | `#1e1e1e` | `#1f1f1f` |
| `user_bubble` | `#2b2c3e` | `#e1e2f2` | `#2d2d0e` | `#2e2e2e` |
| `border_subtle` | `#21212c` | `#ececf1` | `#ffffff` | `#404040` |
| `border_strong` | `#6a6a76` | `#85858e` | `#ffffff` | `#a9a9a9` |
| `text_strong` | `#f4f4f7` | `#08080c` | `#ffffff` | `#ffffff` |
| `text_disabled` | `#5e5e6c` | `#a5a5b0` | `#939393` | `#585858` |
| `accent_hover` | `#9fabff` | `#2c37a7` | `#24e9ff` | `#ffffff` |
| `accent_pressed` | `#7b87db` | `#262f90` | `#00c5db` | `#dbdbdb` |
| `on_accent` | `#141624` | `#ffffff` | `#002024` | `#242424` |
| `on_error` | `#201415` | `#ffffff` | `#241414` | `#242424` |
| `quiet` | `#858596` | `#6c6c7e` | `#d2d2d2` | `#858585` |
| `error_quiet` | `#c196a3` | `#8a4b5a` | `#ff9090` | `#d0d0d0` |
| `warning_quiet` | `#b9a68e` | `#735b3d` | `#ffd000` | `#d0d0d0` |
| `success_quiet` | `#8cb0a5` | `#3e6b5d` | `#00ff6a` | `#d0d0d0` |
| `diff_add_quiet` | `#8ab1a4` | `#3a6d5b` | `#00ff6a` | `#d4d4d4` |
| `diff_del_quiet` | `#c495a1` | `#8f4958` | `#ff9090` | `#a0a0a0` |
| `primary` | `#f4f4f7` | `#08080c` | `#ffffff` | `#ffffff` |
| `on_primary` | `#121218` | `#ffffff` | `#000000` | `#000000` |
| `raised` | `#20202a` | `#ffffff` | `#101010` | `#181818` |

| Derived role | Used for |
|---|---|
| `sidebar` | The sidebar, the settings navigation, the platform title strip in the egui app. |
| `overlay` | Floating surfaces: menus, popovers, the completion popup, tooltips, toasts, dialogs, the command palette; the selected segment of a segmented control. |
| `user_bubble` | The user's message bubble. Only `text` may be drawn on it. |
| `border_subtle` | Lines between panes and inside cards (row separators). |
| `border_strong` | Outlines that must be seen to find the control: unchecked checkboxes and radios, the off state of a toggle, a hovered field or button, the approval card, scroll thumbs. At least 3 : 1 on `background` and `surface`. |
| `text_strong` | Headings, titles, bold text, the selected tab and segment. Used together with weight 600 where the font has it. |
| `text_disabled` | Disabled labels and icons, line numbers in diffs, separators in breadcrumbs. Not for text the user must read. |
| `accent_hover`, `accent_pressed` | A primary button when hovered and pressed. |
| `on_accent`, `on_error` | Text and icons on `accent` and `error` fills. |
| `quiet` | Trace and reasoning text: what the agent did, receding beside the prose (5.19, 5.20). At least 4.5 : 1 on `background` and `surface`. |
| `error_quiet`, `warning_quiet`, `success_quiet` | The glyphs of failures the agent handled and of other quiet marks: half the way from the status colour to `text_muted`. |
| `diff_add_quiet`, `diff_del_quiet` | Line counts at rest (`+18 −4`); full colour on hover and in the selected row. |
| `primary`, `on_primary` | The primary button: paper on ink in dark themes, ink on paper in light ones. |
| `raised` | The fill of raised surfaces (3.7): the composer, cards, the step being opened. Dark themes lift `surface` a step toward `text`; light ones take paper. |

**Layers** are a base colour at an opacity, drawn over whatever is below. They come from
`[derive.<profile>.layer]` as `role = [colour, alpha]`:

| Layer | colour | dark | light | high_contrast |
|---|---|---|---|---|
| `hover` | `text` | 0.06 | 0.05 | 0.12 |
| `pressed` | `text` | 0.10 | 0.09 | 0.20 |
| `selected` | `text` | 0.09 | 0.07 | 0.16 |
| `accent_soft` | `accent` | 0.16 | 0.12 | 0.24 |
| `success_soft` | `success` | 0.16 | 0.12 | 0.24 |
| `warning_soft` | `warning` | 0.10 | 0.07 | 0.24 |
| `error_soft` | `error` | 0.10 | 0.07 | 0.24 |
| `diff_add_bg` | `diff_add` | 0.10 | 0.08 | 0.24 |
| `diff_del_bg` | `diff_del` | 0.10 | 0.08 | 0.24 |
| `scrim` | `#000000` | 0.50 | 0.30 | 0.60 |
| `shadow` | `#000000` | 0.45 | 0.18 | 0.00 |
| `highlight` | `#ffffff` | 0.05 | 0.60 | 0.00 |
| `glow` | `accent` | 0.24 | 0.24 | 0.40 |

| Layer | Used for |
|---|---|
| `hover` | A hovered row, ghost button, icon button, picker or chip. |
| `pressed` | The same while the pointer is down. |
| `selected` | The selected row of a list (session, file, palette result, completion item), a toggled icon button. In the high-contrast profile a selected row also gets a 1 pt `border` outline inside its edge. |
| `accent_soft`, `success_soft`, `warning_soft`, `error_soft` | The fill of chips, badges, banners and the selected radio card. Text on them is `text`; the role colour is for the glyph only. |
| `diff_add_bg`, `diff_del_bg` | The fill of added and removed lines. |
| `scrim` | Behind the command palette and dialogs. |
| `shadow` | The colour of the shadows (3.7). |
| `highlight` | The 1 pt top edge of raised, overlay and modal surfaces (3.7). |
| `glow` | The composer's focus ring and the lit dot of the working indicator. |

Layers cost one alpha blend of a flat rectangle. Besides them, only macOS's system
materials are translucent, where the OS composites them (3.7).

**Custom themes.** A theme file may override any opaque derived role in an optional
`[app]` table, with the same `#rrggbb` syntax as `[colors]`:

```toml
base = "low-dark"
[colors]
accent = "#e0af68"
[app]
sidebar = "#14151c"
```

Unknown keys in `[app]` are an error naming the key, as for `[colors]`. Layers cannot be
overridden. `docs/themes.md` gains this table and the `high_contrast` flag (W0).

**Syntax colours.** Highlighted code uses seven classes, each mapped to a base role in
`[syntax]`: keyword `accent`, string `success`, number `warning`, type `tool`, function
`user`, comment `thinking` (italic), punctuation `text_muted`; everything else `code`.

**Chart colours.** `[chart] series` lists the roles of a chart's series in order (`accent`,
`success`, `warning`, `error`, `code`); `other` (`border_strong`) gathers the rest. They are
roles, so custom themes colour charts too.

**Rules of use.**

1. Body text is `text` or `assistant`; never a status colour.
2. `text_muted` and the status colours may be drawn on `background`, `surface`, `sidebar`,
   `overlay`, and on rows carrying the `hover` or `selected` layer. `thinking` may be drawn
   on `background` and `surface` only.
3. A status colour never appears without its glyph or its word.
4. `accent` is not used for decoration. If something is accent-coloured it is focused,
   selected, a link, or running.
5. At most one primary (`primary`-filled) button is visible in a region.
6. **Colour means state, and state is quiet.** Hue only on small marks: a glyph up to
   14 pt, a 2 pt rail, counts. Never a fill behind text larger than a chip, except a banner.
   Work the agent handled is log, not alarm: its glyphs take the `*_quiet` roles.

### 3.4 Contrast

Ratios are WCAG 2 contrast ratios, computed from the values above (layers composited on
the surface named). Targets: 4.5 : 1 for text, 3 : 1 for glyphs, the focus ring and the
outlines listed under `border_strong`; 7 : 1 for all text in `high-contrast`.

**`low-dark`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #e4e4ec | 14.8 | 13.6 | 15.2 | 11.8 |
| `text_strong` #f4f4f7 | 17.0 | 15.7 | 17.5 | 13.6 |
| `text_muted` #9c9cb0 | 6.9 | 6.4 | 7.1 | 5.6 |
| `accent` #8f9dff | 7.5 | 6.9 | 7.7 | 6.0 |
| `user` #a9b4ff | 9.5 | 8.8 | 9.8 | 7.6 |
| `thinking` #8d8da1 | 5.7 | 5.3 | 5.9 | 4.6 |
| `tool` #a8a8bc | 8.0 | 7.4 | 8.2 | 6.4 |
| `success` #7cc39a | 9.0 | 8.3 | 9.3 | 7.2 |
| `warning` #d6b06c | 9.1 | 8.5 | 9.4 | 7.3 |
| `error` #e58f95 | 7.7 | 7.1 | 8.0 | 6.2 |
| `code` #c3c6d8 | 11.0 | 10.2 | 11.4 | 8.8 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 10.8 |
| `text` on selected sidebar row | 12.7 |
| `text_muted` on selected sidebar row | 5.9 |
| `text_muted` on hovered `overlay` row | 4.8 |
| `on_accent` on `accent` | 7.2 |
| `on_accent` on `accent_hover` | 8.3 |
| `on_accent` on `accent_pressed` | 5.4 |
| `on_error` on `error` | 7.4 |
| `on_primary` on `primary` | 17.0 |
| `code` on added line (`surface`) | 8.5 |
| `code` on removed line (`surface`) | 8.6 |
| `text` on `warning_soft` (`surface`) | 11.3 |
| `text` on `error_soft` (`background`) | 12.7 |
| `text` on `accent_soft` (`surface`) | 10.3 |
| `text` on `selection` | 10.6 |
| `text` on `raised` | 12.8 |
| `text_muted` on `raised` | 6.0 |
| `quiet` on `background` | 5.1 |
| `quiet` on `surface` | 4.8 |
| `diff_add_quiet` on `background` | 7.9 |
| `diff_del_quiet` on `background` | 7.3 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 7.5 |
| `accent` on `surface` | 6.9 |
| `border_strong` on `background` | 3.5 |
| `border_strong` on `surface` | 3.2 |
| `border` on `background` | 1.4 |
| `warning` glyph on `sidebar` | 9.4 |
| `error` glyph on `sidebar` | 8.0 |
| `error_quiet` glyph on `background` | 7.2 |
| `diff_add` marker on added line | 6.9 |
| `diff_del` marker on removed line | 6.1 |
| `meter_ok` on `border` (track) | 5.2 |

**`low-light`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #15151f | 18.1 | 16.5 | 16.8 | 18.1 |
| `text_strong` #08080c | 20.0 | 18.2 | 18.5 | 20.0 |
| `text_muted` #5c5c70 | 6.5 | 5.9 | 6.0 | 6.5 |
| `accent` #3340c2 | 7.9 | 7.2 | 7.3 | 7.9 |
| `user` #3340c2 | 7.9 | 7.2 | 7.3 | 7.9 |
| `thinking` #6a6a7e | 5.3 | 4.8 | 4.9 | 5.3 |
| `tool` #55556a | 7.3 | 6.6 | 6.7 | 7.3 |
| `success` #1f7a4a | 5.3 | 4.9 | 4.9 | 5.3 |
| `warning` #8a5a0a | 5.9 | 5.4 | 5.5 | 5.9 |
| `error` #b83a44 | 5.6 | 5.1 | 5.2 | 5.6 |
| `code` #33384d | 11.6 | 10.5 | 10.7 | 11.6 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 14.1 |
| `text` on selected sidebar row | 14.5 |
| `text_muted` on selected sidebar row | 5.2 |
| `text_muted` on hovered `overlay` row | 5.9 |
| `on_accent` on `accent` | 7.9 |
| `on_accent` on `accent_hover` | 9.5 |
| `on_accent` on `accent_pressed` | 11.1 |
| `on_error` on `error` | 5.6 |
| `on_primary` on `primary` | 20.0 |
| `code` on added line (`surface`) | 9.5 |
| `code` on removed line (`surface`) | 9.4 |
| `text` on `warning_soft` (`surface`) | 15.0 |
| `text` on `error_soft` (`background`) | 16.3 |
| `text` on `accent_soft` (`surface`) | 13.6 |
| `text` on `selection` | 14.3 |
| `text` on `raised` | 18.1 |
| `text_muted` on `raised` | 6.5 |
| `quiet` on `background` | 5.1 |
| `quiet` on `surface` | 4.7 |
| `diff_add_quiet` on `background` | 6.0 |
| `diff_del_quiet` on `background` | 6.4 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 7.9 |
| `accent` on `surface` | 7.2 |
| `border_strong` on `background` | 3.7 |
| `border_strong` on `surface` | 3.3 |
| `border` on `background` | 1.4 |
| `warning` glyph on `sidebar` | 5.5 |
| `error` glyph on `sidebar` | 5.2 |
| `error_quiet` glyph on `background` | 6.5 |
| `diff_add` marker on added line | 4.4 |
| `diff_del` marker on removed line | 4.6 |
| `meter_ok` on `border` (track) | 5.6 |

**`high-contrast`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #ffffff | 21.0 | 19.0 | 21.0 | 16.7 |
| `text_strong` #ffffff | 21.0 | 19.0 | 21.0 | 16.7 |
| `text_muted` #d2d2d2 | 13.9 | 12.6 | 13.9 | 11.0 |
| `accent` #00e5ff | 13.7 | 12.4 | 13.7 | 10.8 |
| `user` #ffff00 | 19.6 | 17.7 | 19.6 | 15.5 |
| `thinking` #bdbdbd | 11.2 | 10.1 | 11.2 | 8.9 |
| `tool` #ffb000 | 11.5 | 10.4 | 11.5 | 9.1 |
| `success` #00ff6a | 15.5 | 14.1 | 15.5 | 12.3 |
| `warning` #ffd000 | 14.3 | 12.9 | 14.3 | 11.3 |
| `error` #ff9090 | 9.6 | 8.7 | 9.6 | 7.7 |
| `code` #e0e0ff | 16.3 | 14.7 | 16.3 | 12.9 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 14.1 |
| `text` on selected sidebar row | 14.5 |
| `text_muted` on selected sidebar row | 9.6 |
| `text_muted` on hovered `overlay` row | 7.6 |
| `on_accent` on `accent` | 11.1 |
| `on_accent` on `accent_hover` | 11.5 |
| `on_accent` on `accent_pressed` | 8.1 |
| `on_error` on `error` | 8.1 |
| `on_primary` on `primary` | 21.0 |
| `code` on added line (`surface`) | 8.2 |
| `code` on removed line (`surface`) | 9.4 |
| `text` on `warning_soft` (`surface`) | 10.6 |
| `text` on `error_soft` (`background`) | 14.4 |
| `text` on `accent_soft` (`surface`) | 11.0 |
| `text` on `selection` | 12.2 |
| `text` on `raised` | 19.0 |
| `text_muted` on `raised` | 12.6 |
| `quiet` on `background` | 13.9 |
| `quiet` on `surface` | 12.6 |
| `diff_add_quiet` on `background` | 15.5 |
| `diff_del_quiet` on `background` | 9.6 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 13.7 |
| `accent` on `surface` | 12.4 |
| `border_strong` on `background` | 21.0 |
| `border_strong` on `surface` | 19.0 |
| `border` on `background` | 21.0 |
| `warning` glyph on `sidebar` | 14.3 |
| `error` glyph on `sidebar` | 9.6 |
| `error_quiet` glyph on `background` | 9.6 |
| `diff_add` marker on added line | 7.8 |
| `diff_del` marker on removed line | 5.6 |
| `meter_ok` on `surface` (track) | 12.4 |

**`mono`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `text_strong` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `text_muted` #a0a0a0 | 8.0 | 7.2 | 8.0 | 6.3 |
| `accent` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `user` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `thinking` #a0a0a0 | 8.0 | 7.2 | 8.0 | 6.3 |
| `tool` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `success` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `warning` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `error` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |
| `code` #ffffff | 21.0 | 18.9 | 21.0 | 16.5 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 13.6 |
| `text` on selected sidebar row | 17.9 |
| `text_muted` on selected sidebar row | 6.9 |
| `text_muted` on hovered `overlay` row | 5.3 |
| `on_accent` on `accent` | 15.5 |
| `on_accent` on `accent_hover` | 15.5 |
| `on_accent` on `accent_pressed` | 11.2 |
| `on_error` on `error` | 15.5 |
| `on_primary` on `primary` | 21.0 |
| `code` on added line (`surface`) | 14.5 |
| `code` on removed line (`surface`) | 16.5 |
| `text` on `warning_soft` (`surface`) | 14.5 |
| `text` on `error_soft` (`background`) | 17.4 |
| `text` on `accent_soft` (`surface`) | 11.9 |
| `text` on `selection` | 10.4 |
| `text` on `raised` | 17.8 |
| `text_muted` on `raised` | 6.8 |
| `quiet` on `background` | 5.7 |
| `quiet` on `surface` | 5.1 |
| `diff_add_quiet` on `background` | 14.2 |
| `diff_del_quiet` on `background` | 8.0 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 21.0 |
| `accent` on `surface` | 18.9 |
| `border_strong` on `background` | 8.9 |
| `border_strong` on `surface` | 8.0 |
| `border` on `background` | 5.3 |
| `warning` glyph on `sidebar` | 21.0 |
| `error` glyph on `sidebar` | 21.0 |
| `error_quiet` glyph on `background` | 13.6 |
| `diff_add` marker on added line | 14.5 |
| `diff_del` marker on removed line | 6.3 |
| `meter_ok` on `border` (track) | 3.9 |

Known exceptions, accepted on purpose:

- `border` and `border_subtle` on `background` are below 3 : 1 in `low-dark` and
  `low-light` (1.4 and lower). Fields and buttons are still found by their `surface` fill
  and label, and every control that would otherwise be defined only by its outline uses
  `border_strong`. Users who need every edge visible use `high-contrast`, where all three
  border roles are `#ffffff`.
- `text_disabled` is below 4.5 : 1 by design, and is used only where WCAG exempts
  (disabled controls) or where the text is redundant (line numbers).
- In `mono`, colour carries nothing. Added and removed lines differ by their `+` and `−`
  markers and their fill; states differ by glyph and word.

A token test recomputes every ratio in these tables from `tokens.toml` and fails below the
targets (W0).

### 3.5 Typography

**Families.**

| Platform | Interface font | Monospace font |
|---|---|---|
| macOS (SwiftUI) | The system font: `Font.system(size:weight:)` (SF Pro). | `Font.system(size:weight:design: .monospaced)` (SF Mono). |
| egui | `LowUI`: a Latin subset of the Inter variable font (weights 400 to 600), bundled as `crates/low-app/assets/fonts/LowUI.ttf`, at most 260 KB, with its OFL licence text beside it. Until that file exists, and if it is rejected (section 13, question 3), egui's bundled Ubuntu-Light. | Hack, which egui already bundles. |
| Mockups | The viewer's system fonts (`[font.mockup]`). | The viewer's system monospace. |

Other scripts and emoji come from system fonts on demand, as today (`system_fonts` in
eframe; the system font cascade on macOS). Nothing else is bundled.

Weights 500 and 600 are set through the font's weight axis: `Font.Weight.medium` and
`.semibold` in SwiftUI; `TextFormat::coords` with `wght` in egui. When the egui interface
font has no weight axis (the Ubuntu-Light fallback, and Hack always), weight is not drawn,
and emphasis rests on colour alone: text specified as weight 600 is drawn in `text_strong`,
which this specification already requires for every such text. No layout may depend on a
bold face being wider.

**Scale.** One scale on both platforms (`[type]`):

| Token | Size / line | Weight | Used for |
|---|---|---|---|
| `title` | 20 / 28 | 600 | Page and onboarding titles. |
| `heading` | 16 / 24 | 600 | Dialog titles, settings group titles, markdown `#`. |
| `subheading` | 14 / 20 | 600 | Card titles, the approval question, markdown `##`. |
| `body` | 14 / 22 [20] | 400 | The transcript, the composer. |
| `body_strong` | 14 / 22 [20] | 600 | Bold in the transcript, markdown `###` and deeper. |
| `ui` | 13 / 18 | 400 | Rows, labels, menus, most of the chrome. |
| `ui_medium` | 13 / 18 | 500 | Buttons, tabs, selected titles. |
| `ui_strong` | 13 / 18 | 600 | Session titles that are unread, header title, emphasised labels. |
| `small` | 12 / 16 | 400 | Second lines, status lines, tool row details, help text. |
| `small_strong` | 12 / 16 | 600 | Project names, small emphasised labels. |
| `micro` | 11 / 14 | 500 | Badges, keycaps, relative times, group heads in menus. |
| `code` | 13 / 20 | 400, mono | Code blocks, inline code, commands in approval cards. |
| `code_small` | 12 / 18 | 400, mono | Tool output, diffs, paths, tool verbs and arguments. |
| `term` | 13 / font row height | 400, mono | The terminal grid. |

Numbers that change in place (tokens, percentages, sizes, times) use tabular figures:
`.monospacedDigit()` in SwiftUI; in egui the `tnum` feature of the bundled font, or the
monospace family where the font has none.

Letter case: sentence case everywhere. No all-caps labels, no letter-spacing changes.

**Text size.** The setting "Text size" offers the steps of `[text_scale]`: 85 %, 92 %,
100 %, 110 %, 125 %, 150 %. Mod+= and Mod+− step through them and Mod+0 returns to 100 %.
In egui the step is the zoom factor (`Context::set_zoom_factor`), so everything scales. In
SwiftUI the step multiplies font sizes, line heights, control heights, row heights and
icon sizes; pane widths and paddings stay. Every layout rule below must hold at 150 %:
controls grow with their text, and rows wrap or truncate with an ellipsis, never overlap.

### 3.6 Space, shape and size

**Spacing** is a 4-point grid with two half steps: `sp2`, `sp4`, `sp6`, `sp8`, `sp12`,
`sp16`, `sp20`, `sp24`, `sp32`, `sp40`, `sp48`, `sp64` (`[space]`). No other gap or padding
value is allowed, except where a component's anatomy in section 5 states one.

**Radii** (`[radius]`):

| Token | Value | Used for |
|---|---|---|
| `r.xs` | 4 | Inline code, keycaps, chips, checkboxes, the selected segment, diff word marks. |
| `r.sm` | 6 | Buttons, icon buttons, pickers, fields, rows in lists and menus, tooltips. |
| `r.md` | 8 | Cards, code blocks, tool cards, banners inside content, radio cards. |
| `r.lg` | 10 | Menus, popovers, the completion popup, toasts, the approval card. |
| `r.xl` | 12 | The composer, the user bubble, dialogs, the command palette. |
| `r.pill` | 999 | Badges, the "Jump to latest" pill, toggles, progress tracks. |

The window itself keeps the platform's own corners.

**Strokes** (`[stroke]`): lines and outlines are 1 pt (`hairline`), drawn inside the
element's bounds. The focus ring is 2 pt of `accent`, outside the element, 1 pt away from
its edge, with the element's radius plus 3. Icons are stroked 1.5 pt. The text caret is
2 pt of `accent`.

**Control sizes** (`[size.comfortable]`, `[size.compact]`, `[size.fixed]`):

| Token | Comfortable | Compact | What |
|---|---|---|---|
| `control` | 28 | 24 | Height of buttons, pickers, segmented controls, small fields; side of icon buttons. |
| `control_lg` | 32 | 28 | Height of large buttons (dialogs, onboarding). |
| `input` | 32 | 28 | Height of text fields. |
| `row` | 28 | 24 | Height of one-line rows: menu items, navigation rows, completion items, to-do rows. |
| `session_row` | 48 | 28 | A session in the sidebar: two lines, or one in compact. |
| `project_row` | 28 | 24 | A project heading in the sidebar. |
| `header` | 44 | 36 | The header band (egui; the macOS toolbar is 52). |
| `tab_bar` | 36 | 30 | A tab bar inside a page. |
| `status_line` | 28 | 24 | The chat status line. |
| `tool_row` | 28 | 24 | A collapsed tool row or reasoning row. |
| `palette_row` | 36 | 30 | A result in the command palette. |
| `body_line` | 22 | 20 | Line height of `body` text. |
| `block_gap` | 12 | 8 | Between blocks of the transcript. |
| `turn_gap` | 24 | 16 | Before a user message. |
| `composer_pad` | 12 | 8 | Top and side padding inside the composer. |
| `card_pad` | 12 | 8 | Padding of cards. |

Fixed in both densities: icons 16 (`icon`), small icons 14, large 20; status glyphs 12;
chips 20 high; badges 16 high; the smallest pointer target 24 x 24 (`hit_min`); scrollbars
8 wide; progress bars 4 high; the meter bar 56 x 6.

**Density.** "Comfortable" is the default. "Compact" swaps the size table, nothing else:
colours, radii, type sizes (except the `body` line height) and pane widths are the same.
The setting is in Settings › Appearance and in the palette ("Toggle compact density").

### 3.7 Elevation

Everything in the layout is flat: panes and cards are separated by fills and 1 pt lines.
Only floating surfaces cast a shadow, and there are two (`[elevation]`):

| Level | Surfaces | Shadow | Also |
|---|---|---|---|
| `overlay` | Menus, popovers, the completion popup, tooltips, toasts, the "Jump to latest" pill | offset 0 / 4, blur 12, spread 0, colour `shadow` | 1 pt `border` outline |
| `modal` | The command palette, dialogs | offset 0 / 8, blur 24, spread 0, colour `shadow` | 1 pt `border` outline, over `scrim` |

In egui: `epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color }`. In SwiftUI:
`.shadow(color:, radius: 6, x: 0, y: 4)` (radius is half the blur) on the surface's
background shape only, never on a container of text. In the high-contrast profile and in
low-memory mode there is no shadow; the outline becomes `border_strong`.

### 3.8 Motion

| Token | Value | Used for |
|---|---|---|
| `fast_ms` | 90 | Colour changes on hover and press; the selected segment sliding. |
| `base_ms` | 140 | A floating surface appearing (opacity 0 to 1, and 4 pt of travel towards its anchor); a disclosure opening. |
| `slow_ms` | 220 | The sidebar and inspector opening and closing; a toast entering. |
| `easing.enter` | cubic-bezier(0.215, 0.61, 0.355, 1) | Anything appearing or growing. egui: `emath::easing::cubic_out`. |
| `easing.exit` | cubic-bezier(0.55, 0.055, 0.675, 0.19) | Anything leaving. egui: `emath::easing::cubic_in`. Exits take `fast_ms`. |

Rules:

1. Only opacity, the position of floating surfaces, and the width of the two side panes
   are animated. The transcript never animates: blocks appear and change size at once.
2. Nothing loops except the spinner, and the spinner is stepped: one frame of the
   `spinner` glyph, rotated by 45 degrees 8 times a second (`spinner_fps`), or 4 times a
   second while a local model reads the prompt (`spinner_fps_reading`). Each step is one
   repaint; there is no interpolation.
3. One spinner at most is animated: the one in the chat status line of the visible
   session. Spinners elsewhere (a running tool row, a loading button, a download) show the
   glyph still. Session rows in the sidebar never animate.
4. Streamed text is drawn at most 30 times a second (`stream_fps`). There is no typing
   caret animation: while a reply streams, a still block (7 x 15, `accent` at 70 %) ends
   its last line.
5. The text caret does not blink in egui (`visuals.text_cursor.blink = false`). In the
   macOS composer the native caret blinks; AppKit redraws only the caret.
6. Elapsed-time labels change once a second and exist only while a turn runs.
7. **Reduced motion** (the system setting on macOS; Settings › Appearance › Reduce motion
   elsewhere; always on in low-memory mode): every duration above is 0 and the spinner
   does not rotate. The phase text and the elapsed time still change.

Other timings: tooltips open after 600 ms of rest and close at once; a toast stays 5 s
(errors stay until closed); "Copied" feedback stays 1.2 s; file completion waits 80 ms
after the last keystroke before asking.

### 3.9 Icons and glyphs

**One icon set, two renderings.** The set has 54 icons, each defined once in
`[icons.<name>]`.

- **macOS** shows the SF Symbol named in the icon's `sf` key (`Image(systemName:)`, weight
  `.regular`, scale `.medium`, at the icon size). The names were checked against the
  system's symbol list; all exist in macOS 13 and later. Two icons have no symbol (`sf` is
  empty): `logo` and `thought`. They are drawn from path data.
- **egui** draws every icon from its path data. No icon font and no image files are
  shipped: the set is original and weighs a few kilobytes of text.

**Path format.** Icons are on a 16 x 16 grid, glyphs on 12 x 12. `stroke` is drawn 1.5
wide in the current colour with no fill; `fill` is filled with the current colour. Path
data uses four commands with absolute coordinates: `M x y`, `L x y`,
`C x1 y1 x2 y2 x y`, `Z`. It is valid SVG path data, so the mockups use it unchanged.

- egui (`crates/low-app/src/ui/icons.rs`): parse each path once at start-up into
  sub-paths of points, flattening every cubic with
  `epaint::CubicBezierShape::flatten(Some(0.1))` in grid units; cache the result per icon.
  To draw at size `s` and position `p`, scale points by `s / 16`, and emit one
  `epaint::PathShape` per sub-path (`line` or `closed_line` with a
  `Stroke::new(1.5 * s / 16, colour)`, or `convex_polygon` for fills; every fill in the set
  is convex). Snap the icon's origin to the pixel grid.
- SwiftUI (`LowUI/Design/Icons.swift`): `LowIcon(name:)` returns the `Image` for the SF
  Symbol, or a `Shape` built from the same path data, stroked with
  `StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round)`.

Icons take the colour of the text they sit with: `text_muted` at rest in icon buttons,
`text` when hovered or active, a status colour only for status.

| Icon | Meaning in LOW | SF Symbol |
|---|---|---|
| `sidebar`, `inspector` | Show or hide the left and right pane | `sidebar.left`, `sidebar.right` |
| `plus`, `attach` | New; the composer's add menu | `plus`, `plus.circle` |
| `search`, `filter` | Search fields; list filters | `magnifyingglass`, `line.3.horizontal.decrease` |
| `settings` | Settings | `gearshape` |
| `chevron_right`, `chevron_down`, `chevron_left`, `chevron_up` | Disclosure, menus, back | `chevron.*` |
| `close`, `more` | Close, dismiss; more actions | `xmark`, `ellipsis` |
| `folder`, `file` | Project; file | `folder`, `doc` |
| `chat`, `terminal` | Rich view; terminal view | `bubble.left`, `terminal` |
| `chip`, `cloud`, `server`, `laptop` | Local model and memory; cloud provider; a server the user runs; this computer | `cpu`, `cloud`, `server.rack`, `laptopcomputer` |
| `offline` | No connection | `wifi.slash` |
| `download`, `play`, `stop`, `pause`, `refresh` | Model and download actions; stop a turn | `arrow.down.to.line`, `play.fill`, `stop.fill`, `pause.fill`, `arrow.clockwise` |
| `arrow_up`, `arrow_down`, `enter` | Send; jump to latest; the Return key | `arrow.up`, `arrow.down`, `return` |
| `check`, `alert`, `error`, `info`, `question` | Results and notices | `checkmark`, `exclamationmark.triangle`, `xmark.circle`, `info.circle`, `questionmark.circle` |
| `copy`, `undo`, `edit`, `trash`, `pin`, `archive`, `external` | Copy; revert and rewind; rename; remove; pin; archive; open outside the app | `doc.on.doc`, `arrow.uturn.backward`, `pencil`, `trash`, `pin`, `archivebox`, `arrow.up.right` |
| `diff`, `plan`, `context` | The Changes, Plan and Context tabs | `plus.forwardslash.minus`, `checklist`, `square.stack.3d.up` |
| `thought` | Reasoning | (path) |
| `key`, `shield`, `keyboard`, `contrast`, `eye`, `eye_off`, `clock` | Keys; permissions; keybindings; appearance; show or hide a secret; queued | `key`, `shield`, `keyboard`, `circle.lefthalf.filled`, `eye`, `eye.slash`, `clock` |
| `logo` | LOW's mark | (path) |

**The mark.** `logo` is three bars rising to the right; only the first, the lowest, is
filled. It stands next to the word LOW in the interface font at weight 600. It is a
placeholder until the project has an icon (section 13, question 5), and it is the only
brand element: there is no illustration, mascot or splash art anywhere in the app.

**Glyphs** (`[glyphs]`, 12 x 12): `ring_dot`, `half_ring`, `diamond_filled`,
`diamond_dot`, `cross`, `dot`, `clock`, `dash` for session status (5.9); `check`, `cross`
and `spinner` for tool results; `todo_pending`, `todo_progress` and `check` for to-dos.
They are always path-drawn on both platforms, so a state looks the same everywhere.

**Keys in text.** Shortcuts are shown in keycaps (5.8). On macOS the modifier symbols ⌘ ⇧
⌥ ⌃ and ↩ are used. Elsewhere keys are words: Ctrl, Shift, Alt, Enter, Esc, Tab, and
arrows are the `arrow_up` and `arrow_down` icons, because egui's bundled fonts lack some of
the symbols.

## 4. Structure and layout

### 4.1 Window anatomy

One main window. Its content has four regions; the names are used throughout.

```
+--------------------------------------------------------------------------------------+
| platform title bar and window controls (not drawn by LOW)                            |
+--------------+------------------------------------------------+----------------------+
| SIDEBAR      | HEADER  44                                     | INSPECTOR tabs  44   |
| 264          |  [=] project > session title   [Rich|Terminal] |  Changes Plan Context|
| (216..420)   |                          [+18 -4] [inspector] [...]            Model  |
|              +------------------------------------------------+----------------------+
|  New session | CHAT AREA                                      | INSPECTOR  360       |
|  Search      |                                                | (300..640)           |
|              |   transcript: one column, at most 760 wide,    |                      |
|  projects    |   centred, scrolls                             |   content of the     |
|   sessions   |                                                |   selected tab       |
|              |   plan strip            28   (when a plan)     |                      |
|              |   composer              80 .. 278              |                      |
|  local model |   chat status line      28                     |                      |
|  downloads   |                                          8     |                      |
|  Models      |                                                |                      |
|  Settings    |                                                |                      |
+--------------+------------------------------------------------+----------------------+
```

- **Sidebar**: sessions by project, and at its foot the local model, downloads, and the
  way to the model manager and settings. Fill `sidebar`.
- **Header**: what is open, the view switch, the way to the inspector. Fill `background`.
- **Chat area**: the conversation with one session. This, and only this, is what the
  terminal view replaces (6.2). Fill `background`.
- **Inspector**: what the session did and what it runs on, in four tabs. Fill
  `background`.

The header band and the inspector's tab bar have the same height and share one bottom
line, so a single hairline runs from the sidebar's edge to the window's edge. Panes are
separated by 1 pt lines of `border_subtle`; there are no gaps, cards or shadows between
panes.

On macOS the header is the window's unified toolbar (52 pt, with the window controls at
its left) and the inspector's tabs sit in a `tab_bar` (36 pt) below it; see section 9.

### 4.2 Routes

The main window shows one route at a time.

| Route | Takes | Reached by | Leaves by |
|---|---|---|---|
| `onboarding(step)` | The whole window. No sidebar. | First launch without a config; "Run setup again" in Settings › Advanced. | Finishing, or "Skip for now". |
| `workspace` | Sidebar + header + chat area + inspector. The chat area shows the selected session, or an empty state (6.12). | Default. Clicking a session. Esc from another route. | n/a |
| `models(view)` | Sidebar stays; the page replaces header, chat area and inspector. `view` is `installed`, `catalog`, `downloads` or `running`. | "Local models" in the sidebar foot; the model row above it (opens `running`); a download row (opens `downloads`); Mod+Shift+M; the palette. | Clicking a session; Esc. |
| `usage` | Sidebar stays; the page replaces header, chat area and inspector (6.13). | "Usage" in the sidebar foot; Mod+Shift+U; the palette; View › Usage (macOS); "Open in Usage" in the inspector; `/usage`. | Clicking a session; Esc. |
| `settings(section)` | egui: the whole window, with its own navigation. macOS: the native Settings window; the main window is unaffected. | "Settings" in the sidebar foot; Mod+,; the palette; links such as "Open Providers". | "Back to sessions"; Esc. |

Routes are plain state: `Route` in `low_view::app` and in the Swift `AppModel`. Changing
route never stops, detaches or reloads a session.

### 4.3 Overlays

Floating surfaces, from the top of the stack down:

1. **Tooltip**: one at a time.
2. **Menu, popover, completion popup**: anchored to a control; closes on Esc, on a click
   outside, or when its anchor scrolls away.
3. **Modal**: the command palette or one dialog, centred horizontally over the window,
   above `scrim`. Opening one closes the other. Esc, or a click on the scrim, closes it
   (a dialog with a destructive default ignores the scrim click).
4. **Toasts**: bottom right of the window, 16 from the edges, at most 3.
5. **Drawer** (egui, narrow windows only): a side pane shown over the chat area (4.5).
6. **"Jump to latest"**: inside the chat area, above the composer.

Esc always closes the topmost of 1 to 5 and nothing else: a tooltip, then a menu, then the
modal, then the newest toast (one per press), then the drawer. Only when none is open does
Esc reach the session (stop the turn). A drawer covers the window's full height below the
app banner, the header included.

Dialogs exist for exactly these: confirming a revert of one file or all files, rewinding
(6.10), removing a project, removing a model file, deleting or archiving a running
session, adding a model from Hugging Face, trusting a project folder, and the engine
failure report (6.11). Everything else happens in place.

### 4.4 Measurements

All from `[layout]` and the size tables.

| Region | Default | Min | Max | Notes |
|---|---|---|---|---|
| Window | 1280 x 800 | egui 480 x 360; macOS 640 x 400 | n/a | Size, position and pane widths are restored on start. |
| Sidebar | 264 | 216 | 420 | Resizable; Mod+B hides and shows it. |
| Inspector | 360 | 300 | 640 | Resizable; ⌥⌘B on macOS and Ctrl+Shift+B elsewhere hide and show it. Closed by default until the session changes a file or makes a plan, then it opens once on Changes or Plan; after the user closes it, it stays closed. |
| Chat area | fills | 400 | n/a | |
| Header | 44 [36] high | | | macOS: toolbar, 52. |
| Transcript column | min(760, chat width − 48) | | 760; 960 with "Wide transcript" on | Centred. Side padding 24; 16 when the chat area is narrower than 560. |
| Composer | 80 [66] high with one line | | text grows to 10 lines, and never above 40 % of the chat area's height; then it scrolls | Same width as the column. One line: 1 + 12 + 22 + 8 + 28 + 8 + 1. |
| Plan strip | 28 high | | | Only when the session has to-dos. Inset 12 from the composer's sides. |
| Chat status line | 28 [24] high | | | Same width as the column. 8 below it. |
| Settings navigation | 220 | | | Settings content column: 680 at most, padding 32. |
| Page column (model manager) | 880 at most | | | Centred, padding 24. |
| Onboarding column | 640 | | | Centred; top band 44, bottom band 56. |
| Command palette | 600 wide, at most 440 high | | | 96 below the top of the content area. |
| Dialog | 440 wide | | | Padding 20. |
| Popover | 320 wide | | 480 | |
| Menu | fits content | 180 | 320 | |
| Toast | 360 wide | | | |
| Tooltip | fits content | | 280 | |
| Completion popup | min(480, column width) | | | Up to 8 rows. |

**Resizing a pane.** The line between two panes has a grip 6 pt wide centred on it. Over
the grip the pointer becomes the horizontal-resize cursor and the line is drawn 2 pt in
`accent`. Dragging resizes within the limits; a double click restores the default width.
With the keyboard: focus the grip with F6 (7.2), then Left and Right move it by 16.

**Scrolling.** The sidebar's list, the transcript, the inspector's content, diff bodies
(both directions), code blocks (horizontally), menus longer than the window, and pages
scroll. Scrollbars are 8 pt wide, drawn over the content, with a `border_strong` thumb of
radius 4 that is visible while the pointer is over the region or it is scrolling (egui:
`ScrollStyle::floating()` with these sizes; macOS: system overlay scrollers).

### 4.5 Narrow windows

`W` is the width of the window's content.

| Class | Width | What changes |
|---|---|---|
| wide | W ≥ 1180 | Sidebar and inspector may both be docked. |
| medium | 760 ≤ W < 1180 | One side pane at a time. Opening one closes the other. When the window shrinks into this class with both open, the inspector closes; when it grows back to wide, the inspector returns. The user's own closing is never undone. |
| narrow | W < 760 | **egui:** a side pane opens as a drawer over the chat area: the sidebar from the left, min(264, W − 56) wide; the inspector from the right, min(360, W − 56) wide; `scrim` covers the rest; Esc or a click on the scrim closes it; choosing a session closes the sidebar drawer. **macOS:** panes stay docked, one at a time; the window's minimum width (640) fits the sidebar (216) and the chat area (400); opening the inspector grows the window to 700 if needed. |
| compact | W < 640 (egui) | Header: the project name and its chevron are hidden; the view switch shows icons only; the changes chip is hidden. Composer: the mode and model pickers show their icon only, and effort moves into the add menu. Status line: speeds are hidden and the meter shows its bar only (numbers in its tooltip). Column padding 16; the user bubble may use the full column. |

What gives way, in order, as the window narrows: the inspector, then the sidebar, then
labels in the header and the composer, then padding. The transcript column and the
composer are never narrower than 368 (400 − 32).

Short windows: the transcript keeps at least 120 of height. To make room, the plan strip
is hidden first, then the composer's maximum drops to 4 lines.

Inspector narrower than 340: its tabs show their icon only (`diff`, `plan`, `context`,
`chip`), each with a tooltip and the same accessible name.

### 4.6 What is remembered

Per window, restored on start: size and position; sidebar and inspector widths and whether
each is open; the selected inspector tab; the open route; the selected session; each
session's view (rich or terminal) and its unsent draft; which projects are collapsed in
the sidebar; which tool cards and reasoning rows the user opened in the sessions kept in
memory. The egui app writes these to `<state>/app.toml`, at most once a second; the macOS
app keeps them in `UserDefaults`. Theme, text size, density and the reasoning default are
preferences shared with the terminal program (`<state>/ui.toml` and `[ui]` in
`config.toml`), not window state.

## 5. Components

Sizes are comfortable [compact]. Colours are roles from section 3. Each component lists
its anatomy, its states and its keys. `mockups/low.css` carries the same values as CSS and
is the visual reference.

### 5.1 Rules for every component

**States.** A component has the states below unless its own section says otherwise.

| State | Meaning | Drawn as |
|---|---|---|
| default | At rest. | As specified. |
| hover | The pointer is over it. | The `hover` layer over its fill, or as specified. The pointer stays an arrow; only links get the hand. |
| pressed | The pointer is down on it, or Space is held. | The `pressed` layer. |
| focused | It has keyboard focus. | The focus ring (3.6). Buttons, rows and other non-text controls show the ring only when focus arrived by keyboard; text fields show it whenever focused. In scrolling lists the ring is drawn 1 pt inside the row, so it is never clipped. |
| disabled | It exists but cannot be used now. | `text_disabled` text and icon, no fill, `border_subtle` outline; no hover; skipped by Tab. If there is a reason, a tooltip states it ("Stop the turn first"). |
| loading | It started something that has not finished. | Its leading icon becomes the still `spinner` glyph, or the glyph is added before the label; the control keeps its width and is not clickable. |
| error | Its value is invalid or its action failed. | `error` outline and a line of help text below. |
| selected | It is the current choice in a group. | The `selected` layer, or as specified. |

An action that cannot apply is hidden (Auto mode when it is not allowed); an action that
applies but cannot run now is disabled with its reason.

**Targets.** Every pointer target is at least 24 x 24, and targets are at least 4 apart.

**Text that does not fit.** One-line labels end in an ellipsis. Paths are cut in the
middle so the file name stays (`src/…/lexer.rs`). A cut label has a tooltip with the full
text. Numbers are never cut.

**Activation.** Space and Enter activate the focused control. In a dialog Enter runs the
default button and Esc cancels.

**Names.** Every interactive element has an accessible name (section 8). An icon without a
label always has a name and a tooltip showing the name and its shortcut.

### 5.2 Button

Anatomy: optional icon 16, label, optional keycap; 6 between them; centred.

| Size | Height | Side padding | Text |
|---|---|---|---|
| small | 24 | 8 | `small` at weight 500 |
| medium (default) | 28 [24] | 12 | `ui_medium` |
| large | 32 [28] | 16 | `ui_medium` |

Radius `r.sm`. In a dialog's action row a button is at least 72 wide.

| Variant | Default | Hover | Pressed | Disabled |
|---|---|---|---|---|
| secondary (the default) | fill `surface`, 1 pt `border`, text `text` | outline `border_strong`, `hover` layer | `pressed` layer | no fill, outline `border_subtle`, text `text_disabled` |
| primary | fill `accent`, text `on_accent` at weight 600 | fill `accent_hover` | fill `accent_pressed` | fill `surface`, outline `border_subtle`, text `text_disabled` |
| ghost | no fill, no outline, text `text` | `hover` layer | `pressed` layer | text `text_disabled` |
| danger | ghost with text `error` | `error_soft` layer | `error_soft` and `pressed` layers | text `text_disabled` |
| danger, solid (dialogs only) | fill `error`, text `on_error` at weight 600 | `hover` layer | `pressed` layer | as primary |

Focused: the focus ring. Loading: the `spinner` glyph before the label, text
`text_muted`, not clickable. A button with a menu ends in `chevron_down` at 12.

Keys: Space or Enter activates.

### 5.3 Icon button

A square of `control` (28 [24]); small variant 24. Radius `r.sm`. Icon 16 (14 in the
small variant), `text_muted`.

| State | Drawn as |
|---|---|
| hover | `hover` layer, icon `text` |
| pressed, or toggled on | `selected` layer, icon `text` |
| focused | focus ring |
| disabled | icon `text_disabled` |

It always has a tooltip with its name and shortcut. A toggle icon button (sidebar,
inspector) reports its pressed state to assistive technology.

### 5.4 Segmented control

A row of two to four choices of which one is on. Used for the Rich | Terminal switch and
the model manager's views.

- Container: height `control`, padding 2, gap 2, radius `r.sm`, fill `surface`, 1 pt
  `border_subtle`.
- Segment: height `control` − 6, side padding 8, radius `r.xs`, optional icon 14, label in
  `small` at weight 500, `text_muted`. A count after the label is `micro`, `text_muted`.
- Selected segment: fill `overlay`, 1 pt `border` outline, text `text_strong`.
- Hover on an unselected segment: text `text`. Disabled segment: `text_disabled`.
- The focus ring goes around the whole control.

Keys: it is one Tab stop. Left and Right move the selection and apply it at once; Home and
End go to the ends. Assistive technology sees a radio group.

### 5.5 Picker and menu

**Picker, inline** (composer): height `control`, padding 0 6 0 8, radius `r.sm`, no
outline; optional icon 14 in `text_muted`, label in `small` at weight 500 and `text`, then
`chevron_down` at 12 in `text_muted`; 4 between parts; at most 220 wide, label cut with an
ellipsis. Hover or open: `hover` layer.

**Picker, outlined** (forms): fill `surface`, 1 pt `border`, height `control` or `input`,
padding 0 8 0 10, label in `ui`; width set by the form (220 by default). Hover: outline
`border_strong`.

**Menu.** Opens below the picker's left edge, 4 away; above when there is no room, and
always above for pickers in the composer. Width: the anchor's width or more, 180 to 320.
Padding 4, radius `r.lg`, fill `overlay`, 1 pt `border`, `overlay` shadow.

| Part | Spec |
|---|---|
| Item | Height `row`, side padding 8, radius `r.sm`, 8 between parts: a 12 `check` glyph column in `accent` (shown on the current value, empty otherwise) or an icon 16; label `ui`; at the right a keycap, or a value in `small` `text_muted`. |
| Item with description | Height 44: label, and below it a line in `small` `text_muted`. |
| Group head | Height 24, side padding 8, `micro`, `text_muted`. |
| Separator | 1 pt `border_subtle`, 4 above and below. |
| Filter field | A small search field at the top, when the menu has more than 12 items. |
| Highlight (pointer or arrow keys) | `hover` layer. |
| Disabled item | `text_disabled`, with a reason at the right when there is one. |
| Destructive item | Label `error`; last in the menu, after a separator. |

Menus are flat: no submenus. A context menu is the same menu opened at the pointer.

Keys: Space, Enter or Down on the picker opens the menu with the current value
highlighted. Up and Down move (wrapping), Home and End jump, typing letters jumps to the
next item starting with them, Enter or Space chooses and closes, Esc closes without
choosing and returns focus to the picker, Tab closes and moves on.

### 5.6 Text field

Height `input` (32 [28]); small variant `control`. Side padding 10. Radius `r.sm`. Fill
`surface`, 1 pt `border`. Text `ui` in `text`; placeholder `text_muted`. An icon 14 may
lead (6 before the text); an icon button 24 may trail (clear, show).

| State | Drawn as |
|---|---|
| hover | outline `border_strong` |
| focused | outline `accent`, plus the focus ring |
| error | outline `error`; below, 6 away: `error` icon 14 and help text in `small` `error` |
| disabled | no fill, text `text_disabled` |
| read-only | no fill, outline `border_subtle`; text can be selected and copied |

A label sits above (`small` at weight 500, `text`, 6 away); help text sits below (`small`,
`text_muted`, 6 away). A multi-line field is at least 3 lines of 18 with 8 above and
below.

Kinds:

- **Search**: `search` icon, small height. Esc clears it; Esc again leaves it.
- **Secret** (API keys): the value is drawn as dots (`SecureField` on macOS,
  `TextEdit::password(true)` in egui). An `eye` icon button shows it while pressed-on.
  The value is never logged, never placed in a tooltip, and cannot be copied while hidden.
- **Number**: a unit in `text_muted` after the value (tokens, %, MiB, s). Up and Down
  change it by 1, with Shift by 10. Out of range is the error state with the range in the
  help text.
- **Shortcut capture** (Settings › Keybindings): shows the current chord as keycaps.
  Enter or a click starts capture: outline `accent`, text "Press keys". The next chord is
  taken; Esc cancels; Backspace clears. A chord already in use is the error state with
  "Used by Toggle sidebar" and a "Replace" button.

Keys: the platform's own editing keys. In a one-line field Enter runs the form's default
action and Esc restores the value it had when focus arrived.

### 5.7 Toggle, checkbox, radio, radio card

| Control | Off | On | Other states |
|---|---|---|---|
| Toggle, 32 x 18, radius 9 | 1 pt `border_strong`, a 12 knob in `text_muted` 2 from the left | fill `accent`, knob `on_accent` 2 from the right | hover: knob `text`, or fill `accent_hover`; disabled: outline `border_subtle`, knob `text_disabled` |
| Checkbox, 16 x 16, `r.xs` | 1 pt `border_strong` | fill `accent`, `check` glyph in `on_accent`; mixed: `dash` glyph | hover: outline `text_muted`; disabled: outline `border_subtle` |
| Radio, 16 circle | 1 pt `border_strong` | 1 pt `accent`, a 10 dot of `accent` inside | as checkbox |

A label follows at 8, in `ui`. Clicking the label, or anywhere in a settings row, changes
the control. Each shows the focus ring. Keys: Space changes a toggle or checkbox; in a
radio group the arrow keys move and select, and the group is one Tab stop.

**Radio card.** A choice with an explanation. Radius `r.md`, fill `surface`, 1 pt
`border`, padding 12, 10 between parts: icon 16, then a title in `ui_strong` and
`text_strong` over a description in `small` `text_muted`, then a radio at the right.
Hover: outline `border_strong`. Selected: outline `accent` and the `accent_soft` layer.
The whole card is the target; cards in a group behave as a radio group.

### 5.8 Chip, badge, keycap

**Chip.** Height 20, side padding 6, radius `r.xs`, 4 between glyph and label, `small`.

| Variant | Drawn as | Used for |
|---|---|---|
| neutral | fill `surface`, 1 pt `border_subtle`, text `text` | file chips (label in `code_small`), plain facts |
| quiet | no fill, 1 pt `border`, text `text_muted` | licences, "Environment", "Default" |
| ok, warn, err, accent | no outline, fill `success_soft` / `warning_soft` / `error_soft` / `accent_soft`, text `text`, a 12 glyph in the role colour | fit verdicts, risks, "Suggested", "Recommended", "Running" |

A chip that can be clicked (a file chip, a preset) has hover (`hover` layer, outline
`border_strong`), selected (outline `accent`, `accent_soft` layer) and the focus ring.
Preset chips in forms are 28 high.

**Badge.** A count or a short state beside a label. Height 16, at least 16 wide, side
padding 5, radius `r.pill`, `micro`. Neutral: `selected` layer as fill, `text_muted`.
Accent and warning: `accent_soft` or `warning_soft`, `text`. Above 99 it reads "99+".

**Keycap.** Height 18, at least 18 wide, side padding 4, radius `r.xs`, 1 pt `border`,
fill `background`, `micro` in `text_muted`. On a primary button: no fill, outline and text
in the button's text colour at 75 % opacity. On macOS a chord is one keycap ("⌘K"); on the
other platforms each key is its own keycap, 2 apart ("Ctrl" "K").

### 5.9 Status glyphs and the spinner

A session is in exactly one of nine states. Each has a glyph, a colour role and a word.
The word is what a row's second line starts with and what a screen reader says.

| State | Glyph (`[glyphs]`) | Colour | Word | When | From |
|---|---|---|---|---|---|
| idle | none (the column stays empty) | n/a | Idle | Open or saved, waiting for the user. | `SessionStatus::Idle` |
| starting | `half_ring` | `accent` | Starting | Resolving the model or loading a local server. | `Starting` |
| running | `ring_dot` | `accent` | Working | A turn is in progress. | `Running` |
| needs approval | `diamond_filled` | `warning` | Needs approval | A tool waits for the user's decision. | `NeedsApproval` |
| asked | `diamond_dot` | `warning` | Asked a question | The model asked the user something. | `Asked` |
| failed | `cross` | `error` | Failed | The last turn ended with an error. | `Failed` |
| finished | `dot` | `accent` | Finished | A turn ended while the session was not on screen. Cleared when it is viewed. | `Finished` |
| queued | `clock` | `text_muted` | Queued | Waiting for a local model another session is using. | `SessionStatus::Queued` (D2) |
| disconnected | `dash` | `text_disabled` | Disconnected | The engine process is down. | host state |

The glyph is 12 x 12, centred in a column 16 wide. Glyphs in the sidebar are still
pictures: they do not spin or pulse.

The same glyphs mark tool results: `check` in `success` (done), `cross` in `error`
(failed), `diamond_filled` in `warning` (waiting for approval), `dash` in `text_muted`
(denied or stopped), and the spinner (running).

**Spinner.** The `spinner` glyph: three quarters of a ring, 1.5 stroke. Sizes: 12 in rows
and chips, 14 in the chat status line, 16 in buttons and large states. Colour: `accent` in
the status line, otherwise the colour of the text beside it. Only the status line's
spinner rotates, in steps (3.8). Its role is a progress indicator named "Working".

### 5.10 Progress bar and memory-fit bar

**Progress bar.** Height 4 (thin: 2), radius `r.pill`, track `border`, fill `accent`. It
shows a known fraction only; its filled width is rounded to whole points, so it repaints
only when a point is gained. When the fraction is unknown there is no bar: show the
spinner glyph and words. Paused: fill `text_muted`. Failed: fill `error`. In the
high-contrast profile the track has no fill and a 1 pt `border` outline. The line of facts
beside or below it is `small`, `text_muted`, tabular: "2.1 of 3.4 GB · 14 MB/s · about
4 min left".

**Memory-fit bar.** What a local model takes of this machine's memory budget.

```
Memory                                                        7.9 of 10.6 GB
[==== weights =====================|== KV cache ====|=c=|                  ]
 # Weights 5.4 GB   # KV cache 2.1 GB   # Compute 0.4 GB   # Free 2.7 GB
```

- Label row: "Memory" in `small` at weight 500; the total at the right, tabular.
- Bar: height 8, radius 4, track `border`. The full width is the budget (GPU memory free
  minus the headroom). Segments in this order, 1 pt apart: weights in `accent`, KV cache
  in `user`, compute buffers in `tool`. What is left of the track is free memory.
- Legend, 8 below: for each part an 8 x 8 square (radius 2) in its colour, the name in
  `small` `text_muted`, the value in `small` at weight 500, tabular. "Free" has a
  `border`-coloured square.
- A plan for a model that is not running uses the thin form: height 4, segments at 60 %
  opacity, no legend, and one line of text ("would use 3.1 of 10.6 GB at 64K context").
- Over budget: the bar is full, its last 8 pt are `error`, and the text says by how much
  ("needs 11.2 GB, 0.6 GB more than this computer has for models").
- In `mono` the segments differ only by their order and the gaps; the legend carries the
  meaning. In the high-contrast profile the track is an outline.

**Fit chip.** The verdict of the fit planner as a chip: "Fits" (ok, `check`), "Tight"
(warn, `alert`), "Too big" (err, `cross`). While a file's header is being read: quiet chip
with the spinner glyph, "Checking". With no network: quiet chip, "Unknown".

### 5.11 Tooltip, popover, dialog

**Tooltip.** Padding 4 x 8, radius `r.sm`, fill `overlay`, 1 pt `border`, `overlay`
shadow, text `small`; keycaps may follow the text at 6. At most 280 wide, then it wraps.
It opens after the pointer rests 600 ms, or 600 ms after keyboard focus arrives; below its
target, centred, flipped when there is no room. It closes when the pointer or focus
leaves, on any key, and on Esc. It never contains anything to click.

**Popover.** A small floating panel tied to a control: 320 wide (480 at most), padding 12,
radius `r.lg`, fill `overlay`, 1 pt `border`, `overlay` shadow. Focus moves into it; Esc
or a click outside closes it and returns focus to its control. Used for the context
breakdown, the compaction and revert confirmations, and the "always allow" choice.

**Dialog.** 440 wide, padding 20, radius `r.xl`, fill `overlay`, 1 pt `border`, `modal`
shadow, over `scrim`. Title in `heading`; text in `ui` `text_muted`; then content; then
actions at the bottom right, 8 apart, the main action last. Focus stays inside it; it
starts on the first field, or on the default button. Enter runs the default button; Esc
cancels. When the main action destroys something (revert all, remove a model file), it is
a solid danger button, the default button is Cancel, and a click on the scrim does
nothing.

### 5.12 Tabs

Bar: height `tab_bar` (36 [30]; `header` height when it is the top band of the inspector
in the egui app), side padding 12, 16 between tabs, a `border_subtle` line at the bottom.
Tab: label in `ui_medium` `text_muted`, an optional badge 6 after it. Selected: label
`text_strong` and a 2 pt `accent` line under the tab, on the bar's bottom line. Hover:
label `text`. Focus ring around the label.

Keys: the bar is one Tab stop; Left and Right select the neighbouring tab and show its
panel at once; Home and End jump. Roles: tab list, tab, tab panel.

### 5.13 Rows

All rows: radius `r.sm`, `hover` layer on hover, `selected` layer when selected, focus
ring inside the row.

**Session row** (sidebar). Height `session_row` (48 [28]). Padding 6 8 6 6.

```
[glyph 16] Title of the session, cut with an ellipsis…        2m
           Second line: state or model · turns
```

- Line 1: title in `ui` `text`; at the right, 8 away, the time of last activity in `micro`
  `text_muted` (now, 2m, 18m, 2h, 1d, 3d, then a date such as "12 Nov").
- Line 2, 2 below: `small`, `text_muted`, cut with an ellipsis. Its text depends on the
  state:

| State | Line 2 | Colour |
|---|---|---|
| idle | model name · n turns | `text_muted` |
| starting | Starting model name | `text_muted` |
| running | Working · model name; with the host's detail (D1): the phase, e.g. "Reading 4.1K of 8.1K" | `text_muted` |
| needs approval | Needs approval; with detail: "Needs approval · edit tests/parser.rs" | `warning` |
| asked | Asked a question | `warning` |
| failed | Failed; with detail: "Failed · model ran out of memory" | `error` |
| finished | Finished; with detail: "Finished · 6 files changed" | `text_muted` |
| queued | Queued for model name | `text_muted` |
| disconnected | Disconnected | `text_disabled` |

- Selected: title in `ui_medium` `text_strong`. Finished (unread): title in `ui_strong`
  `text_strong`.
- Hover or keyboard focus: the time gives way to a small `more` icon button.
- Compact density: one line (glyph, title, time); line 2 moves to the tooltip.
- Times are recomputed whenever the sidebar is drawn for another reason, and when the
  window gains focus. No timer runs for them.

Keys: Up and Down move in the list across projects; Enter opens; Delete (Backspace on
macOS) archives, with an "Undo" toast; the menu key or Shift+F10 opens the context menu
(7.5).

**Project row** (sidebar). Height `project_row`. Padding 0 4. `chevron_down` (open) or
`chevron_right` (closed) at 12, 4, then the folder's name in `small_strong` `text_muted`.
At the right, when closed: a warning badge with the number of its sessions that need the
user, else a neutral badge with the number of sessions. Hover: a small `plus` icon button
("New session in api-server") and a small `more` button appear at the right. A project
whose folder is missing shows the `alert` icon in `warning` before its name.

Keys: Enter or Space opens and closes it; Right opens, Left closes.

Under a project, at most 5 sessions show at first; then a row "Show 7 more" (height `row`,
left padding 30, `small` `text_muted`) reveals 10 more each time.

**Navigation row** (sidebar foot, settings navigation). Height `row`, side padding 8, icon
16, 8, label in `ui`; `text_muted`. Hover: `text`. Selected: `selected` layer,
`text_strong`. A keycap or badge may sit at the right.

**File row** (inspector, Changes). Height 32, padding 0 8 0 12, 8 between parts: a kind
mark 16 x 16 with radius `r.xs` ("M" in `warning` on `warning_soft` for a changed file,
"A" in `success` on `success_soft` for a created one; `micro`, mono, weight 600); the path
in `code_small` with the folders in `text_muted` and the name in `text`, cut in the middle;
the line counts in `code_small` at weight 500 (`+18` in `diff_add`, `−4` in `diff_del`).
Hover: a small `undo` icon button ("Revert this file") appears before the counts. A
reviewed file shows a `check` glyph in `text_muted` after the counts.

**Settings row.** In a card, rows separated by `border_subtle`. At least 48 high, padding
8 x 12. Left: a label in `ui_medium` `text`, and 2 below it a description in `small`
`text_muted`. Right: one control. A row with a toggle is one target.

**List row** (model lists, provider lists, found folders). At least 40 high, padding
6 x 12, 10 between parts, separated by `border_subtle` inside a card. With a radio or
checkbox at the left, the whole row is its target.

### 5.14 Disclosure

A row that opens to show more below it: reasoning, tool output, grouped steps, reports,
the server log, projects. The row has a chevron at 12 (`chevron_right` closed,
`chevron_down` open; the glyph is swapped, not rotated). The content appears at once
(opacity only, `base_ms`). The open state of each is remembered while its session stays in
memory.

Keys: Enter or Space toggles; Right opens; Left closes.

### 5.15 Toast and banner

**Toast.** Something happened elsewhere and the user may want to act. Width 360, padding
10 10 10 12, radius `r.lg`, fill `overlay`, 1 pt `border`, `overlay` shadow. An icon 16
(`info` in `text_muted`, `check` in `success`, `alert` in `warning`, `error` in `error`),
then a title in `ui_strong` `text_strong` over at most three lines in `small`
`text_muted`, then at most one small ghost button, then a small `close` icon button.
Toasts stack at the bottom right, 8 apart, newest lowest, three at most (a fourth removes
the oldest). One stays 5 s, longer while the pointer is on it; an error stays until
closed. Toasts never take keyboard focus; their action is also offered in the command
palette for as long as the toast is shown.

**Banner.** A condition that lasts and affects what the user can do. A strip at least 36
high, padding 6 x 12, text in `ui`: icon 16, one or two lines of text, at the right up to
two small buttons and, when it can be dismissed, a small `close` button. A `border_subtle`
line below.

| Kind | Fill | Icon |
|---|---|---|
| neutral | `surface` | `info` in `text_muted` |
| warning | `warning_soft` over `background` | `alert` in `warning` |
| error | `error_soft` over `background` | `error` in `error` |

App banners span the window under the title bar. Session banners span the chat area under
the header, and stay there in the terminal view too. One of each at most is shown; an
error outranks a warning, which outranks a neutral banner; the rest wait.

### 5.16 Skeleton and empty state

**Skeleton.** A still placeholder for content that is on its way: rectangles with radius
`r.xs` filled with the `hover` layer, shaped like the lines they stand for (12 high; 60 %,
85 % and 40 % of the width). No shimmer. It appears only if loading has taken 150 ms. It
is used in four places: the transcript while a session attaches (three blocks), the
sidebar while the session index loads (four rows), the file list of a rewind preview
(three rows), and model lists while the machine is probed. In low-memory mode the word
"Loading" replaces it.

**Empty state.** Centred in its region: an optional icon 20 in `text_muted`; a title in
`subheading` `text_strong`; one or two lines in `ui` `text_muted`, at most 360 wide; up to
two buttons, at most one primary. 8 between icon and title, 4 between title and text, 16
before the buttons. Section 6.12 lists every empty state and its words.

### 5.17 Composer

Where the user writes. It is the bottom of the chat area, as wide as the transcript column.

```
     +- plan strip  28 ------------------------------------------------------+
     | (o) Update the parser test's expectation              Plan - 3 of 5 > |
+----+-----------------------------------------------------------------------+----+
| Reply, or type / for commands and @ for files                                   |  text
|                                                                                 |
| [+] [Ask v] [bonsai-2.5-27b v] [Effort: medium v]                 [stop] [send] |  controls
+---------------------------------------------------------------------------------+
```

**Box.** Radius `r.xl`, fill `surface`, 1 pt `border`; while its text has focus the
outline is `border_strong`. Inside, top to bottom: `composer_pad` (12 [8]); the text; 8
[6]; the control row, `control` high, 8 [6] from the sides and from the bottom.

**Text.** `body` type in `text`, side padding 14. One line at rest, growing to 10 lines,
then scrolling. The placeholder (`text_muted`) says what Enter will do:

| Situation | Placeholder |
|---|---|
| New session | Ask LOW to explain, change or run something |
| After the first turn | Reply, or type / for commands and @ for files |
| A turn is running | Add a message: it is sent when this turn ends |
| A question is waiting | Type your answer |
| Plan mode | Describe what to plan. Nothing is changed in this mode. |
| No model, engine down, or session locked | The reason, e.g. "Set up a model to start"; the box is disabled |

**Control row**, left to right:

1. **Add** icon button (`plus`). Menu: "Mention a file  @", "Command  /", "Remember a note
   in LOW.md  #". Each inserts its character and opens the completion popup.
2. **Mode picker.** `shield` icon and the permission mode. The label's colour tells how
   much LOW may do unasked: "Plan" in `accent`, "Ask" in `text`, "Accept edits" in
   `warning`, "Auto" in `error`. Menu items carry a description:

   | Item | Description | Sends |
   |---|---|---|
   | Plan | Read-only. LOW proposes, you decide. | `Op::SetMode { plan }` |
   | Ask | Edits and commands ask first. | `ask` |
   | Accept edits | Edits inside the project run. Commands still ask. | `accept-edits` |
   | Auto | Everything runs except high-risk actions. | `auto`; listed only when `auto_allowed` |

   The menu's last line, in `small` `text_muted`: "Shift+Tab cycles".
3. **Model picker.** An icon for where the model runs (`chip` on this computer, `cloud`,
   or `server`) and the model's name without its provider. Menu groups: "On this computer"
   (each installed model, with "Ready", "Stopped" or its fit chip at the right), "Cloud",
   "Servers"; then a separator and "Manage models". Choosing another model in a session
   that has no turns reopens the session with it. In a session with turns, each item has
   the description "Starts a new session", and does that, until the engine supports
   changing the model in place; then it changes it, and a divider "model changed" appears.
   When the model runs on the user's ChatGPT plan (a provider of type `chatgpt`), the
   picker is followed by "Using ChatGPT plan ·" in `small` `text_muted` and a ghost small
   button "Manage usage", which opens https://chatgpt.com/settings/usage (OpenAI's
   guidelines).
4. **Effort picker.** "Effort: medium". Menu: Default, Off, Low, Medium, High, Extra high,
   Max (`Op::SetReasoning`). Below the items, a line in `small` `text_muted` states the
   price, because a change starts a new context epoch: for a local model "The model
   re-reads the conversation: about 2.5 min"; for a cloud model "The provider's cache is
   rebuilt on the next request". The picker is hidden for a model that has no reasoning
   control, when that is known (11.4).
5. At the right: **Stop** and **Send**, each 28 x 28 [24] with radius `r.sm`.

   | Situation | Shown |
   |---|---|
   | Idle, no text | Send, disabled: fill is the `hover` layer, `arrow_up` in `text_disabled` |
   | Idle, text | Send: fill `accent`, `arrow_up` in `on_accent`; hover `accent_hover`; pressed `accent_pressed` |
   | Turn running, no text | Stop only: fill `overlay`, 1 pt `border_strong` inside, `stop` icon in `text` |
   | Turn running, text | Stop, then Send (its tooltip reads "Send when this turn ends") |

**Reading line.** While a local model reads the prompt, a progress bar 2 pt high lies on
the box's top edge, 12 in from each side: track `border`, fill `accent`, value
`processed / total`. It changes at most 4 times a second.

**Queued messages.** A message sent during a turn waits in the engine. Until the engine
takes it, it is listed above the plan strip: a row 28 high with radius `r.md`, a 1 pt
dashed `border` outline, the `clock` glyph in `text_muted`, the message's first line, and
"Queued" in `small` `text_muted` at the right. Three rows at most, then "2 more queued".
The row goes away when the message appears in the transcript.

**Special first characters.** `/` at the start opens command completion. `@` at the start
or after a space opens file completion. A line starting with `# ` is a note for `LOW.md`:
the status line reads "Enter saves this line to LOW.md", and Send's name is "Remember".

**Dropping files** on the chat area outlines the box with a 2 pt dashed `accent` line and
shows "Drop to mention 2 files" in the status line (7.4).

**Keys.**

| Key | Does |
|---|---|
| Enter | Send. With "Send with Mod+Enter" on (Settings › General), Enter adds a line and Mod+Enter sends. |
| Shift+Enter, Alt+Enter, Ctrl+J | New line. |
| Up, in an empty box | Bring back the previous message of this project (up to 50); Up and Down then walk the history. |
| Shift+Tab | Next permission mode: Ask, Accept edits, Plan, (Auto), Ask. |
| Esc | Close the completion popup. Else, if the box is empty and a turn runs, stop the turn. Never clears text. |
| Tab | Accept a completion; else move focus on. |
| Mod+L, or `/` typed while focus is outside any text field | Focus the composer. |

**Completion popup.** Opens above the box, 6 away, aligned to its left edge; width
min(480, column); padding 4; radius `r.lg`; fill `overlay`; 1 pt `border`; `overlay`
shadow.

- Item: height `row`, side padding 8, 8 between parts, radius `r.sm`.
  Commands: the name in `code_small` at weight 500, its arguments in `code_small`
  `text_muted`, the description in `small` `text_muted` at the right.
  Files: `file` or `folder` icon 14, the path in `code_small` with folders in
  `text_muted`, cut in the middle.
- The current item has the `selected` layer; the pointer moves the selection.
- At most 8 items, then the list scrolls. No match: one disabled item, "No commands
  match" or "No files match".
- Foot: 24 high, a `border_subtle` line above, `micro` `text_muted`: "arrows move ·
  Enter or Tab inserts · Esc closes", with keycaps.
- Keys: Up and Down move (wrapping); Enter or Tab inserts the item and a space; Esc closes
  and keeps the text; typing filters.
- Matching: commands by prefix first, then by subsequence; files by the shared fuzzy
  scorer, best 50. File queries wait 80 ms after the last keystroke.

**Plan strip.** Shown when the session has to-dos. Height 28, 12 in from the box's sides,
attached to its top: 1 pt `border_subtle` on the top and sides, radius `r.md` on the top
corners, fill `background`, side padding 10. Left: the glyph and text (`small` at weight
500, `text`) of the step in progress, else of the first pending step, else `check` and
"All 5 steps done". Right: "Plan · 3 of 5" in `small` `text_muted`, and `chevron_right`.
The whole strip is a button that opens the inspector on Plan.

### 5.18 Chat status line and context meter

One line under the composer, `status_line` high, as wide as the column, side padding 6,
`small` type. Left: what the session is doing. Right: speeds, cost, and the context meter.

**Left side.**

| Phase | Glyph | Text (`text`) | Then, in `text_muted` |
|---|---|---|---|
| Idle, nothing sent yet | none | n/a | Enter to send · Shift+Enter for a new line · / for commands · @ for files |
| Idle, after a turn | none | n/a | Last turn 0:42 · read 8.1K tok, 7.9K from cache · wrote 412 tok |
| Loading a local model | spinner | Loading bonsai-2.5-27b | · needs 7.9 of 10.6 GB |
| Reading (local) | spinner, 4 steps a second | Reading 4.1K of 8.1K tok | · 128 tok/s · about 31 s left |
| Reading (cloud) | spinner | Waiting for the model | · 0:03 |
| Thinking | spinner | Thinking | · 0:09 |
| Writing | spinner | Writing | · 0:12 · 12.4 tok/s |
| Running a tool | spinner | Running cargo test parser | · 0:03 |
| Compacting | spinner | Compacting | · 0:05 |
| Waiting for approval | `diamond_filled`, `warning` | Waiting for your approval | · 0:42 this turn |
| Waiting for an answer | `diamond_dot`, `warning` | Waiting for your answer | |
| Queued for a local model | `clock`, `text_muted` | Queued for bonsai-2.5-27b | · behind "Fix flaky parser test" · will re-read 18K tok, about 2.5 min |

Compacting is shown whatever the phase under it; a loading local model is shown before it.

While a turn runs and is not waiting for the user, the left side ends with the keycap Esc
and "stops". The spinner is 14, in `accent`. Times count from `phase_since`; the label
changes once a second.

**Right side.** For a local model with known speeds: "read 118 tok/s · wrote 12.4 tok/s".
For a metered model: the session's cost, "$0.042", with " +" when some of its requests
have no price ("$0.042 +"), or "no price" when none had one. For a ChatGPT plan: "ChatGPT
plan". A host that does not send `Status.billing`: the cost when there is one, as before.
Then the meter. Speeds and cost are `text_muted`, tabular, and are the first thing dropped
when space is short. The words are `low_view::usage::session_cost` and its Swift mirror,
checked against `tests/fixtures/ui/usage-format.json`.

**Context meter.** A button, 20 high, side padding 6, radius `r.xs`:

- A bar 56 x 6 with radius 3: track `border`; fill up to `used / window` in `meter_ok`,
  `meter_warn` once `used >= warn_at`, `meter_crit` once `used >= compact_at`; two 1 pt
  marks in `text_disabled` at `warn_at` and `compact_at`. In the high-contrast profile
  the track has no fill and a 1 pt `border` outline, as for the progress bar, so the fill
  sits on `surface`.
- A label in `small` `text_muted`, tabular.

| State | Label | Extra cue |
|---|---|---|
| ok | 18.2K / 64K · re-read ~2.5 min | n/a |
| warning | 46.1K / 64K · compacts at 57.6K | `alert` glyph 12 in `warning` before the bar; label in `text` |
| critical | 58.2K / 64K · compacting next turn (or "compact now" when automatic compaction is off) | `alert` glyph in `error`; label in `text` |

"re-read ~2.5 min" is `full_reread_secs`: how long this model would take to read the whole
context again. It is shown for local models whose reading speed is known, and it is what a
compaction, a change of effort, or losing the model to another session costs.

Hover: `hover` layer. Click or Enter opens the **context popover** (320 wide):

```
Context                                              epoch 2
[=========|                                   :      :     ]
18.2K of 64K tokens · 28 %

Tool results          9.1K  ==========
Replies               3.9K  ====
Tool definitions      2.2K  ==
System prompt         1.6K  ==
Memory and summary    0.9K  =
Your messages         0.5K  =

Cached on the server 17.9K · reads 118 tok/s
Re-reading everything: about 2.5 min
45.8K free, 8K of it kept for the reply

[Compact…]  [Open the Context tab]
```

Rows are the non-zero categories of `ContextMeter.by`, largest first: name in `small`,
tokens tabular, and a bar 4 high in `border_strong` whose length is its share of the
largest. Facts are `small` `text_muted`. "Compact…" asks first (6.1.5).

### 5.19 Message blocks

The transcript is a column of blocks, `block_gap` (12 [8]) apart; a user message has
`turn_gap` (24 [16]) above it. Each block is one `Cell`.

**User message.** A bubble at the right edge of the column, at most 85 % of its width.
Padding 9 x 14, radius `r.xl`, fill `user_bubble`, text in `body` and `text`, shown as
typed with line breaks kept. `@path` mentions are drawn as file chips, and text between
backticks in the mono font. More than 12 lines: the first 10, then a small ghost button
"Show all 48 lines".

On hover or keyboard focus, small icon buttons appear to the left of the bubble, level
with its first line: `copy` ("Copy message") and `undo` ("Rewind to here"). In a compact
window, where the bubble may fill the column, they sit on a small `overlay` capsule over
the bubble's top right corner. A message that cannot be rewound to (no checkpoint) has no
`undo` button.

**Assistant message.** The full column, no bubble, no avatar, no name. Markdown, in `body`
type and the `assistant` colour:

| Element | Drawn as |
|---|---|
| Paragraph | `body`; 10 between paragraphs and other elements of one message. |
| Heading | `#`: `heading`; `##`: `subheading`; deeper: `body_strong`. All in `text_strong`, 16 above (none when first), 6 below. |
| Bold, italic, strike-through | Weight 600 and `text_strong`; italic; a line through. |
| Link | `accent`; underlined on hover and focus; a tooltip shows the address; a click opens it in the browser. |
| Inline code | `code` type and colour on a fill of `surface` (the `hover` layer when already on `surface`), radius `r.xs`, padding 1 x 4. |
| List | 20 of indent per level; the marker in `text_muted`; 4 between items. |
| Quote | A 2 pt `border_strong` line at the left, 12 of padding, text in `text_muted`, italic. |
| Rule | A `border_subtle` line with 12 above and below. |
| Table | 1 pt `border_subtle` grid; header row in `body_strong` on `surface`; cells padded 6 x 10; wider than the column: it scrolls sideways. |
| Code block | 5.22 |
| Image | Not drawn; its link is shown. |

While a reply streams, a still block caret ends its last line (3.8). The last block of a
finished turn is followed by a line 24 high: a small `copy` icon button ("Copy reply",
which copies the reply's markdown) and, for the latest turn, its cost in `small`
`text_muted`: "0:42 · read 8.1K tok, 7.9K from cache · wrote 412 tok", plus "· $0.012"
for a cloud model. The line's height is always there, so nothing shifts on hover; for
earlier turns the button shows on hover or focus.

**Reasoning.** A disclosure row `tool_row` high: the `thought` icon and a label in `ui`,
both in `thinking`, then a chevron. Label: "Thinking · 96 words" while it streams (the
count changes at most 4 times a second); afterwards "Thought for 14 s" when the duration
is known, else "Thought · 96 words". Open: the text below in 13 / 20 italic `thinking`,
behind a 2 pt `border_subtle` line, 14 from it; while streaming, its last 8 lines.
"Show reasoning" (Ctrl+T, Settings › Appearance) decides whether rows start open.

**Notice.** A line from LOW itself, in `small`: information in `text_muted` with no icon;
a warning in `text` after an `alert` icon 14 in `warning`. An **error** is a block: fill
`error_soft`, radius `r.md`, padding 10 x 12, the `error` icon in `error`, the text in
`ui` and `text`, and under it small buttons where an action exists ("Copy details", "Open
model manager", "Open Providers", "Try again").

**Divider.** A label in `micro` `text_muted` between two `border_subtle` lines: "context
compacted · epoch 2", "context cleared", "rewound", "model changed", "reasoning level
changed · context restarted", "earlier conversation compacted".

**Report.** The answer to `/context` or `/stats`: a card (radius `r.md`, fill `surface`,
1 pt `border_subtle`) with a disclosure header 32 high (title in `ui_strong`) and the
text in `code_small`, padded 10 x 12, scrolling sideways. It starts open and closes when
the next user message is sent.

**Earlier messages.** When the session has more cells than are loaded, the transcript
starts with a centred ghost button: "Show 100 earlier messages", and "1,240 in all" in
`small` `text_muted`.

### 5.20 Tool rows and cards

One row per tool call, quiet by default.

```
[v] read   tests/parser.rs:1-150                 150 of 212 lines · 1.4K tok        >
[x] bash   cargo test parser                     exit 101 · 3.2 s                   v
```

**Row.** Height `tool_row`. A glyph column 16 wide (5.9); 8; the verb in `code_small` at
weight 600 and the `tool` colour; 8; the argument in `code_small` and `text`, on one line,
cut with an ellipsis (paths in the middle); 8; details in `small` `text_muted`; and, when
there is output to show, a chevron 12 in `text_disabled` at the right edge. The verb is
the first word of the cell's title and the argument is the rest. Details come from the
tool's summary, joined by " · ": its `detail`, its tokens when above 0 ("1.4K tok"), its
time when 1 s or more ("3.2 s"), and "capped" when the output was cut. The row is a
button: hover shows the `hover` layer (extended 6 beyond the column on both sides), and a
click or Enter opens it.

| State | Glyph | Details |
|---|---|---|
| running | spinner (still) | the time so far, "0:03" |
| waiting for approval | `diamond_filled`, `warning` | "waiting for approval" in `warning` |
| done | `check`, `success` | as above |
| failed | `cross`, `error` | in `error`, e.g. "exit 101 · 3.2 s" |
| denied or stopped | `dash`, `text_muted` | "denied" or "stopped" |

A tool row is waiting for approval when its cell is still streaming and the session's
first pending item is an approval.

**Card** (the open form). Radius `r.md`, fill `surface`, 1 pt `border_subtle`.

- Header: the same row, 32 high, padding 0 10 0 6, with `chevron_down`.
- Body: the output in `code_small` and `text_muted`, padding 8 12 10 30 so it starts under
  the verb; at most 12 lines high, then it scrolls. For `edit` and `write`, when the
  output is a diff, the body is a diff view (5.23).
- Foot, when the output is longer than what is loaded or was capped: 28 high, a
  `border_subtle` line above, `small` `text_muted`, left padding 30: "212 lines · the last
  60 shown" and a link "Show all" (loads up to 64 KB); or "Capped to save context. Full
  output: spill/0003-bash.txt" with a small ghost "Copy path".

What opens by itself:

- A running tool that prints output shows its card with the last 6 lines.
- When it ends well, the card closes to a row, unless the user opened it.
- When it fails, the card stays open with the last 12 lines.
- `edit` and `write` stay closed; their details show the counts ("+18 −4").
- Ctrl+O opens or closes the most recent tool.

**Group.** Reading is frequent and dull, so read-only steps fold together. A run of two or
more tool cells in a row whose verbs are all `read`, `glob`, `grep` or `fetch`, each
finished without error, is drawn as one row:

```
[v] explored   4 files, 2 searches               6.3K tok · 51 s to read            >
```

- Verb "explored". Argument: counts by kind: files (`read`, distinct paths), searches
  (`glob`, `grep`), pages (`fetch`); zero counts are left out.
- Details: the sum of the steps' tokens, and for a local model with a known reading speed
  the time those tokens take to read ("51 s to read").
- While its newest step still runs: the spinner glyph, that step's title as the argument,
  and "step 3" as details. The row never changes height while it grows.
- A read-only step that fails is not folded: it ends the group and gets its own row.
- Open: the steps are listed under the row, indented 24, each a normal tool row.

Settings › Appearance › "Tool steps" chooses "Grouped" (default), "Each on its own row",
or "Open" (every card open).

### 5.21 Approval, plan and question cards

These are the blocks that wait for the user. They are part of the transcript, always its
last block, never a window. Other sessions stay usable while one waits.

**Approval card.** Radius `r.lg`, fill `surface`, 1 pt `border_strong`.

```
+--------------------------------------------------------------------------------+
| (shield) Allow edit to tests/parser.rs?                                 +1 -1  |  40
+--------------------------------------------------------------------------------+
| (!) Outside the project folder                                                 |  risk, if any
+--------------------------------------------------------------------------------+
|  @@ -118,7 +118,7 @@ fn tokens_after_comment() {                               |
|  118 118      let toks = lex("a // note\nb");                                  |  preview
|  120     -        kinds(&toks), vec![Ident, Comment, Ident, Newline]           |
|      120 +        kinds(&toks), vec![Ident, Comment, Newline, Ident]           |
+--------------------------------------------------------------------------------+
| [Allow once  Mod+Enter] [Always allow edit(tests/*) v] [Deny…]    [Stop turn Esc] |  48
+--------------------------------------------------------------------------------+
```

- **Header**, 40 high, side padding 12: the `shield` icon in `warning`; the question in
  `subheading` and `text_strong`, with the path or command in the mono font; at the right
  the line counts for an edit, and a warning badge "2 more waiting" when the queue is
  longer. The question is built from the request's title: `edit X` gives "Allow edit to
  X?", `write X` "Allow writing X?", `bash …` "Allow this command?", `fetch …` "Allow
  fetching from host?", anything else "Allow title?".
- **Risk**, one strip per entry of `risk`: fill `warning_soft`, padding 8 x 12, an `alert`
  icon 14 in `warning`, the text in `small` and `text`.
- **Preview**, by `preview_kind`. Diff: a diff view with two number columns, at most 18
  lines (324) high, then it scrolls. Command: the command in `code` type and colour after
  a `$` in `text_muted`, wrapping, padded 10 x 12, and under it the folder it runs in, in
  `small` `text_muted`. Text: `body` text, at most 12 lines, then it scrolls.
- **Actions**, 48 high, side padding 12, 8 apart:

  | Button | Kind | Sends |
  |---|---|---|
  | Allow once | primary | `Decision::AllowOnce` |
  | Always allow `rule` | secondary with a menu; the rule (`suggested_rule`) in the mono font. Menu: "For this session" (`AllowSession`), "For this project · saved to .low/settings.toml" (`AllowProject`, when project rules are available). Without a suggested rule the button reads "Allow for this session" and has no menu. | as chosen |
  | Deny… | secondary | opens the deny form |
  | Stop turn | ghost danger, at the right | `Op::Interrupt` |

- **Deny form**, in place of the actions: a text field that fills the row ("What should
  LOW do instead? Optional."), then "Deny" (secondary, the default) and "Cancel" (ghost).
  "Deny" sends `Decision::Deny { feedback }`.
- After a click the buttons are disabled and the clicked one shows the spinner glyph until
  the engine answers; then the card is gone and the tool row above it carries on.
- Narrower than 520: "Stop turn" moves to a second row.

Keys:

| Key | Where | Does |
|---|---|---|
| Mod+Enter | anywhere in the window when this session is shown and no dialog is open, unless the composer has focus and holds text | Allow once |
| Mod+Shift+Enter | same | Always allow, for this session |
| Mod+Shift+Backspace | same | Open the deny form |
| Y, A, N | when the card has focus | Allow once; always allow for this session; open the deny form (N again denies without a note) |
| Esc | when the card has focus, or the composer is empty | Stop the turn |
| Tab | in the card | Move through its buttons |

When an approval arrives in the session on screen and the transcript follows (7.6): the
whole card comes into view, and if the composer is empty focus moves to the card (a focus
ring around the whole card). If the user is typing, or has scrolled up, nothing moves and
focus stays put; the "Jump to latest" pill reads "Approval needed" (5.25), and using it
brings the card into view and focuses it.

**Plan card.** When the model leaves plan mode it asks to have its plan approved (a
request of kind `Meta`). Same shell as the approval card, with the `plan` icon in
`accent`, the title "Plan ready", and the plan drawn as markdown, at most half the
transcript's height, then scrolling. Actions: "Approve and allow edits" (primary,
`AllowSession`; Mod+Enter), "Approve, ask before each edit" (secondary, `AllowOnce`;
Mod+Shift+Enter), "Keep planning…" (secondary; opens the deny form with "What should
change?"; Mod+Shift+Backspace), and "Stop turn".

**Question card.** When the model asks the user something. Same shell, with the `question`
icon in `accent` and the title "LOW asks". The question in `body` type. Each option is a
secondary button across the card, 32 high, left-aligned, with a keycap 1 to 9 before its
label, 6 apart. Under them, in `small` `text_muted`: "Or type an answer below." An answer
is a click, the option's digit (when the card has focus or the composer is empty), or text
sent from the composer; each sends `Op::AskAnswer`.

### 5.22 Code block and file chip

**Code block.** Radius `r.md`, fill `surface`, 1 pt `border_subtle`.

- Bar, 28 high, padding 0 4 0 12, a `border_subtle` line below: the language in `micro`
  `text_muted` (nothing when unknown), and a small `copy` icon button at the right. After
  a copy it shows the `check` glyph for 1.2 s and its tooltip reads "Copied".
- Body: `code` type and colour with the syntax classes of 3.3, padding 10 x 12. Lines do
  not wrap; the body scrolls sideways. With "Wrap code" on (Settings › Appearance) lines
  wrap with a hanging indent of two characters.
- More than 40 lines: the first 24, then a foot 28 high with a ghost "Show all 132 lines".
- Colouring is applied once the block is complete, for blocks of at most 400 lines, and
  not in low-memory mode. Until then the text is plain `code` colour.
- With focus on the block and no selection, Mod+C copies all of it.

**File chip.** A neutral chip with the `file` icon at 12 and the path, with an optional
line range, in `code_small`: `src/lexer.rs:40-52`. A click opens the file's diff in the
inspector when the session changed that file, else opens the file with the system's
default application. Its context menu: Open, Show in the file manager, Copy path, Mention
in the composer.

### 5.23 Diff view

One component for the approval preview, edit tool cards and the Changes tab.

```
 old  new
  41   41      pub fn peek(&mut self) -> Option<&Token> {
  43       -           let tok = self.next()?;
       43  +           let tok = self.scan()?;
```

- Type `code_small` (12 / 18); each line is 18 high.
- Columns: old line number and new line number, each 32 wide, right-aligned, 6 before the
  next column, in `text_disabled`; a marker column 16 wide, centred, "+" in `diff_add` or
  "−" in `diff_del`; then the code in `code`.
- A view narrower than 420 has one number column, 36 wide: the new number, or the old one
  on removed lines.
- Added lines are filled with `diff_add_bg`, removed lines with `diff_del_bg`, across the
  whole width.
- Hunk header: 24 high, side padding 12, the `hover` layer as fill, text in `text_muted`,
  cut with an ellipsis: `@@ -40,8 +40,10 @@ impl Lexer {`.
- The `---` and `+++` lines are not shown; the path is in the surrounding header. "No
  newline at end of file" is shown in `text_muted`, italic.
- Line numbers are computed from the hunk headers.
- Lines do not wrap. The code column scrolls sideways as one; numbers and markers stay.
- More than 400 lines: the first 200, then "Show all 1,240 lines". A binary file: "Binary
  file changed". Larger than 1 MB: "Too large to show (2.4 MB)".
- Copying a selection copies the code without numbers and markers.
- Keys, with focus in the view: Up and Down scroll a line, Page Up and Page Down a page,
  Left and Right sideways, N and P jump to the next and previous hunk.

### 5.24 To-do list

The agent's plan, read-only. Each item is a row at least `row` high, padding 5 x 12: a
glyph 12, level with the first line, 8, the text in `ui`.

| Status | Glyph | Text |
|---|---|---|
| pending | `todo_pending` in `text_muted` | `text` |
| in progress | `todo_progress` in `accent` | `text` at weight 500 |
| done | `check` in `success` | `text_muted` |

Done items are not struck through. Above the list: "3 of 5 done" in `small` `text_muted`
and a progress bar.

### 5.25 "Jump to latest"

A pill that appears when the transcript is not at its end (7.6): 28 high, padding
0 12 0 8, radius `r.pill`, fill `overlay`, 1 pt `border`, `overlay` shadow; the
`arrow_down` icon at 14 and a label in `small` at weight 500. It is centred in the chat
area, 12 above the plan strip or composer.

| Situation | Before the label | Label |
|---|---|---|
| The user scrolled up | n/a | Jump to latest |
| New content arrived since | `dot` glyph in `accent` | Jump to latest |
| An approval waits below | `diamond_filled` in `warning` | Approval needed |
| A question waits below | `diamond_dot` in `warning` | Question waiting |

A click, Enter on it, or the "Jump to latest" key (End; 7.1) scrolls to the end and
follows again.

## 6. Screens

Each screen lists its layout, its content, its states and what the user can do. Mockups:
`mockups/workspace.html`, `terminal.html`, `onboarding.html`, `settings-providers.html`,
`models.html`, `palette.html`.

### 6.1 Workspace

The `workspace` route: sidebar, header, chat area, inspector (4.1).

#### 6.1.1 Sidebar

```
+----------------------------+
| [+ New session       Mod+N]|  8 padding; button `control` high, full width
| [(search) Search sessions ]|  8 below; small search field
|                            |
| v api-server               |  project row 28
|  <> Fix flaky parser test  |  session rows 48
|     Needs approval · edit… |
|  (c) Add retry to the fetch|
|     Queued for bonsai-2.5… |
|  .  Upgrade dependencies   |
|     Finished · 6 files …   |
|     Show 7 more            |
| v notes-site               |
|  x  Draft the 0.4 changelog|
| > dotfiles             (3) |
|            (list scrolls)  |
+----------------------------+
| (chip) bonsai-2.5-27b      |  local model row, two lines
|        Ready · 7.9 of 10.6…|
|        granite-4.2-8b  62% |  download row, 2 pt bar
| (chip) Local models        |  navigation rows 28
| (usage) Usage  Mod+Shift+U |
| (set)  Settings      Mod+, |
+----------------------------+
```

**Top.** "New session" is a secondary button, left-aligned, with the `plus` icon and its
keycap at the right. It starts a session in the project of the selected session, or in the
most recently used project; with no project it opens the folder chooser. Mod+Shift+N
opens a menu of projects first. Below it, the search field.

**List.** Padding 8. Projects in this order: pinned first, then by last use. Under each,
its sessions by last activity, newest first; archived sessions are left out. Rows are
specified in 5.13, states in 5.9. A project heading and its sessions are 2 apart; a
project starts 10 below the previous project's last row.

**Search.** Typing filters sessions by title with the fuzzy scorer; the matching letters
are drawn in `text_strong`. Projects with no match are hidden; matching projects are shown
open. Esc clears. No match: the text "No sessions match 'xyz'" in `small` `text_muted`.
A small `filter` icon button at the field's right opens a menu: "Group by project"
(default) or "Most recent first" (one flat list), and "Show archived".

**Foot.** A `border_subtle` line above, padding 8, 2 between rows.

- **Local model row**, shown when a local model is configured: the `chip` icon, the name
  in `ui_medium`, and a second line in `small` `text_muted`. It opens the model manager on
  Running.

  | State | Second line |
  |---|---|
  | running | Ready · 7.9 of 10.6 GB, plus "· 1 waiting" when sessions queue for it |
  | loading | Loading (with the `half_ring` glyph) |
  | stopped | Stopped · starts when a session needs it |
  | failed | Could not load, in `error` |
  | llama.cpp missing | llama.cpp not found, in `warning` |
  | several running | 2 models running · 9.1 of 10.6 GB |

- **Download rows**, one per active download, two at most, then "1 more download": the
  model's name and "62 % · 4 min" in `small` `text_muted`, and a thin progress bar. Each
  opens the model manager on Downloads.
- **Navigation rows**: "Local models" (`chip`), "Usage" (`usage`, with its keycap; 6.13)
  and "Settings" (`settings`, with its keycap). The row of the open route is selected.

**States of the whole sidebar.**

| State | Shown |
|---|---|
| Session index loading | Four skeleton rows under each known project. |
| No projects | "No projects yet" in `small` `text_muted`, and a ghost button "Add a project". |
| A project with no sessions | Under its heading: "No sessions yet", `small` `text_muted`, left padding 30. |
| A project's folder is missing | The heading has the `alert` icon; its sessions are `text_disabled`. |
| Engine down | Every session shows the `dash` glyph; "New session" is disabled. |

A folder dropped on the sidebar becomes a project (7.4).

#### 6.1.2 Header

```
[=]  api-server  >  Fix flaky parser test            [ Rich | Terminal ]  +18 -4  [|=]  [...]
```

Height `header`, side padding 8, 8 between groups, 4 between the controls at the right.

| Part | Spec | Does |
|---|---|---|
| Sidebar toggle | Icon button `sidebar`; pressed look while the sidebar is open. | Mod+B |
| Project | `ui`, `text_muted`. | Click: a menu with "New session here", "Show in the file manager", "Copy path". |
| Separator | `chevron_right` at 12, `text_disabled`. | |
| Session title | `ui_strong`, `text_strong`, cut with an ellipsis; "New session" until the session has a title. | Double click, or Enter with focus on it: rename in place (a small field; Enter saves, Esc cancels). |
| View switch | Segmented control: "Rich" (`chat`), "Terminal" (`terminal`). | F2 (6.2) |
| Changes chip | Shown when the session has changed files: `+18` in `diff_add` and `−4` in `diff_del`, `code_small` at weight 500, in a ghost button `control` high. | Opens the inspector on Changes; closes it when it is already there. Mod+Shift+D |
| Inspector toggle | Icon button `inspector`; pressed look while open. | ⌥⌘B, Ctrl+Shift+B |
| More | Icon button `more`. | Menu: Rename, Copy resume command (`low --resume <id>`), Export…, Archive, and after a separator Delete… |

With no session selected the header holds only the sidebar toggle and the word LOW.

#### 6.1.3 Transcript

The scrolling part of the chat area. The column has 16 above its first block and 16 below
its last. Blocks are those of 5.19 to 5.21, in the order of the session's cells.

- The apps hold a window of the session: the last 200 cells (100 in low-memory mode) and
  any earlier pages the user loaded (5.19, "Earlier messages").
- While a session attaches, after 150 ms: three skeleton blocks.
- Following and "Jump to latest": 7.6.
- A session with no messages shows the new-session state (6.12).
- Text in a block can be selected with the pointer and copied. A selection does not cross
  blocks; "Copy message" and "Copy reply" cover the whole.
- With keyboard focus in the transcript: Up and Down move between blocks (the focused
  block has the focus ring); Enter or Space runs its main action (open a tool row, focus
  an approval card's first button); Page Up, Page Down, Home and End scroll; Alt+Up and
  Alt+Down jump to the previous and next user message.

#### 6.1.4 Dock

Below the transcript, in the same column, bottom-up: 8 of space; the chat status line
(5.18); the composer (5.17); the plan strip when there are to-dos; queued messages when
there are any. The "Jump to latest" pill floats 12 above the dock.

#### 6.1.5 Inspector

Four tabs: **Changes** (badge: number of changed files), **Plan** (badge: "3/5"),
**Context**, **Model**. Each is in the palette; Changes also has its own key (7.1). The
inspector's width and tab are remembered.

**Changes.** What this session did to files, measured from each file's content before the
session first touched it.

```
+------------------------------------------+
| 2 files changed  +42 -4      [Revert all…]|  36
| [M] src/lexer.rs                 +18 -4   |  file rows 32; six at most, then the list scrolls
| [A] tests/lexer_peek.rs          +24      |
+------------------------------------------+
| src/lexer.rs             (c) (cp) (^) (<) |  file header 36, fill `surface`
+------------------------------------------+
| @@ -40,8 +40,10 @@ impl Lexer {           |
|  41      pub fn peek(&mut self) -> …      |  diff view, one number column, fills the rest
|  43 -        let tok = self.next()?;      |
|  43 +        let tok = self.scan()?;      |
+------------------------------------------+
| [ ] Mark as reviewed       0 of 2 reviewed|  40
+------------------------------------------+
```

- Summary row: "2 files changed" in `small` at weight 500, the totals in `code_small`, and
  at the right a small ghost button "Revert all…".
- File rows (5.13). Selecting one asks the engine for its diff (`Op::FileDiff`) and shows
  it below. The first file is selected when the tab opens. While the diff is on its way,
  after 150 ms: skeleton lines. If it fails: "Could not load the diff." and "Try again".
- File header: the path in `code_small` at weight 500, cut in the middle; then small icon
  buttons: `chat` "Comment to the agent", `copy` "Copy path", `external` "Open the file",
  `undo` "Revert this file".
- Diff view (5.23) on `surface`.
- Foot: a checkbox "Mark as reviewed" for the shown file and, at the right, "0 of 2
  reviewed" in `small` `text_muted`. The mark is the user's own note; it is kept with the
  window state and cleared when the file changes again.
- When a shown file changes again, the diff is asked for again and stays scrolled where it
  was if that line still exists.
- Empty: the `diff` icon, "No changes yet", "Files this session edits appear here."

Reverting and commenting are described in 6.9.

**Plan.** "3 of 5 done" and a progress bar (padding 12), then the to-do list (5.24). In
plan mode, a neutral line under the list: "Plan mode: nothing is changed until you approve
a plan." Empty: the `plan` icon, "No plan yet", "When LOW makes a to-do list for a task,
it appears here."

**Context.** What fills the model's window, and what reading it costs.

```
Context                                         epoch 2
[==========|                             :       :     ]     bar 8 high
18.2K of 64K tokens · 28 %
Warns at 70 % · compacts at 90 %

Tool results          9.1K  ============
Replies               3.9K  =====
Tool definitions      2.2K  ===
System prompt         1.6K  ==
Memory and summary    0.9K  =
Your messages         0.5K  =

Cached on the server            17.9K
Reading speed                   118 tok/s
Re-reading everything           about 2.5 min
Free                            45.8K
Kept for the reply              8K

Pins
 1  Always run cargo fmt before finishing        [x]

[Compact…]  [Clear…]  [Reload memory files]  [Full report]
```

- The bar is the context meter at full width, 8 high, with its two marks. Categories and
  facts as in the context popover (5.18); facts are rows with the label in `small`
  `text_muted` and the value at the right, tabular. Reading facts are shown for local
  models only.
- Pins: each pinned note with its number and a small `close` icon button ("Unpin"), which
  sends `Command::Unpin`. Until the list of pins is available to the apps (11.4), this
  section reads "Pinned notes are listed in the full report."
- "Compact…" opens a popover: "Compact the conversation? LOW writes a summary and carries
  on from it. Re-reading everything now would take about 2.5 min; after compacting it
  takes less." Buttons "Cancel" and "Compact" (`Command::Compact`). The price is the
  meter's `full_reread_secs`; for cloud models the sentence about time is left out.
- "Clear…" opens a popover: "Start fresh in this session? The conversation leaves the
  model's context. Files are not touched." "Cancel", "Clear" (`Command::Clear`).
- "Reload memory files" sends `Command::MemoryReload`. "Full report" sends
  `Command::ContextReport`; the report arrives as a block in the transcript.
- While a turn runs these commands wait for it to end; the buttons show that in their
  tooltip.

**Model.** What the session runs on.

- Card "Model": the name in `ui_strong`; a quiet chip with the provider; the effort. For a
  local model: a state chip ("Ready", "Loading", "Stopped", "Could not load"); a line in
  `small` `text_muted`, "port 51234 · 64K context · q8_0 KV cache"; the memory-fit bar
  (5.10); "Reads 118 tok/s" and "Writes 12.4 tok/s"; "1 other session is waiting for this
  model" when that is so; buttons "Open the model manager" and a ghost "Stop model". For a
  cloud model: where the key comes from ("Key in the keychain"), the window LOW uses, and
  the session's cost.
- Disclosure "Server log" (local models): the last 50 lines in `code_small` `text_muted`
  on a `surface` card at most 240 high, and a ghost button "Open the log file".
- Card "This session": rows of label and value: turns; requests; tokens read, with how
  many came from cache and how many were written to it ("48.9K · 48K from cache · 0.9K
  written to cache"); tokens written; reasoning tokens, when above 0; time spent reading,
  writing and in tools; cost, in the words of 7.9 by who pays (`Status.billing`: "$0.042",
  "$0.042 · 3 requests have no price", "No price for this model", "Included in your
  ChatGPT plan", "Local"); price ("$4 in / $20 out per million tokens · as of 29 Nov
  2026", when `Status.price` is there); started; folder; session id (mono, with a small
  `copy` button). Ghost buttons "Copy resume command" and "Open in Usage" (this session's
  drill-down, 6.13).

### 6.2 Terminal view

LOW's terminal program is a complete interface of its own. The terminal view puts that
real interface, the same code, inside the chat area for people who prefer it. It is a way
of looking at one session, chosen per session.

```
+--------------+------------------------------------------------+----------------------+
| SIDEBAR      | [=] api-server > Fix flaky…  [Rich|TERMINAL] … | Changes Plan Context |
| (unchanged)  +------------------------------------------------+----------------------+
|              |  8 padding                                     | INSPECTOR            |
|              |   LOW  local/bonsai-2.5-27b · ~/code/…    ask  | (unchanged, live)    |
|              |  › The parser test tokens_after_comment fails… |                      |
|              |    ▸ read tests/parser.rs:1-150                |                      |
|              |      └ ✓ 150 of 212 lines · 1432 tok           |                      |
|              |  ┌ Allow edit tests/parser.rs? ─────────────┐  |                      |
|              |  │ [y] yes  [a] always  [n] no  [esc] stop  │  |                      |
|              |  └──────────────────────────────────────────┘  |                      |
|              |  ┌ message ─────────────────────────────────┐  |                      |
|              |  └──────────────────────────────────────────┘  |                      |
|              |   ctx ███░░░░░░░░░ 18.2K/64.0K 28% · cached…   |                      |
+--------------+------------------------------------------------+----------------------+
```

**What it replaces.** The chat area: transcript, queued messages, plan strip, composer,
chat status line and the "Jump to latest" pill. The terminal program draws its own
versions of all of these.

**What stays, unchanged and live.** The sidebar with its states; the header with the
title, the view switch, the changes chip and the inspector toggle; the inspector and all
four tabs, fed by the same session; session and app banners; toasts and notifications; the
command palette; every other route. Nothing outside the chat area ever looks like a
terminal.

**The switch.**

- The segmented control in the header: "Rich" and "Terminal". The selected segment is the
  current view. Tooltip: "Terminal view" with the keycap F2.
- F2 toggles, from anywhere in the window.
- The palette: "Switch to the terminal view" / "Switch to the rich view".
- Typing `/gui` in the terminal view returns to the rich view. Quitting the terminal
  program there (`/quit`, Ctrl+D, Ctrl+C on an empty prompt) also returns to the rich
  view; it never closes the session or the app.
- Settings › General › "Default view" sets the view new sessions start in (rich by
  default). `low-app --terminal` makes Terminal the default for that run. Neither hides
  the panes.
- The switch is immediate (no transition), works in the middle of a turn, and loses
  nothing: both views are fed by one engine session. The view of each session is
  remembered. Text typed but not sent is carried across.

**The grid.**

- It fills the chat area below the header, 8 in from each side, on `background`.
- Font: the `term` token, 13 pt monospace (Hack in egui, SF Mono on macOS), times the text
  size setting. A cell is the font's advance wide and its row height tall. Columns and rows
  are what fits: `floor((width − 16) / cell width)` by `floor((height − 16) / cell
  height)`. The mockup's grid is 100 x 54.
- Resizing the area re-flows the terminal program at the new size, at most 10 times a
  second while a drag lasts.
- Colours: the terminal program draws with the same theme. Cells with default colours use
  `text` on `background`; selection is `selection`.
- Cursor: a filled block in `text` when the grid has keyboard focus, an outline when it
  does not. There is no focus ring around the grid; the cursor is the indicator.
- It is redrawn only when the session, its size or the input changed, at most 25 times a
  second, and at most 8 times a second for the terminal program's own spinner.

**Input.**

- With focus in the grid, every key goes to the terminal program, except the app's global
  keys (marked G in 7.1), which the app takes first. On macOS every Cmd chord stays with
  the app. So Enter, Esc, Tab, Shift+Tab, Ctrl+T, Ctrl+O, Ctrl+C, Ctrl+D and the arrows
  mean what they mean in a terminal.
- Approvals and questions are answered in the terminal program's own prompt (`y`, `a`,
  `n`, `esc`, a digit). The rich view's approval keys do not apply here.
- Text from an input method appears at the cursor while it is composed, underlined, and
  is sent when committed.
- Pointer: the wheel scrolls the terminal program's transcript, 3 lines a notch. A drag
  selects cells in reading order. Mod+C copies when there is a selection (without one, on
  Windows and Linux, Ctrl+C goes to the terminal program). Mod+V pastes as one paste.
  The context menu: Copy, Paste, Select all, Switch to the rich view.
- Files dropped on the grid are pasted as `@path` mentions.

**States.** Attaching: an empty grid. Engine down: the grid keeps its last picture and the
session banner explains (6.11). A window too small for 20 x 5 cells shows the rich view's
empty frame with the words "Make the window larger for the terminal view".

**Limits, stated in Settings next to "Default view".** Screen readers get the grid as one
block of text and are not told about changes; the rich view is the accessible one. Input
methods, wide characters and selection work but are simpler than in a terminal emulator.

### 6.3 Onboarding

Shown on the first launch without a config, in the main window, with no sidebar. Three
steps: Welcome, Model, Project.

```
+--------------------------------------------------------------------------------+
| (logo) LOW            (1) Welcome -- (2) Model -- (3) Project     Skip for now |  44
+--------------------------------------------------------------------------------+
|                      Where should the model run?                               |  32 above
|                      You can change this later in Settings.                    |
|                      [On this computer] [Cloud API key] [A server I run]       |  column 640
|                      ( detail of the chosen path )                             |
+--------------------------------------------------------------------------------+
|                                                          [Back]  [Continue]    |  56
+--------------------------------------------------------------------------------+
```

- **Top band**, 44 high, a `border_subtle` line below: the mark and "LOW" at the left;
  the stepper centred; a ghost button "Skip for now" at the right.
- **Stepper**: per step a circle 18 across and a label in `small` at weight 500, joined by
  lines 24 long. Done: `check` in `accent`, outlined in `accent`. Current: filled `accent`,
  number in `on_accent`, label `text_strong`. Later: outlined in `border_strong`,
  `text_muted`. Done steps can be clicked to go back.
- **Column**, 640 wide, centred, starting 32 below the band; 12 between its blocks, 16 in
  forms. The title is `title` type; one line of `ui` `text_muted` under it.
- **Bottom band**, 56 high, a line above: "Back" (secondary) and the main button (primary,
  large), right-aligned to the column. Enter presses the main button; Esc goes back.

**Step 1, Welcome.** The block is centred vertically: the mark at 40 in `accent`;
"Welcome to LOW"; two lines in `body` `text_muted` ("An agent that reads, edits and runs
code in your project. Built for ordinary computers."); a card of three rows, each an icon
and a sentence (`laptop` "Runs models on this computer, or in the cloud with your own
key"; `shield` "Asks before it edits files or runs commands"; `eye_off` "No telemetry.
Requests go only to the providers you set up."); a large primary button "Get started".
No bottom band.

**Step 2, Model.** Three radio cards in one row, equal widths, 12 apart, each with an icon,
a title and one line: "On this computer" (private, free, slower), "Cloud API key" (ChatGPT
plan, or an API key: Claude, OpenAI, OpenRouter), "A server I already run" (Ollama, LM
Studio, llama-server). A line
that does not fit wraps and all three cards grow together. Under them, the detail of the
chosen card.

*On this computer.*

1. A card with two rows. First: `chip`, "This computer: 16 GB memory, Apple M5, about
   10.6 GB usable for models". Second: the state of llama.cpp: `check` in `success`,
   "llama.cpp found: version b6123" and its path in the mono font, and a ghost "Check
   again"; or, when it is missing, the `alert` icon in `warning`, "llama.cpp was not
   found. Local models need its llama-server program.", and the buttons "How to install",
   "Locate…", "Check again".
2. A card listing models as radio rows 48 high: the name in `ui_medium` over a description
   in `small` `text_muted`; the file size (a column 56 wide, right-aligned, tabular); the
   fit chip (72); the context it would get (72, `small` `text_muted`). The model LOW would
   pick has an accent chip "Suggested" and is selected. Models that do not fit are listed
   last, cannot be selected, and say why: "Needs 14.6 GB; this computer has 10.6 GB for
   models." The last row, 40 high: "Other: a Hugging Face repository or a .gguf file",
   with a chevron; it opens a field and a "Choose a file…" button in place.
3. Once a model is chosen and "Continue" is pressed, or at once with the "Download"
   button in the row, a card for the download: the file name in the mono font, "Pause" and
   "Cancel" (small), a progress bar, "2.1 of 3.4 GB · 14 MB/s · about 4 min left", and
   "You can continue while it downloads."

| State | Shown |
|---|---|
| Looking at the machine | Skeleton rows in both cards; "Looking at this computer". |
| No connection | A warning banner in the column: "No connection. Models cannot be downloaded now." Fit chips read "Unknown". |
| Nothing fits | In place of the list: "No suggested model fits in 3.1 GB. A cloud key or a server on another machine will work." |
| Download paused, verifying, failed, finished | As the download rows of 6.5. |

*Cloud API key.*

1. A card of radio rows: ChatGPT plan (first and chosen by default; "Sign in with your
   ChatGPT account; no API key"), Anthropic, OpenAI, OpenRouter. The ChatGPT plan replaces
   items 2 to 5 with the card below.
2. "API key": a secret field with an `eye` button; help: "Stored in the system keychain.
   Never written to config.toml." If the provider's environment variable is set, the
   field is replaced by "Using ANTHROPIC_API_KEY from your environment" and a ghost
   "Use a different key".
3. A "Test" button and its result beside it: nothing yet; the spinner glyph and "Testing";
   `check` in `success` and "Key works · 14 models"; or the `error` icon and the
   provider's answer in `error` ("401: the key was rejected").
4. "Model": an outlined picker 320 wide with the provider's models, enabled after a test
   that passed.
5. A line "Where do I get a key?" with the `external` icon; it opens the provider's site.

"Continue" is enabled once a key has passed its test.

*ChatGPT plan* (Sign in with ChatGPT; the words are OpenAI's guidelines and never "Codex",
"Sign in with OpenAI" or "Powered by").

1. A padded card: "Use your ChatGPT plan" in `ui_medium`; "Complete eligible AI requests in
   LOW with usage included in your ChatGPT plan or credits balance. LOW is free and adds no
   charge." in `small` `text_muted`; a large primary button "Continue with ChatGPT" (text
   only until OpenAI's approved mark is in the icon set).
2. Pressed, it starts a `sign_in` job. The page the job reports (an address on this
   computer that holds no token) opens in the system browser once per job; the card says
   the spinner glyph and "Finish signing in in your browser.", with "Open the page again"
   (small) and "Cancel" (ghost small). Cancel stops the job and says nothing.
3. Signed in: `check` in `success` and "Signed in as ada@example.com". Signed in without
   plan use: "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW.
   Enable it, or use an API key." in `warning` and a primary "Enable ChatGPT plan usage"
   (the sign-in again with the consent page). Expired: "Your ChatGPT sign-in has expired or
   was disconnected. Sign in again." in `error`.
4. A sign-in that fails shows the job's sentence as it is, in `error` with the `error`
   icon, and a ghost "Register again" beside the button (a fresh registration).
5. "Model": the outlined picker, 320 wide, with the plan's models by their display names
   (the slug is saved: `chatgpt/<slug>`), enabled once they are listed; the first listed is
   chosen.
6. A line "Manage usage" with the `external` icon; it opens ChatGPT's usage settings.

"Continue" is enabled once signed in with plan use and a model is chosen. The first
sign-in that allows plan use opens a dialog over the app, once: "You're using your
ChatGPT plan", "Eligible AI requests in LOW use your ChatGPT plan. You can manage usage in
ChatGPT settings.", and "Got it".

*A server I already run.*

1. Preset chips, 28 high: "Ollama 127.0.0.1:11434", "LM Studio 127.0.0.1:1234",
   "llama-server 127.0.0.1:8080", "Custom". A preset fills the address.
2. "Server address" field; "API key" field with the placeholder "Only if the server needs
   one".
3. A "Detect" button and its result: "Ollama · 4 models"; or in `error`, "Nothing answers
   at this address"; or "It answers, but lists no models: type the model's name".
4. A card of the server's models as radio rows; or a text field for the name.
5. "Context window", a number field in tokens, with help "Used when the server does not
   report it."

**Step 3, Project.** Title "Open a project"; "LOW works inside one folder at a time."

1. A drop area: a card 96 high with a 1 pt dashed `border_strong` outline, the `folder`
   icon, a primary button "Choose a folder…", and "or drop a folder here".
2. When the terminal program was used before: a card "Found from the terminal", rows 40
   high with a checkbox, the folder's name, its path in `code_small` `text_muted`, and
   "last used 2 days ago" at the right.
3. "How much should LOW ask before acting?": three radio cards, stacked 8 apart: "Ask
   first" (edits and commands ask before they run; chip "Recommended"; selected), "Accept
   edits" (file edits inside the project run without asking; commands still ask), "Plan
   only" (read-only: LOW proposes and you decide).

The main button is "Start", enabled once a folder is chosen or ticked.

**Finishing.** LOW writes the config, stores the key, adds the projects, and opens the
workspace with a new session in the first project. If the download is still running, a
neutral session banner says "granite-4.2-8b is downloading (62 %). Your first message is
sent when it is ready.", and the composer accepts text. "Skip for now" opens the
workspace with a neutral app banner "No model is set up." and a button "Set up a model";
the composer is disabled until one is.

Below 720 of width the three choice cards stack.

### 6.4 Settings

```
+----------------------+---------------------------------------------------------+
| < Back to sessions Esc| Providers                                               |
| [(search) Search…   ] | Where models come from. Keys are kept in the system…    |
|  General              | +-----------------------------------------------------+ |
|  Appearance           | | Anthropic                     [Test][Replace][Remove]| |
|  Providers        <   | | (v) Key in the keychain · last tested today          | |
|  Local models         | +-----------------------------------------------------+ |
|  Permissions          | | OpenAI                                    [Add key]  | |
|  Keybindings          | +-----------------------------------------------------+ |
|  Context              | [+ Add an OpenAI-compatible server]                     |
|  Projects             |                                                         |
|  Advanced             | Defaults                                                |
|  About                | | Default model               [anthropic/claude-… v] |  |
+----------------------+---------------------------------------------------------+
   220, fill `sidebar`       padding 32, column at most 680
```

- **Navigation**: 220 wide, padding 8, rows 28 with an icon: General (`settings`),
  Appearance (`contrast`), Providers (`key`), Local models (`chip`), Permissions
  (`shield`), Keybindings (`keyboard`), Context (`context`), Projects (`folder`), Advanced
  (`terminal`), About (`info`). Above them, in the egui app, "Back to sessions" with
  `chevron_left` and the keycap Esc; then a small search field. Search filters by the
  words of sections and rows: sections without a match are `text_disabled`, and matching
  rows get the `accent_soft` layer for as long as the query stands.
- **Content**: padding 32; a column of at most 680; 16 between blocks. A section starts
  with its name in `title` type and one or two lines in `ui` `text_muted` (at most 560
  wide). Settings are settings rows (5.13) in cards; a group of cards has a `subheading`
  title.
- **Saving.** Every change applies at once and is written in place, keeping the user's
  comments. There is no Save button. If the write fails, an error banner at the top of the
  content says why and the control returns to its old value.
- On macOS this is the native Settings window (9), 780 x 560 at least, with the same
  navigation and content and no "Back" row.

**General.**

| Row | Control | Stored as |
|---|---|---|
| Default view | Segmented: Rich, Terminal. Help: the terminal view's limits (6.2). | `[app] default_view` |
| When LOW starts | Picker: "Reopen the last sessions", "Start with a new session". | `[app] on_start` |
| Send with | Segmented: Enter, Mod+Enter. | `[app] send_key` |
| Notify when a session finishes / needs approval or asks / fails / a download finishes | Four toggles, all on. | `[app.notify]` |
| Only when LOW is in the background | Toggle, on. | `[app.notify] background_only` |
| Play a sound | Toggle, off. | `[app.notify] sound` |
| The `low` command | "Installed at /usr/local/bin/low", or a button "Install…". | n/a |
| Check for updates | A button "Check now" (no picker: LOW never checks on its own). Help: "LOW asks its releases page only when you click." Disabled, with "LOW has no public address yet.", while the build has no releases address. | `[app] check_updates` (only `"never"`) |

**Appearance.**

| Row | Control | Stored as |
|---|---|---|
| Theme | A grid of theme cards, 148 x 92, each a still preview drawn in that theme's own colours (a `background` field, a `surface` bar, two lines of `text`, an `accent` dot), its name below. The built-in four, then themes from the themes folder. Selected: a 2 pt `accent` outline. A ghost button "Open the themes folder". With `NO_COLOR` set: a neutral banner "NO_COLOR is set: the mono theme is used." | `ui.toml` `theme` |
| Follow the system's light or dark setting | Toggle, off. On: two pickers, "Light theme" and "Dark theme". | `[ui] follow_system`, `theme_light`, `theme_dark` |
| Density | Segmented: Comfortable, Compact. | `[app] density` |
| Text size | Segmented with six steps: 85 %, 92 %, 100 %, 110 %, 125 %, 150 %. | `[app] text_scale` |
| Wide transcript | Toggle, off: the column is 960 instead of 760. | `[app] wide_transcript` |
| Show reasoning | Toggle. | `ui.toml` `show_thinking` |
| Tool steps | Picker: Grouped, Each on its own row, Open. | `[app] tool_steps` |
| Wrap code | Toggle, off. | `[app] wrap_code` |
| Reduce motion | macOS: follows the system, shown as a fact. Elsewhere: toggle. | `[app] reduce_motion` |
| Low-memory mode | Picker: Automatic, On, Off. Help: what it turns off (10.3), and the current state: "On: this computer has 8 GB of memory." | `[app] low_memory` |

**Providers.** As in `mockups/settings-providers.html`.

- A card with one row per provider, 52 high: the name in `ui_medium`; a status line in
  `small` with a glyph; actions at the right as small buttons.

  | Provider state | Status line | Actions |
  |---|---|---|
  | Key stored | `check` in `success`, "Key in the keychain · last tested today" | Test, Replace, Remove (ghost danger) |
  | Key from the environment | "Key from OPENROUTER_API_KEY in your environment", and a quiet chip "Environment" | Test |
  | No key | "No key" | Add key |
  | Editing a key | The row grows: a secret field with `eye`, "Save and test" (primary, small), "Cancel" (ghost), the help line, and the test's state at the right | n/a |
  | Local server found | `dot` in `success`, "127.0.0.1:11434 · running · 4 models" | Refresh |
  | Custom server | Its address; a quiet chip "OpenAI-compatible"; when it does not answer, the `error` icon and "not reachable" in `error` | Edit, Retry, Remove |
  | ChatGPT, signed in | A quiet chip "ChatGPT plan"; `check` in `success`, "Signed in as ada@example.com" (a slot other than `chatgpt` adds its id: "ada@example.com (chatgpt-work)") | Manage usage (ghost), Sign out (ghost danger) |
  | ChatGPT, plan use off | `alert` in `warning`, "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. Enable it, or use an API key." | Enable ChatGPT plan usage (primary), Sign out |
  | ChatGPT, expired | `error` in `error`, "Your ChatGPT sign-in has expired or was disconnected. Sign in again." | Continue with ChatGPT (primary), Register again (ghost) |
  | ChatGPT, signed out | "Not signed in"; after a sign-out OpenAI did not confirm, under it in `warning`: "Signed out on this computer. OpenAI did not confirm it; you can disconnect LOW in ChatGPT settings." | Continue with ChatGPT, Register again |
  | ChatGPT, signing in | The spinner glyph and "Finish signing in in your browser." | Open the page again, Cancel (ghost) |

  Until the built-in `chatgpt` slot has been signed in to, a padded card above the rows
  offers it: "Use your ChatGPT plan", the line of the onboarding card, and "Continue with
  ChatGPT". A failed sign-in's sentence shows under the card or row in `error`. The rows
  say who is signed in and where the tokens are kept, never a token.
- A secondary button with `plus`: "Add another ChatGPT account". It opens a padded row with
  a field "Account name" (placeholder `chatgpt-work`; help: "A name for the account in
  config.toml, such as chatgpt-work. Requests use the account of the model you choose; LOW
  never switches accounts by itself."), "Save and sign in" (primary, small) and "Cancel"
  (ghost). The name takes letters, digits, `-` and `_`, and not a built-in or existing
  provider id ("Type a name.", "Use letters, digits, - and _ only.", "<name> is taken
  already." under the field). Saving writes `providers.<name>.type = "chatgpt"`, reads the
  accounts again, and signs in to that slot only; a write that fails says why under the
  field.

- A secondary button with `plus`: "Add an OpenAI-compatible server". It adds an open row
  with fields for a name, the address, an optional key, and models with their context
  windows.
- "Defaults": "Default model" (used for new sessions) and "Default effort" (how hard the
  model thinks, when it can be set), each with an outlined picker 220 wide.
- A line in `small` `text_muted`: "Saved to config.toml in place; your comments are
  kept.", and a ghost button "Open config.toml".

**Local models.**

| Row | Control | Stored as |
|---|---|---|
| llama-server program | The path, read-only, with its state under it ("version b6123", or "not found" in `warning`); a button "Locate…". | `local.server_binary` |
| Keep models loaded | Picker: "Until LOW quits", "Always". | `local.keep_alive` |
| Port | Picker: Automatic, Fixed; with Fixed, a number field. | `local.port` |
| Memory kept free for the system | Number field, MiB. | `local.gpu_headroom_mib` |
| Models folder | The path, and "Open". | n/a |
| Hugging Face token | A fact: "HF_TOKEN is set in your environment", or "Not set. Only gated repositories need it." | n/a |

A secondary button: "Open the model manager".

**Permissions.**

- "Default mode": three radio cards (Plan, Ask, Accept edits) with the descriptions of the
  mode picker (5.17). Under them: "Auto mode is offered when the sandbox is on and its
  check passes; otherwise only when LOW is started with `--dangerously-auto`." Stored as `permissions.default_mode`.
- "Rules": three cards, "Allow", "Ask first", "Deny". Each lists its rules as rows 32
  high, the rule in `code_small`, a small `trash` icon button at the right; the last row
  is a field (mono, placeholder `bash(cargo test*)`) and an "Add" button. A rule that does
  not parse leaves the field in its error state with the parser's message. Above the
  cards, in `small` `text_muted`: "A rule is tool(pattern). * matches anything. Deny wins
  over ask, and ask wins over allow." Stored as `permissions.allow`, `ask`, `deny`.
- "Folders LOW may also write to": rows of paths with a remove button, and "Add a
  folder…". Stored as `permissions.add_dirs`.
- "Always protected", a card with no controls: "~/.ssh, ~/.aws, ~/.gnupg, the keychain and
  similar stores cannot be read or written, whatever the rules say. A .env file always
  asks unless a rule names it."

**Keybindings.** A search field; then a table grouped as in 7.1 (General, Session,
Composer, Approvals): the action's name, its shortcut in a capture field (5.6), and a
small `undo` icon button ("Reset") on rows that differ from the default. A ghost danger
button "Reset all…" at the end. Stored as `[keys]`, and shared with the terminal program
where the action exists there.

**Context.**

| Row | Control | Stored as |
|---|---|---|
| Compact automatically | Toggle, on. Off: LOW only suggests it. | `context.auto_compact` |
| Warn at | Number, %. | `context.warn_pct` |
| Compact at, local models | Number, %. | `context.compact_pct_local` |
| Compact at, cloud models | Number, %. | `context.compact_pct_cloud` |
| Longest tool result, local models | Number, seconds of reading. Help: "Output is cut to what the model reads in this time, between 600 and 4,000 tokens. The rest is saved to a file the model can page through." | `context.max_read_secs_per_result` |
| Longest tool result, cloud models | Number, tokens. | `context.cloud_result_cap` |
| Largest window for cloud models | Number, tokens. | `context.cloud_max_tokens` |
| Memory files | Editable list of file names. | `memory.files` |
| Memory budget, local / cloud | Two numbers, tokens. | `memory.budget_local`, `budget_cloud` |

**Projects.** A card of rows, one per project: the `folder` icon, the name (double click
to rename), the path in `code_small` `text_muted`; toggles "Trusted" (the project's own
rules and commands apply) and "Pinned"; a `more` menu with "Show in the file manager" and
"Remove from LOW" ("The folder and its files are not touched."). A missing folder shows
the `alert` icon and a "Locate…" button. Below: "Add a project…".

**Advanced.**

| Row | Control |
|---|---|
| Renderer (egui app) | Picker: Automatic, OpenGL, wgpu. "Takes effect when LOW restarts." |
| Files | Rows with an "Open" button: config.toml, the themes folder, sessions and logs. The credentials file is named but never opened or shown. |
| Engine | "Running", and a button "Restart the engine". |
| Fall back to another Claude model after a refusal | Toggle (`anthropic.fallbacks`). |
| Diagnostics | "Copy diagnostics": what `low doctor` prints. |
| Setup | "Run setup again": opens onboarding. |

**About.** The mark and LOW, the version, "MIT or Apache-2.0"; links that open in the
browser (Documentation, Source, Report a problem); "No telemetry. Requests go only to the
providers you set up, and to Hugging Face when you download a model."; a disclosure with
the licences of bundled components.

### 6.5 Model manager

The `models` route (4.2). The sidebar stays; the page takes the rest.

```
+--------------+---------------------------------------------------------------------+
| SIDEBAR      | [=] Local models           [Installed 2|Catalog|Downloads 1|Running 1]|  44
|              +---------------------------------------------------------------------+
|              |   (chip) This computer  16 GB memory · Apple M5 · 10.6 GB…  [Check]  |  column 880
|              |   +---------------------------------------------------------------+ |
|              |   | bonsai-2.5-27b  (Running) (Default)   [Stop][Benchmark][Details]| |
|              |   | Ternary-Bonsai-2.5-27B-Q2_0.gguf · 7.7 GB on disk · port 51234… | |
|              |   | Memory                                          7.9 of 10.6 GB | |
|              |   | [====== weights ======|== KV ==|c|                           ] | |
|              |   | Reads 118 tok/s     Writes 12.4 tok/s     Sessions 2 · 1 waiting| |
|              |   +---------------------------------------------------------------+ |
+--------------+---------------------------------------------------------------------+
```

- **Page head**, `header` high: the sidebar toggle, "Local models" in `subheading`, and at
  the right a segmented control with the four views and their counts.
- **Body**: padding 24, one column of at most 880, 16 between blocks.
- **Machine card**, on every view: `chip`, "This computer" in `ui_medium` `text_strong`,
  then "16 GB memory · Apple M5 · 10.6 GB usable for models · llama.cpp b6123" in `ui`
  `text_muted`, and a small ghost button "Check again" with `refresh`. While probing: the
  spinner glyph and "Looking at this computer". llama.cpp missing: the card becomes a
  warning banner with "How to install", "Locate…", "Check again".

**Installed.** Downloads in progress first, as download rows in a card. Then one card per
installed model (padding 16, 12 between its parts):

- Title row: the model's id in `subheading`; chips: "Running" (ok, `ring_dot`), "Loading"
  (accent, `half_ring`), "Could not load" (err); "Default" (quiet); for a stopped model its
  fit chip. At the right, small buttons:

  | State | Buttons |
  |---|---|
  | running | Stop · Benchmark · Details (with a chevron; goes to Running) |
  | stopped | Run (primary, `play`) · Benchmark · Make default (ghost) · Remove… (ghost danger) |
  | loading | Cancel |
  | failed | Try again · Details |

- Meta line in `small` `text_muted`: the file, its size on disk, and for a running model
  the port, the context and the KV cache type; for a stopped one what it would use:
  "would use 3.1 of 10.6 GB at 64K context".
- Running: the memory-fit bar (5.10). Stopped: the thin plan bar.
- Running: under a `border_subtle` line, three facts side by side, each a label in `micro`
  `text_muted` over a value in `ui_medium`: "Reads 118 tok/s", "Writes 12.4 tok/s",
  "Sessions 2 · 1 waiting".

"Stop" on a model that sessions are using asks first, in a popover: "2 sessions use this
model. A running turn is interrupted." "Remove…" opens a dialog: "Remove granite-4.2-3b?
The 1.9 GB file is deleted from this computer." with a solid danger button. "Benchmark"
measures reading and writing speed; the button shows the spinner glyph meanwhile, and the
facts update.

At the end: secondary buttons "Add from Hugging Face…" and "Add a .gguf file…", and "Files
are kept in ~/.local/share/low/models." in `small` `text_muted`. Empty: the `chip` icon,
"No local models yet", "Pick one from the catalog. LOW chooses the file that fits this
computer.", a primary "Browse the catalog" and a secondary "Add a .gguf file…".

**Catalog.** A card listing the suggested models, smallest first. Each row is 48 high:

| Column | Width | Content |
|---|---|---|
| Disclosure | 16 | chevron |
| Name | fills | the name in `ui_medium`, over what it is in `small` `text_muted` |
| Licence | 80 | quiet chip |
| Size | 84, right-aligned | "from 3.0 GB", tabular |
| Fit | 76 | fit chip, from the quick estimate; after the row was opened, from the real files |
| Action | 104, right-aligned | "Download" (small secondary: the recommended file); or `check` and "Installed"; or the spinner glyph and "Downloading" |

Opening a row reads the repository's file list (meanwhile: the spinner glyph and "Reading
the file list") and shows it in an inset table (40 in from the left, 12 from the right
and bottom; 1 pt `border_subtle`; radius `r.sm`; fill `background`): a head row and file
rows 28 high with a radio (a `check` when installed), the file in `code_small`, its size,
and how it would run: a glyph and "Fits · 64K context · q8_0 KV". The file LOW recommends
has an accent chip "Recommended". The table's foot: a small primary button "Download
6.0 GB" for the selected file and, in `small` `text_muted`, why the recommended file is
recommended.

Models whose smallest file cannot fit are folded into a last row, 40 high: "5 larger
models are hidden: they need more memory than this computer has.", a "Too big" chip, and
a ghost "Show". Shown, their Download button is disabled with the reason in its tooltip.

"Add from Hugging Face…" opens a dialog with one field ("Repository or file address") and
"Look up"; the answer is the same file table, then "Download". "Add a .gguf file…" opens
the file chooser, then a dialog with the file's plan (thin fit bar, verdict) and "Add".

**Downloads.** A card of rows; 74 high with a bar, 60 without. Left: the file name in
`code_small` at weight 500 and the percentage; the progress bar; a line of facts. Right, a
column 128 wide with small buttons.

| State | Bar and facts | Buttons |
|---|---|---|
| downloading | `accent`; "2.1 of 3.4 GB · 14 MB/s · about 4 min left" | Pause · Cancel |
| paused | `text_muted`; "Paused at 1.2 of 4.6 GB" | Resume · Cancel |
| waiting for a connection | `text_muted`; `clock`, "Waiting for a connection" | Cancel |
| verifying | full; the spinner glyph, "Checking SHA-256" | n/a |
| failed | `error`; the `error` icon, the reason, "The part already downloaded is kept." | Retry · Remove |
| finished | none; `check` in `success`, "Finished · 3.4 GB · added as local/granite-4.2-8b" | Start a session (ghost) |

Finished rows stay until LOW quits or "Clear finished" is pressed. Empty: "No downloads",
"Models you download from the catalog appear here."

**Running.** For each running model: its card as in Installed; then "Sessions using this
model", a card of rows 40 high with the session's status glyph, its title, its project in
`text_muted`, and at the right, in `small` `text_muted`, "Has the model · waiting for
approval" or "Waiting · will re-read 18K tokens, about 2.5 min" (a row opens its session);
then "Server log", a card with the last 50 lines in `code_small` `text_muted`, at most 240
high, and a ghost "Open the log file". Empty: "No model is running", "A local model starts
when a session needs it.", and a secondary "Show installed models".

Keys: Mod+Shift+M opens the route; Left and Right on the view switch; Esc returns to the
workspace.

### 6.6 Command palette

Mod+K, or Mod+Shift+P. A modal (4.3): 600 wide, at most 440 high, 96 below the top of the
window's content, radius `r.xl`, fill `overlay`, 1 pt `border`, `modal` shadow, over
`scrim`.

```
+----------------------------------------------------------+
| (search) com|                                       Esc  |  48, `body` type
+----------------------------------------------------------+
| Sessions                                                 |  group head 24
| (chat) Speed up zsh completion   dotfiles · finished     |  rows 36
| Actions                                                  |
| (ctx)  Compact the conversation        /compact  [enter] |  selected
| (copy) Copy the resume command                           |
| Commands                                                 |
| (term) /compact   summarise the conversation to free…    |
+----------------------------------------------------------+
| [^][v] to move   [enter] to run   Esc to close    > / …  |  28
+----------------------------------------------------------+
```

- **Input**, 48 high, side padding 14: the `search` icon, the query in `body` type, the
  keycap Esc at the right.
- **Results**, padding 4. A group head is 24 high (`micro`, `text_muted`). A row is
  `palette_row` high, side padding 10, radius `r.sm`: an icon 16 in `text_muted`; the
  title in `ui`, with the matched letters in `accent` at weight 600; a subtitle in `small`
  `text_muted`; at the right the action's shortcut as keycaps, or a command's name in
  `code_small`. The current row has the `selected` layer and an `enter` keycap.
- **Foot**, 28 high, `micro` `text_muted`: keycaps with "to move", "to run", "to close",
  and at the right "Type > for actions, / for commands".

**What it finds.**

| Group | Items | Limit |
|---|---|---|
| Sessions | Every session by title; the subtitle is its project and state. Opens it. | 5 |
| Actions | Everything in the keyboard map (7.1), plus: change model, set effort, set mode, switch theme, change density, text size, add a project, compact, clear, rewind the last turn, copy the last reply, copy the resume command, rename, archive, check for updates, restart the engine, and each settings section. | 8 |
| Commands | The slash commands, run in the current session. | 5 |
| Projects | By name. Starts a session there. | 3 |
| Settings | Single settings by their label. Opens the section with the row highlighted. | 3 |

With an empty query: "Recent" (the five sessions used before this one) and "Suggested"
(a session that needs the user, if any, first; then New session, the view switch, Changes,
Local models, Settings). A query starting with `>` shows actions only; with `/`, commands
only. Groups appear in the order above and are left out when empty; inside a group,
results are ranked by the fuzzy scorer. No result: one row, "Nothing matches 'xyz'".

An action that needs a choice continues in the palette: "Change model" replaces the list
with the models, and a chip in the input names the step ("Model"). Backspace in an empty
input goes back a step. Moving through themes previews each one.

Keys: Up, Down, Page Up, Page Down move; Enter runs the current row and closes; Esc
closes; the shortcut that opened it closes it.

**Session switcher.** Ctrl+Tab, held: a list 420 wide, centred like the palette, of the
nine most recently used sessions (status glyph, title, project). Each further Tab moves
down, Shift+Tab up; releasing Ctrl opens the current one. A quick Ctrl+Tab, released
within 150 ms, goes straight to the previous session and draws nothing.

### 6.7 Notifications

Something happened in a session the user is not looking at.

| Event | Operating-system notification | In the app |
|---|---|---|
| A session needs approval | "Approval needed" / "Fix flaky parser test (api-server): edit tests/parser.rs" | Warning toast with "Show"; sidebar glyph and line; badge |
| A session asked a question | "LOW has a question" / the session, and the question's first 80 characters | The same |
| A session finished | "Finished" / "Upgrade dependencies (api-server) · 6 files changed · 4 min" | Sidebar: unread |
| A session failed | "Session failed" / the session, and the error's first line | Error toast with "Show"; sidebar |
| A download finished | "Model ready" / "granite-4.2-8b (3.4 GB) is installed." | Success toast with "Start a session" |
| A download failed | "Download failed" / the file and the reason | Error toast with "Show" |

Rules:

1. Never for the session that is on screen in the focused window.
2. With "Only when LOW is in the background" on (the default), the operating system is
   used only when LOW is not the front application; otherwise the toast is used.
3. Once per change of state. A later notification for the same session replaces the
   earlier one. Viewing the session withdraws it.
4. A click brings LOW to the front and opens the session, with focus on the approval card
   or question if there is one. Notifications carry no buttons: nothing is approved
   without seeing it.
5. The count of sessions that need the user is shown on the Dock icon (macOS); in the egui
   app it prefixes the window title, "(2) LOW", and the taskbar entry asks for attention
   once.
6. The operating system's permission is asked the first time a notification would be
   sent, not at launch. If it was refused, Settings › General shows "Notifications are
   turned off for LOW in the system's settings" and a button that opens them.
7. No sound unless the user turned it on.

Toasts (5.15) are also used for: "Copied", "Session archived" with "Undo", "Reverted
src/lexer.rs", "Rewound · 3 files restored", "Engine restarted", and the result of "Check
now".

### 6.8 Approvals, step by step

1. The model calls a tool that needs permission. Its tool row appears with the warning
   glyph and "waiting for approval"; the approval card (5.21) appears under it as the last
   block; the status line reads "Waiting for your approval"; the session's sidebar row
   shows "Needs approval".
2. If the session is on screen, focus moves to the card unless the user is typing (5.21).
   If it is not, a notification is sent (6.7).
3. The user decides: a button, or a key. The card disappears; the tool row carries on
   (running, then done or failed), or shows "denied".
4. If further tools need permission, the next card appears. Several requests never show
   at once: the header of the current card counts the rest.

Details:

- LOW waits as long as it takes. On a shared local model, after 20 s the model may be
  lent to a queued session; this session's status line then reads "Waiting for your
  approval · the model is serving another session".
- A message sent while a card waits is queued (5.17).
- Changing the mode while a card waits affects later calls, not this one.
- A denial may carry a note for the model; it is the fastest way to redirect it.
- In the terminal view the same request is answered in the terminal program (6.2).
- When the engine is down the buttons are disabled, and the card stays.

### 6.9 Reviewing and reverting changes

Changes are written when a tool runs: after approval in Ask mode, at once in Accept edits.
The diff is seen in three places:

1. **Before**, in the approval card (Ask mode): the proposed edit.
2. **In passing**, in the tool row: the counts, and the edit's diff when the row is opened.
3. **In total**, in the inspector's Changes tab: each file compared with its content
   before the session first changed it. The header chip gives the totals and opens it.

**Reviewing.** Select a file, read its diff, tick "Mark as reviewed". The mark is cleared
if the file changes again.

**Commenting.** "Comment to the agent" puts `@src/lexer.rs:40-47` into the composer (the
hunk under the pointer or with keyboard focus; just the path when there is none), moves
focus there, and leaves the sentence to the user.

**Reverting one file.** The `undo` button in the file header or on the file's row opens a
popover: "Revert src/lexer.rs? It goes back to its content before this session. LOW tells
the model." with "Cancel" and "Revert". For a file the session created: "Delete
tests/lexer_peek.rs? This session created it." and "Delete file" (danger). It sends
`Op::RevertFile`. During a turn the popover adds "It is reverted when the current turn
ends.", and the row shows "revert queued" until then. Afterwards the row is gone and a
toast confirms.

**Reverting everything.** "Revert all…" opens a dialog listing the files and what happens
to each ("restored", "deleted"), with "Cancel" (default) and a solid danger "Revert 2
files". It sends one `Op::RevertFile` per file.

Version 1 has no per-hunk revert, no staging and no commit; they are listed in 13.

### 6.10 Rewind

Going back to an earlier message, undoing what came after.

**Where from.** The `undo` button beside a user message; that message's context menu;
`/rewind [n]`; the palette's "Rewind the last turn".

```
+----------------------------------------------------------+
| Rewind to this message?                                  |
| "The parser test tokens_after_comment fails about one…"  |
|                                                          |
| (o) Conversation and files                               |
| ( ) Conversation only                                    |
| ( ) Files only                                           |
|                                                          |
| Files that will change                                   |
|  [M] src/lexer.rs            restored          -18 +4    |
|  [A] tests/lexer_peek.rs     deleted                     |
|                                                          |
| Messages after this one leave the conversation. What     |
| came before stays in the model's cache, so nothing is    |
| read again. This cannot be undone.                       |
|                                    [Cancel]  [Rewind]    |
+----------------------------------------------------------+
```

- A dialog (5.11). Under the title, the message's first line in `ui` `text_muted`.
- Three radios, sending `Op::Rewind` with `conversation` and `files` set accordingly.
- "Files that will change": the answer to `Op::RewindPreview`, as file rows with what
  happens to each. While it is on its way, after 150 ms: three skeleton rows. None: "No
  files change." With "Conversation only" the list is `text_disabled` and headed "Files
  stay as they are".
- The main button is a solid danger "Rewind" when files change, a primary "Rewind" when
  they do not. "Cancel" is the default.
- During a turn the main button is disabled, with "Stop the turn first" and a ghost "Stop
  turn" beside it.

**Afterwards.** The transcript ends before that message; a divider "rewound" follows; the
message's text is put in the composer, unless a draft is there (then a toast offers
"Insert the old message"); a toast reads "Rewound · 2 files restored"; the Changes tab
shows the new list.

### 6.11 When things go wrong

An error says what happened, what LOW did about it, and what the user can do, in words.
Details can always be copied.

| Condition | Where | Words | Actions |
|---|---|---|---|
| The engine stopped | Error app banner | "LOW's engine stopped. Restarting (attempt 2 of 3)." | n/a |
| It came back | Toast | "Engine restarted. Your sessions were resumed." | n/a |
| It stopped three times in a minute | The chat area and pages are replaced by an error state: `error` icon, "The engine keeps stopping", "Your sessions are saved. They resume when it runs again.", and the last 50 lines it printed, in a code block at most 240 high | as left | Try again (primary) · Copy details · Open the logs folder |
| A local model could not be loaded | Error session banner, and an error block in the transcript with the log's last lines in a disclosure | "bonsai-2.5-27b could not be loaded." | Try again · Open the model manager · Use another model |
| Not enough memory, known before loading | Error block with the thin fit bar | "Not enough memory for bonsai-2.5-27b. It needs 11.2 GB; 10.6 GB is available." Then one row per remedy, each with a small button: "Use a 32K context (needs 8.9 GB)", "Use a q8_0 KV cache (needs 9.6 GB)", "Pick a smaller file", "Close other applications, then try again". | Use 32K · Use q8_0 · Open the catalog · Try again |
| The model stopped during a session | Error block | "The model stopped (exit code 137). The system may have run out of memory. It will re-read 18K tokens, about 2.5 min, when it starts again." | Restart the model · Open the model manager |
| No connection to a cloud provider | Warning session banner; an error notice for the turn | "No connection to api.anthropic.com." | Try again · Use a local model |
| A key was rejected | Error session banner | "Anthropic rejected the key (401)." | Open Providers |
| The provider is busy | Notice; the status line reads "Waiting to retry · 0:08" | "The provider is busy. Trying again in 8 s (2 of 5)." | Stop |
| llama.cpp is missing | Warning session banner | "llama.cpp was not found. Local models need it." | How to install · Locate… |
| The context is full and automatic compaction is off | Warning session banner; the meter is critical | "The context is full. Compact it to continue." | Compact… |
| The session is open in another program | Empty state in the chat area | "This session is open elsewhere", "It is in use by low in a terminal (process 4242)." | Try again |
| The project's folder is gone | Warning session banner; the composer is disabled | "The folder ~/code/api-server was not found." | Locate… · Remove the project |
| config.toml cannot be read | Error app banner; LOW runs on defaults | "config.toml has an error on line 14: expected a string." | Open config.toml · Reload |
| A download failed | Its row (6.5) and a toast | The reason: "Connection lost", "Not enough disk space: needs 3.4 GB, 1.1 GB free", "The file did not match its checksum" | Retry · Remove |
| A turn stopped at the step limit | Notice | "Stopped after 50 steps." | Continue (sends "continue") |

While the engine is down: session rows show the `dash` glyph, "New session" and the
composer are disabled, drafts are kept, and approval cards keep their place with disabled
buttons.

### 6.12 First run and empty states

| Place | When | Icon | Title | Text | Buttons |
|---|---|---|---|---|---|
| Window | First launch, no config | n/a | n/a | Onboarding (6.3) | n/a |
| Chat area | No projects | `folder` | Open a project folder | LOW works inside a folder: it reads, edits and runs code there. You can also drop a folder on this window. | Add a project… (primary) |
| Chat area | A project, no session selected | `chat` | Start a session in api-server | n/a | New session (primary) |
| Transcript | A new session | n/a | see below | | |
| Sidebar | No projects | n/a | n/a | No projects yet | Add a project (ghost) |
| Sidebar | Search finds nothing | n/a | n/a | No sessions match 'xyz' | n/a |
| Inspector, Changes | No changes | `diff` | No changes yet | Files this session edits appear here. | n/a |
| Inspector, Plan | No to-dos | `plan` | No plan yet | When LOW makes a to-do list for a task, it appears here. | n/a |
| Model manager, Installed | No models | `chip` | No local models yet | Pick one from the catalog. LOW chooses the file that fits this computer. | Browse the catalog (primary) · Add a .gguf file… |
| Model manager, Downloads | None | `download` | No downloads | Models you download from the catalog appear here. | n/a |
| Model manager, Running | None | `chip` | No model is running | A local model starts when a session needs it. | Show installed models |
| Usage | No usage yet | `usage` | No usage yet | The tokens and cost of every request appear here. | n/a |
| Palette | No result | n/a | n/a | Nothing matches 'xyz' | n/a |

**A new session.** Centred in the transcript, in a block 520 wide:

- "What should we do in api-server?" in `title` type.
- One line in `ui` `text_muted` about the model: "bonsai-2.5-27b on this computer · 64K
  context · reads about 118 tok/s"; for a cloud model, "claude-opus-5-5 · Anthropic".
  When a local model is not loaded yet: "The model loads when you send your first
  message."
- A card of three rows 40 high, each an icon and a sentence; a click puts the sentence in
  the composer and does not send it: `file` "Explain how this project is organised";
  `check` "Find and fix a failing test"; `plan` "Plan a change without touching files"
  (also switches to Plan mode).
- A line in `small` `text_muted`: "@ mentions a file · / lists commands · # remembers a
  note".
- In the very first session only, one more line: "LOW asks before it edits files or runs
  commands. The mode picker changes that."

After onboarding was skipped: a neutral app banner, "No model is set up.", with "Set up a
model".

### 6.13 Usage

The tokens and cost of every model request, kept on this computer (docs/usage.md). The
host answers from its usage history (bridge-protocol.md 7.7); the page never asks a
provider.

**Route.** `usage`, a peer of `models`: the sidebar stays and the page takes the rest.

- Reached by the navigation row "Usage" (`usage` icon) in the sidebar foot, between
  "Local models" and "Settings"; by Mod+Shift+U (`app.usage`); by the palette; by "Open in
  Usage" in the inspector (this session's drill-down); and by `/usage` in the composer
  (`session.send` answers `{"action":"usage","arg":"week"}`; `session` opens this
  session's drill-down).
- Left by clicking a session, or Esc.
- macOS: the same page in the main window, and View › Usage.

```
+----------+----------------------------------------------------------------------+
| SIDEBAR  | [=] Usage                              [Today|7 days|30 days|Year|All] |  44
|          +----------------------------------------------------------------------+
|          |  Cost          Tokens read        Tokens written    Requests    Time   |  column 880
|          |  $7.41         4.1M               88.4K             412         1 h 25 |
|          |  estimate      3.9M from cache    21K reasoning     3 retried          |
|          |  ChatGPT plan: about $0.548 at API prices                              |
|          |  (chip)  Local · 1.9M read, 88K written                                |
|          |  (cloud) Included in your ChatGPT plan · 620K read, 41K written        |
|          |          See your limits                                               |
|          |  (info)  12 requests have no price · 120K tokens       [Add a price…]  |
|          |                                                                        |
|          |  [Cost|Tokens]                                             $1.92 max   |
|          |   ▂ ▅ █ ▃ ▁ ▆ ▄                                                        |  chart 120 [96]
|          |  23 Nov                                                        29 Nov  |
|          |                                                                        |
|          |  [All projects v][All models v][All providers v][All kinds v]          |
|          |                              [ ] Current prices   (refresh)  [Export…] |
|          |  [Model|Project|Provider|Day|Session]                                  |
|          |  Name                     Requests    Read   Written    Time     Cost  |  rows 32
|          |  (cloud) claude-opus-5-5       289    3.2M     61K     58 min   $7.41  |
|          |  (cloud) gpt-6.2-sol            64    620K     41K     19 min   Plan · ~$0.548 |
|          |  (chip)  bonsai-2.5-27b         47    1.9M     88K      8 min   Local  |
|          |  (cloud) gpt-x                  12    120K      4K      2 min   no price |
|          |  Costs are estimates from list prices as of 29 Nov 2026. …  [Prices…]  |
+----------+----------------------------------------------------------------------+
```

- **Page head**: the sidebar toggle, "Usage" in `subheading`, and a segmented control for
  the range (Today, 7 days, 30 days, Year, All; radio group "Range").
- **Totals card**: five cells (Cost, Tokens read, Tokens written, Requests, Time), the
  value in `title` and its note in `small` `text_muted`, tabular.
  - Cost is what is billed: metered requests at their price. Under it, when a ChatGPT plan
    was used: "ChatGPT plan: about $0.548 at API prices", never added to the cost.
  - Under the cells, one line per class that has usage: Local, the plan, and no price.
    The plan line ends with the link "See your limits" (`CHATGPT_USAGE_URL`).
  - "Add a price…" opens a popover with the `[[prices]]` snippet for the first model none
    of whose requests has a price, else the first with an unpriced request, with "Copy"
    and "Open config.toml".
- **Chart**: bars per day up to 92 days, per ISO week up to two years, then per month.
  - Cost: one `accent` bar per bucket.
  - Tokens: three stacked segments 1 pt apart, with the memory-fit bar's legend (5.10):
    cached read in `tool`, fresh input in `accent`, written in `user`. In `mono` the order
    and the legend carry the meaning.
  - No grid. One max label at top right, and the first and last dates below.
  - Clicking a bar narrows the range to it. One focus stop: Left and Right move, Enter
    narrows.
  - Its accessible name is a sentence: "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed
    25 Nov". The table carries the numbers.
- **Filters**: four pickers (5.5); the toggle "Current prices" (the Cost column shows the
  figure at today's prices with the recorded one beside it in `text_muted`); `refresh`;
  "Export…" (a save dialog, then `usage.export`, CSV or JSON).
- **Table**: a segmented control for the grouping (radio group "Group by").
  - Columns are tabular and right-aligned. A header click sorts.
  - The Cost cell uses the words of 7.9: "$7.41", "no price", "Local", and for the plan
    "Plan · ~$0.548" (or "ChatGPT plan" without an API price).
  - A quiet chip "Approximate" marks rows that hold `approx` records. Tooltip: "From
    sessions saved before LOW kept each request. Totals per turn; the day is the
    session's."
  - "not reported" replaces tokens where every record is `partial`.
  - Windowed; 200 rows, then "Show more".
  - A Model, Project or Provider row sets that filter. A Day row sets the range. A Session
    row opens the drill-down.
- **Session drill-down**, in place:
  - A back row "‹ Usage"; the title, project, models and the session's totals; "Open
    session" (disabled with a tooltip when its log is gone); "Copy resume command".
  - One row per request: time, kind chip (Turn 6, Sub-agent, Compaction, Pre-warm),
    served model, read (fresh · cached · written to cache), written (reasoning), took (and
    time to first token), retries, cost.
  - 100 a page, with "Show earlier".
- **Foot**: "Costs are estimates from list prices as of 29 Nov 2026. Your provider's
  invoice is what you pay. Usage is kept on this computer." Then "Prices…" and "Open
  folder".
- **Prices…** lists the resolved table (yours, fetched, LOW's, each with its date and
  page) and the problems of your rows. Its head says "Prices as of 29 Nov 2026 (shipped
  with LOW)" or "(updated 16 Dec 2026)", and past 180 days adds "They may have changed."
  "Check for latest prices" asks LOW's own price table once (`usage.update_prices`) and
  says what changed: "3 prices changed, 2 added." While the build has no prices address it
  is disabled, with "Price updates are not set up in this build."

**States:**

| State | Shown |
|---|---|
| Loading | After 150 ms, skeleton rows; "Loading" in low-memory mode |
| Empty | The `usage` icon, "No usage yet", "The tokens and cost of every request appear here." |
| Importing | A neutral banner with a thin progress bar and Cancel: "Reading 212 older sessions · 64 %. Totals grow until it ends." (the `usage_import` job, started the first time the page opens) |
| Failed | "Could not read the usage history." and "Try again" |

**Narrow windows.** Columns go in this order: Time, Requests, then Read and Written merge
into "Tokens".

**Cheap by rule (section 10):**

- The page asks once when it opens, and again on a change of range, filter or grouping, on
  `refresh`, when the import job ends, and when a session's status leaves "running" while
  the page is the route (at most once every 5 seconds).
- No timers, no animation, no polling.
- The chart is at most 315 flat rectangles (105 weekly bars of three segments) with whole-point heights. Its geometry is cached
  by data version, width, metric and theme. The tooltip repaints only when the hovered bar
  changes. egui: `painter.rect_filled`; SwiftUI: one `Canvas`, no Swift Charts, no implicit
  animation.

The data, the words and the outline are fixed by `tests/fixtures/ui/usage-summary.json`,
`usage-format.json` and `outline-usage.txt`; the mockup is `mockups/usage.html`.

## 7. Interaction

### 7.1 Keyboard map

Mod is Cmd on macOS and Ctrl elsewhere. Every binding can be changed in Settings ›
Keybindings and in `[keys]`, under the action name in the first column; the terminal
program shares the names it knows. **G** marks the app's global keys: they work wherever
focus is, including in the terminal view, where the app takes them before the terminal
program sees them.

**General**

| Action | macOS | Windows, Linux | |
|---|---|---|---|
| `app.palette` Command palette | ⌘K, ⇧⌘P | Ctrl+K, Ctrl+Shift+P | G |
| `session.new` New session | ⌘N | Ctrl+N | G |
| `session.new_in` New session in a chosen project | ⇧⌘N | Ctrl+Shift+N | G |
| `view.terminal` Rich or terminal view | F2 | F2 | G |
| `view.sidebar` Show or hide the sidebar | ⌘B | Ctrl+B | G |
| `view.inspector` Show or hide the inspector | ⌥⌘B | Ctrl+Shift+B | G |
| `inspector.changes` Open the Changes tab | ⇧⌘D | Ctrl+Shift+D | G |
| `session.switcher` Most recent sessions | ⌃Tab, ⌃⇧Tab | Ctrl+Tab, Ctrl+Shift+Tab | G |
| `session.goto_n` Session 1 to 9 in the sidebar | ⌘1 … ⌘9 | Ctrl+1 … Ctrl+9 | G |
| `session.prev`, `session.next` Session above, below | ⇧⌘[, ⇧⌘] | Ctrl+PageUp, Ctrl+PageDown | G |
| `session.next_attention` Next session that needs you | ⇧⌘A | Ctrl+Shift+A | G |
| `sidebar.search` Search sessions | ⇧⌘F | Ctrl+Shift+F | G |
| `app.models` Model manager | ⇧⌘M | Ctrl+Shift+M | G |
| `app.usage` Usage | ⇧⌘U | Ctrl+Shift+U | G |
| `app.settings` Settings | ⌘, | Ctrl+, | G |
| `app.shortcuts` List of shortcuts (opens Settings › Keybindings) | ⌘/ | Ctrl+/ | G |
| `app.pane_next`, `app.pane_prev` Next, previous pane | F6, ⇧F6 | F6, Shift+F6 | G |
| `app.zoom_in`, `app.zoom_out`, `app.zoom_reset` Text size | ⌘=, ⌘−, ⌘0 | Ctrl+=, Ctrl+−, Ctrl+0 | G |
| `app.quit` Quit | ⌘Q | Ctrl+Q | G |

The inspector's other tabs have no default key; they are in the palette and can be given
one. No default uses Ctrl+Alt with a letter or digit, because that is AltGr on many
keyboards.

**Session** (rich view)

| Action | macOS | Windows, Linux |
|---|---|---|
| `composer.focus` Go to the composer | ⌘L | Ctrl+L |
| `turn.stop` Stop the turn | Esc | Esc |
| `mode.cycle` Next permission mode (in the composer) | ⇧Tab | Shift+Tab |
| `reasoning.toggle` Show or hide reasoning | ⌃T | Ctrl+T |
| `tool.toggle_last` Open or close the last tool | ⌃O | Ctrl+O |
| `transcript.latest` Jump to latest | End, ⌘↓ | End, Ctrl+End |
| `transcript.prev_user`, `transcript.next_user` Previous, next message of yours | ⌥↑, ⌥↓ | Alt+Up, Alt+Down |
| `reply.copy` Copy the last reply | ⇧⌘C | Ctrl+Shift+C |

**Composer**: Enter sends; Shift+Enter, Alt+Enter or Ctrl+J adds a line; Up in an empty
box recalls; Tab accepts a completion (5.17).

**Approvals**

| Action | macOS | Windows, Linux | Where |
|---|---|---|---|
| `approval.allow_once` | ⌘↩ | Ctrl+Enter | Anywhere in the window, unless the composer has focus and holds text |
| `approval.allow_always` | ⇧⌘↩ | Ctrl+Shift+Enter | Same |
| `approval.deny` | ⇧⌘⌫ | Ctrl+Shift+Backspace | Same |
| Allow once, always, deny | Y, A, N | Y, A, N | With focus on the card |
| Pick an option of a question | 1 … 9 | 1 … 9 | With focus on the card, or an empty composer |

**Esc**, everywhere, in this order: close the topmost floating surface (4.3); leave a
route other than the workspace; with an empty composer or focus on a pending card, stop
the running turn. Esc never discards text.

**In the terminal view**, only the G keys belong to the app. Everything else is the
terminal program's (6.2).

### 7.2 Focus

- **Where focus starts.** Workspace: the composer; with a card waiting and an empty
  composer, the card. Terminal view: the grid. Palette: its input. A dialog: its first
  field, else its default button. Onboarding and settings: nowhere, until Tab.
- **Where it returns.** Closing a floating surface returns focus to what opened it.
  Sending a message leaves focus in the composer. Choosing a session moves it to that
  session's composer.
- **Panes.** F6 moves through the panes that are open: sidebar list, transcript, composer,
  inspector. Shift+F6 goes back. With the palette this makes every region reachable in two
  keystrokes.
- **Tab order** in the workspace follows reading order: sidebar (New session, search, the
  list as one stop, model row, download rows, navigation rows); header (sidebar toggle,
  project, title, view switch, changes chip, inspector toggle, more); transcript (one
  stop; arrows inside); the buttons of a waiting card; plan strip; composer text; its
  controls; the context meter; inspector tabs (one stop); the tab's content.
- Lists, tab bars, segmented controls, menus and radio groups are one Tab stop each, with
  arrow keys inside.
- Shift+Tab in the composer changes the mode, as in other agent tools. To leave the
  composer backwards, use Shift+F6.
- On macOS, Tab reaches buttons only when the system's "Keyboard navigation" setting is
  on, as in every Mac application. F6, the palette and the shortcuts work regardless.

### 7.3 Pointer

- One click selects or activates. A double click is only ever a shortcut for something
  that also has a menu item (rename, reset a pane's width).
- Actions that appear on hover (a row's more button, a message's buttons, a file row's
  revert) also appear on keyboard focus and exist in the context menu.
- The secondary button (Ctrl+click on macOS) opens a context menu (7.5).
- The wheel or two fingers scroll the region under the pointer. Shift+wheel, or a sideways
  swipe, scrolls code and diffs sideways. A scrolling block inside the transcript (tool
  output, a long diff) takes the wheel while it can move; at its end the transcript moves.
- Text can be selected by dragging in message text, code, diffs, tool output and logs. A
  double click selects a word, a triple click a line.
- Pointer shapes: an I-beam over selectable text and fields, a horizontal-resize arrow
  over pane grips, a hand over links, an arrow everywhere else.
- No gestures: no pinch, no swipe to navigate, no long press.

### 7.4 Drag and drop

| Dragged | Dropped on | Result |
|---|---|---|
| A folder | The sidebar, or a workspace with no project | It becomes a project, opened in the sidebar; a toast "Added api-server" offers "New session". |
| A folder | Step 3 of onboarding | It is the chosen folder. |
| Files or folders | The chat area | `@path` mentions are inserted at the caret, relative to the project when inside it, absolute otherwise. Ten at most; beyond that a toast says how many were left out. |
| A `.gguf` file | Anywhere outside the composer; the model manager | The "Add this model" dialog (6.5). |
| Text | The composer | Inserted at the caret. |
| Files | The terminal view | Pasted as `@path` mentions. |

While something that can be dropped is over a target, the target has a 2 pt dashed
`accent` outline 4 inside its edge, and the status line (or, outside the workspace, a
neutral chip centred in the target) says what will happen: "Drop to mention 2 files".
Nothing inside the app is dragged in version 1: lists are not reordered by hand.

### 7.5 Context menus

Opened with the secondary button, the menu key, or Shift+F10 on the focused item.

| On | Items |
|---|---|
| Session row | Open · Rename · Copy resume command · Archive · Delete… |
| Project row | New session here · Show in the file manager · Copy path · Pin (Unpin) · Remove from LOW… |
| User message | Copy · Rewind to here… |
| Assistant message | Copy selection · Copy reply |
| Link | Open link · Copy link |
| Code block | Copy code · Wrap lines |
| Tool row or card | Open (Close) · Copy command, or Copy path · Copy output · Show all output |
| File chip | Open · Show in the file manager · Copy path · Mention in the composer |
| File row (Changes) | Open the file · Copy path · Comment to the agent · Mark as reviewed · Revert this file… |
| Diff | Copy · Comment on this hunk |
| Composer | Cut · Copy · Paste · Select all · Mention a file · Command |
| Terminal grid | Copy · Paste · Select all · Switch to the rich view |
| Model card | Run (Stop) · Make default · Show the file · Copy the model's id · Remove… |

Destructive items are last, after a separator, in `error`, and always end in an ellipsis
because they ask before acting.

### 7.6 Streaming and following

- The transcript **follows** when its end is within 24 of the bottom of the view. While
  following, new content keeps the end in view.
- Any upward scroll by the user stops following at once. The "Jump to latest" pill
  appears (5.25).
- Following resumes when the user scrolls back to within 24 of the end, uses the pill,
  presses End, or sends a message.
- While not following, what the user is reading does not move: the top visible block
  stays where it is when blocks above or below change height, and new blocks are added
  out of sight. An approval or question that arrives does not scroll the view; the pill
  says so.
- Streamed text is drawn at most 30 times a second, and only for the session on screen.
- Each session keeps its scroll position and whether it was following for as long as it
  is in memory. A session opened afresh starts at its end, following.
- Resizing the window keeps the end in view when following, else the top visible block.

### 7.7 Long content

The numbers are in `[limits]` of the token file.

| Content | Limit | Beyond it |
|---|---|---|
| A user message | 12 lines | The first 10 and "Show all n lines". |
| A code block | 40 lines | The first 24 and "Show all n lines". Colouring only up to 400 lines. |
| Tool output in a card | 12 lines visible | Scrolls inside the card; "Show all" loads up to 64 KB; beyond that the saved file is named. |
| A diff | 400 lines | The first 200 and "Show all n lines"; 1 MB: not shown. |
| A diff in an approval card | 18 lines visible | Scrolls inside the card. |
| A plan in a plan card | Half the transcript's height | Scrolls inside the card. |
| Reasoning, while it streams | 8 lines | Earlier lines scroll away; all of it afterwards. |
| The transcript | 200 cells in memory (100 in low-memory mode) | "Show 100 earlier messages". |
| A line in code, a diff, tool output | The width | Sideways scrolling; never wrapped unless "Wrap code" is on. |
| A title, a path, a label | Its box | An ellipsis (paths in the middle) and a tooltip. |
| Sessions under a project | 5 | "Show n more", 10 at a time. |
| The composer | 10 lines, or 40 % of the chat area | Scrolls inside. |

### 7.8 Several sessions at once

- Sessions are independent. Opening another one stops nothing; a session keeps working in
  the background until it finishes or needs the user.
- Only the session on screen is drawn. A background session reaches the interface as a
  change of state (5.9), at most 4 times a second, and nothing else.
- The sidebar is where the user sees all of them: the glyph and second line of each row,
  the badge on a closed project, and the count on the Dock icon or in the window title.
  "Next session that needs you" (⇧⌘A, Ctrl+Shift+A) walks through those waiting.
- The order of rows does not change because a state changed. Rows move only when a
  session gets a new message from the user.
- **One local model, several sessions.** A local model serves one session at a time,
  because its cache holds one conversation. A session that needs it while another has it
  is "queued": its row and status line say so, with the price of the switch ("will re-read
  18K tok, about 2.5 min"). When the model is free it goes to the session that has waited
  longest. Before sending in a session that does not hold the model, the Send button's
  tooltip states the same price. Cloud models are not queued.
- A session that has not been looked at for a while may be put to sleep by the engine.
  The user sees no difference except three skeleton blocks for a moment on return.
- Each session keeps its own draft, view and scroll position. The inspector's tab belongs
  to the window (4.6), so it stays when another session is chosen.
- Quitting with sessions at work asks first: "2 sessions are still working. They stop now
  and can be resumed later." with "Cancel" and "Quit". Archiving or deleting a working
  session asks in the same way.

### 7.9 Words and numbers

- Sentence case. No exclamation marks. No "please", no "oops", no "successfully".
- A button says what it does ("Revert", "Allow once"), not "OK" or "Yes". Anything that
  opens a further question ends in an ellipsis.
- The product is "LOW" in every sentence; never "I", never "the assistant".
- Tokens: below 1,000 as they are; from 1,000, one decimal and K ("18.2K"); from 100,000
  no decimal ("128K"). "tok" in dense lines, "tokens" in sentences.
- Speeds: "118 tok/s"; one decimal below 20 ("12.4 tok/s").
- Sizes: GB with one decimal from 1 GB, else whole MB.
- Elapsed time: m:ss ("0:42", "12:05"). Estimates: "about 31 s", "about 2.5 min", "about
  1 h 10 min"; never a false precision.
- Relative time: now, 2m, 18m, 2h, 1d, 3d, then a date.
- Money: "$0.042" below one dollar, "$1.37" above. A cost is an estimate from list prices,
  always in USD.
- Who pays: a metered model's cost; "no price" for a metered request without one (the
  inspector: "No price for this model", or "$0.042 · 3 requests have no price"); "Included
  in your ChatGPT plan · about $0.548 at API prices" for a ChatGPT plan ("Plan · ~$0.548"
  in a table cell, "ChatGPT plan" without an API price); "Local" for a model on this
  computer or a local server. The plan's API price is never added to a cost.
- Percentages are whole numbers.

## 8. Accessibility

The target is WCAG 2.2 level AA for the rich view on both platforms.

### 8.1 Seeing

- **Contrast**: the ratios and exceptions of 3.4. `high-contrast` reaches 7 : 1 for text
  and draws every edge in white.
- **Not by colour alone**: every state has a glyph and a word (5.9); added and removed
  lines have `+` and `−`; the meter adds a glyph and words when it warns (5.18); the mode
  picker shows the mode's name; errors have an icon and text. The `mono` theme is the
  test: the app must be fully usable in it.
- **Focus** is always visible: a 2 pt `accent` ring with at least 3 : 1 against what is
  around it, or the caret in text.
- **Text size**: six steps up to 150 % (3.5). At 150 % nothing overlaps or is cut without
  an ellipsis and a tooltip; rows grow; the composer's controls fall back to icons before
  they would wrap.
- **Targets**: at least 24 x 24, 4 apart.
- **Motion**: nothing flashes; the only repeated movement is a stepped spinner; "Reduce
  motion" removes all of it (3.8).

### 8.2 Without a pointer

Everything can be done from the keyboard (7.1, 7.2). Specifically: every hover-only
control also appears on focus and in a context menu; every drag has another way (pane
widths with arrow keys on the grip; dropping files with `@` completion; dropping a folder
with "Add a project"); every double click has a menu item; no action depends on timing.
Esc always backs out one level and never loses text.

### 8.3 Screen readers

Every interactive element has a role, a name, and where it applies a value and a state.
The names below are fixed: tests on both platforms look elements up by them (12.4).
Braces mark the parts that vary.

| Element | Role | Name | Value or state |
|---|---|---|---|
| New session button | button | New session | |
| Sidebar search | text field | Search sessions | |
| Sidebar filter | button with menu | Filter sessions | the choices in effect, "Grouped by project, archived shown" |
| Sidebar list | list | Sessions | |
| Project row | row, expandable | {name}, project | expanded or collapsed; "{n} need you" when so |
| Session row | row | {title} | "{state word}, {detail}, {project}, {time}"; selected |
| Local model row | button | Local model {name} | "Ready, 7.9 of 10.6 gigabytes, 1 waiting" |
| Its Stop button, and the inspector's Model tab's | button | Stop model | |
| Navigation rows | button | Local models; Usage; Settings | selected |
| Sidebar toggle, inspector toggle | toggle button | Sidebar; Inspector | pressed |
| Pane grips | splitter | Resize sidebar; Resize inspector | the pane's width, "260 points" |
| Session title | heading | {title} | |
| View switch | radio group; radios | View; Rich, Terminal | checked |
| Changes chip | button | Changes | "2 files, 42 added, 4 removed" |
| More | button with menu | More actions | |
| Transcript | list (a log) | Conversation | |
| User message | item | You | {text} |
| Assistant message | item | LOW | {text} |
| Reasoning row | button, expandable | Reasoning | "{n} words"; expanded or collapsed |
| Tool row | button, expandable | {verb} {argument} | "{state}, {details}" |
| Group row | button, expandable | Explored | "4 files, 2 searches" |
| Approval card | group | Approval needed: {title} | |
| Its buttons | button (Always allow: button with menu) | Allow once; Always allow; Deny; Stop turn | the rule, for Always allow |
| Question card | group | LOW asks: {question} | |
| Its options | button | {n}: {option} | |
| Composer text | multi-line text field | Message | |
| Composer controls | button with menu | Add; Permission mode; Model; Reasoning effort | the current choice |
| Send, Stop | button | Send; Stop | disabled when so |
| A queued message's remove button | button | Take back | |
| Plan strip | button | Plan | "3 of 5 done. Now: {step}" |
| Chat status line | status | {its text} | the rest of the line (see below) |
| Context meter | button | Context | "28 percent used, 18.2K of 64K tokens, re-reading takes about 2.5 minutes" |
| "Jump to latest" | button | Jump to latest; Approval needed; Question waiting | |
| Inspector tabs | tab list; tabs | Inspector; Changes, Plan, Context, Model | selected; the badge as "2 files", "3 of 5" |
| File row | row | {path} | "changed (or created), 18 added, 4 removed, reviewed" |
| Revert buttons | button | Revert this file; Revert all | |
| Reviewed checkbox | checkbox | Mark as reviewed | checked |
| Diff view | text area, read-only | Diff of {path} | lines read as "added: …", "removed: …" |
| To-do item | item | {text} | pending, in progress, done |
| Memory-fit bar | image | Memory | "7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7" |
| Progress bar | progress indicator | {what it measures} | percent |
| Spinner | progress indicator | Working | |
| Fit chip | text | Fits; Tight; Too big | |
| Command palette | dialog; text field; list | Command palette; Search; Results | |
| Toast, banner | alert (errors, warnings) or status | {its text} | |
| Terminal grid | text area | Terminal view | the visible text |
| Settings navigation (6.4): "Back to sessions" (egui only), then the eleven sections (MCP servers from v0.2) | button | Back to sessions; General, Appearance, Providers, Local models, Permissions, MCP servers, Keybindings, Context, Projects, Advanced, About | selected |
| Settings search | text field | Search settings | |
| Onboarding stepper | group | Step {n} of 3 | the steps, "Welcome done, Model current, Project next" |
| Model manager view switch | radio group; radios | Local models view; Installed, Catalog, Downloads, Running | checked; the count, "2 models" |
| Machine card (6.5) | group | This computer | its line, "16 GB memory · Apple M5 · 10.6 GB usable for models" |
| Model card (6.5) | group | {model id} | its chips and meta line, "Running, Default, port 51234, 64K context" |
| Provider row (6.4), named by its provider (ChatGPT plan, Anthropic, OpenAI, OpenRouter, a server's name); the ChatGPT offer card | group | {provider}; Use your ChatGPT plan | its status line, "Key in the keychain" |
| An approval card's diff preview | text area, read-only | Diff of {path} | as the diff view |
| Send, for a `# ` note | button | Remember | |

The chat status line's name, `{its text}`, is the words of the "Text" column of 5.18
("Waiting for your approval", "Writing", "Loading bonsai-2.5-27b"; for an idle session the
first part, "Last turn 0:42"); what follows in `text_muted` ("0:42 this turn", "12.4
tok/s") is its value, so the name does not change as the clock ticks.

Every other control is named by its visible label as shown, an ellipsis included and a
keycap left out ("Check again", "Remove…", "Continue with ChatGPT"); the names in the table
are as written there, without the label's ellipsis ("Revert all", "Deny"). Icons that only repeat a label are hidden
from assistive technology. Keycaps inside
buttons are not read as part of the name; the shortcut is exposed as the element's
keyboard shortcut where the platform has that notion.

**What is announced** without the user asking:

| Event (session on screen) | Announcement | Urgency |
|---|---|---|
| An approval is needed | Approval needed: {title} | at once |
| A question is asked | LOW asks: {question} | at once |
| A turn ends | LOW finished. {n} files changed. | when idle |
| A turn fails | {the error's first sentence} | at once |
| The turn was stopped | Stopped | when idle |
| A toast appears | {its title and text} | when idle; errors at once |

Streamed text, tool steps and the ticking status line are not announced; they can be read
by moving through the transcript. Background sessions announce through notifications.

How: in SwiftUI, `accessibilityLabel`, `accessibilityValue`, `accessibilityAddTraits`,
`accessibilityElement(children:)` for composed rows, and
`AccessibilityNotification.Announcement` for announcements. In egui, `Response::widget_info`
with `WidgetInfo::labeled(role, enabled, name)` and `current_text_value`, as
`session_ui.rs` does today, and one hidden status node with a polite or assertive live
setting whose text is the last announcement.

### 8.4 The terminal view

It is one text area whose value is the visible screen. Changes are not announced, and its
contents are not separate elements. It meets the keyboard and contrast requirements but
not the screen-reader ones, and it is never the only way to do anything: the rich view is
one key away (F2), and Settings says so beside "Default view".

## 9. Platform adaptation

### 9.1 The same everywhere

Routes and what each contains; the four regions and their order; every component's
anatomy, sizes, colours, states and words; the token file; the status glyphs; the
keyboard map (with Cmd for Ctrl); what is remembered; what is announced; the terminal
view's place and behaviour; the rules of sections 7, 8 and 10. A user who moves between a
Mac and a Windows machine finds every control in the same place doing the same thing.

### 9.2 What follows the platform

| Matter | macOS (SwiftUI) | Windows, Linux, older macOS (egui) |
|---|---|---|
| Title bar and window controls | The system's, merged with the header: `NavigationSplitView` under a unified toolbar (52 pt) without a title. The sidebar runs the window's full height. | The system's own title bar above the content, titled "LOW" (or "(2) LOW"). The header band (44) is the first row of the content. |
| Header | Toolbar items: sidebar toggle (the system's), project and title as the principal item, then the view switch, changes chip, inspector toggle and more. | Drawn by LOW (6.1.2). |
| Sidebar | The sidebar column, with `.scrollContentBackground(.hidden)` and an opaque `sidebar` fill. No translucent material. Width limits through `navigationSplitViewColumnWidth(min:ideal:max:)`. | `egui::Panel::left`, resizable within the same limits. |
| Inspector | `.inspector(isPresented:)` with `inspectorColumnWidth(min:ideal:max:)`. Its tabs are a 36 pt bar under the toolbar. | `egui::Panel::right`. Its tabs are the 44 pt band beside the header. |
| Narrow windows | Minimum 640 x 400; panes stay docked, one at a time (4.5). | Minimum 480 x 360; panes become drawers (4.5). |
| Menu bar | A full menu bar built from the keyboard map: LOW (About, Settings…, Quit), File (New Session, New Session In…, Add Project…, Close Window), Edit (the standard items), View (Sidebar, Inspector, Rich View, Terminal View, Changes, text size, density), Session (Stop, Next Mode, Model…, Effort…, Compact…, Rewind Last Turn…, Rename, Archive), Window, Help (Keyboard Shortcuts, Documentation). | No menu bar. The palette lists every action. |
| Settings | The Settings scene: a separate window, 780 x 560 or more, opened with ⌘,. | A route in the main window (6.4). |
| Menus and context menus | The system's menus (`Menu`, `.contextMenu`), with the items, order and words of this specification. | LOW's menu (5.5). |
| Popovers and dialogs | `.popover` and `.sheet` with the content specified here; confirmations of destructive actions use `.confirmationDialog`. | LOW's popover and dialog (5.11), `egui::Modal` for dialogs. |
| Tooltips | `.help()`, with the shortcut in the text: "Sidebar (⌘B)". | LOW's tooltip with keycaps (5.11). |
| Fonts | SF Pro and SF Mono through `Font.system`. | The bundled subset and Hack (3.5). |
| Icons | SF Symbols, except the mark, `thought` and all glyphs (3.9). | Path-drawn (3.9). |
| Keys in text | ⌘ ⇧ ⌥ ⌃ ↩ symbols, one keycap per chord. | Words, one keycap per key. |
| Composer | An `NSTextView` in a representable, so Return handling, input methods and the completion popup behave; the system's caret. | `egui::TextEdit::multiline` with the completion popup; a still caret. |
| Scrollbars | The system's overlay scrollers. | Floating, 8 wide (4.4). |
| Text scale | Multiplies type and control sizes (3.5). | The zoom factor: everything scales. |
| Keyboard navigation | Tab reaches all controls only with the system setting on (7.2). | Tab reaches all controls. |
| File and folder choosers | `NSOpenPanel` / `fileImporter`. | `rfd`. |
| Notifications and badge | `UNUserNotificationCenter`; a count on the Dock icon. | `notify-rust`; a count in the window title and an attention request. |
| Keys storage | The keychain. | The platform's credential store, else `credentials.toml`. |
| Reduce motion, contrast | Read from the system (`accessibilityReduceMotion`; "Increase contrast" suggests the `high-contrast` theme once, as a toast with "Switch"). | Settings only. |
| Light and dark | "Follow the system" uses the system's appearance. | "Follow the system" uses what the window toolkit reports; where it reports nothing, the dark theme. |
| Terminal grid | A SwiftUI `Canvas`, one text run at a time, row by row, under an `NSView` that takes keys, input methods, drops and accessibility (one text area). | The existing cell painter (`term/grid.rs`). |
| Accessibility tree | SwiftUI's; pane dividers are the system split view's, unnamed (12.4). | AccessKit through egui; pane grips are named splitters. |
| Full screen, window tabs | Full screen is supported; window tabbing is turned off. | Whatever the window manager does. |

Custom-drawn in SwiftUI so that both apps match: buttons, icon buttons, the segmented
control, pickers' closed state, fields' outline, chips, badges, rows, tabs, cards,
toasts, banners, the palette, and everything in the transcript and composer. Each is a
small `View` with a `ButtonStyle` or shape background that reads the tokens; none wraps a
stock control whose look the system owns.

Right-to-left layouts and translations are not part of version 1. All text is in English
and laid out left to right; strings are kept in one table per app so that this can change.

## 10. Low-end rendering

The app must stay light beside a model that is using most of the machine. These rules
bind the design as much as the code: a mockup that needs a blur is wrong.

### 10.1 What the design never uses

1. **Blur and translucent materials**: no background blur, no vibrancy, no frosted
   panels. The sidebar is opaque on every platform.
2. **Large or stacked shadows**: one shadow of blur 12 or 24, under at most two floating
   surfaces at a time, never under scrolling content.
3. **Gradients, images, illustrations, avatars, animated pictures.** Fills are flat.
   Icons are vectors of a few points.
4. **Continuous animation**: no shimmer, pulse, marquee, typing dots, progress stripes or
   animated gradients. The one spinner moves in 8 or 4 steps a second (3.8).
5. **Layout animation** in the transcript, lists or panes' contents. Only opacity, a
   floating surface's position, and the two side panes' width change over time.
6. **Per-frame work**: nothing may ask for a redraw on every frame. No hover effect that
   follows the pointer continuously (no spotlight, no parallax, no magnification).
7. **Translucency over text** other than the state layers of 3.3, which are flat fills.
8. **Timers while idle**: no blinking, no clock, no polling that redraws. Relative times
   refresh when something else causes a redraw.
9. **Wide repaint for a small change**: a streaming reply changes one block; a download
   changes one bar by whole points; a status change redraws one row.
10. **Unbounded lists**: every list that can grow is windowed (the transcript, session
    lists, logs, diffs, catalog files).

### 10.2 Budgets

| What | Limit | Token |
|---|---|---|
| Frames while nothing changes, window visible | 0 | n/a |
| Frames while the window is hidden or covered | 0, also in the middle of a turn | n/a |
| Redraws for streamed text | 30 a second | `motion.stream_fps` |
| Redraws while a local model reads the prompt | 4 a second | `motion.spinner_fps_reading` |
| Redraws for the spinner and elapsed time otherwise | 8 a second | `motion.spinner_fps` |
| State changes drawn for background sessions | 4 a second, all together | `motion.status_fps_background` |
| Redraws for a download | when the bar gains a point or the text changes; at most 2 a second | n/a |
| Floating surfaces with a shadow at once | 2 | n/a |
| Cells laid out in the transcript | those in view plus one screen above and below | n/a |
| Cells kept per session on screen | 200, plus pages the user asked for | n/a |
| Sessions kept ready for instant return | 3 | n/a |
| Frame build time, 95th percentile, 10,000-cell session | 4 ms on the reference Mac; to be set for the 8 GB reference machine | n/a |

Measured figures and the method are in `docs/app-perf.md`.

### 10.3 Low-memory mode

On by default when the machine has 8 GB of memory or less; a setting otherwise (6.4). It
is a set of switches (`[low_memory]`), and the user is told once, by a neutral toast:
"Low-memory mode is on to leave room for the model. Change it in Settings."

| Normally | In low-memory mode |
|---|---|
| Syntax colours in code blocks | Off: plain `code` colour |
| Shadows under floating surfaces | Off: a `border_strong` outline instead |
| Transitions (3.8) | Off; reduced motion is on |
| The spinner rotates 8 times a second | 4 times a second |
| Streamed text is drawn 30 times a second | 20 times a second |
| 200 cells per session, 100 more per page | 100 cells, 50 per page |
| 3 sessions kept ready | 1 |
| Skeletons while loading | The word "Loading" |
| Idle sessions sleep after 10 minutes | After 3 minutes |
| Theme previews in Settings drawn for every theme | Drawn for the visible rows only |

The model manager also warns in this mode when a plan leaves less than 1 GB for the rest
of the system: a warning banner on the model's card, "This model leaves 614 MB for
everything else. LOW and other applications may become slow." (sizes as 7.9 writes
them; the sum is in 12.7).

### 10.4 What each toolkit must do

**egui.**

- Never call `Ui::spinner` or `Context::request_repaint` without a cause. Timed redraws go
  through one scheduler that asks `request_repaint_after` for the nearest deadline only.
- `visuals.text_cursor.blink = false`; `style.animation_time = 0.14`, and 0 with reduced
  motion; `visuals.window_shadow` and `popup_shadow` set from `[elevation]`, or none.
- The transcript is the virtual list: heights cached by cell version, width, theme and
  text scale; only visible cells are laid out; `LayoutJob`s cached per cell version.
- Icons and glyphs are tessellated once per size and colour and reused.
- A closed pane or a covered route is not laid out at all.
- No images and no textures besides the font atlas.

**SwiftUI.**

- Each cell is its own observable object, so a streaming update re-evaluates one row.
- `LazyVStack` in the transcript and lists; no `GeometryReader` inside rows.
- No `.blur`, no `Material`, no `.shadow` except on the background shape of a floating
  surface. `.drawingGroup` is not needed and not used.
- No implicit animation: transcript and status updates run in a transaction with
  animations disabled; `withAnimation` only for the cases of 3.8.
- A `TimelineView` exists only while a turn runs. When the window is covered or
  minimised, the app tells the host to stop sending updates.

### 10.5 Checks

`--self-test` on both apps (12.4) reports, and fails on: frames or host updates in two
idle seconds, for each of: the workspace with the composer focused, the terminal view,
the model manager with a paused download, the settings page, the Usage page, and the
workspace while a background session runs a scripted turn (allowed: state changes only); redraws per second
during a scripted stream (at most 30) and a scripted read (at most 4); the number of
shadows drawn in low-memory mode (0); memory with one session; time to the first frame.

## 11. Implementation map

Which file draws what, and what it reads. Paths under `apps/macos/Sources/` follow the
package layout of the macOS plan (`LowProtocol`, `LowClient`, `LowModels`, `LowUI`,
`LowApp`); paths under `crates/low-app/src/` follow the egui plan (`ui/`, `term/`). Views
hold no logic: every decision named below as a "pure function" lives in the model layer
(`LowModels`, or `low-view` for the egui app) and is what the tests exercise.

### 11.1 Shared (Rust)

| File | Holds |
|---|---|
| `crates/low-view/src/tokens.rs` (new) | `Tokens` (parsed `tokens.toml`), `Palette::resolve(&Theme)`, `Layer`, `Density`, `contrast()`, icon and glyph paths, syntax and status maps. |
| `crates/low-view/src/theme.rs` | The corrected built-in values (3.2); `Theme.high_contrast`; the `[app]` table of theme files. |
| `crates/low-view/examples/design_tokens.rs` (new) | Prints `Tokens.generated.swift` (`-- swift`) and `tokens.css` (`-- css`). |
| `crates/low-view/src/format.rs` (new) | The number, time and size formats of 7.9; relative times; the status-line text for a phase; the meter's label and state. Used by the egui app and by the bridge, so both apps print the same strings. |
| `crates/low-view/src/group.rs` (new) | Folding read-only tool cells into groups (5.20); the "waiting for approval" rule. |
| `crates/low-view/src/fuzzy.rs`, `keymap.rs`, `palette.rs` | As planned: the shared scorer, the action names of 7.1 with their defaults per platform, the palette's grouping and limits (6.6). |
| `tests/fixtures/ui/a11y-names.txt` (new) | The names of 8.3, one per line. |
| `tests/fixtures/ui/outline-*.txt` (new) | The expected outline (role and name per line) of the six mockup screens for the fixture session. |

### 11.2 macOS app

`LowUI/Theme.swift` of the macOS plan is replaced by the `Design/` folder.

| Screen or component (section) | Files in `LowUI/` | Reads |
|---|---|---|
| Tokens, palette, type, sizes, motion (3) | `Design/Tokens.generated.swift`, `Design/Look.swift` (the environment value: palette, size set, text scale, reduced motion, low memory), `Design/Typography.swift`, `Design/Motion.swift` | `Hello.theme` (resolved palette), `Hello.low_memory`, settings |
| Icons and glyphs (3.9) | `Design/Icons.swift` (`LowIcon`, path parser, `GlyphShape`) | generated paths |
| Names (8.3) | `Design/A11yNames.swift` | fixture |
| Button, icon button, segmented, picker (5.2–5.5) | `Components/LowButton.swift`, `IconButton.swift`, `Segmented.swift`, `LowPicker.swift` | n/a |
| Fields, toggles, radio card (5.6, 5.7) | `Components/LowField.swift`, `SecretField.swift`, `ShortcutField.swift`, `Toggles.swift`, `RadioCard.swift` | n/a |
| Chip, badge, keycap; status glyph, spinner (5.8, 5.9) | `Components/Chip.swift`, `StatusGlyph.swift` | `SessionStatus` |
| Progress, memory-fit bar, fit chip (5.10) | `Components/ProgressBar.swift`, `FitBar.swift` | `models.overview` plan parts |
| Popover and dialog shells, tabs, rows, disclosure, card (5.11–5.14) | `Components/Shells.swift`, `Tabs.swift`, `Rows.swift`, `Disclosure.swift`, `Card.swift` | n/a |
| Toast, banner, skeleton, empty state (5.15, 5.16) | `Components/Toast.swift`, `Banner.swift`, `Skeleton.swift`, `EmptyState.swift` | `AppModel.toasts`, `AppModel.host` |
| Window, routes, panes, narrow rules (4) | `RootView.swift`, `SessionScreen.swift` (both owned by the lead), `Shell/Panes.swift` | `AppModel.route`, `WindowState` |
| Sidebar (6.1.1) | `Shell/SidebarView.swift`, `ProjectRowView.swift`, `SessionRowView.swift`, `SidebarSearch.swift`, `SidebarFooter.swift` | `projects.list`, `sessions.list`, `app.event` (status, titles), `job.event`, `models.overview` |
| Header (6.1.2) | `Shell/HeaderToolbar.swift`, `ViewSwitch.swift`, `ChangesChip.swift` | `SessionState.title`, `changes`, `SessionModel.viewMode` |
| Banners and error states (6.11) | `Shell/AppBanners.swift`, `SessionBanners.swift`, `EngineFailureView.swift` | `HostEvent.disconnected`, notices, `Status.server` |
| Transcript (6.1.3, 5.19) | `Transcript/TranscriptView.swift`, `UserMessageView.swift`, `AssistantMessageView.swift`, `MarkdownRenderer.swift`, `ReasoningRow.swift`, `NoticeView.swift`, `DividerView.swift`, `ReportCard.swift`, `EarlierButton.swift`, `JumpPill.swift`, `NewSessionView.swift` | `Cell` (`kind`, `text`, `blocks`, `streaming`, `item`), `session.cells`, `Status.last_turn` |
| Tool rows, cards, groups (5.20) | `Transcript/ToolRow.swift`, `ToolCard.swift`, `ToolGroup.swift` | `Cell.title`, `summary`, `text`, `text_len`; `session.cell_text` |
| Code block, file chip (5.22) | `Transcript/CodeBlockView.swift`, `FileChip.swift` | `Block` of kind `code`, `Span.c` |
| Diff view (5.23) | `Common/DiffView.swift` | `DiffLine` list; line numbers from the pure function |
| Composer (5.17) | `Composer/ComposerView.swift`, `ComposerTextView.swift`, `CompletionPopup.swift`, `ModePicker.swift`, `ModelPicker.swift`, `EffortPicker.swift`, `SendStop.swift`, `PlanStrip.swift`, `QueuedRows.swift` | `Hello.commands`, `complete.files`, `Status.mode`, `model`, `reasoning`, `busy`, `todos`, `Hello.auto_allowed` |
| Status line, context meter and popover (5.18) | `StatusBar/StatusLineView.swift`, `ContextMeterView.swift`, `ContextPopover.swift` | `Status.phase`, `phase_since_ms`, `reading`, `meter`, `stats`, `last_turn`, `server` |
| Approval, plan and question cards (5.21) | `Approvals/ApprovalCard.swift`, `PlanCard.swift`, `QuestionCard.swift`, `DenyForm.swift` | `PendingView`; sends `session.op` |
| Inspector (6.1.5) | `Inspector/InspectorView.swift`, `ChangesTab.swift`, `PlanTab.swift`, `ContextTab.swift`, `ModelTab.swift` | `changes`, the diff event, `todos`, `Status.meter`, `Status.server`, `stats`, `models.overview` |
| Revert and rewind (6.9, 6.10) | `Inspector/RevertPopover.swift`, `RevertAllDialog.swift`, `RewindDialog.swift` | sends `revert_file`, `rewind_preview`, `rewind` |
| To-do list (5.24) | `Inspector/TodoList.swift` | `todos` |
| Terminal view (6.2) | `Terminal/TerminalView.swift`, `TerminalGridView.swift`, `TermKey.swift` | `term.frame`; sends `term.input`, `term.resize` |
| Onboarding (6.3) | `Onboarding/OnboardingView.swift`, `StepperView.swift`, `WelcomeStep.swift`, `ModelStep.swift`, `LocalPath.swift`, `CloudPath.swift`, `ServerPath.swift`, `ProjectStep.swift` | `jobs.*` (probe, list models, validate key, pull), `keys.set`, `settings.set`, `projects.add` |
| Settings (6.4) | `Settings/SettingsView.swift`, `SettingsNav.swift`, and one file per section: `General`, `Appearance` (with `ThemeCard.swift`), `Providers`, `LocalModels`, `Permissions`, `Keybindings`, `Context`, `Projects`, `Advanced`, `About` | `settings.get`, `settings.set`, `keys.*`, `rules.check`, `Hello.keymap`, `projects.*` |
| Model manager (6.5) | `Models/ModelsPage.swift`, `MachineCard.swift`, `InstalledView.swift`, `ModelCard.swift`, `CatalogView.swift`, `CatalogFiles.swift`, `DownloadsView.swift`, `DownloadRow.swift`, `RunningView.swift`, `AddModelDialogs.swift` | `models.overview`, `jobs.*`, `job.event` |
| Usage (6.13) | `Usage/UsageView.swift` and the page's parts under `LowUI/Usage/`; the model in `LowModels/Usage/` | `usage.summary`, `usage.records`, `usage.export`, `usage.prices`, `usage.update_prices`, the `usage_import` job |
| Palette and switcher (6.6) | `Palette/PaletteView.swift`, `SessionSwitcher.swift` | `PaletteModel` |
| Menu bar (9.2) | `LowApp/AppCommands.swift` | `Keymap` |
| Notifications (6.7) | `LowApp/Notifier.swift` | `NotificationPolicy`, `app.event` |

### 11.3 egui app

`src/session_ui.rs` and `src/spinner.rs` are replaced by the modules below; their drawing
code for markdown, tool cells and diff lines is the starting point for `session/`.

| Screen or component (section) | Files in `crates/low-app/src/` | Reads |
|---|---|---|
| Tokens applied to egui; fonts (3) | `ui/theme.rs` (`Look`, `apply(ctx, &Look)`: visuals, spacing, text styles, shadows, scroll style, cursor), `ui/fonts.rs` | `low_view::tokens`, `Theme`, `UiPrefs`, `[app]` |
| Icons and glyphs (3.9) | `ui/icons.rs` | `Tokens.icons`, `Tokens.glyphs` |
| Names and announcements (8.3) | `ui/a11y.rs` (name constants; `announce(ctx, text, urgency)` through `Context::accesskit_node_builder`) | fixture |
| Widgets (5.2–5.16) | `ui/widgets/button.rs`, `icon_button.rs`, `segmented.rs`, `picker.rs` (picker and menu), `field.rs`, `toggle.rs` (toggle, checkbox, radio, radio card), `chip.rs` (chip, badge, keycap), `status.rs` (glyphs, spinner), `progress.rs`, `fitbar.rs`, `tooltip.rs`, `popover.rs`, `dialog.rs`, `tabs.rs`, `rows.rs`, `disclosure.rs`, `toast.rs`, `banner.rs`, `skeleton.rs`, `empty.rs`, `card.rs`, `scroll.rs`, `vlist.rs` | `Look` |
| Window, routes, panes, drawers, overlay order (4) | `ui/frame.rs` (`pub fn frame(ui, &AppModel, &mut UiCache) -> Vec<UiAction>`), `ui/panes.rs` | `AppModel.route`, window state |
| Sidebar (6.1.1) | `ui/sidebar.rs`, `ui/sidebar_foot.rs` | `AppModel.projects`, `sessions`, `jobs`; `AppEvent` |
| Header (6.1.2) | `ui/header.rs` | `SessionView.session`, `changes`, view mode |
| Banners, toasts, error states (5.15, 6.11) | `ui/banners.rs`, `ui/toasts.rs`, `ui/failure.rs` | `AppModel.toasts`, notices, `ServerEvent` |
| Transcript (6.1.3, 5.19) | `ui/session/transcript.rs`, `cells.rs` (user, assistant, notice, divider, report), `md.rs`, `reasoning.rs`, `jump.rs`, `new_session.rs` | `SessionView.cells`, `show_thinking`, `last_turn` |
| Tool rows, cards, groups (5.20) | `ui/session/tool.rs` | `Cell.title`, `summary`, `text`, `streaming`; `low_view::group` |
| Code block, file chip (5.22) | `ui/session/code.rs`, `filechip.rs` | `MdBlock` of kind `Code`; `low_view::highlight` |
| Diff view (5.23) | `ui/widgets/diff.rs` | unified diff text |
| Composer (5.17) | `ui/session/composer.rs`, `completion.rs`, `pickers.rs`, `plan_strip.rs`, `queued.rs` | `slash::COMMANDS`, file list, `SessionView.mode`, `model`, `reasoning`, `busy`, `todos`, `draft` |
| Status line, meter, popover (5.18) | `ui/session/status_line.rs`, `meter.rs` | `phase`, `phase_since`, `reading`, `meter`, `last_timings`, `stats`; `low_view::format` |
| Approval, plan, question cards (5.21) | `ui/session/approval.rs` | `SessionView.pending` |
| Inspector (6.1.5) | `ui/inspector/mod.rs`, `changes.rs`, `plan.rs`, `context.rs`, `model.rs` | `changes`, `diff`, `todos`, `meter`, `stats`, server status, model overview |
| Revert and rewind (6.9, 6.10) | `ui/inspector/revert.rs`, `rewind.rs` | `rewind_preview`; sends `Op::RevertFile`, `RewindPreview`, `Rewind` |
| Terminal view (6.2) | `term/view.rs`, `term/grid.rs`, `term/input.rs` (existing), `ui/session/terminal.rs` (placing it, focus, global keys, context menu, drops) | `TuiSession` |
| Onboarding (6.3) | `ui/pages/onboarding/mod.rs`, `welcome.rs`, `model.rs`, `project.rs` | `OnboardingState`, jobs |
| Settings (6.4) | `ui/pages/settings/mod.rs` and one file per section: `general.rs`, `appearance.rs`, `providers.rs`, `local.rs`, `permissions.rs`, `keybindings.rs`, `context.rs`, `projects.rs`, `advanced.rs`, `about.rs` | `SettingsDraft`, `Config`, secrets status |
| Model manager (6.5) | `ui/pages/models/mod.rs`, `installed.rs`, `catalog.rs`, `downloads.rs`, `running.rs` | `ModelsState`, jobs |
| Usage (6.13) | `ui/pages/usage/**`, `ui/widgets/bars.rs`, `fx_usage.rs` | `low_view::app::usage::UsageModel`, `low_view::usage`, `Host::usage_*` |
| Palette and switcher (6.6) | `ui/palette.rs`, `ui/switcher.rs` | `PaletteState` |
| Notifications (6.7) | `effects.rs` (existing plan) | `Effect::Notify` |

### 11.4 Data the design needed that did not exist

Each is additive. Until it lands, the fallback applies; nothing in the design is blocked.
All thirteen have landed, D3 in part (status column); the fallbacks stay as what
an app does with an older host.

| # | Addition | Used by | Fallback | Status (Wave 4) |
|---|---|---|---|---|
| D1 | `detail: Option<String>` on the session status event (`AppEvent::Status`), a few words from the host: the phase, the request's title, the error's first line, "6 files changed" | Second line of session rows (5.13); notifications (6.7) | The state's word alone | Landed: `AppEvent::Status.detail`, both apps. |
| D2 | `SessionStatus::Queued`, set by the local-model gate, with the session it waits behind | Session rows, status line, model manager (7.8) | Shown as "Working" | Landed: the local-model gate queues sessions (`AppEvent::Queue`), both apps. |
| D3 | The resolved palette in `Hello.theme` (base, derived, layers), and a notification when the theme changes | macOS colours (3.1) | The built-in palettes from the generated file | Landed in part: the host sends `Theme.palette` (protocol 16); the bridge fixtures leave it out. No event says that the theme changed. |
| D4 | In terminal view the host keeps sending `status`, `pending`, `todos` and `changes` for the session, without cell patches | The inspector and sidebar staying live (6.2) | The app re-attaches the rich view in the background | Landed: the host pauses cell patches in the terminal view and keeps the rest live. |
| D5 | `elapsed_ms` on finished reasoning cells | "Thought for 14 s" (5.19) | "Thought · 96 words" | Landed: `elapsed_ms`, from the engine's `reasoning_ms` on replay. |
| D6 | The reasoning levels the model accepts, and whether it has a control at all, in the session's status | The effort picker (5.17) | All six levels are offered; the nearest lower one is used | Landed: `Status.reasoning_control`; both effort pickers read it. |
| D7 | The list of pins (number and text) in the session state | Context tab (6.1.5) | "Pinned notes are listed in the full report." | Landed: `pins` in the snapshot and on the wire; both apps list the pins. |
| D8 | In the model overview, per running server: the plan's memory parts (weights, KV, compute, budget), the sessions using it, and who is queued | Memory-fit bar, Running view, sidebar foot (5.10, 6.5) | Total only; no session list | Landed: `memory`, `sessions`, `holder` and `queued` of `models.overview`'s running servers. The inspector's Model tab reads its model's running server there; `ServerStatus.memory_mb` is withdrawn. The "less than 1 GB left" warning needs no new field (12.7). |
| D9 | An operation to take back a queued message | A remove button on queued rows (5.17) | Queued rows cannot be removed | Landed: `Op::Unqueue`, both apps. |
| D10 | Table cells kept apart, and link targets, in parsed markdown (already listed in the macOS plan) | Tables and links (5.19) | Table rows as mono text; links not clickable | Landed: table cells and `href` on the wire and in `low_view::markdown`. |
| D11 | `Decision::AllowProject` writing the rule to the project's settings | "For this project" in the approval menu (5.21) | The item is not shown | Landed: the engine writes the rule to `.low/settings.toml`; both approval menus offer it. |
| D12 | Changing the model inside a session (`Op::SetModel`) | Model picker (5.17) | "Starts a new session" | Landed: `Op::SetModel`, `/model`, both model pickers, and "Use in this session" (12.5). |
| D13 | Keys in `[app]` and `[ui]` named in 6.4 that do not exist yet (`default_view`, `on_start`, `send_key`, `density`, `text_scale`, `wide_transcript`, `tool_steps`, `wrap_code`, `reduce_motion`, `low_memory`, `notify.*`, `follow_system`, `theme_light`, `theme_dark`), and a default effort | Settings (6.4) | Kept in the app's own state file until the keys exist | Landed: the keys are in config.toml (`settings.get` lists them), and `default_effort`. |

## 12. Work packages

For several agents working at once. Each package owns a set of files that no other
package touches, builds against stated contracts, and is done when its checks pass
without a person looking at the screen.

### 12.1 The packages

`E` packages are the egui app, `M` packages the macOS app. An `M` package restyles and
completes the views that the macOS plan's package of the same area created; where that
package (S2 to S9) is still under way, the `M` package is the same owner's next task. No
package changes models, host calls or wire types except through 11.4.

| ID | Package | Owns | Needs |
|---|---|---|---|
| **W0** | Tokens and palette | `crates/low-view/src/tokens.rs`, `format.rs`, `group.rs`; the edits to `theme.rs` and the exports in `lib.rs`; `crates/low-view/examples/design_tokens.rs`; `apps/macos/Sources/LowUI/Design/Tokens.generated.swift`; `docs/design/mockups/tokens.css`; `docs/themes.md`; `tests/fixtures/ui/` | nothing |
| **E1** | egui foundation | `crates/low-app/src/ui/mod.rs` (declares every module of 11.3, each created as a stub), `ui/theme.rs`, `fonts.rs`, `icons.rs`, `a11y.rs`, all of `ui/widgets/`; `crates/low-app/assets/fonts/`; `crates/low-app/tests/widgets.rs`; removes `src/spinner.rs` | W0 |
| **M1** | SwiftUI foundation | `LowUI/Design/` (except the generated file), `LowUI/Components/`; `Tests/LowUITests/Components*` | W0 |
| **E2** | egui shell | `ui/frame.rs`, `panes.rs`, `sidebar.rs`, `header.rs`, `banners.rs`, `toasts.rs`, `failure.rs`; `tests/shell.rs` | E1 |
| **M2** | macOS shell | `LowUI/Shell/` except `SidebarFooter.swift`; `LowApp/AppCommands.swift` | M1 |
| **E3** | egui transcript | `ui/session/transcript.rs`, `cells.rs`, `md.rs`, `reasoning.rs`, `tool.rs`, `code.rs`, `filechip.rs`, `jump.rs`, `new_session.rs`; `tests/transcript.rs` | E1 |
| **M3** | macOS transcript | `LowUI/Transcript/` | M1 |
| **E4** | egui composer, status, approvals | `ui/session/composer.rs`, `completion.rs`, `pickers.rs`, `plan_strip.rs`, `queued.rs`, `status_line.rs`, `meter.rs`, `approval.rs`; `ui/widgets/diff.rs` (handed over by E1 as a stub); `tests/composer.rs`, `tests/approval.rs` | E1 |
| **M4** | macOS composer, status, approvals | `LowUI/Composer/`, `StatusBar/`, `Approvals/`, `Common/DiffView.swift` | M1 |
| **E5** | egui inspector | `ui/inspector/`; `tests/inspector.rs` | E1; uses the diff widget read-only |
| **M5** | macOS inspector | `LowUI/Inspector/` | M1 |
| **E6** | egui onboarding | `ui/pages/onboarding/`; `tests/onboarding.rs` | E1 |
| **M6** | macOS onboarding | `LowUI/Onboarding/` | M1 |
| **E7** | egui settings | `ui/pages/settings/`; `tests/settings.rs` | E1 |
| **M7** | macOS settings | `LowUI/Settings/` | M1 |
| **E8** | egui model manager | `ui/pages/models/`, `ui/sidebar_foot.rs`; `tests/models.rs` | E1 |
| **M8** | macOS model manager | `LowUI/Models/`, `LowUI/Shell/SidebarFooter.swift` | M1 |
| **E9** | egui palette and switcher | `ui/palette.rs`, `ui/switcher.rs`; `tests/palette.rs` | E1 |
| **M9** | macOS palette and switcher | `LowUI/Palette/`; `LowApp/Notifier.swift` | M1 |
| **E10** | egui terminal view in place | `ui/session/terminal.rs`, and the changes to `term/view.rs` that the placement needs; `tests/termview.rs` | E2 |
| **M10** | macOS terminal view | `LowUI/Terminal/` | M2 |
| **X1** | Parity and performance (the lead) | The outline fixtures; `--self-test` in both apps; `docs/app-perf.md`; fixes at the seams; `RootView.swift`, `SessionScreen.swift`, `ui/mod.rs` after E1 | all |

Each package also owns the tests that mirror its files. The lead alone edits
`docs/design/ui-spec.md`, `docs/design/tokens.toml`, the mockup pages, `README.md`,
`CHANGELOG.md`, and the files frozen by the macOS plan. A package that finds the
specification wrong or silent says so to the lead; it does not improvise a value.

### 12.2 Order

1. **W0**, alone. Everything depends on its token and palette types.
2. **E1** and **M1**, in parallel. They end with a gallery of every component (a test
   fixture in egui, a preview view in SwiftUI) that the screen packages copy from.
3. **E2** and **M2**: the frame the screens sit in.
4. **E3, E4, M3, M4**: the session.
5. **E5 to E9, M5 to M9**, in any order.
6. **E10, M10**.
7. **X1**.

From step 2 on, one agent per package can work at once; ownership is disjoint, so the
order only keeps `main` runnable. Each package rebases on `main`, keeps its tests green,
and commits in small pieces.

### 12.3 Contracts

**Tokens and palette (W0 gives; everyone takes).**

```rust
// crates/low-view/src/tokens.rs
pub struct Tokens { /* space, radius, stroke, sizes, layout, type scale, motion,
                       elevation, low_memory, icons, glyphs, syntax, status */ }
impl Tokens {
    pub fn get() -> &'static Tokens;
    pub fn sizes(&self, density: Density) -> &SizeSet;
    pub fn icon(&self, name: &str) -> Option<&IconPaths>;      // 16 x 16
    pub fn glyph(&self, name: &str) -> Option<&IconPaths>;     // 12 x 12
}
pub enum Density { Comfortable, Compact }
pub struct Layer { pub color: Rgb, pub alpha: f32 }
pub struct Palette {            // Serialize + Deserialize; sent to the macOS app
    pub base: Colors,           // the 20 roles
    pub sidebar: Rgb, pub overlay: Rgb, pub user_bubble: Rgb, pub border_subtle: Rgb,
    pub border_strong: Rgb, pub text_strong: Rgb, pub text_disabled: Rgb,
    pub accent_hover: Rgb, pub accent_pressed: Rgb, pub on_accent: Rgb, pub on_error: Rgb,
    pub hover: Layer, pub pressed: Layer, pub selected: Layer, pub accent_soft: Layer,
    pub success_soft: Layer, pub warning_soft: Layer, pub error_soft: Layer,
    pub diff_add_bg: Layer, pub diff_del_bg: Layer, pub scrim: Layer, pub shadow: Layer,
    pub high_contrast: bool, pub dark: bool,
}
impl Palette { pub fn resolve(theme: &Theme) -> Palette; }
pub fn contrast(a: Rgb, b: Rgb) -> f64;
```

The generated Swift file exposes the same names: `Tokens.Space.sp8`, `Tokens.Radius.md`,
`Tokens.Size.comfortable.control`, `Tokens.Layout.sidebarDefault`, `Tokens.Motion.baseMs`,
`Tokens.icons["search"]`, `Palette` (Codable, same fields in camel case),
`Palette.builtin["low-dark"]`.

**The look (E1 and M1 give).** One value carries everything a component needs to draw.

```rust
// crates/low-app/src/ui/theme.rs
pub struct Look { pub palette: Palette, pub size: SizeSet, pub density: Density,
                  pub text_scale: f32, pub reduce_motion: bool, pub low_memory: bool,
                  pub weights: bool /* the interface font has a weight axis */ }
pub fn look(ui: &egui::Ui) -> std::sync::Arc<Look>;       // stored in the egui context
pub fn apply(ctx: &egui::Context, look: Look);            // on start and on any change
```

```swift
// LowUI/Design/Look.swift
public struct Look: Sendable { public var palette: Palette; public var size: SizeSet
    public var density: Density; public var textScale: Double
    public var reduceMotion: Bool; public var lowMemory: Bool }
extension EnvironmentValues { public var look: Look { get set } }
```

**Components.** In egui each is a builder that implements `egui::Widget`, added with
`ui.add(...)`, and returns the `Response`; it reads the look itself:
`Button::new("Allow once").primary().keycap(Key::AllowOnce)`,
`IconButton::new(Icon::Sidebar, names::SIDEBAR).toggled(open)`,
`Segmented::new(names::VIEW, &mut value, &[("Rich", Icon::Chat), ("Terminal", Icon::Terminal)])`.
In SwiftUI each is a `View` with the same vocabulary:
`LowButton("Allow once", variant: .primary, keycap: .allowOnce) { … }`,
`IconButton(.sidebar, name: A11y.sidebar, isOn: $open)`. A component never takes a colour
or a size as a parameter: variants and the look decide.

**Screens.** egui: a screen is a function
`fn sidebar(ui: &mut egui::Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>)`.
It draws from the model, never changes it, and reports what the user did as actions.
SwiftUI: a screen is a `View` with `init(model:)` that reads an observable model and
calls its methods.

**Names.** `ui/a11y.rs` (`pub mod names`) and `Design/A11yNames.swift` (`enum A11y`) hold
the names of 8.3 as constants. Both must contain exactly the lines of
`tests/fixtures/ui/a11y-names.txt`.

**Pure functions** (in `low-view` for egui and the bridge; mirrored in `LowModels` only
where Swift cannot get the result from the host): the status line's text for a status;
the meter's state and label; relative time; number formats; grouping of tool cells; line
numbers of a diff; which panes are docked at a width; the palette's result list for a
query; the grid size for an area and a cell size; the composer's placeholder and buttons
for a situation. Every one has table-driven tests.

### 12.4 Acceptance checks

All run headless: `cargo test` (egui through `egui_kittest`, with
`--no-default-features`), `scripts/swift.sh test` (Swift Testing), and `--self-test` on
each app.

| ID | Passes when |
|---|---|
| W0 | The built-in themes in `theme.rs` equal `tokens.toml`. `Palette::resolve` of each built-in theme equals its `derived` table and layer values. Every ratio in the tables of 3.4 is recomputed and meets its target. A theme file with only `[colors]` resolves; an `[app]` override applies; an unknown `[app]` key is an error naming it. Every icon and glyph path parses with only M, L, C, Z and stays inside its grid; every icon has an `sf` name except `logo` and `thought`. The generated Swift file and `tokens.css` equal the generator's output. `a11y-names.txt` exists and has no duplicate. |
| E1 | In a gallery harness: every widget is found by role and name; Space and Enter activate; disabled widgets are skipped by Tab; a segmented control and a tab bar move with arrow keys; a menu opens, moves, chooses and closes by keyboard and returns focus. Control heights equal the size tokens in both densities. The harness goes idle (no repaint requested) with every widget on screen; a spinner asks for its next frame no sooner than 125 ms (250 ms in reading mode). Drawing an icon twice builds its shape once. |
| M1 | Every component's descriptor (a pure function returning role, name, value) matches 8.3. `ImageRenderer` renders the gallery in the four palettes and both densities to non-empty images. `LowIcon` parses every path. Sizes come from `Look.size`. |
| E2, M2 | The outline of the workspace for three fixtures (no projects; one idle session; sessions in every state) equals the expected outline. State to glyph, word and colour follows 5.9 for all nine states. The pane rule of 4.5 holds at widths 1280, 1000, 700 and 600 (which panes are docked, which are drawers). Search filters rows. The sidebar and inspector keys toggle. Relative times and second lines follow 5.13. egui: Esc closes a drawer. macOS: the menu bar holds every G action of 7.1. |
| E3, M3 | Replaying the chat fixtures yields the expected outline. Grouping: two or more finished read-only steps fold; a failed one ends the group; a running last step shows its title. Markdown blocks render to the expected segments. The follow rules of 7.6 hold as a state machine (scroll, send, new content, approval). With 10,000 cells, laid-out cells stay within the view plus overscan. Streaming requests frames no faster than 30 a second. |
| E4, M4 | The composer's placeholder and buttons match the tables of 5.17 for every situation. Enter, Shift+Enter, Up, Tab and Esc behave as specified. Completion opens on `/` and `@`, filters, inserts. Each approval button and key sends the exact `Op`; the approval keys do nothing while the composer has focus and text. The status line's text matches 5.18 for each phase. The meter's state and label change at `warn_at` and `compact_at`. Diff line numbers are right on fixtures; the one-number form is used below 420. |
| E5, M5 | The Changes list follows `changes`. Selecting a file sends `file_diff`. Revert sends `revert_file` after confirmation; "Revert all" sends one per file. The reviewed mark clears when the file changes. The rewind dialog sends `rewind_preview`, shows its files, and sends `rewind` with the flags of the chosen radio; it is disabled during a turn. The Context tab's numbers equal the meter fixture; the compaction popover contains the formatted re-read time. |
| E6, M6 | Each path of step 2 reaches the end with the expected effects through fakes: a pull job started; a key stored and tested; a server detected and a model chosen. "Continue" and "Start" are enabled exactly as 6.3 says. Every job event maps to the stated download state. Skipping leads to the workspace with the banner. |
| E7, M7 | For every row of 6.4, changing the control issues the stated key and value (one table-driven test). An invalid rule shows the parser's message. A shortcut already in use shows the conflict. Search dims and highlights. Choosing a theme changes the look. |
| E8, M8 | The overview fixture yields the expected outline of Installed, Catalog, Downloads and Running. Fit-bar segment widths equal `round(part / budget * width)`. Verdicts map to the three chips. Each download state of 6.5 follows from its job events. Buttons start, pause, cancel and remove through the right calls. The sidebar foot follows jobs and servers. |
| E9, M9 | The shared fuzzy vectors pass. The palette's groups, order and limits for the queries "", "com", ">th" and "/co" equal the expected lists. The switcher orders by recent use. A notification is produced once per change of state and never for the session on screen. |
| E10, M10 | F2 and the header control switch the view and back, mid-turn, keeping the draft. Every G key of 7.1 is taken by the app and every other key reaches the terminal program (one table-driven test). The grid size for an area and a cell size follows 6.2. While the terminal view is on, the inspector's Changes, Plan and Context still follow the session. |
| X1 | Both apps produce the expected outline for each of the six mockup screens from the shared fixture, so their structure is the same (the rules below). The palette's results on the palette screen equal `tests/fixtures/ui/palette.json`. `--self-test` reports zero frames (egui) or updates (macOS) in two idle seconds for each case of 10.5, stays within the redraw limits, draws no shadow in low-memory mode, and prints memory and first-frame time, which are recorded in `docs/app-perf.md`. |

**Parity outlines (X1).** The six screens are `workspace`, `terminal`, `onboarding`,
`settings-providers`, `models` and `palette`. Their state is built once, in
`low_view::fixtures` (the egui tests draw it), and written in bridge form by `low-bridge`'s
`ui_fixtures` example to `tests/fixtures/ui/screens/<screen>.jsonl` (the macOS tests replay
it; a golden test keeps the files equal to the generator). What the user does on a screen
(opening the inspector on Changes, the terminal view, the palette, a route) is not a
message: each app's test does it after the replay. `tests/fixtures/ui/outline-<screen>.txt`
is the expected outline, in the format of `low_view::outline`:

- One element a line: two spaces a level, a canonical role (`low_view::outline::ROLES`),
  one space, the accessible name. No values and no states.
- What is listed: every control, the elements of the table of 8.3, headings, and cards as
  groups. Plain text (role `text`) only for the fit chips. Containers nest their content:
  lists, radio groups, tab lists, tab panels, groups and dialogs. Layout containers without
  a name are left out and their content takes their place.
- Order is reading order (7.2): the sidebar (top, list, foot), the header, the chat area
  (the session banner, the transcript with a waiting card inside it, then the dock top
  down: queued messages, plan strip, composer, its controls, the status line, the context
  meter), the inspector.
- While a modal dialog or the palette is open, the outline is the dialog alone.
- A line only one app has starts with `[egui] ` or `[mac] `. Allowed: the pane grips (egui
  names them; macOS uses the system split view's dividers), "Back to sessions" (egui shows
  Settings in the window; macOS has a Settings window), and the drawers of narrow windows.

What these checks cannot see, and a person must review against the mockups once per
platform: exact spacing and alignment, text rendering, the feel of scrolling and resizing,
input methods, and the screen reader's speech.

### 12.5 Settled in Wave 4

Questions the packages raised, answered. Where the apps disagreed, the choice is marked
with the app that changes. Everything else here is what both apps do already.

**Words.**

| Where | Words |
|---|---|
| Trust dialog (4.3), before the first session of an undecided folder with its own settings or commands | Title "Trust {folder}?"; text "This folder has its own settings or commands for LOW, in .low/ or imported by LOW.md. They are used only in folders you trust, since anyone could have written them. You can change this in Settings › Projects."; buttons "Don't trust" (the default, also Esc) and "Trust". |
| Settings › Projects | Beside the "Trusted" toggle of a folder nobody has answered for: "Not decided yet". Turning it on asks: "Trust {project}?", "The project's own rules and commands will apply.", "Cancel", "Trust". Removing: "Remove {project} from LOW?", "The folder and its files are not touched." (6.4). |
| Stop on a model sessions use (5.17, 6.5), in a popover | One session: "1 session uses this model." over "If it is answering, it stops; otherwise it loads the model again on its next message." Several: "{n} sessions use this model." over "One that is answering stops; the others load it again on their next message." Buttons "Cancel" and "Stop". No question when no session uses it. |
| Making a model the default (6.4, 6.5) | Toast "{model} is the default for new sessions." ({model} without its provider), with the button "Use in this session" when a session is on screen and runs another model; it sends `Op::SetModel` (D12). |
| Model picker, a stopped local model that fits | "Stopped" (5.17); "Tight" and "Too big" for the others. |
| Revert (6.9) | One file: "Reverted {path}". "Revert all": one toast, "Reverted {n} files". |
| Rewind (6.10) | "Rewound · {n} files restored", "Rewound · 1 file restored", or "Rewound" when no file changed. "Files only" keeps the conversation, so its note is only "This cannot be undone." |
| Copying | "Copied the diagnostics" (Settings › Advanced); "Copied the install command" (How to install); "Copied" elsewhere. Each is the toast's title, with no text under it. |
| Dropping files (7.4) | Ten at most, in the composer and in the terminal view; the rest are left out with the toast "{n} files were left out" ("1 file was left out"). |
| Rewinding with a draft in the composer (6.10) | The rewound message goes back into the composer only when it is empty; otherwise the draft stays and a toast titled "Your draft was kept", with the message's first line, offers "Insert the old message". |
| Queued message (5.17) | Its remove button is named "Take back" (8.3, D9). |
| Machine line (6.5) | "16 GB memory · Apple M5 · 10.6 GB usable for models": installed memory in whole GB; then "· llama.cpp b6123" when the host reports the server's version (`server_version` of `models.overview`'s machine). Nothing else about llama.cpp when it is found; the warning row when it is not. |
| Model inspector tab, "Tokens read" (6.1.5) | Everything the model read: input, cache reads and cache writes (`Usage::prompt_total`), then "· {n} from cache". |
| Context categories (6.1.5, 5.18) | System prompt, Tool definitions, Memory and summary, Pinned notes, Your messages, Replies, Reasoning, Tool results, Images. |
| Status line (5.18) | Its accessible name is the "Text" column ("Waiting for your approval"); the rest is its value (8.3). |
| Open elsewhere (6.11) | "It is in use by {program} (process {pid})." where {program} is "low in a terminal" (the lock says `terminal`, or from older versions `interactive` or `headless`), "the LOW app" (`app`), or "another LOW process" (anything else, or nothing). |
| Sidebar filter's value (8.3) | "Grouped by project" or "Most recent first", then ", archived shown" when archived sessions are shown: "Grouped by project, archived shown". |

**Remedies** on session banners (6.11), the same in both apps: "Try again" (a load that
failed, a model that did not fit, or after "No connection", where it sends `continue` so
the turn goes on), "Open the model manager", "Open the catalog", "Use another model",
"Open Providers", "How to install" (copies `brew install llama.cpp` or the platform's
command), "Locate…" (llama-server, or a project folder that moved: `projects.update`
with `path`), "Compact…", "Remove the project", "Open config.toml", "Reload"
(`config.reload`), and for a model that does not fit, "Use {ctx}" ("Use 32K") and
"Use {kv}" ("Use q8_0"), which write the local model's own `ctx` or `kv` and start it
again. While a session's folder is missing, its composer is disabled and its placeholder
is the banner's sentence.

**Behaviour.**

- Esc and toasts: 4.3 (the newest toast closes before a drawer). Drawers are full height
  below the app banner.
- An approval that arrives while the user reads further up does not scroll (5.21 follows
  7.6).
- The inspector's tab belongs to the window (4.6); 7.8 no longer lists it per session.
- The approved plan stays in the transcript, as the finished plan card; the Plan tab shows
  the to-do list only.
- The meter's warn and compact points are the host's `warn_at` and `compact_at`, in
  tokens; their percentages in Settings › Context are of the whole window (`window`), not
  of the window less the reserved output.
- "Comment to the agent" refers to the new file's lines: `@src/lexer.rs:40-47`.
- `/quit` in the rich view closes the session view: nothing is selected, as after closing
  a session.
- Typing while the first model downloads (6.12): the composer takes the message and sends
  it once the session opens.
- Plan cards draw their plan with the transcript's markdown renderer.
- The palette (6.6): `tests/fixtures/ui/palette.json`, made from `low_view::palette`, is the
  reference for groups, titles, order and limits, not the mockup's list. A `>` or `/` query
  keeps the limits of the table (8 actions, 5 commands).
- Number formats (7.9): tokens below 1,000 as they are ("900", never "0.9K"); sizes below
  1 GB in whole MB ("312 MB", never "0.3 GB" or "312.4 MB").
- Disabled radio cards: title and line in `text_disabled`, the outline `border_subtle`.
  Disabled controls are exempt from the contrast targets (3.4), so a disabled card's line
  says why it cannot be chosen.
- Terminal view (6.2): drops as in the composer (ten at most, `@path`); `dim` text is
  mixed 0.45 of the way to the background; an input method's text is drawn at the cursor
  cell and its candidate window is placed under it. The macOS grid is drawn with `Canvas`
  (9.2).
- Highlighting (5.22): diff code blocks class added lines as strings, removed lines as
  numbers (the warning colour), hunk ranges as types and headers as keywords; the diff
  view itself (5.23) colours by line kind, not by class.
- The self-test's report and its fields are described in `docs/app-perf.md` (10.5).
- The pane grips' value (8.3), "260 points": on macOS the system splitter's value
  description, which VoiceOver reads; AppKit keeps the splitter's own value, the
  divider's position.
- `low://` links open what they name and bring the window forward, as `low app` does:
  `low://session/{id}`, `low://project/{path}`, `low://open?project={path}&session={id}`
  (either or both; percent-encoded), and `low://` or any other link of the scheme for the
  window alone. A session id is letters, digits, `-` and `_`; anything else in a link is
  left out.
- "Add a .gguf file…" (6.5) is never disabled. It opens the file chooser and adds the
  file it picks at once (`models.add_file`); the dialog with the file's plan waits for a
  host plan of a file on this computer. "Add from Hugging Face…" looks the address up
  (`models.files`) and shows the catalog's file table, then "Download {size}".
- A model card (6.5) reads as the mockup does: its name, its chips, its buttons, the meta
  line, then the memory bar (`image Memory`) and the facts.
- The parity outlines keep only the differences 12.4 allows. The approval card's title is
  not a heading (the card's name already says it), the welcome card of 6.12 is not a named
  group, and a ChatGPT account's row is not a group inside "Use your ChatGPT plan".

**Status of 12.4.** The checks of W0 and of the E and M packages run in both apps' test
suites. For X1, the shared parts are in place: the six screens' state and their bridge
form (with the golden test), the six outlines and `palette.json`. Each app's outline tests
against them, and the figures of 10.5 are in `docs/app-perf.md`, measured by the lead at
the end of Wave 4.

### 12.6 Settled in Wave 5

| Where | Words |
|---|---|
| A sub-agent that hit a limit | Its result ends with one marker: "[stopped: step limit of {n}]", "[stopped: time limit of {s} s]", "[stopped: token limit of {n}]" or "[stopped: interrupted by the user]". |
| An approval asked by a sub-agent | The approval card's question starts with "From the sub-agent: ", then the sub-agent's task. |
| An MCP server that changed its tools | Notice: "server `{name}` changed its tools; this session uses the new list after /compact or /clear". Shown once per change. |
| Settings › MCP servers, card states | "Ready", "Needs trust", "Turned off". Controls are named "Enabled", "Key for {server}", "Tools ({n})", "Refresh tools", "Set key…", "Remove key", "Show log" / "Hide log"; on macOS also "Project". |
| Default mode (6.6) | "Auto mode is offered when the sandbox is on and its check passes; otherwise only when LOW is started with --dangerously-auto." |
| Check for updates | See the General row in 6.6: "Check now" only, never on a timer. |

A pre-tool hook cannot block `task` itself; it sees and can block each tool call the
sub-agent makes.

### 12.7 Settled in W5.5

| Where | Words |
|---|---|
| Model card in low-memory mode (10.3, 6.5) | A warning banner on the card of an installed model that is not running and has a `plan`, on a machine with no GPU or a `unified` one, when `left = machine.ram_available_mb − plan.used_mib()` (both from `models.overview`) is below 1024: "This model leaves {n} MB for everything else. LOW and other applications may become slow." {n} is `left` in whole MB (7.9), and 0 when the plan needs more than is available. Not shown outside low-memory mode. |
| Status line during a compaction (5.18) | Spinner, "Compacting", then the clock, with Esc "stops". It is shown over every phase; only a loading local model comes before it. A compaction on a local model shows no reading progress, in both apps. |
| "Add a price…" (6.13) | Names the first model none of whose requests has a price; when every unpriced model has some priced requests, the first with an unpriced request. |
| Settings › Advanced, Renderer (egui app, 6.4) | Automatic, OpenGL or wgpu, written to `[app] renderer` as `"auto"`, `"opengl"` or `"wgpu"`; "Takes effect when LOW restarts." `LOW_RENDERER` still wins. The Linux build has no wgpu: there `"wgpu"` means Automatic. |

**Behaviour.**

- The inspector's Model tab (6.1.5) takes its memory-fit bar, "· q8_0 KV cache" and "1
  other session is waiting for this model" from the running server of its model in
  `models.overview` (D8). The overview is read when the tab is shown and again on `server`
  events, never on a timer. Without a running server, no bar. With more than one waiting:
  "{n} other sessions are waiting for this model"; the session on screen is never counted.
- "Copy diagnostics" (Settings › Advanced) asks the host (`app.diagnostics`) in both apps;
  an older host without the method leaves the Mac's button disabled with its reason. Success
  is the toast "Copied the diagnostics"; any other failure is an error toast titled with the
  host's message.
- A custom server's model window is written with `settings.set` and `model`
  (`providers.<id>.models.context_window`), never as a table.
- The parity of the settings rows (6.4): `tests/fixtures/ui/settings-rows.json`, made from
  `low_view::app::settings::ROWS`, is the reference for the rows each app lists; every
  palette setting is a row there or one of the listed composites. Two rows differ on purpose:
  the Mac words `app.send_key`'s choices with its own keys (⌘↩), and shows `app.reduce_motion`
  as a fact, because macOS decides it.
- The inspector's diff view and the common diff view stay apart; they share the line
  numbering.
- `-m MODEL` reaches only an app that `low app` starts; an app already running opens the
  folder or session and ignores the model.

## 13. Open questions

For the project's owner. Each has the choice this specification made, so work can start;
changing an answer changes the sections named.

1. **Theme colours.** Sixteen built-in colour values change so that text passes contrast
   (3.2). The terminal program shares the themes and gets the same values. Accept, or keep
   the old values for the terminal program and let the app differ?
2. **The names "Rich" and "Terminal"** for the two views come from the existing plans.
   Alternatives: "Chat | Terminal", "App | Terminal". (6.1.2, 6.2)
3. **A bundled interface font for the egui app**: a Latin subset of Inter (OFL 1.1, at
   most 260 KB) gives real weights and the same text on Windows and Linux. The
   alternative ships nothing new and uses egui's Ubuntu-Light, with emphasis by colour
   only. The font's reserved-name terms were not checked; the file is named `LowUI.ttf`
   to be safe. (3.5)
4. **Inspector opens by itself once**, the first time a session changes a file or makes a
   plan. Keep, or leave it closed until asked? (4.4)
5. **The mark** (three bars, the lowest filled) is a placeholder. An application icon is
   still needed for the Dock, the taskbar and the installers. (3.9)
6. **Read-only steps are folded by default** ("explored 4 files, 2 searches"). People who
   want every step can change "Tool steps". Is folded the right default? (5.20)
7. **Approving from the keyboard**: Mod+Enter allows once from anywhere in the window
   unless the user is typing; Esc stops a turn without asking. Both follow other agent
   apps. Comfortable? (5.21, 7.1)
8. **Small additions to the engine and host** that the design uses (11.4), above all D1 (a
   few words of detail with each state), D2 (a "queued" state), D4 (the inspector staying
   live in terminal view) and D8 (memory parts per running model). Approve them as part
   of the app work?
9. **Low-memory mode turns off syntax colours** on machines with 8 GB or less. That is
   the largest visible loss. Keep the threshold, or make colours a separate switch? (10.3)
10. **Minimum window size**: 480 x 360 in the egui app (panes become drawers), 640 x 400 on
    macOS (panes stay docked). (4.5)
11. **Left out of version 1**: reverting single hunks, staging and committing, search
    inside a conversation, images in messages, steering a running turn, reordering by
    drag, translations and right-to-left layout. Any of these needed sooner?
12. **Notifications carry no buttons**, so nothing is approved unseen. Keep? (6.7)

## Appendix A. Sources

Read in November 2026. Labels are those used in section 2. Product documentation unless
noted; nothing here was checked against a running app.

Claude Code desktop and web
- A1 https://code.claude.com/docs/en/desktop.md
- A5 https://code.claude.com/docs/en/web-quickstart.md
- A7 user reports, seen only as search results: https://claudeissues.com/issue/74172-desktop-app-sidebar-running-indicator-stays-pulsing-on-idle-sessions-esp-after-i

Codex in the ChatGPT desktop app
- O3 https://learn.chatgpt.com/docs/reference/commands.md
- O4 https://learn.chatgpt.com/docs/projects.md
- O8 https://learn.chatgpt.com/docs/code-review.md
- O9 https://learn.chatgpt.com/docs/permission-modes.md
- O10 https://learn.chatgpt.com/docs/notifications.md
- O12 https://learn.chatgpt.com/docs/integrated-terminal.md
- O13 https://learn.chatgpt.com/docs/reference/slash-commands.md
- O14 https://learn.chatgpt.com/docs/models.md

Cursor
- R3 https://cursor.com/docs/release-notes
- R6 https://cursor.com/docs/agent/overview
- R11 https://forum.cursor.com/t/agents-approval-window/170388 (forum)
- R12 https://forum.cursor.com/t/new-version-hides-agent-tool-call-details-in-defiance-of-setting/165292 (forum)
- R13 https://forum.cursor.com/t/when-using-agents-window-should-approve-undo-diffs-be-visible-and-actionable-in-the-files-tab-and-other-questions/160526 (forum)

Zed
- Z1 https://zed.dev/docs/ai/agent-panel
- Z2 https://zed.dev/docs/ai/tool-permissions
- Z3 https://zed.dev/docs/ai/agent-profiles
- Z5 https://zed.dev/docs/ai/parallel-agents
- Z6 https://zed.dev/releases/stable

OpenCode
- N1 https://opencode.ai/docs/tui/
- N2 https://opencode.ai/docs/keybinds/
- N3 desktop changelog: https://opencode.ai/changelog?area=desktop

GitHub Copilot in VS Code
- C2 https://code.visualstudio.com/docs/agents/run/agents-window
- C3 https://code.visualstudio.com/docs/agents/run/approvals
- C4 https://code.visualstudio.com/docs/copilot/chat/chat-checkpoints
- C5 https://code.visualstudio.com/docs/copilot/chat/copilot-chat
- C6 https://code.visualstudio.com/docs/agents/run/sessions/organize-sessions
- C12 https://code.visualstudio.com/updates/v1_103 (seen only as a search result)

Devin Desktop (formerly Windsurf)
- W3 https://docs.devin.ai/desktop/terminal
- W4 https://docs.devin.ai/desktop/agent-command-center

Warp
- P1 https://docs.warp.dev/agents/local-agents/interacting-with-agents/terminal-and-agent-modes/
- P2 https://docs.warp.dev/code/code-review/
- P4 https://docs.warp.dev/platform/managing-cloud-agents/
- P6 https://docs.warp.dev/agents/capabilities/task-lists/
- P7 https://docs.warp.dev/agents/capabilities/agent-notifications/

Others
- L1 Cline checkpoints: https://docs.cline.bot/features/checkpoints
- J1 Jan, managing models: https://docs.jan.ai/desktop/manage-models
- M7 LM Studio, third-party guide: https://jessefreeman.gitbook.io/ai-for-dev/installation/05_04_picking_models_in_lm_studio

Not verified, and treated as such above: how Claude Code's desktop app marks session
state in its sidebar; how the Codex view draws tool calls and approval buttons; the
visual style of every product; LM Studio's exact hardware labels.
