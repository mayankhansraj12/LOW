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
| Shift+Tab cycles the permission mode | Cursor [R3], Zed profiles [Z3], OpenCode agents [O2]; Claude Code desktop does not [A1] | Shift+Tab cycles, as in LOW's terminal program |
| Tool activity folded into summary rows that expand; a setting for how much is shown | Claude Code view modes [A1], Cursor "Explored N tools" and density setting [R12], VS Code "Completed N steps" [C5] | Read-only steps fold into one row; edits and commands get their own: section 5.20 |
| Approval inline in the chat, on the tool that asked, with once / always / deny | Zed [Z2], VS Code [C3], Devin Desktop [W3], Cursor [R3], Codex (Enter approves, Esc declines) [O3] | An inline card with the diff or command, four choices and keys: section 5.21 |
| A count of changed lines that opens a review surface at the side, with per-file revert | Claude Code Changes pane [A1][A5], Codex Review tab [O8], Cursor Changes tab [R13], Zed Review Changes [Z1], Warp Code Review pane [P2] | Header chip opens the inspector's Changes tab: section 6.9 |
| A to-do list shown as a compact strip near the composer and in full at the side | OpenCode to-do pill [O3], Warp task chip [P6], Cursor plan pill [R3], VS Code to-do list (unverified) [C12] | Plan strip above the composer and a Plan tab: sections 5.17, 5.24 |
| A context indicator near the composer with a breakdown on demand | Claude Code Context card [A1], Cursor usage ring [R3], Zed token count [Z1], Warp Context Usage [P1] | A meter that also gives the re-read time: section 5.18 |
| Messages typed during a turn are queued | Zed [Z1], VS Code [C5], Cursor [R6], OpenCode [O3], Claude Code [A1] | Queued and shown above the composer; no "steer" in version 1 |
| Rewind or checkpoints on user messages | Cursor [R6], VS Code [C4], OpenCode `/undo` [O1], Cline [L1]; Zed removed its checkpoints in 1.27 [Z6] | "Rewind to here" on every user message, with a file preview: section 6.10 |
| A command palette on Mod+K | Codex [O3], Cursor [R3]; Mod+Shift+P in VS Code and Zed | Mod+K, with Mod+Shift+P as a second binding: section 6.6 |
| An OS notification when a background session finishes or needs the user | Claude Code [A1], Codex [O10], Zed [Z1], Warp [P7], Devin Desktop [W4] | Same, never for the session in front: section 6.7 |
| Local model catalog with a "fits this computer" label per model or file, and download progress | Jan ("Fits" / "May be slow" / "Won't fit") [J1], LM Studio offload labels (unverified, third-party guide) [M7] | A verdict per file and a memory bar by part: section 6.5 |
| An embedded terminal as a pane or tab | Claude Code [A1], Codex [O12], Zed Terminal Threads [Z1], OpenCode [O3], Warp (terminal first) [P1] | Different on purpose: LOW's terminal view is its own terminal interface for the same session, not a shell |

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
| `[elevation.*]`, `[motion]`, `[motion.easing]`, `[low_memory]` | Shadows, durations, rates, and what low-memory mode changes. |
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
| `accent` | Primary buttons, the focus ring, links, the selected tab's underline, toggles that are on, running and unread glyphs. |
| `selection` | Selected text, and the selection in the terminal grid. |
| `user` | The tint of the user's message bubble (through `user_bubble`); the keyword syntax class. |
| `assistant` | The assistant's prose. |
| `thinking` | Reasoning text and its row label; comments in code. |
| `tool` | The verb of a tool row (`read`, `edit`, `bash`); the function syntax class. |
| `success`, `warning`, `error` | Results and notices: glyphs, short status words, and (through the `*_soft` layers) the fill of banners and chips. |
| `code` | Inline code and the plain text of code blocks and diffs. |
| `diff_add`, `diff_del` | The `+` and `−` markers and the line-count numbers; through layers, the fill of added and removed lines. |
| `meter_ok`, `meter_warn`, `meter_crit` | The fill of the context meter below the warning mark, between the marks, and at or above the compaction mark. |

Values of the built-in themes:

| Role | `low-dark` | `low-light` | `high-contrast` | `mono` |
|---|---|---|---|---|
| `background` | `#15171b` | `#fafaf7` | `#000000` | `#000000` |
| `surface` | `#1d2026` | `#f0f0ea` | `#101010` | `#111111` |
| `border` | `#30353f` | `#d4d4cc` | `#ffffff` | `#808080` |
| `text` | `#d8dbe2` | `#24262b` | `#ffffff` | `#ffffff` |
| `text_muted` | `#99a0ac` | `#5e6471` | `#c8c8c8` | `#a0a0a0` |
| `accent` | `#5fbfa6` | `#136f5d` | `#00e5ff` | `#ffffff` |
| `user` | `#8fb8ff` | `#2563c9` | `#ffff00` | `#ffffff` |
| `assistant` | `#d8dbe2` | `#24262b` | `#ffffff` | `#ffffff` |
| `thinking` | `#8d94a3` | `#666c76` | `#bdbdbd` | `#a0a0a0` |
| `tool` | `#c9a86a` | `#8a5a00` | `#ffb000` | `#ffffff` |
| `success` | `#6fcf8f` | `#1a7b42` | `#00ff6a` | `#ffffff` |
| `warning` | `#e6b450` | `#975f00` | `#ffd000` | `#ffffff` |
| `error` | `#f17d84` | `#c2353f` | `#ff6b6b` | `#ffffff` |
| `selection` | `#2b3a4a` | `#d9e8ff` | `#303060` | `#404040` |
| `code` | `#b8c4d6` | `#3d4452` | `#e0e0ff` | `#ffffff` |
| `diff_add` | `#6fcf8f` | `#1a7b42` | `#00ff6a` | `#ffffff` |
| `diff_del` | `#f17d84` | `#c2353f` | `#ff6b6b` | `#a0a0a0` |
| `meter_ok` | `#5fbfa6` | `#136f5d` | `#00e5ff` | `#ffffff` |
| `meter_warn` | `#e6b450` | `#975f00` | `#ffd000` | `#ffffff` |
| `meter_crit` | `#f17d84` | `#c2353f` | `#ff6b6b` | `#ffffff` |

Sixteen of these values differ from `crates/low-view/src/theme.rs` as it is today. They
are changed so that every text role reaches 4.5 : 1 on every surface it may sit on (3.4).
The work package that owns `theme.rs` (W0) updates it; the terminal program gets the same
slightly stronger colours.

| Theme | Role | Was | Now |
|---|---|---|---|
| low-dark | `text_muted` | `#8a92a0` | `#99a0ac` |
| low-dark | `thinking` | `#7d8597` | `#8d94a3` |
| low-dark | `error`, `diff_del`, `meter_crit` | `#ef6b73` | `#f17d84` |
| low-light | `text_muted` | `#6b7280` | `#5e6471` |
| low-light | `accent`, `meter_ok` | `#16806b` | `#136f5d` |
| low-light | `thinking` | `#7a808c` | `#666c76` |
| low-light | `success`, `diff_add` | `#1d8a4a` | `#1a7b42` |
| low-light | `warning`, `meter_warn` | `#a86a00` | `#975f00` |
| high-contrast | `error`, `diff_del`, `meter_crit` | `#ff4040` | `#ff6b6b` |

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

`on_accent` and `on_error` (text and icons on a fill of `accent` or `error`) come from
`[derive.on]`: take `d = mix(source, #000000, 0.86)`; the result is `d` when
`contrast(source, d) >= contrast(source, #ffffff)`, else `#ffffff`. `contrast` is the
WCAG 2 contrast ratio from relative luminance.

Resulting values of the built-in themes (the `derived` tables of the token file):

| Role | `low-dark` | `low-light` | `high-contrast` | `mono` |
|---|---|---|---|---|
| `sidebar` | `#101215` | `#f1f1ee` | `#000000` | `#000000` |
| `overlay` | `#282b31` | `#fefefd` | `#1e1e1e` | `#1f1f1f` |
| `user_bubble` | `#2b3240` | `#dce2e7` | `#2d2d0e` | `#2e2e2e` |
| `border_subtle` | `#23262d` | `#e7e7e2` | `#ffffff` | `#404040` |
| `border_strong` | `#666a73` | `#888987` | `#ffffff` | `#a9a9a9` |
| `text_strong` | `#eff1f3` | `#0e0f11` | `#ffffff` | `#ffffff` |
| `text_disabled` | `#5e626b` | `#a4a8ad` | `#8c8c8c` | `#585858` |
| `accent_hover` | `#75c8b2` | `#105f50` | `#24e9ff` | `#ffffff` |
| `accent_pressed` | `#52a48f` | `#0e5245` | `#00c5db` | `#dbdbdb` |
| `on_accent` | `#0d1b17` | `#ffffff` | `#002024` | `#242424` |
| `on_error` | `#221212` | `#ffffff` | `#240f0f` | `#242424` |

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

**Layers** are a base colour at an opacity, drawn over whatever is below. They come from
`[derive.<profile>.layer]` as `role = [colour, alpha]`:

| Layer | colour | dark | light | high_contrast |
|---|---|---|---|---|
| `hover` | `text` | 0.06 | 0.05 | 0.12 |
| `pressed` | `text` | 0.10 | 0.09 | 0.20 |
| `selected` | `text` | 0.09 | 0.07 | 0.16 |
| `accent_soft` | `accent` | 0.16 | 0.12 | 0.24 |
| `success_soft` | `success` | 0.16 | 0.12 | 0.24 |
| `warning_soft` | `warning` | 0.16 | 0.12 | 0.24 |
| `error_soft` | `error` | 0.16 | 0.12 | 0.24 |
| `diff_add_bg` | `diff_add` | 0.16 | 0.14 | 0.24 |
| `diff_del_bg` | `diff_del` | 0.16 | 0.14 | 0.24 |
| `scrim` | `#000000` | 0.50 | 0.30 | 0.60 |
| `shadow` | `#000000` | 0.45 | 0.18 | 0.00 |

| Layer | Used for |
|---|---|
| `hover` | A hovered row, ghost button, icon button, picker or chip. |
| `pressed` | The same while the pointer is down. |
| `selected` | The selected row of a list (session, file, palette result, completion item), a toggled icon button. In the high-contrast profile a selected row also gets a 1 pt `border` outline inside its edge. |
| `accent_soft`, `success_soft`, `warning_soft`, `error_soft` | The fill of chips, badges, banners and the selected radio card. Text on them is `text`; the role colour is for the glyph only. |
| `diff_add_bg`, `diff_del_bg` | The fill of added and removed lines. |
| `scrim` | Behind the command palette and dialogs. |
| `shadow` | The colour of the one shadow (3.7). |

Layers cost one alpha blend of a flat rectangle. That is the only translucency in the app.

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
`[syntax]`: keyword `user`, string `success`, number `warning`, type `accent`, function
`tool`, comment `thinking` (italic), punctuation `text_muted`; everything else `code`.

**Rules of use.**

1. Body text is `text` or `assistant`; never a status colour.
2. `text_muted` and the status colours may be drawn on `background`, `surface`, `sidebar`,
   `overlay`, and on rows carrying the `hover` or `selected` layer. `thinking` may be drawn
   on `background` and `surface` only.
3. A status colour never appears without its glyph or its word.
4. `accent` is not used for decoration. If something is accent-coloured it is focused,
   primary, selected, a link, or running.
5. At most one primary (accent-filled) button is visible in a region.

### 3.4 Contrast

Ratios are WCAG 2 contrast ratios, computed from the values above (layers composited on
the surface named). Targets: 4.5 : 1 for text, 3 : 1 for glyphs, the focus ring and the
outlines listed under `border_strong`; 7 : 1 for all text in `high-contrast`.

**`low-dark`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #d8dbe2 | 12.9 | 11.8 | 13.5 | 10.2 |
| `text_strong` #eff1f3 | 15.8 | 14.4 | 16.6 | 12.5 |
| `text_muted` #99a0ac | 6.8 | 6.2 | 7.1 | 5.4 |
| `accent` #5fbfa6 | 8.1 | 7.4 | 8.5 | 6.4 |
| `user` #8fb8ff | 8.9 | 8.1 | 9.4 | 7.1 |
| `thinking` #8d94a3 | 5.9 | 5.4 | 6.2 | 4.7 |
| `tool` #c9a86a | 7.9 | 7.2 | 8.3 | 6.3 |
| `success` #6fcf8f | 9.4 | 8.5 | 9.8 | 7.4 |
| `warning` #e6b450 | 9.4 | 8.6 | 9.8 | 7.4 |
| `error` #f17d84 | 6.8 | 6.2 | 7.2 | 5.4 |
| `code` #b8c4d6 | 10.2 | 9.3 | 10.6 | 8.0 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 9.3 |
| `text` on selected sidebar row | 11.2 |
| `text_muted` on selected sidebar row | 5.9 |
| `text_muted` on hovered `overlay` row | 4.6 |
| `on_accent` on `accent` | 8.0 |
| `on_accent` on `accent_hover` | 9.0 |
| `on_accent` on `accent_pressed` | 6.0 |
| `on_error` on `error` | 6.9 |
| `code` on added line (`surface`) | 6.6 |
| `code` on removed line (`surface`) | 7.1 |
| `text` on `warning_soft` (`surface`) | 8.4 |
| `text` on `error_soft` (`background`) | 10.1 |
| `text` on `accent_soft` (`surface`) | 8.7 |
| `text` on `selection` | 8.4 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 8.1 |
| `accent` on `surface` | 7.4 |
| `border_strong` on `background` | 3.3 |
| `border_strong` on `surface` | 3.0 |
| `border` on `background` | 1.5 |
| `warning` glyph on `sidebar` | 9.8 |
| `error` glyph on `sidebar` | 7.2 |
| `diff_add` marker on added line | 6.1 |
| `diff_del` marker on removed line | 4.8 |
| `meter_ok` on `border` (track) | 5.6 |

**`low-light`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #24262b | 14.5 | 13.2 | 13.4 | 15.0 |
| `text_strong` #0e0f11 | 18.3 | 16.8 | 16.9 | 19.0 |
| `text_muted` #5e6471 | 5.7 | 5.2 | 5.2 | 5.9 |
| `accent` #136f5d | 5.8 | 5.3 | 5.4 | 6.0 |
| `user` #2563c9 | 5.4 | 5.0 | 5.0 | 5.6 |
| `thinking` #666c76 | 5.1 | 4.6 | 4.7 | 5.2 |
| `tool` #8a5a00 | 5.7 | 5.2 | 5.2 | 5.9 |
| `success` #1a7b42 | 5.1 | 4.6 | 4.7 | 5.3 |
| `warning` #975f00 | 5.1 | 4.6 | 4.7 | 5.3 |
| `error` #c2353f | 5.2 | 4.7 | 4.8 | 5.4 |
| `code` #3d4452 | 9.4 | 8.5 | 8.6 | 9.7 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 11.6 |
| `text` on selected sidebar row | 11.8 |
| `text_muted` on selected sidebar row | 4.6 |
| `text_muted` on hovered `overlay` row | 5.4 |
| `on_accent` on `accent` | 6.1 |
| `on_accent` on `accent_hover` | 7.6 |
| `on_accent` on `accent_pressed` | 9.1 |
| `on_error` on `error` | 5.4 |
| `code` on added line (`surface`) | 7.1 |
| `code` on removed line (`surface`) | 7.0 |
| `text` on `warning_soft` (`surface`) | 11.4 |
| `text` on `error_soft` (`background`) | 12.1 |
| `text` on `accent_soft` (`surface`) | 11.2 |
| `text` on `selection` | 12.2 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 5.8 |
| `accent` on `surface` | 5.3 |
| `border_strong` on `background` | 3.4 |
| `border_strong` on `surface` | 3.1 |
| `border` on `background` | 1.4 |
| `warning` glyph on `sidebar` | 4.7 |
| `error` glyph on `sidebar` | 4.8 |
| `diff_add` marker on added line | 3.9 |
| `diff_del` marker on removed line | 3.9 |
| `meter_ok` on `border` (track) | 4.1 |

**`high-contrast`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #ffffff | 21.0 | 19.0 | 21.0 | 16.7 |
| `text_strong` #ffffff | 21.0 | 19.0 | 21.0 | 16.7 |
| `text_muted` #c8c8c8 | 12.6 | 11.4 | 12.6 | 10.0 |
| `accent` #00e5ff | 13.7 | 12.4 | 13.7 | 10.8 |
| `user` #ffff00 | 19.6 | 17.7 | 19.6 | 15.5 |
| `thinking` #bdbdbd | 11.2 | 10.1 | 11.2 | 8.9 |
| `tool` #ffb000 | 11.5 | 10.4 | 11.5 | 9.1 |
| `success` #00ff6a | 15.5 | 14.1 | 15.5 | 12.3 |
| `warning` #ffd000 | 14.3 | 12.9 | 14.3 | 11.3 |
| `error` #ff6b6b | 7.6 | 6.9 | 7.6 | 6.0 |
| `code` #e0e0ff | 16.3 | 14.7 | 16.3 | 12.9 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 14.1 |
| `text` on selected sidebar row | 14.5 |
| `text_muted` on selected sidebar row | 8.7 |
| `text_muted` on hovered `overlay` row | 6.9 |
| `on_accent` on `accent` | 11.1 |
| `on_accent` on `accent_hover` | 11.5 |
| `on_accent` on `accent_pressed` | 8.1 |
| `on_error` on `error` | 6.6 |
| `code` on added line (`surface`) | 8.2 |
| `code` on removed line (`surface`) | 10.2 |
| `text` on `warning_soft` (`surface`) | 10.6 |
| `text` on `error_soft` (`background`) | 15.4 |
| `text` on `accent_soft` (`surface`) | 11.0 |
| `text` on `selection` | 12.2 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 13.7 |
| `accent` on `surface` | 12.4 |
| `border_strong` on `background` | 21.0 |
| `border_strong` on `surface` | 19.0 |
| `border` on `background` | 21.0 |
| `warning` glyph on `sidebar` | 14.3 |
| `error` glyph on `sidebar` | 7.6 |
| `diff_add` marker on added line | 7.8 |
| `diff_del` marker on removed line | 4.8 |
| `meter_ok` on `border` (track) | 1.5 |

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
| `code` on added line (`surface`) | 11.9 |
| `code` on removed line (`surface`) | 14.7 |
| `text` on `warning_soft` (`surface`) | 11.9 |
| `text` on `error_soft` (`background`) | 14.5 |
| `text` on `accent_soft` (`surface`) | 11.9 |
| `text` on `selection` | 10.4 |

| Non-text pair | Ratio |
|---|---|
| `accent` (focus ring, fills) on `background` | 21.0 |
| `accent` on `surface` | 18.9 |
| `border_strong` on `background` | 8.9 |
| `border_strong` on `surface` | 8.0 |
| `border` on `background` | 5.3 |
| `warning` glyph on `sidebar` | 21.0 |
| `error` glyph on `sidebar` | 21.0 |
| `diff_add` marker on added line | 11.9 |
| `diff_del` marker on removed line | 5.6 |
| `meter_ok` on `border` (track) | 3.9 |

Known exceptions, accepted on purpose:

- `border` and `border_subtle` on `background` are below 3 : 1 in `low-dark` and
  `low-light` (1.5 and lower). Fields and buttons are still found by their `surface` fill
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

Esc always closes the topmost of 1 to 5 and nothing else. Only when none is open does Esc
reach the session (stop the turn).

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
| Inspector | 360 | 300 | 640 | Resizable; Mod+Alt+B (Mod+Option+B) hides and shows it. Closed by default until the session changes a file or makes a plan, then it opens once on Changes or Plan; after the user closes it, it stays closed. |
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
