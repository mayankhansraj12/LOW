# LOW: user interface specification

Version 1, with the frontier round's design: ink, paper and one light; the brand's mark;
the motion system; steps and trace; Review; Allow everything. This document defines the
whole interface of the LOW desktop app: what is on screen, how big it is, what colour it
is, how it behaves, and who builds which file. It applies to both apps:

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
3. **Still when idle, fluid when alive.** Nothing repaints unless the user or a session
   did something. Every change of state has a transition, and every transition ends.
   Ambient motion only for work that runs (3.8).
4. **Time is the unit.** On a slow machine the cost of an action is seconds of reading.
   The context meter, compaction, switching sessions on a shared local model and model
   loading all state their cost in time before the user commits.
5. **Colour means state, and state is quiet.** Ink, paper and one light: `accent` is the
   colour of what is alive. Hue appears only on small marks: a glyph up to 14 pt, a 2 pt
   rail, counts. Never a fill behind text larger than a chip, except a banner. Work the
   agent handled is log, not alarm. Every state also has a shape or a word, so the `mono`
   theme and colour-blind users lose nothing.
6. **Depth with restraint.** Three raised levels, each with a hairline highlight and one
   shadow (3.7). System materials only where the OS composites them. Nothing translucent
   behind scrolling text. The mark and its launch animation are the only pictures.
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
| A count of changed lines that opens a review surface at the side, with per-file revert | Claude Code Changes pane [A1][A5], Codex Review tab [O8], Cursor Changes tab [R13], Zed Review Changes [Z1], Warp Code Review pane [P2] | Header chip opens the inspector's Review tab, with per-hunk keep and revert and line comments: section 6.9 |
| A to-do list shown as a compact strip near the composer and in full at the side | OpenCode to-do pill [N3], Warp task chip [P6], Cursor plan pill [R3], VS Code to-do list (unverified) [C12] | Plan strip above the composer and a Plan tab: sections 5.17, 5.24 |
| A context indicator near the composer with a breakdown on demand | Claude Code Context card [A1], Cursor usage ring [R3], Zed token count [Z1], Warp Context Usage [P1] | A meter that also gives the re-read time: section 5.18 |
| Messages typed during a turn are queued | Zed [Z1], VS Code [C5], Cursor [R6], OpenCode [N3], Claude Code [A1] | Queued and shown above the composer; "Send now" steers the running turn (wave F5) |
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
| `user` | `#a9b4ff` | `#3340c2` | `#a9b4ff` | `#ffffff` |
| `assistant` | `#e4e4ec` | `#15151f` | `#ffffff` | `#ffffff` |
| `thinking` | `#8d8da1` | `#6a6a7e` | `#bdbdbd` | `#a0a0a0` |
| `tool` | `#a8a8bc` | `#55556a` | `#d4c6ff` | `#ffffff` |
| `success` | `#7cc39a` | `#1f7a4a` | `#00ff6a` | `#ffffff` |
| `warning` | `#e6b48c` | `#8a5826` | `#ffb866` | `#ffffff` |
| `error` | `#e58f95` | `#b83a44` | `#ff9090` | `#ffffff` |
| `selection` | `#2a2d4a` | `#dfe3ff` | `#303060` | `#404040` |
| `code` | `#c3c6d8` | `#33384d` | `#e0e0ff` | `#ffffff` |
| `diff_add` | `#7cc39a` | `#1f7a4a` | `#00ff6a` | `#ffffff` |
| `diff_del` | `#e58f95` | `#b83a44` | `#ff9090` | `#a0a0a0` |
| `meter_ok` | `#8f9dff` | `#3340c2` | `#00e5ff` | `#ffffff` |
| `meter_warn` | `#e6b48c` | `#8a5826` | `#ffb866` | `#ffffff` |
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
| `control` | mix(`surface`, `text`, 0.07) | mix(`surface`, `text`, 0.07) | mix(`surface`, `text`, 0.07) |
| `ink` | mix(`text`, `background`, 0.45) | mix(`text`, `background`, 0.45) | mix(`text`, `background`, 0.45) |

`on_accent` and `on_error` (text and icons on a fill of `accent` or `error`) come from
`[derive.on]`: take `d = mix(source, #000000, 0.86)`; the result is `d` when
`contrast(source, d) >= contrast(source, #ffffff)`, else `#ffffff`. `contrast` is the
WCAG 2 contrast ratio from relative luminance.

Resulting values of the built-in themes (the `derived` tables of the token file):

| Role | `low-dark` | `low-light` | `high-contrast` | `mono` |
|---|---|---|---|---|
| `sidebar` | `#0e0e13` | `#f6f6f6` | `#000000` | `#000000` |
| `overlay` | `#262630` | `#ffffff` | `#1e1e1e` | `#1f1f1f` |
| `user_bubble` | `#2b2c3e` | `#e1e2f2` | `#22242d` | `#2e2e2e` |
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
| `warning_quiet` | `#c1a89e` | `#735a4b` | `#ffb866` | `#d0d0d0` |
| `success_quiet` | `#8cb0a5` | `#3e6b5d` | `#00ff6a` | `#d0d0d0` |
| `diff_add_quiet` | `#8ab1a4` | `#3a6d5b` | `#00ff6a` | `#d4d4d4` |
| `diff_del_quiet` | `#c495a1` | `#8f4958` | `#ff9090` | `#a0a0a0` |
| `primary` | `#f4f4f7` | `#08080c` | `#ffffff` | `#ffffff` |
| `on_primary` | `#121218` | `#ffffff` | `#000000` | `#000000` |
| `raised` | `#20202a` | `#ffffff` | `#101010` | `#181818` |
| `control` | `#282832` | `#e4e4e8` | `#212121` | `#222222` |
| `ink` | `#86868d` | `#7e7e84` | `#8c8c8c` | `#8c8c8c` |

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
| `control` | The fill of a soft secondary button (the approval card's scope and Deny…): no outline at rest; `high-contrast` keeps one. |
| `ink` | Marks that are data and not live: single-series chart bars, done segments of the plan shelf, progress that is not running. `accent` is kept for what is live. |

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
| `diff_add_bg` | `diff_add`; light `#2fb86e` | 0.10 | 0.16 | 0.24 |
| `diff_del_bg` | `diff_del` | 0.10 | 0.09 | 0.24 |
| `diff_add_word` | `diff_add` | 0.26 | 0.22 | 0.45 |
| `diff_del_word` | `diff_del` | 0.26 | 0.20 | 0.45 |
| `note_bg` | `accent` | 0.10 | 0.07 | 0.24 |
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
| `diff_add_bg`, `diff_del_bg` | The fill of added and removed lines. In light themes added lines take a brighter green than `diff_add` (at `diff_add` 0.08 they read grey on white); the token test re-proves 3.4 on them. |
| `diff_add_word`, `diff_del_word` | The words that changed inside a pair of removed and added lines (5.23), radius 3, inset 1 pt top and bottom. |
| `note_bg` | A saved review comment (5.23). |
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
`[syntax]`: keyword `accent`, string `success`, number and type `tool`, function
`user`, comment `thinking` (italic), punctuation `text_muted`; everything else `code`.

**Chart colours.** Each built-in theme has its own five series colours and `other`, the
series that gathers the rest (`[chart.themes.<name>]`): the lit ink first, then magenta,
violet, aqua and orange, never a status colour and never yellow, checked with the dataviz
palette validator for colour-blind and normal vision between neighbours (stacks only touch
neighbours), the lightness band and chroma of their mode, and contrast; tokens.toml has the
figures. On the light theme slots 2, 4 and 5 are below 3:1 on white, so a chart is never
the only place a number is (the tooltip names every series; the table has them). `mono` is one grey ramp,
told apart by the legend's order and the 2 pt gaps. A custom theme colours charts with the
roles of `[chart] series` (`accent`, `success`, `warning`, `error`, `code`) and `other`
(`border_strong`).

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
7. **At most one outline per nesting level**: a card or its children, not both. A card
   with an outline holds soft (filled) or ghost controls; an outlined control sits on a
   plain surface.
8. **`accent` marks what is live, selected or focused.** It is not a data colour unless the
   datum is live: a running model's weights, the plan's live step, the hovered bar. Data
   at rest is `ink`, and categories of one whole are the ink ramp.

**The ink ramp** (`[chart] ink_ramp`): `text` at 0.85, 0.65, 0.5, 0.38, 0.28 and 0.2, drawn
over the surface, for the category segments of one stacked meter (the Context tab's
categories, a model's memory parts), largest share first; a seventh category repeats the
last step. Its swatches in a legend use the same layers. `low_view::tokens::ChartTokens::
ink_ramp`, egui `Look::ink_ramp(i)`, Swift `Tokens.inkRamp`.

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
| `warning` #e6b48c | 10.0 | 9.3 | 10.3 | 8.0 |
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
| `text` on `control` | 11.5 |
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
| `warning` glyph on `sidebar` | 10.3 |
| `error` glyph on `sidebar` | 8.0 |
| `error_quiet` glyph on `background` | 7.2 |
| `diff_add` marker on added line | 6.9 |
| `diff_del` marker on removed line | 6.1 |
| `meter_ok` on `border` (track) | 5.2 |
| `ink` on `background` | 5.2 |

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
| `warning` #8a5826 | 6.0 | 5.5 | 5.5 | 6.0 |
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
| `code` on added line (`surface`) | 9.2 |
| `code` on removed line (`surface`) | 9.3 |
| `text` on `warning_soft` (`surface`) | 15.0 |
| `text` on `error_soft` (`background`) | 16.3 |
| `text` on `accent_soft` (`surface`) | 13.6 |
| `text` on `selection` | 14.3 |
| `text` on `raised` | 18.1 |
| `text_muted` on `raised` | 6.5 |
| `text` on `control` | 14.3 |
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
| `diff_add` marker on added line | 4.2 |
| `diff_del` marker on removed line | 4.5 |
| `meter_ok` on `border` (track) | 5.6 |
| `ink` on `background` | 4.0 |

**`high-contrast`**

| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |
|---|---|---|---|---|
| `text` #ffffff | 21.0 | 19.0 | 21.0 | 16.7 |
| `text_strong` #ffffff | 21.0 | 19.0 | 21.0 | 16.7 |
| `text_muted` #d2d2d2 | 13.9 | 12.6 | 13.9 | 11.0 |
| `accent` #00e5ff | 13.7 | 12.4 | 13.7 | 10.8 |
| `user` #a9b4ff | 10.7 | 9.7 | 10.7 | 8.5 |
| `thinking` #bdbdbd | 11.2 | 10.1 | 11.2 | 8.9 |
| `tool` #d4c6ff | 13.3 | 12.1 | 13.3 | 10.6 |
| `success` #00ff6a | 15.5 | 14.1 | 15.5 | 12.3 |
| `warning` #ffb866 | 12.3 | 11.1 | 12.3 | 9.8 |
| `error` #ff9090 | 9.6 | 8.7 | 9.6 | 7.7 |
| `code` #e0e0ff | 16.3 | 14.7 | 16.3 | 12.9 |

| Pair | Ratio |
|---|---|
| `text` on `user_bubble` | 15.5 |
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
| `text` on `warning_soft` (`surface`) | 11.2 |
| `text` on `error_soft` (`background`) | 14.4 |
| `text` on `accent_soft` (`surface`) | 11.0 |
| `text` on `selection` | 12.2 |
| `text` on `raised` | 19.0 |
| `text_muted` on `raised` | 12.6 |
| `text` on `control` | 16.1 |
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
| `warning` glyph on `sidebar` | 12.3 |
| `error` glyph on `sidebar` | 9.6 |
| `error_quiet` glyph on `background` | 9.6 |
| `diff_add` marker on added line | 7.8 |
| `diff_del` marker on removed line | 5.6 |
| `meter_ok` on `surface` (track) | 12.4 |
| `ink` on `background` | 6.2 |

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
| `text` on `control` | 15.9 |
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
| `ink` on `background` | 6.2 |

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
| `display` | 28 / 34 | 600 | The onboarding title: a page's one typographic anchor. |
| `title` | 20 / 28 | 600 | Page titles. |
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
| `metric` | 22 / 28 | 600, tabular | The value of a stat tile, the Context tab's total. |
| `term` | 13 / font row height | 400, mono | The terminal grid. |

`metric` is the one step whose token sets `tabular`: it always has tabular figures.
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
| `r.lg` | 12 | Menus, popovers, the completion popup, toasts, the approval card. |
| `r.xl` | 14 | The composer, the user bubble, dialogs, the command palette. |
| `r.pill` | 999 | Badges, the "Jump to latest" pill, toggles, progress tracks. |

The window itself keeps the platform's own corners. **Nested radii:** an inner shape's
radius is the outer radius minus the padding between them, never under 4 (`r.xs`). Two
steps of the scale are 2 pt apart at most below `r.md` and 2 above, so a nesting reads.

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
| `turn_gap` | 32 | 20 | Before a user message. |
| `step_gap` | 2 | 2 | Between consecutive steps of one run (5.20). |
| `composer_pad` | 12 | 8 | Top and side padding inside the composer. |
| `card_pad` | 12 | 8 | Padding of cards. |
| `review_summary` | 40 | 34 | The Review tab's summary bar (6.1.5). |
| `review_index_row` | 28 | 24 | A row of the Review tab's file index. |
| `review_file` | 32 | 28 | A file section's sticky header. |
| `review_hunk` | 24 | 22 | A hunk header. |
| `review_send` | 44 | 38 | The Review tab's send bar. |
| `settings_row` | 40 | 32 | A row of a settings group (6.4). |

Fixed in both densities: icons 16 (`icon`), small icons 14, large 20; status glyphs 12;
chips 20 high; badges 16 high; the smallest pointer target 24 x 24 (`hit_min`); scrollbars
8 wide; progress bars 4 high; the meter bar 56 x 6; the memory-fit bar 8 high
(`fit_bar`); the load sequence's stage bar 4 high with 2 between stages and 4 between it
and its words (`load_stage`, `load_stage_gap`, `load_label_gap`); a stat tile 72 high
(`stat_tile`); a stacked meter 8 high (`stacked_bar`).

**Density.** "Comfortable" is the default. "Compact" swaps the size table, nothing else:
colours, radii, type sizes (except the `body` line height) and pane widths are the same.
The setting is in Settings › Appearance and in the palette ("Toggle compact density").

### 3.7 Elevation

Panes are separated by fills and 1 pt lines. Three levels are raised above them
(`[elevation]`):

| Level | Surfaces | Drawn as |
|---|---|---|
| `raised` | The composer, cards, the step being opened, the waiting card (with the `overlay` shadow and no outline: the one thing that needs the user is the one lifted thing) | fill `raised`, 1 pt `border_subtle`, 1 pt `highlight` on the top edge, shadow 0 / 1, blur 3, at half the `shadow` layer's strength (`strength = 0.5`) |
| `overlay` | Menus, popovers, the completion popup, tooltips, toasts, the "Jump to latest" pill | fill `overlay`, 1 pt `border`, 1 pt `highlight` on the top edge, shadow 0 / 4, blur 12, colour `shadow` |
| `modal` | The command palette, dialogs | as `overlay`, shadow 0 / 8, blur 24, over `scrim` |

- In egui: `epaint::Shadow { offset, blur, spread, color }`, with the colour's alpha scaled
  by `strength`. egui paints a shadow every frame it draws (it caches none), which costs
  nothing while nothing is drawn (10.2). The `highlight` edge is a 1 pt line.
- In SwiftUI: `.shadow(color:, radius:, x:, y:)` (radius is half the blur) on the surface's
  background shape only, never on a container of text.
- **Materials, macOS only.** The sidebar is drawn in the opaque `sidebar` fill, not a
  material (10.1). The palette and popovers use the system's popover material: the OS
  compositor draws it, the app draws no extra frames. It is opaque in low-memory mode and
  under "Reduce transparency".
- **Gradients, egui.** No blur. Depth comes from the levels above and from two-stop
  vertex-colour gradients (`Shape::gradient_rect`, a 3 % delta) on the primary button and
  the composer. egui has no radial or multi-stop gradient; none is used.
- In the high-contrast profile and in low-memory mode there is no shadow and no
  highlight; the outline becomes `border_strong`.

### 3.8 Motion system

**Principles.**

1. Every change of state has a transition, and every transition ends. The longest is
   `page_ms` (420); the launch is the one exception (`intro_ms`, 2 s).
2. Transitions run at the display's rate while they are live. No frame is drawn once
   nothing is live.
3. Ambient motion only for work that runs in the session on screen, in a visible window:
   the working indicator and the turning marks of running tools and sub-agents. They share
   one frame schedule; waiting and finished marks are still.
4. Motion follows cause: things come from where they were triggered and leave towards
   where they went.
5. Layout animation never moves what the user is reading: above the reading anchor, sizes
   change at once.

**Tokens** (`[motion]`):

| Token | Value | Used for |
|---|---|---|
| `micro_ms` | 90 | Hover and press colour. |
| `fast_ms` | 140 | Small fades, chevrons, exits. |
| `base_ms` | 200 | A disclosure, a popover, the pill, a card. |
| `slow_ms` | 320 | The side panes, sheets, a route change. |
| `page_ms` | 420 | The longest transition allowed. |
| `settle_ms` | 450 | After the last event or input, frames stop within this. |
| `intro_ms`, `intro_max_ms` | 2000, 2200 | The launch (6.14), and what the self-test allows it. |
| `stream_fps` | 30 | Text layouts a second while a reply streams. |
| `stream_reveal_ms` | 160 | The ink edge stays this long after a stream ends. |
| `ambient_fps`, `ambient_fps_balanced` | 30, 15 | Ambient motion in egui and the terminal (macOS composites its own). |
| `ambient_duty_pct` | 8 | Ambient frames use at most this share of one core… |
| `ambient_floor_fps` | 20 | …but come at least this often (the tier's rate when lower), so what works still moves when frames are dear. |
| `ambient_fps_unfocused` | 12 | Ambient frames of a visible window without focus. |
| `spinner_fps`, `spinner_fps_reading` | 8, 4 | The stepped glyph of the reduced tier. |
| `shimmer_ms` | 1400 | One skeleton sweep. |
| `working_ms` | 1600 | The working indicator's dot, along the lower bar and back. |
| `working_trail_ms` | 200 | The light's trail: where the dot was this long before. |
| `pulse_ms` | 320 | A meter crossing its warning mark pulses once. |
| `follow_max_speed` | 3000 | Points a second: the follow glide's fastest. |
| `rise`, `pill_rise`, `toast_slide`, `veil` | 12, 8, 16, 48 | Distances in points (1.7 of the frontier plan, below). |
| `press_scale`, `pop_scale`, `pill_scale`, `palette_scale` | 0.97, 1.15, 0.96, 0.98 | Scales. |

| Curve (`[motion.easing]`) | Control points | Used for |
|---|---|---|
| `enter` | (0.16, 1), (0.3, 1) | Appearing, revealing. |
| `in_out` | (0.65, 0), (0.35, 1) | Moving between two resting places. |
| `exit` | (0.4, 0), (1, 1) | Leaving; always `fast_ms`. |

| Spring (`[motion.spring]`) | Response, damping | Used for |
|---|---|---|
| `snappy` | 0.22 s, 0.90 | Toggles, the segmented thumb, the pill, a press. |
| `smooth` | 0.35 s, 1.00 | Panes, the follow glide, progress values. |
| `gentle` | 0.55 s, 0.85 | The launch's dock, sheets. |

**Spring maths, shared.** `low_view::motion` (pure): state `(x, v)`,
`k = (2π / response)²`, `c = 2 · damping · 2π / response`, semi-implicit Euler in 4 ms
sub-steps, a frame clamped to 1/30 s; settled within 0.5 pt and below 5 pt/s (for values
of 0 to 1: 0.001 and 0.01), then snapped to the target and removed. SwiftUI uses
`.spring(response:dampingFraction:)` with the same two numbers, and the Mac's
`SpringState` steps values the app drives itself the same way.
`tests/fixtures/ui/motion-vectors.json` pins the trajectories for both apps.

**Tiers** (`[app] motion = "auto" | "full" | "balanced" | "reduced"`, default `auto`):

| Tier | `auto` chooses it when | Transitions | Ambient | Stream |
|---|---|---|---|---|
| full | otherwise | at the display's rate | 30 a second, at least 20 (macOS: the compositor) | 30 layouts a second, the ink edge on |
| balanced | this host has a local model loaded | at the display's rate, at most 60 a second | 15 a second | 30 layouts a second, the ink edge on |
| reduced | the system's reduce-motion setting, the setting itself, or low-memory mode | none: states change at once | low-memory mode: the stepped glyph, 4 times a second; reduce motion or the setting: still | 30 (20 in low-memory mode) layouts a second, no ink edge |

The system's reduce-motion setting and low-memory mode reduce whatever the setting says.
`Look` carries the tier (`motion` in egui's `ui/theme.rs` and in `Design/Look.swift`).

**The scheduler: what guarantees zero idle frames.**

- egui: `crates/low-app/src/ui/motion.rs`. `Motion::value(id, target, spec) -> f32`,
  `Motion::ambient(cause) -> phase`, and `Motion::end_frame(ctx)`, called once a frame from
  `shell.rs`. `end_frame` asks `low_view::motion::next_repaint`:
  - a transition live: `ctx.request_repaint()` (balanced: every 1/60 s);
  - only ambient motion live: `request_repaint_after(clamp(frame_ms × 100 /
    ambient_duty_pct, 1 / ambient_fps, 1 / min(ambient_floor_fps, ambient_fps)))`,
    `frame_ms` a running average of the frame cost: a 30 ms frame on a long transcript
    gets 20 frames a second, not the 2.7 that looked like a still picture;
  - nothing live, or the window hidden: nothing is requested.
  - Every ambient registration names its cause (`Cause::Turn(session)`, `Work` for a
    running tool's or sub-agent's mark, `Loading`, `Skeleton`, `Intro`); the scheduler
    drops it when the cause is gone, the window is hidden, or the session leaves the
    screen. egui does not slow an unfocused window by itself, so the scheduler does, to
    `ambient_fps_unfocused`.
  - `Motion::live()` is what the self-test reads (10.5).
  - No widget calls `request_repaint` for animation itself. Repaints for layout causes
    (new cells, a resize) stay where they are.
- macOS: SwiftUI transitions end by themselves. The ambient indicator is a `CAShapeLayer`
  with a `CAKeyframeAnimation` in an `NSViewRepresentable`, added when a turn starts and
  removed when it ends: the render server runs it, and the app applies no updates.
  `TimelineView(.animation)` is allowed only in the launch overlay, which leaves the view
  tree when it ends.
- Terminal: a deadline in the event loop exists only while something is live (the intro,
  a busy turn); the 100 ms tick stays gated on a busy turn. Each tick moves the working
  light and turns the running marks one step; with reduced motion (`[app] reduce_motion`
  or `motion = "reduced"`; a terminal has no system setting) the ticks stop moving them.

**Micro-interactions.**

| # | Where | Motion |
|---|---|---|
| 1 | Buttons, chips | Hover layer in `micro_ms`; a press scales to 0.97 on `snappy` |
| 2 | Focus ring | Grows from 0 to 2 pt with its opacity, `fast_ms` |
| 3 | Segmented control, toggle | Thumb and knob slide on `snappy` |
| 4 | Disclosure | The chevron rotates 90° (`fast_ms`); the content reveals by height and opacity (`base_ms`, `enter`). Above the reading anchor: at once |
| 5 | Send | The bubble rises 12 pt from the composer and fades in (`base_ms`); Send turns into Stop by a cross-fade and a 0.9 to 1 scale |
| 6 | Streamed text | At most 30 layouts a second. Between layouts an *ink edge* (a 48 pt veil over the newest text) glides to the new end on `snappy`; gone 160 ms after the stream ends. No blinking caret |
| 7 | Following | The view's offset springs to the end on `smooth`, at most 3000 pt a second, instead of snapping a line at a time |
| 8 | Jump to latest | Glides in at most `page_ms`; farther than three views, a 120 ms fade-through instead of a long scroll |
| 9 | Pill | Rises 8 pt, fades and scales 0.96 to 1 on `snappy`; leaves in `fast_ms` |
| 10 | A tool row finishing | Its glyph cross-fades with a 1.15 to 1 pop; a finished step folds its rows (`base_ms`) |
| 11 | Working indicator | The mark at 16 pt: the light glides along the lower bar and back, 1.6 s, `in_out`, with a trail (5.9). A running tool's or sub-agent's spinner turns an eighth at a time, `spinner_fps` a second |
| 12 | Skeleton | One shimmer sweep per 1400 ms while loading; still in the reduced tier |
| 13 | Side panes | Width on `smooth`; the inspector's tab content cross-fades (`fast_ms`) |
| 14 | Palette | Scale 0.98 to 1 and fade (`base_ms`); the selection slides between rows on `snappy` |
| 15 | Toasts | Slide in 16 pt from the right; the stack reflows on `smooth` |
| 16 | Progress, context meter, fit bar | Values move on `smooth`. Crossing the warning mark pulses once (320 ms) |
| 17 | Approval card | Arrives rising 12 pt. On Allow it folds into its tool row, whose glyph pops |
| 18 | Charts | Bars grow from the baseline, 12 ms apart, 320 ms in all, on first show and on a change of range. The crosshair follows the pointer |
| 19 | Theme change | A whole-window cross-fade, 200 ms |
| 20 | Trace | The focus pull: hovering or focusing a step lifts its rows from `quiet` to `text_muted` in 140 ms |

Pointer-following effects are allowed only where they carry information (the chart's
crosshair, the diff gutter's comment button). No spotlight, parallax or magnification.

Other rules:

1. The text caret does not blink in egui (`visuals.text_cursor.blink = false`). In the
   macOS composer the native caret blinks; AppKit redraws only the caret.
2. Elapsed-time labels change once a second and exist only while a turn runs.
3. Tooltips open after 600 ms of rest and close at once; a toast stays 5 s (errors stay
   until closed); "Copied" feedback stays 1.2 s; file completion waits 80 ms after the
   last keystroke before asking.

### 3.9 Icons and glyphs

**One icon set, two renderings.** The set has 61 icons, each defined once in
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
| `diff`, `plan`, `context` | The Review, Plan and Context tabs | `plus.forwardslash.minus`, `checklist`, `square.stack.3d.up` |
| `expand`, `collapse` | Enter and leave review mode (6.1.5) | `arrow.up.left.and.arrow.down.right`, `arrow.down.right.and.arrow.up.left` |
| `thought` | Reasoning | (path) |
| `key`, `shield`, `keyboard`, `contrast`, `eye`, `eye_off`, `clock` | Keys; permissions; keybindings; appearance; show or hide a secret; queued | `key`, `shield`, `keyboard`, `circle.lefthalf.filled`, `eye`, `eye.slash`, `clock` |
| `image`, `fork`, `skill`, `globe` | An image in a message; fork a session; a skill; web search | `photo`, `arrow.triangle.branch`, `book.closed`, `globe` |
| `paperclip` | Attach files (5.26): the add menu's first item, the drop target | `paperclip` |
| `logo` | LOW's mark | (path) |

**The mark.** LOW's mark is two bars and a light: an upper pill, a wider lower bar, and a
round hole through the lower bar near its right end. One source holds its geometry,
`docs/design/brand/mark.toml`, traced from the owner's brand image
(`docs/design/brand/low-logo.png`); its ink is `#15151f`. From it come:

| Output | For |
|---|---|
| `[icons.logo]` in `tokens.toml` | The 16-grid icon: the mark hinted to quarter units (`[grid16]`: gap 0.75, hole widened to 1.1), filled as 26 convex pieces that overlap where they meet, so egui's anti-aliased edges leave no seam and "every fill is convex" holds |
| `Design/Brand.generated.swift` | `BrandMark` and `BrandWordmark`, SwiftUI shapes filled even-odd (`Brand.fill`), and the dot maps |
| `low_view::brand` | `MARK`, `DOTS_1X` (27 x 12, 219 dots, the terminal's) and `DOTS_2X` (54 x 24, 910 dots, the apps') |
| `tests/fixtures/ui/logo-dots.json` | The dot maps, for every port |
| `xtask/src/brandicon.rs` | The app icon: the mark in paper (`#f5f5fa`) on an ink tile (`#1c1c28` to `#111118`), 56 % of the tile's width; 16 and 24 px drawn at their size from `[grid16]` |

`cargo run -p low-view --example design_tokens -- brand` writes the first, second and
fourth; a test keeps each equal to the generator. The dot maps are hand-tuned and stored;
the vector guards them: every lit dot's centre lies inside the mark grown by 0.6 of the
pitch, every dark dot's outside the mark shrunk by as much.

The wordmark "low" is drawn from three paths (the l a bar, the o a ring, the w one
polygon), never typeset. The mark's hole is the app's status light (6.1.1). The launch
animation (6.14) is the only moving brand element; there is no other illustration, mascot
or splash art.

**Glyphs** (`[glyphs]`, 12 x 12): `ring_dot`, `half_ring`, `diamond_filled`,
`diamond_dot`, `cross`, `dot`, `clock`, `dash` for session status (5.9); `check`, `cross`
and `spinner` for tool results; `todo_pending`, `todo_progress` and `check` for to-dos;
`wrap` for a diff line's continuation rows (5.23).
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
| 264          |  [=] project > session title   [Rich|Terminal] |  Review Plan Context |
| (216..420)   |                        [Review 4] [inspector] [...]            Model  |
|              +------------------------------------------------+----------------------+
|  New session | CHAT AREA                                      | INSPECTOR  360       |
|  Search      |                                                | (300..640)           |
|              |   transcript: one column, at most 760 wide,    |                      |
|  projects    |   centred, scrolls                             |   content of the     |
|   sessions   |                                                |   selected tab       |
|              |   composer              80 .. 278              |                      |
|              |    (+ its plan shelf 28 when a plan)           |                      |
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

**One header band.** On both apps the header is one solid band in `background` with one
bottom hairline, the same over the chat area and the inspector and on every route. Nothing
scrolls under it: the transcript's first line starts below the band. The crumb (project and
title) leads; the controls (view switch, Review chip, inspector toggle, more) sit at the chat
column's trailing edge, whether or not the inspector is open. There is one sidebar toggle,
LOW's own `IconButton(.sidebar)`, at the band's leading edge; on macOS the system's toggle is
removed. Pages (Usage, Models) draw no second toggle and no head of their own (6.13, 6.5).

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
3. **Modal**: the command palette, one dialog or one sheet, centred horizontally over the
   window, above `scrim`. Opening one closes the other. Esc, or a click on the scrim,
   closes it (a dialog with a destructive default ignores the scrim click). A sheet is a
   modal that shows something rather than asks: the preview sheet (6.16, egui) and the
   sub-agent sheet (6.18, both apps), drawn by LOW over `scrim`, not a system sheet.
4. **Toasts**: bottom right of the window, 16 from the edges, at most 3.
5. **Drawer** (egui, narrow windows only): a side pane shown over the chat area (4.5).
6. **"Jump to latest"**: inside the chat area, above the composer.

Esc always closes the topmost of 1 to 5 and nothing else: a tooltip, then a menu, then the
modal, then the newest toast (one per press), then the drawer. Only when none is open does
Esc reach the session (stop the turn). A drawer covers the window's full height below the
app banner, the header included.

Dialogs exist for exactly these: confirming a revert of one file or all files, rewinding
(6.10), removing a project, removing a model file, deleting or archiving a running
session, adding a model from Hugging Face, trusting a project folder, confirming Allow
everything for a project (6.15), and the engine failure report (6.11). Everything else
happens in place.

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
| Plan shelf | 28 high | | | Only when the session has to-dos. The composer's top shelf, as wide as it (5.17). |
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

**Resizing a pane.** The line between two panes has a grip 6 pt wide centred on it.

| Affordance | macOS | egui |
|---|---|---|
| Hit area | AppKit's divider, plus a 6 pt overlay that only tracks the pointer (it takes no hits) | The 6 pt grip |
| Hover | After `grip_dwell_ms` (150) on the grip, the line is drawn 2 pt in `accent`; the system's horizontal-resize cursor at once | The same: the line lights after the dwell, not at once |
| Drag | The line stays `accent`. The width moves within the pane's limits; the Review tab recomputes its wrap only when its column count changes | The same |
| Double click | Back to the default width (360 or 264) on `smooth`, through `NSSplitView.setPosition`, from a double-click recogniser on the split view within 4 pt of a divider | The same |
| Settle snap | On mouse up within `grip_snap` (8) of the default width, the pane glides to it | The same |
| Keyboard | F6 to the grip (7.2), then Left and Right move it by 16 | The same |
| Menu | View › Reset Pane Widths (7.3: a double click is only a shortcut for a menu item) | The palette's "Reset pane widths" |
| Remembered | Saved within a second of the drag's end; the saved width is the drawn width | The same |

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
| compact | W < 640 (egui) | Header: the project name and its chevron are hidden; the view switch shows icons only; the Review chip is hidden. Composer: the mode and model pickers show their icon only, effort moves into the add menu, and the sandbox chip is hidden. Status line: speeds are hidden and the meter shows its bar only (numbers in its tooltip). Column padding 16; the user bubble may use the full column. |

What gives way, in order, as the window narrows: the inspector, then the sidebar, then
labels in the header and the composer, then padding. The transcript column and the
composer are never narrower than 368 (400 − 32).

Short windows: the transcript keeps at least 120 of height. To make room, the plan shelf
is hidden first, then the composer's maximum drops to 4 lines.

Inspector narrower than 340: its tabs show their icon only (`diff`, `plan`, `context`,
`chip`), each with a tooltip and the same accessible name.

A window that opens narrow shows the panes its class allows from its first frame: the
class is worked out from the window's real content width before the first render, not
from a default. On macOS `WindowModel` takes the opening width, so a window opened at 800
shows one pane.

**Review mode** (6.1.5) is the same on both apps and in every class: the Review tab takes
the chat area's place, and the inspector's pane closes and gives its room back. Below a
720 pt area (`review_rail_from`) its file rail is hidden; the diff is side by side only
from a diff pane of 880 pt (`review_split_from`).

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
| secondary (the default), soft | fill `control`, no outline, text `text`; in the high-contrast profile a 1 pt `border_strong` outline stays | `hover` layer | `pressed` layer | fill `control` at half, text `text_disabled` |
| primary | fill `primary` (paper on ink, ink on paper), text `on_primary` at weight 600, a two-stop gradient of 3 % | `hover` layer | `pressed` layer, scale 0.97 | fill `surface`, outline `border_subtle`, text `text_disabled` |
| ghost | no fill, no outline, text `text` | `hover` layer | `pressed` layer | text `text_disabled` |
| danger | ghost with text `error` | `error_soft` layer | `error_soft` and `pressed` layers | text `text_disabled` |
| danger, solid (dialogs only) | fill `error`, text `on_error` at weight 600 | `hover` layer | `pressed` layer | as primary |

Focused: the focus ring. Loading: the `spinner` glyph before the label, text
`text_muted`, not clickable. A button with a menu ends in `chevron_down` at 12. `accent`
is not a button fill: it is the light (3.2).

The soft secondary keeps rule 7 of 3.3: a card's buttons have no outline of their own,
so a card is the one outline of its level. Primary, soft secondary and ghost are the only
three weights a row of buttons uses, in that order of loudness.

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

**Placeholder.** A picker with no value shows its placeholder in `text_muted`, never an
empty label: "Choose a model", "Sign in to list models", "No models yet". It is the
picker's accessible value too.

**Menu.** Opens below the picker's left edge, 4 away; above when there is no room, and
always above for pickers in the composer. Width: the anchor's width or more, 180 to 320.
Padding 4, radius `r.lg`, fill `overlay`, 1 pt `border`, `overlay` shadow.

| Part | Spec |
|---|---|
| Item | Height `row`, side padding 8, radius `r.sm`, 8 between parts: a 12 `check` glyph column in `accent` (shown on the current value, empty otherwise) or an icon 16; label `ui`; at the right a keycap, or a value in `small` `text_muted`. |
| Item with description | At least 44 high: label, and below it the description in `small` `text_muted`, wrapping to two lines at most (then an ellipsis). The mode picker's menu is 320 wide (`picker_w`), so no description is cut. |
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
fill `background`, `micro` in `text_muted`. On a primary button: no fill, the text in the
button's text colour (`on_primary`) at 0.7 on a 1 pt outline of it at 0.25, so it stays
legible without a second box. On macOS a chord is one keycap ("⌘K"); on the
other platforms each key is its own keycap, 2 apart ("Ctrl" "K").

**Where keycaps go.** In tooltips, menus, the command palette, and on the primary action
of a waiting card. Not at rest in navigation rows or the sidebar: a shortcut there is in
the row's tooltip. Fewer boxes.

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

The same states light the mark's hole in the brand row (6.1.1): a ring at rest, filled
`accent` while any session works, `warning` while one needs the user, `error` after a
failure not yet seen.

The same glyphs mark tool results: `check` in `success` (done), `cross` in `error`
(failed), `diamond_filled` in `warning` (waiting for approval), `dash` in `text_muted`
(denied or stopped), and the spinner in `accent` (running), which turns.

**The working indicator.** In the chat status line of the session on screen, the mark at
16 pt in `text`: its light glides along the lower bar and back every 1.6 s (`working_ms`,
`in_out`), the light in `accent` set in a ring of `background` cut out of the bar, on a
`glow` halo 2.4 times its radius, with a trail in `accent` at 0.45 from where it was
`working_trail_ms` before. egui runs it through the scheduler at the tier's ambient rate.
The Mac app runs it as a `CALayer` animation the render server draws, so the ambient frame
tokens of 3.8 (`ambient_fps`, `ambient_fps_balanced`, `ambient_floor_fps`,
`ambient_duty_pct`, `ambient_fps_unfocused`) do not apply there. In low-memory mode it
is the stepped `spinner` glyph at 14, rotated 45 degrees 4 times a second; with reduced
motion, the still mark (below). Its role is a progress indicator named "Working". The
terminal draws it as the mark's Braille bars in the text colour with a lit run of
`accent` cells: the light's cell in bold, its trail's behind it.

**What runs moves.** The spinner of a running tool row, of a running sub-agent (in the
transcript, the sub-agent sheet and the Agents tab, 6.1.6) and of the Agents tab's head
while its sub-agents work turns: an eighth of a turn `spinner_fps` times a second (4 in
low-memory mode), through the scheduler (`Cause::Work`). The terminal turns them with its
tick (`⣾ ⣽ ⣻ ⢿ ⡿ ⣟ ⣯ ⣷`; in ASCII the rows keep `~`). Waiting, finished and queued marks
are still pictures, and so are the sidebar's.

**Reduced motion.** When the user asks for it (`[app] reduce_motion`, or `motion =
"reduced"`), the working indicator and every running mark are still: the mark with its
light at the hole, the spinner unturned. Low-memory mode only slows them (the stepped
glyph); with both, they are still.

**The sandbox chip on the Mac.** The Mac window is never compact (its minimum width is
640, 4.5), so the chip beside the mode picker that says the session's sandbox has no
compact rule there: it always shows. In the egui app's compact class it is hidden.

**Spinner.** The `spinner` glyph: three quarters of a ring, 1.5 stroke. Sizes: 12 in rows
and chips, 14 in the chat status line, 16 in buttons and large states. Colour: `accent`
where it marks running work, else the colour of the text beside it. It turns where it
marks running work (above); in buttons, chips and pages that load it is still.

### 5.10 Progress bar and memory-fit bar

**Progress bar.** Height 4 (thin: 2), radius `r.pill`, track `border`, fill `accent`. It
shows a known fraction only; its filled width is rounded to whole points, so it repaints
only when a point is gained. When the fraction is unknown there is no bar: show the
spinner glyph and words. Paused: fill `text_muted`. Failed: fill `error`. In the
high-contrast profile the track has no fill and a 1 pt `border` outline. The line of facts
beside or below it is `small`, `text_muted`, tabular: "2.1 of 3.4 GB · 14 MB/s · about
4 min left". The rate is `JobEvent::Progress.rate` (bytes a second, smoothed by the host);
without it the line leaves the rate out.

**Memory-fit bar.** What a local model takes of this machine's memory budget.

```
Memory                                                        7.9 of 10.6 GB
[==== weights =====================|== KV cache ====|=c=|                  ]
 # Weights 5.4 GB   # KV cache 2.1 GB   # Compute 0.4 GB   # Free 2.7 GB
```

- Label row: "Memory" in `small` at weight 500; the total at the right, tabular.
- Bar: height 8, radius 4, track `border`. The full width is the budget (GPU memory free
  minus the headroom). Segments in this order, 1 pt apart, in the ink ramp: weights, KV
  cache, compute buffers; a running model's weights are `accent` (3.3 rule 8). What is left of the track is free memory.
- Legend, 8 below: for each part an 8 x 8 square (radius 2) in its colour, the name in
  `small` `text_muted`, the value in `small` at weight 500, tabular. "Free" has a
  `border`-coloured square.
- A plan for a model that is not running uses the thin form: height 4, segments at 60 %
  opacity, no legend, and one line of text ("would use 3.1 of 10.6 GB at 64K context").
- Over budget: the bar is full, its last 8 pt are `error`, and the text says by how much
  ("needs 11.2 GB, 0.6 GB more than this computer has for models").
- In `mono` the segments differ only by their order and the gaps; the legend carries the
  meaning. In the high-contrast profile the track is an outline.

**Load sequence.** One component for a local model that is loading: the status line, the
model card, the sidebar foot and the new-session state draw it (`loadbar.rs`,
`LoadSequence.swift`; the stage mapping is `low_view::app::models`').

```
 Loading bonsai-2.5-27b · about 9 s left                                  [Cancel]
 [ Start ####|# Read ####|## Load ###......|.. Warm .... ]
```

- Words: "Loading {model}", then the time left when the host knows it ("about 9 s
  left", `low_view::format::load_line`), else the stage's word and the elapsed time
  ("Reading the model · 3 s"). `small`, tabular, `text_muted`, the model in `text`.
- The stage bar, `load_stage` (4) high, four segments `load_stage_gap` (2) apart: Start,
  Read, Load, Warm. The host reports five stages (`LoadStage::Start`, `Read`, `Weights`,
  `Setup`, `Warm`); `Weights` and `Setup` are both drawn as Load, one shared function.
  Passed stages are `ink`, the live one `accent` filled to `progress` (or pulsing at rest
  in the reduced tier: no pulse, a still fill), the rest `border`.
- With a recorded load of the same model, `progress` and `eta_ms` come with the stage; the
  bar eases towards 0.9 and never passes it before Ready. Without one there is no fraction:
  the live segment is filled whole in `accent_soft` and the words carry the elapsed time.
- The memory-fit bar below it fills as the stages pass (`LocalState::Loading.parts`).
- Words change at most twice a second (`load_events_ms`). Ready ends it; nothing is drawn
  afterwards.

**Stat tile.** A figure with its label: `stat_tile` (72) high, padding 12, fill `surface`,
radius `r.md`, no outline (3.3 rule 7). The label in `small` `text_muted`, the value in
`metric`, the note in `small` `text_muted` on exactly two lines (the model gives two
strings, so tiles in a row line up; a first string alone may wrap onto the second line). An unknown value is "—", never 0. As a selector
(Usage) the chosen tile has a 2 pt `accent` underline, not an outline.

**Stacked bar.** One whole split into parts: `stacked_bar` (8) high, radius 4, segments
1 pt apart, in the ink ramp (3.3), no segment under 2 pt; a live part may be `accent`. A
legend row each: an 8 x 8 swatch (radius 2), the label in `small` `text_muted`, the value
and share at the right, tabular. Inside a table row the bar is 120 wide and `progress` (4)
high.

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
           Second line: state or turns
```

- Line 1: title in `ui` `text`; at the right, 8 away, the time of last activity in `micro`
  `text_muted` (now, 2m, 18m, 2h, 1d, 3d, then a date such as "12 Nov").
- Line 2, 2 below: `small`, `text_muted`, cut with an ellipsis. Its text depends on the
  state:

| State | Line 2 | Colour |
|---|---|---|
| idle | n turns | `text_muted` |
| starting | Starting | `text_muted` |
| running | The host's phase (D1), e.g. "Reading 4.1K of 8.1K"; without one, "Working" | `text_muted` |
| needs approval | Needs approval; with detail: "Needs approval · edit tests/parser.rs" | `warning` |
| asked | Asked a question | `text_muted` |
| failed | Failed; with detail: "Failed · model ran out of memory" | `text_muted` |
| finished | Finished; with detail: "Finished · 6 files changed" | `text_muted` |
| queued | Queued | `text_muted` |
| disconnected | Disconnected | `text_muted` |

The model is not on the row: it is in the row's tooltip, the header's picker and the
inspector. `rows::second_line` and `RowText.secondLine` keep their signatures and ignore
the model.

- Selected: title in `ui_medium` `text_strong`, the `selected` layer, and a 2 pt `accent`
  rail at the row's left edge. Finished (unread): title in `ui_strong` `text_strong`.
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

**File row** (inspector, Review). Height 32, padding 0 8 0 12, 8 between parts: a kind
mark, outlined, 14 x 14 in `text_muted` and `mono` (`~` changed, `+` created, `−` deleted:
the shape and the word carry the meaning, no fill); the path in `code_small` with the
folders in `text_muted` and the name in `text`, cut in the middle; the line counts in
`code_small` at weight 500 (`+18` in `diff_add_quiet`, `−4` in `diff_del_quiet`; full
`diff_add` and `diff_del` on hover and in the selected row).
Hover: a small `undo` icon button ("Revert this file") appears before the counts. A
reviewed file shows a `check` glyph in `text_muted` after the counts.

**Settings row.** In a card, rows separated by `border_subtle`. At least `settings_row`
(40 [32]) high, padding 8 x 12. Left: a label in `ui_medium` `text`, and 2 below it a one-line description in `small`
`text_muted` (more goes behind an `info` popover, 6.4). Right: one control. A row with a toggle is one target.

**Second lines** of session rows are `text_muted` whatever the state, except "Needs
approval", which stays `warning`: the glyph carries the state, once.

**List row** (model lists, provider lists, found folders). At least 40 high, padding
6 x 12, 10 between parts, separated by `border_subtle` inside a card. With a radio or
checkbox at the left, the whole row is its target.

### 5.14 Disclosure

A row that opens to show more below it: reasoning, tool output, steps, reports, the
server log, projects. The row has a chevron at 12 that rotates 90 degrees as it opens
(`fast_ms`). The content reveals by height and opacity (`base_ms`, `enter`) and closes
with `exit`; above the reading anchor it opens and closes at once, so what is being read
does not move (3.8). The open state of each is remembered while its session stays in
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
85 % and 40 % of the width). One shimmer sweeps across it every `shimmer_ms` (1400) while
it loads, registered with the scheduler as `Cause::Skeleton`; in the reduced tier it is
still. It appears only if loading has taken 150 ms. It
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
+---------------------------------------------------------------------------------+
| (o) Step 4 of 5 · Update the parser test's expectation          [=][=][=][~][ ] > |  plan shelf 28
+---------------------------------------------------------------------------------+
| Reply, or type / for commands and @ for files                                   |  text
|                                                                                 |
| [+] [Ask v] [bonsai-2.5-27b v] [Effort: medium v]                 [stop] [send] |  controls
+---------------------------------------------------------------------------------+
```

**Box.** A `raised` surface (3.7): radius `r.xl`, fill `raised` with a two-stop gradient of
3 %, 1 pt `border_subtle`, the `highlight` edge; while its text has focus a 3 pt `glow`
ring grows in around it (`fast_ms`). Inside, top to bottom: the plan shelf when there is a
plan; `composer_pad` (12 [8]); the text; 8 [6]; the control row, `control` high, 8 [6] from
the sides and from the bottom.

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
2. **Mode picker.** A neutral chip: the permission mode's name in `text`, after a state
   dot that tells how much LOW may do unasked. No coloured words.

   | Item | Dot | Description | Sends |
   |---|---|---|---|
   | Plan | `accent`, filled | Read-only. LOW proposes, you decide. | `Op::SetMode { plan }` |
   | Ask | none | Edits and commands ask first. | `ask` |
   | Accept edits | `text`, hollow (a setting, not a caution) | Edits inside the project run. Commands still ask. | `accept-edits` |
   | Auto | `warning`, filled | Everything runs except high-risk actions. | `auto`; listed only when `auto_allowed` |
   | Allow everything | `warning`, filled, with a 2 pt `warning` rail on the composer's top edge | Runs without asking, except what 6.15 lists. | `allow-all`; last, under a separator, after its confirmation (6.15) |

   The menu's last line, in `small` `text_muted`: "Shift+Tab cycles". Allow everything is
   not in the cycle.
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
   measured price of a change: for a local model "The model re-reads the conversation:
   about 2.5 min"; for a cloud model that keeps its cache across an effort change,
   nothing; else "The next request re-reads 48K tokens at full price, about $0.19". The
   picker is hidden for a model that has no reasoning control, when that is known (11.4).
5. At the right: **Stop** and **Send**, each 28 x 28 [24] with radius `r.sm`.

   | Situation | Shown |
   |---|---|
   | Idle, no text | Send, disabled: fill is the `hover` layer, `arrow_up` in `text_disabled` |
   | Idle, text | Send: fill `primary`, `arrow_up` in `on_primary`; hover and pressed layers over it, pressed at 0.97 scale |
   | Turn running, no text | Stop only: fill `overlay`, 1 pt `border_strong` inside, `stop` icon in `text` |
   | Turn running, text | Stop, then Send (its tooltip reads "Send when this turn ends") |

**Reading line.** While a local model reads the prompt, a progress bar 2 pt high lies on
the box's top edge, 12 in from each side: track `border`, fill `accent`, value
`processed / total`. It changes at most 4 times a second.

**Queued messages.** A message sent during a turn waits in the engine. Until the engine
takes it, it is listed above the composer: a row 28 high with radius `r.md`, a 1 pt
dashed `border` outline, the `clock` glyph in `text_muted`, the message's first line, and
"Queued" in `small` `text_muted` at the right. Three rows at most, then "2 more queued".
The row goes away when the message appears in the transcript. Each row also offers a
small soft "Send now" (`queued.send_now`), which steers the running turn with that message:
`Op::Steer { text, queued: Some(id) }` takes it out of the queue and appends it after the
current step's tool results, in one step. The words are
`low_view::format::SEND_NOW`.

**Attached files** (5.26). "Attach files…" is the add menu's first item, with every model
(`composer.attach`, ⇧⌘I), followed by a separator; a drop anywhere on the chat area and a
paste attach too (7.4, 5.26). The files go in the tray, inside the box under the plan
shelf and above the text: tiles that say what each file will cost. (The image chips of F5,
offered only with vision, gave way to it; `session.send`'s `images` still works for older
clients.)

**References** (F5). `#` after a space (or at the start of a word) completes turns and
tool results by their handle (`complete.refs`): rows "#6 Fix the flaky parser test",
"#6.3 bash cargo test -p parser"; Enter inserts `#6.3`. `# ` with a space at the start of a
line stays "remember a note".

**New-session state** (6.12) asks for no choice: LOW works the same for every task (one
built-in profile, docs/profiles.md), and the composer is ready to type. A user's own
profiles stay an advanced option of the command line and config.toml, with no control in
the apps.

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

**Plan shelf.** Shown when the session has to-dos: the composer's top shelf, so the dock
is one object (plan-design-pass 2.3). It is inside the box, as wide as it, under its top
corners, 28 high, with a 1 pt `border_subtle` hairline under it; it shares the box's fill
and outline and has none of its own. Left: the glyph of the step in progress (else of the
first pending step, else `check`), then the step's place in `text_muted` ("Step 4 of 5 ·")
and its text (`small` at weight 500, `text`); once all are done, "All 5 steps done".
Right: five progress segments, 10 x 3 and 2 apart, the share done in `ink` and the step in
progress in `accent` (the one live thing), the rest in `border`, then `chevron_right`.
Side padding 10 (14 on the Mac, where the glyph lines up with the text). The whole shelf
is a button named "Plan", its value "Step 4 of 5: {step}. 3 done", that opens the
inspector on Plan; its hover layer takes the box's top corners. A new step slides in from
below over `base_ms`; the segments fill on `smooth`. One counting convention: a place
reads "Step n of m", progress reads "k done"; neither is a bare "3 of 5", and the steps of
the transcript carry no plan count (5.20).

### 5.18 Chat status line and context meter

One line under the composer, `status_line` high, as wide as the column, side padding 6,
`small` type. Left: what the session is doing. Right: speeds, cost, and the context meter.
While the turn's sub-agents are live, the left side counts them (5.27, "3 sub-agents
working · 1 waiting for you").

**Left side.**

| Phase | Glyph | Text (`text`) | Then, in `text_muted` |
|---|---|---|---|
| Idle, nothing sent yet | none | n/a | Enter to send · Shift+Enter for a new line · / for commands · @ for files |
| Idle, after a turn | none | n/a | Last turn 0:42 · input 8.1K · output 412 · 97 % cached |
| Loading a local model | working indicator | Loading bonsai-2.5-27b | · needs 7.9 of 10.6 GB |
| Reading (local) | working indicator | Reading 4.1K of 8.1K tok | · 128 tok/s · about 31 s left |
| Reading (cloud) | working indicator | Waiting for the model | · 0:03 |
| Thinking | working indicator | Thinking | · 0:09 |
| Writing | working indicator | Writing | · 0:12 · 12.4 tok/s |
| Running a tool | working indicator | Running cargo test parser | · 0:03 |
| Compacting | working indicator | Compacting | · 0:05 |
| Waiting for approval | `diamond_filled`, `warning` | Waiting for your approval | · 4 min |
| Waiting for an answer | `diamond_dot`, `warning` | Waiting for your answer | |
| Queued for a local model | `clock`, `text_muted` | Queued for bonsai-2.5-27b | · behind "Fix flaky parser test" · will re-read 18K tok, about 2.5 min |

Compacting is shown whatever the phase under it; a loading local model is shown before it.

While a turn runs and is not waiting for the user, the left side ends with the keycap Esc
and "stops". The working indicator (5.9) is the mark at 16, its dot in `accent`; in the
reduced tier, the stepped `spinner` glyph at 14. Times count from `phase_since`; the label
changes once a second. A wait for the user is said in calm words that change once a minute
(`low_view::format::waited`): "just now" under a minute, then "4 min", then "1 h 2 min";
it counts from the phase's start, not the turn's, and nothing is scheduled while it waits,
so the words are brought up to date by the next frame drawn.

**Right side.** For a local model with known speeds: "input 118 tok/s · output 12.4 tok/s".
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
`turn_gap` (32 [20]) above it, and consecutive steps are `step_gap` (2) apart: prose,
then a tight cluster of steps, then prose. Each block is one `Cell`.

**User message.** A bubble at the right edge of the column, at most 85 % of its width.
Padding 9 x 14, radius `r.xl`, fill `user_bubble`, text in `body` and `text`, shown as
typed with line breaks kept. `@path` mentions are drawn as file chips, and text between
backticks in the mono font. More than 12 lines: the first 10, then a small ghost button
"Show all 48 lines".

**Handles** (F5). Every block has a handle (`Cell.handle`: `#6` for turn 6's user message
and answer, `#6.3` for its third tool call). On hover or focus it shows in the gutter at
the block's left, level with its first line, in `micro` `text_disabled`; a click copies
it ("Copied #6.3" for `copied_ms`). Showing it asks for no frame afterwards. Context menus
gain "Copy reference" and "Quote in reply" (7.5).

**Steered messages.** A message the user sent with "Send now" while a turn ran
(`Shown.steer`) is a user bubble placed where the engine took it, between the step's tool
results and what follows, with "Steered" in `micro` `text_muted` above its first line.

**Attached files** of a user message are a group above its bubble (5.26): its images as a
gallery, then its other files as cards; a message of files alone has no bubble.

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
| A reference in prose | `path:line` and `#6.3` (`Inline::Ref`; never inside code spans or links) become a neutral chip in `code_small`: a path opens Review when the session changed that file, else the file; a handle scrolls to its block and opens it. In the wire form a `Span` with `style::REF` and `href` (`low:#6.3`, `low:file:src/x.rs:40`). |

While a reply streams, its text is laid out at most 30 times a second and an ink edge
(a 48 pt veil over the newest text) glides to the new end between layouts; it is gone 160
ms after the stream ends (3.8, #6). There is no caret. The last block of a
finished turn is followed by a line 24 high: a small `copy` icon button ("Copy reply",
which copies the reply's markdown) and, for the latest turn, its cost in `small`
`text_muted`: "0:42 · input 8.1K · output 412 · 97 % cached" (the cached share when the
turn read any of its input from the cache, or the engine counted it), plus "· $0.012" for
a cloud model. Tokens are always input, output and cached, never read or written; the
words are `low_view::format::turn_foot`, checked in `usage-format.json` `turn_words`. The line's height is always there, so nothing shifts on hover; for
earlier turns the button shows on hover or focus.

**Reasoning** (level 4 of 5.20). A disclosure row `tool_row` high: the `thought` icon and a
label in `small`, both in `quiet`, then a chevron. Label: "Thinking · 96 words" while it
streams (the count changes at most 4 times a second); afterwards one line, "Thought 14 s"
when the duration is known, else "Thought · 96 words". While it streams and the row is
closed, a two-line ticker shows its newest words, the upper line fading under a 48 pt
veil. Open: the text below in `small` 12 / 16, upright, `quiet`, behind a 2 pt
`border_subtle` line, 14 from it; while streaming, its last 8 lines. "Show reasoning"
(Ctrl+T, Settings › Appearance) decides whether rows start open. No literal blur: the
reasoning recedes by size, tone and the veil.

**Notice.** A line from LOW itself, in `small`: information in `text_muted` with no icon;
a warning in `text` after an `alert` icon 14 in `warning`. The first two retries of a
provider request are silent in the transcript (`limits.silent_retries`; the status line
says them); the notice appears from the third.

**Error.** The one loud thing, and only for an error the user must handle (a turn that
ended in failure): a block with fill `surface`, radius `r.md`, padding 10 x 12, a 2 pt
`error` rule at its left edge, the `error` icon 14 in `error`, a title in `ui_strong`
`text_strong`, the text in `ui` `text_muted`, and under it small buttons where an action
exists ("Copy details", "Open model manager", "Open Providers", "Try again"). No red fill.
An error the agent handled is a trace row (5.20).

**Divider.** A label in `micro` `text_muted` between two `border_subtle` lines: "context
compacted · epoch 2", "context cleared", "rewound", "model changed", "reasoning level
changed · context restarted", "earlier conversation compacted".

**Report.** The answer to `/context` or `/stats`: a card (radius `r.md`, fill `surface`,
1 pt `border_subtle`) with a disclosure header 32 high (title in `ui_strong`) and the
text in `code_small`, padded 10 x 12, scrolling sideways. It starts open and closes when
the next user message is sent.

**Earlier history.** Earlier messages load by themselves as the reader scrolls toward
them; there is no control for it. While the view is within `transcript_runway` cells (150;
75 in low-memory mode) of the first one loaded, the next `transcript_page` (200; 100) come
in above it, and what is being read does not move (7.6). Only a reader who outruns the
loading, by dragging the scroller to the top or pressing Home, meets the top sentinel: three
skeleton blocks at the top of the column (the word "Loading" in low-memory mode), which
load pages of `transcript_page_max` (500) for as long as they are in view, and go when the
session's first message is in.

**Preloading.** A session on screen that follows its end with no turn running loads its
earlier history in the background, starting a second after it was shown (or after a turn
ended, or following resumed), `transcript_page` (200) at a time with a short pause between
pages, until all of it is in or `transcript_preload_max` cells are (10,000; off in low-memory
mode). So scrolling up a session that was read for a moment puts nothing in above the
reader: every row is already there. Scrolling away from the end, a turn starting, or the
session leaving the screen pauses it; the runway above takes over meanwhile. A kept session
keeps what was preloaded when it is left, up to the same limit.

### 5.20 Steps and trace

The conversation reads as prose; what the agent did to get there recedes into a quiet trace
beside it. Four levels:

| Level | What | Type | Colour | Behaviour |
|---|---|---|---|---|
| 1 Prose | The user's message, LOW's answer | `body` 14 / 22 | `text` | Always open |
| 2 Step | A titled step ("Checking how sessions are stored") | `ui_medium` 13 / 18 | `text_muted`; `text` while live or hovered | One line when done; open while live |
| 3 Trace | Tool rows, their output, diffs in passing | `code_small` 12 / 18 | `quiet` | Hidden under a finished step; its last 3 rows while live (`limits.trace_live_rows`) |
| 4 Reasoning | Reasoning summaries, when shown | `small` 12 / 16, upright | `quiet` | One line "Thought 14 s"; live: the two-line ticker (5.19) |

```
|  I'll check how the lexer handles comments, then run the test.                |  prose
|                                                                               |
|  o  Checking the lexer's comment handling  3 actions · 0:08  >                |  a finished step
|  |                                                                            |
|  @  Fixing the token order  live · 0:12  v                                   |  the live step
|  |    edit  src/lexer.rs                           +2 −2                      |  trace rows, quiet
|  |    $ cargo test parser                          0:04                       |
|  |    thought 6 s                                                          >  |
```

**Steps** (`low_view::group::steps`; parity `tests/fixtures/ui/steps.json`, Rust and
`LowModels/Transcript/ToolSteps.swift`).

- A step is a narration (a progress note, or assistant text followed by tool calls in the
  same response) and the tool calls up to the next narration. Every tool call belongs to
  a step.
- **Its title.** A step narrated by a progress note takes the note's first sentence, at
  most 80 characters (`limits.step_title_chars`). A step narrated by assistant text, and a
  step with no narration, take a title made from their calls: "Explored 4 files, 2
  searches", "Edit tests/parser.rs", "Ran the parser tests", "Ran cargo test". The
  assistant text is already prose just above the step, so the step never repeats its first
  sentence.
- **A note with no call** after it, before the step ends, is a note row (one line in
  `small` `quiet`), not a step: a step always has at least one call, and "0 actions" never
  shows.
- **Counting.** A step's place in the plan reads "Step 4 of 5"; progress reads "3 done".
  The live step carries no plan chip of its own: the plan shelf says it.
- A `task` row (a sub-agent) is a step of its own.
- Assistant text that narrates stays prose, a row of its own just above its step; a
  progress note is drawn only as its step's title (opened, the whole note when it says
  more). Reasoning followed by calls joins their step; reasoning before the answer is a
  row of its own. The user's message, a notice, a report and a divider end a step.
- The last step is live while the turn runs, also between requests; a step is failed when
  its last call failed. A step whose call waits for approval shows the `diamond_filled`
  glyph in `warning` and draws no meta, in both apps; it is spoken as "waiting", with no
  plan count. `steps.json` holds the cases.
- Steps are computed once per change of cells (cached by `generation`). The live step lays
  out at most 3 rows; a folded step is one row of the virtual list.

**The trace rail.** A 1 pt `border_subtle` line 8 pt inside the column's left edge joins
the steps of one answer. Each step has a node 8 pt across: a ring when done, filled
`accent` while live, a cross in `error_quiet` when the step's last action failed.

**Step line.** `tool_row` high: the node, the title, then its meta in `micro` `text_muted`
("3 actions · 0:08", "live · 0:12"), then a chevron right after the meta (not at the
column's far edge). The whole row takes the `hover` layer, radius `r.sm`. A click or Enter
opens or folds it.
Hovering or focusing a step lifts its rows from `quiet` to `text_muted` in 140 ms (the
focus pull, 3.8 #20).

**Trace row.** 22 [20] high: a glyph column 16 wide (5.9); 8; the verb in `code_small` at
weight 600 in `tool` (a neutral); 8; the argument in `code_small` and `quiet`, cut with an
ellipsis (paths in the middle); 8; details in `small` `text_muted`; and, when there is
output to show, a chevron 12 in `text_disabled`. The verb is the first word of the cell's
title, or the command's label (`bash`'s `description`) when there is one; the argument is
the rest. Details come from the tool's summary, joined by " · ": its `detail`, its tokens
when above 0 ("1.4K tok"), its time when 1 s or more ("3.2 s"), and "capped" when the
output was cut. The row is a button: hover shows the `hover` layer, and a click or Enter
opens it.

| State | Glyph | Details |
|---|---|---|
| running | spinner in `accent`, turning (5.9) | the time so far, "0:03" |
| waiting for approval | `diamond_filled`, `warning` | none: the card is directly below |
| done | `check`, `success_quiet` | as above |
| failed, and the turn went on | `cross` 12 in `error_quiet` | its detail ("exit 101") in `text_muted` |
| denied or stopped | `dash`, `text_muted` | "denied" or "stopped" |

A tool row is waiting for approval when its cell is still streaming and a pending
approval names its call (`group::tool_state` takes the whole queue: a sub-agent's request
carries its `task` call, so two sub-agents waiting are two waiting rows and the others keep
running). A sub-agent's work is a step titled "Sub-agent · {task}", and adjacent `task`
calls are one step, "3 sub-agents", with a line each (5.27). A finished row's glyph cross-fades with a 1.15 to 1 pop
(3.8 #10).

**Card** (a trace row opened). A `raised` surface (3.7), radius `r.md`.

- Header: the same row, 32 high, padding 0 10 0 6, with the chevron turned down.
- Body: the output in `code_small` and `quiet`, padding 8 12 10 30 so it starts under the
  verb; at most 12 lines high, then it scrolls. For `edit` and `write`, when the output is
  a diff, the body is a diff view (5.23).
- Foot, when the output is longer than what is loaded or was capped: 28 high, a
  `border_subtle` line above, `small` `text_muted`, left padding 30: "212 lines · the last
  60 shown" and a link "Show all" (loads up to 64 KB); or "Capped to save context. Full
  output: spill/0003-bash.txt" with a small ghost "Copy path".

**The failure rule.** An error the agent handled is a log line; an error the user must
handle is the only loud thing.

- A failed call inside a turn that goes on is a trace row with a cross in `error_quiet`,
  and it stays closed with its step.
- It opens by itself, with its last 12 lines (`limits.tool_failed_lines`), only when it is
  the last action of a turn that ended in failure, or the user's own `!command`.
- The turn's own error is the error block of 5.19.

What else opens by itself: the live step, showing its last 3 trace rows; a running tool
that prints output shows its card with the last 6 lines while it is one of them. When a
step finishes it folds to its line (`base_ms`), unless the user opened it. Ctrl+O opens or
closes the most recent tool.

Settings › Appearance › "Tool steps" chooses "Steps" (default), "Each on its own row", or
"Open" (every card open).

### 5.21 Approval, plan and question cards

These are the blocks that wait for the user. They are part of the transcript, always its
last block, never a window. Other sessions stay usable while one waits.

**Approval card.** Radius `r.lg`, the `raised` fill with the `overlay` shadow (3.7) and no
outline: the one thing that needs the user is the one lifted thing. Its only ring is its
own focus ring; its buttons light their focus ring only when they themselves have focus,
never because the card does (each control reads its own focus, not the inherited one).

```
+----------------------------------------------------------------------+
| (shield) Allow edit to tests/parser.rs?                      +1 -1   |  40
+----------------------------------------------------------------------+
| (!) Outside the project folder                                       |  risk, if any
+----------------------------------------------------------------------+
|    tokens_after_comment  118-121                                     |  preview: the
| 118      let toks = lex("a // note\nb");                             |  Review line
| 120 -        kinds(&toks), vec![Ident, Comment, [Ident, Newline]]    |  renderer;
| 120 +        kinds(&toks), vec![Ident, Comment, [Newline, Ident]]    |  [..] = word marks
+----------------------------------------------------------------------+
| [Allow once  Mod+Enter]  [Allow edits in tests/ for this session v] |  the buttons flow
| [Deny…]                                                   Stop turn  |  onto more rows
+----------------------------------------------------------------------+
   menu:  This pattern: edit(tests/*)                                Mod+Shift+Enter
          Every edit, this session
          This pattern, for this project · saved to .low/settings.toml
```

It arrives rising 12 pt (3.8 #17); on Allow it folds into its tool row, whose glyph
pops.

- **Header**, 40 high, side padding 12: the `shield` icon in `warning`; the question in
  `subheading` and `text_strong`, with the path or command in the mono font; at the right
  the line counts for an edit, and a warning badge "2 more waiting" when the queue is
  longer. The badge is a button, "Next request": it shows the next request without
  answering this one; with focus on the card `]` shows the next and `[` the one before.
  The card draws `AppState::current_pending` (the request stepped to while it still
  waits, else the oldest). A sub-agent's request says "From the sub-agent: {task}" above
  the header, a link that shows that sub-agent in the Agents tab. Sub-agents that ask the
  same thing (the same tool with the same command or target) while one of them waits share
  one request, so they make one card: it names the first of them, each of them shows as
  waiting, and the answer, "once" and "deny" included, goes to all of them. The question is built from the request's title: `edit X` gives "Allow edit to
  X?", `write X` "Allow writing X?", `bash …` "Allow this command?", `fetch …` "Allow
  fetching from host?", anything else "Allow title?".
- **Risk**, one strip per entry of `risk`: fill `warning_soft`, padding 8 x 12, an `alert`
  icon 14 in `warning`, the text in `small` and `text`.
- **Preview**, by `preview_kind`. Diff: the Review line renderer (5.23), with the hunk
  label (`hunk_label`) in place of the raw `@@` line, wrapping and word marks; one number
  column below 560, two from it; at most 18 lines (324) high, then it scrolls. Command: the command in `code` type and colour after
  a `$` in `text_muted`, wrapping, padded 10 x 12, and under it the folder it runs in, in
  `small` `text_muted`. Text: `body` text, at most 12 lines, then it scrolls.
- **Actions**, rows of 48, side padding 12, 8 apart. The buttons flow onto as many rows as
  they need; nothing is ever cut off or pushed out of the card. The scope button truncates
  in its middle and is never narrower than 160 pt.

  | Button | Kind | Sends |
  |---|---|---|
  | Allow once | primary, with its keycap legible: `on_primary` at 0.7 on a 1 pt `on_primary` 0.25 outline | `Decision::AllowOnce` |
  | Allow … for this session | soft secondary with a menu. Its label names the default scope in words: "Allow `cargo test` for this session", "Allow edits in `src/a/` for this session". The menu lists exactly the request's `scopes`: "This pattern: `bash(cargo test*)`" (`AllowSession`, one rule per segment of a compound command), "Every bash command, this session" (`AllowTool`; offered on ordinary asks only, never on a risk), "This pattern, for this project · saved to .low/settings.toml" (`AllowProject`). Without a rule, "this pattern" is not offered. A grant that is more than a pattern of the tool says what it covers (`format::session_grant`, the words `GRANT_*`), its pattern or path in the code font: "Allow `npm install` outside the sandbox for this session" (`bash-outside` rules), "Allow this command for this session" (`bash-exact`: that command line only), "Allow `npm install` outside the sandbox, and this command, for this session" (both), "Allow reading `/srv/data` for this session" (`read` rules, the folder without its `/**`). When only "once" is offered (a risk, a leave-the-sandbox ask no rule may cover, the user's own `ask` rule), the button is gone. The request's `why`, whenever it has one, is a line under the header, whatever the buttons: "Asked every time: runs as administrator", "Your rule `bash(git push*)` asks every time", "For this session at most: runs outside the sandbox". | as chosen |
  | Deny… | soft secondary | opens the deny form |
  | Stop turn | ghost in `text_muted`, `error` on hover (not red at rest), at the right, with no keycap: Esc is in its tooltip ("Stop turn (Esc)") and its shortcut, since a second keycap beside Allow once's would make two loud things | `Op::Interrupt` |

  "Always allow" is not a label or a name any more: every grant names how long it lasts,
  and the session button is named "Allow for this session" in both apps, whatever it
  allows (its value is the rule).

- **Deny form**, in place of the actions: a text field that fills the row ("What should
  LOW do instead? Optional."), then "Deny" (secondary, the default) and "Cancel" (ghost).
  "Deny" sends `Decision::Deny { feedback }`.
- After a click the buttons are disabled and the clicked one shows the spinner glyph until
  the engine answers; then the card is gone and the tool row above it carries on.
- The words of the scope button and its menu are the same in both apps ("Allow edits in
  `tests/` for this session"), from the shared words of this section.

Keys:

| Key | Where | Does |
|---|---|---|
| Mod+Enter | anywhere in the window when this session is shown and no dialog is open, unless the composer has focus and holds text | Allow once |
| Mod+Shift+Enter | same | The default "for this session" scope |
| Mod+Shift+Backspace | same | Open the deny form |
| Y, A, T, N | when the card has focus | Allow once; this pattern for this session; the whole tool for this session (when offered); open the deny form (N again denies without a note) |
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
inspector when the session changed that file and its diff has lines (not a binary file),
else opens the file with the system's default application. Its context menu: Open, Show in the file manager, Copy path, Mention
in the composer.

### 5.23 Diff view

One line renderer for the approval preview, edit tool cards and the Review tab. In Review
it also acts on what it shows: hunk actions and line comments (below). The approval
preview and tool cards use it without them.

```
 58   pub fn next(&mut self) -> Option<Token> {
 62 -     self.skip_trivia();
 62 +     // scan() skips trivia once, so a
  ~           comment that ends a                      continuation row
 63 +     // chunk is not skipped a second time.
```

**Columns**, from x = 0:

| Column | Width | Content |
|---|---|---|
| Number | `max(28, digits × ch + 10)`; 32 for files up to 999 lines | `code_small`, tabular, right-aligned, `text_disabled` (`text_muted` on the hovered or selected row) |
| Marker | 12 | "+" in `diff_add`, "−" in `diff_del`, centred, with a gap before the code |
| Code | to 8 pt from the right edge | `code_small` (12 / 18) in the `[syntax]` colours |

`ch` is the mono advance: 7.22 pt at 12 pt in both SF Mono and Hack. Each row is 18 high.

- **One number column below 560 pt** (`diff_one_number_below`): the new number, or the old
  one on removed lines. Two from 560: old, then new. The old number adds little in a
  unified view and costs four columns of code.
- Added lines are filled with `diff_add_bg`, removed lines with `diff_del_bg`, across the
  whole width, continuation rows included.
- The `---` and `+++` lines are not shown; the path is in the surrounding header. "No
  newline at end of file" is shown in `text_muted`, italic. Line numbers are computed from
  the hunk headers.

**Fit to width** (the default). Three steps, in order:

1. **Trim shared indentation**, below 480 pt (`review_trim_below`). The smallest leading
   white space over the hunk's non-blank rows (a tab counts 4) is removed when it is 4
   columns or more (`common_indent`). The hunk header's chip "⇥4" says so. Copying and
   commenting use the full text.
2. **Wrap with a hanging indent.** A line that still does not fit breaks at the last break
   point at or before the limit. Continuation rows start 4 columns deeper than the line's
   own indent, capped at half the width. The number column shows the `wrap` glyph in
   `text_disabled`, and the tint continues.
3. **Cap at 6 rows** (`wrap_max_rows`). The sixth ends in "…"; the tooltip and "Open in
   the editor" give the rest, so a minified line cannot take the panel.

The rules are one shared function, `low_view::format::wrap_code(text, cols, trim,
max_rows) -> Vec<WrapRow>` (`WrapRow { start, end, indent, cut }`: a byte range, the
row's indent in columns, and whether it ends in "…"), ported to Swift in
`LowModels/Inspector/DiffWrap.swift`, both pinned by `tests/fixtures/ui/diff-wrap.json`:

- Tabs are 4 columns. Width is the terminal grid's cell width (wide characters 2,
  combining 0).
- `lead` is the leading white space minus `trim`; `hang = min(lead + 4, cols / 2)`.
- Break points: after white space, after one of `, ; ( [ {`, or before a `.` that a letter
  or `_` follows. A break point in the first third of a row is ignored; with none, the row
  breaks hard at the limit. White space at a break is not drawn.

So both apps break a line at the same column. Wraps are cached by (line, columns, trim)
and recomputed only when the column count changes.

**Wrapping off** (W, or the Review options menu; remembered per window in `ReviewPrefs`).
Rows stay single. Each hunk's code column scrolls sideways as one (Shift+wheel, a sideways
swipe, Left and Right by 4 characters); numbers and markers stay put. A 16 pt veil to the
row's fill marks where a line continues, so nothing ends without a sign. Tool cards keep
their sideways scroll and gain the veil when wrapping is off.

**Word marks.** In a run where removed and added lines pair one to one (at most 8 lines,
`word_marks_max_lines`), the changed words get a stronger fill: `diff_del_word` and
`diff_add_word`, radius 3, inset 1 pt top and bottom. "Ident, Newline" against "Newline,
Ident" is visible at a glance. No marks when more than 60 % of a line changed. Tokens are
runs of `[A-Za-z0-9_]`, runs of white space, and single other characters, compared by
longest common subsequence: `low_view::format::word_marks(old, new)`, ported in
`LowModels/Inspector/DiffWords.swift`, pinned by `tests/fixtures/ui/diff-words.json`.

**Syntax colour** in both apps, from `low_view::highlight` (the Mac draws it too). Classes
and word marks are cached by line.

**Hover.** No fill, so a hovered removed line stays readable. The number brightens; in
Review the marker cell shows the comment button, `plus` 12 in a 16 pt `accent_soft` circle.

**Selection.** The `selected` layer over the tint, and a 2 pt `accent` rail at x = 0.

**Long and odd diffs.** More than 400 lines: the first 200, then "Show all 1,240 lines". A
binary file: "Binary file changed". Larger than 1 MB: "Too large to show (2.4 MB)".
Copying a selection copies the code without numbers and markers.

**Keys**, with focus in the view: Up and Down move a line, Page Up and Page Down a page,
Left and Right sideways (wrapping off), N and P the next and previous hunk.

**In Review** (6.1.5, 6.9):

- **Hunk header**, `review_hunk` (24 [22]) high, padding 0 6 0 24, no fill, a top hairline
  in `border_subtle` except right under a file header. Left to right:
  - the label in `code_small` at weight 500, `text_muted` (`text` on hover or under the
    cursor). It is `low_view::app::review::hunk_label(context, lines)`: the header's
    section without its trailing `{`, then the function the change is in ("impl Lexer ·
    next"), else "line 40". Fixture `review-labels.json`; both apps show the same label;
  - the range in `small`, tabular, `quiet` ("58–68");
  - the trim chip "⇥4" in `micro` `text_disabled`, with the tooltip "4 columns of shared
    indentation are hidden at this width";
  - flexible space; the counts, quiet;
  - **Keep**: `check` 12 in a 24 x 24 box; **Revert**: `undo` 14 in a 24 x 24 box.
- **Both buttons are always drawn**, quietly:

  | State | Look |
  |---|---|
  | At rest | `quiet` |
  | Pointer anywhere in the hunk, or the cursor on it | `text` |
  | Pointer on Revert | `error` on the `error_soft` layer |
  | Kept | Keep is `success` on `success_soft` and reads as pressed |

  From 420 pt, hover or the cursor swaps the counts for the words "Keep" and "Revert" in
  `small` at weight 500, cross-fading in `micro_ms`; the room is reserved, so nothing
  shifts. Tooltips carry the keys: "Keep hunk (A)", "Revert hunk (X)".
- **The cursor hunk.** A 2 pt `accent` rail at x = 0 runs from its header's top to its last
  row and slides between hunks on `snappy`. No bar fill.
- **Kept.** Keep marks the hunk reviewed and folds it to its header: the label in
  `text_disabled`, the range, "kept" in `small` `text_muted` and the pressed Keep. A click
  on the label opens and folds it. The mark is the user's note, kept with window state and
  cleared when the hunk's text changes (hunks are known by their content's hash).
- **Revert** undoes that hunk alone, at once (X): `Op::RevertHunks { path, rev, hunks }`,
  where `rev` is the content hash the diff was made from (`Event::Diff.rev`). The engine
  records it, so a rewind undoes it. If the file changed since, the engine answers with a
  fresh diff and a notice and reverts nothing. During a turn it waits for the turn's end:
  the hunk shows the `clock` glyph and "revert queued", with no buttons and no lines.
- **Long hunks.** When a hunk shows more than 16 rows (`review_foot_rows`), a 28 pt foot
  follows its last row with right-aligned ghost small buttons "Comment", "Revert", "Keep":
  the decision is offered where the reading ends.

**Comments.**

- **Start one** from the gutter's button, with C on the selected lines, or from a hunk
  foot's "Comment".
- **The editor** opens under the comment's last line, from the code column's left edge to
  8 pt from the right, by height and opacity in `base_ms`. Fill `raised`, radius `r.md`,
  1 pt outline (`accent` while focused, `border` otherwise). Inside: a plain field in `ui`
  13 / 18, 1 to 8 lines, placeholder "Say what to change…". Below it a 28 pt row: at the
  left the place in `micro` `text_muted` ("Line 83", "Lines 58–61", "Line 62, removed");
  at the right a ghost small "Cancel" and a secondary small "Add comment" with its keycap.
  The key follows the composer's "Send with" setting. It is never a primary button.
- **Esc keeps text** (7.1). Esc in a field that holds text saves it as a draft and closes
  the editor; Esc in an empty field closes it. Only "Cancel" discards.
- **A saved comment is a note, not a card.** The editor's left and right edges, 4 above
  and below; fill `note_bg`, radius `r.sm`, a 2 pt `accent` rail on its leading edge,
  padding 6 x 8; text in `ui` 13 / 18 `text`. No bubble icon and no "Line 64" label: it
  sits under line 64. A range shows "lines 58–61" in `micro` above the text, and its rows
  get a 2 pt `accent` bar in the number column. On hover and focus, `edit` and `trash` icon
  buttons (20) at its top right; a click or Enter edits it. Deleting it shows a toast with
  "Undo" for `toast_ms`.
- Comments are drafts (`low_view::app::review`, and its Swift mirror). "Send n comments to
  LOW" writes one message, queued during a turn, in the shape
  `tests/fixtures/ui/review-message.json` fixes:

  ```
  Review comments:
  - src/lexer.rs:43 `let tok = self.scan()?;`: use peek_token here; scan() consumes whitespace
  ```

**The send bar.** Present only while there is a draft or an open editor; it rises
`review_send` (44 [38]) in `base_ms`, fill `surface`, a top hairline, padding 0 12. While
it shows, the scroll gets the same bottom inset, so no line sits behind it.

- At the left, the panel's one primary button, small: "Send 2 comments to LOW" (Mod+Enter
  with focus in the panel).
- At the right, a ghost small "2 drafts ▾". Its popover (320 wide) lists each draft as
  `path:line` in `code_small` `text_muted` with its first line; a click jumps to it,
  `trash` removes it, and "Discard all…" is at its foot. Below 420 pt during a turn, the
  right side reads "sent when the turn ends" in `small` `text_muted` instead.
- Key hints are not in a footer: they are in the tooltips and in "Keyboard shortcuts" (?),
  a popover listing the Review table of 7.1.

### 5.24 To-do list

The agent's plan, which the user may edit (6.1.5, Plan). Each item is a row at least `row`
high, padding 5 x 12: a glyph 12, level with the first line, 8, the text in `ui`; at the
right, for a step that ran, its time and action count ("0:41 · 6"), and on hover a `more`
button: Edit, Skip, Move up, Move down, Remove. A click on a row scrolls the transcript to
where that step ran. Under the list, "+ Add a step…". An edit sends `Op::EditTodos
{ todos }`; the engine replaces its list and tells the model, at the next step boundary
during a turn.

| Status | Glyph | Text |
|---|---|---|
| pending | `todo_pending` in `text_muted` | `text` |
| in progress | `todo_progress` in `accent` | `text` at weight 500 |
| done | `check` in `success` | `text_muted` |

Done items are not struck through. Above the list: "Step 4 of 5" for position and "3 done"
for progress, in `small` `text_muted` (never "4 of 5" unlabelled), and a 4 pt bar: done in
`ink`, the live step in `accent`.

- **Activity as rows.** A step that ran lists what it did under its title, indented 20:
  its tool groups as rows in `small` `text_muted` ("Explored 2 files, 1 search", "edit
  tests/parser.rs"); the live step shows its last three trace rows. A 1 pt rail in
  `border_subtle` joins the glyph centres. A click on a row scrolls the transcript there.
- **Pending rows** reorder by drag and by ⌥↑ and ⌥↓, edit on Enter or a double click, and
  carry a drag handle and the `more` button, both quiet at rest (`text_disabled`, `text`
  on hover); nothing is hover-only.

### 5.25 "Jump to latest"

A pill that appears when what is below the view matters (7.6): 28 high, padding 0 12 0 8,
radius `r.pill`, fill `overlay`, 1 pt `border`, the `highlight` edge, `overlay` shadow; the
`arrow_down` icon at 14 and a label in `small` at weight 500. It is centred in the chat
area, 12 above the composer. It rises 8 pt, fades and scales from 0.96 on
`snappy`, and leaves in `fast_ms`.

It shows only when one of these holds:

- the end is more than `limits.pill_distance` below the view: the larger of 240 pt and
  `pill_view_frac` (40 %) of the view's height;
- an approval or a question waits below and its card is not fully in view;
- following is paused and more than one view of new content has arrived.

Once shown it stays until the end is back within `follow_threshold` (24), so it cannot
flicker at the boundary. It never appears during a glide the app started, nor from an
overscroll bounce at the end. `tests/fixtures/ui/follow.json` (events in; `following` and
`pill` out) is read by `Follow` in egui's `transcript.rs` and by `FollowState` in
`Follow.swift`.

| Situation | Before the label | Label |
|---|---|---|
| The user scrolled up | n/a | Jump to latest |
| New content arrived since | `dot` glyph in `accent` | Jump to latest |
| An approval waits below | `diamond_filled` in `warning` | Approval needed |
| A question waits below | `diamond_dot` in `warning` | Question waiting |

A click, Enter on it, or the "Jump to latest" key (End; 7.1) glides to the end in at most
`page_ms` (farther than three views, a 120 ms fade-through instead) and follows again.

### 5.26 Attachments

Any supported file can go with a message (plan-attachments): an image, a PDF, text or code,
a Word document, a spreadsheet, slides. The host keeps one private copy, says what it will
cost before it is sent, and writes every word the apps show of it (`low_view::attach`,
`tests/fixtures/ui/attach-format.json`), so the two apps and the terminal cannot drift.
The mockup is `research/mockup-attachments.html` of the planning notes.

**Stance.** A file is content, not chrome: it gets a picture only where the picture is the
content (an image; a PDF's first page where the system draws it), else the `file` icon and
words. Cost before commit: every tile carries its tokens, the meter shows what the draft
adds, a local model shows minutes. Say what the model will get ("as text", "pages 3–5 as
images", "left out"); never a silent conversion. One shape: a tile in the composer, a card
in the transcript, a row in the Context tab, the same parts in the same order. Still: no
spinner on a tile, a bounded number of thumbnails, none in low-memory mode.

**The add menu.** "Attach files…" first, with the `paperclip` at 14 and its keycap, then a
`border_subtle` separator, then "Mention a file", "Command", "Remember a note in LOW.md".
Offered with every model. The Add button's tooltip is "Add files, mentions and commands".
The picker: title "Attach files", button "Attach", several files, no folders; the Mac's
`NSOpenPanel` has no type filter (LOW decides by content) and says "Images, PDFs,
documents, spreadsheets, text and code"; egui's filters are "Supported files", "Images",
"PDF", "Documents", "All files". The idle hint of the status line (5.18) gains a last part,
the first to go when space is short: "· drop or paste files".

**The tray** sits inside the composer box, under the plan shelf and above the text:
`composer_pad` from the top and sides, `sp8` [6] above the text. Tiles flow from the left,
`sp6` apart, and wrap; `limits.tray_rows` (2) show, then the tray scrolls inside itself.
At most `limits.files_per_message` (10) files a message.

**The tile** (`size.file_tile` 48 [40] high; its text plus 84 wide, within
`file_tile_min` 160 and `file_tile_max` 240):

| Part | Drawn as |
|---|---|
| Box | Radius `r.md`, fill `surface`, 1 pt `border_subtle`. Hover: the `hover` layer and a `border_strong` outline. Focus: the ring. A press scales to `press_scale` |
| Well | `size.file_well` 40 [32], 4 from the box's edges, radius `r.xs`, fill `background`. An image: its thumbnail, filled and clipped. A PDF on the Mac: its first page, fitted, on white. Otherwise the icon at 16 in `text_muted`: `image` for a picture without a thumbnail, else `file` |
| Name | `ui_medium`, `text`, one line, an ellipsis in the middle that keeps the extension; the tooltip has it whole |
| Facts | `small`, `text_muted`, tabular, one line, parts joined by " · "; the token part is last and never cut |
| Remove | A small `close` icon button (target 24, icon 12): `quiet` at rest, `text` when the tile is hovered or focused; always drawn |

| State | Well | Facts line | Mark |
|---|---|---|---|
| Reading (only past `limits.stage_quiet_ms`, 300 ms) | A skeleton | "Reading…", then "Reading page 37 of 120" | A 2 pt bar on the bottom edge, inside the corners, track `border`, fill `accent`, where a count exists |
| Ready | Picture or icon | The facts | None |
| Converted | The same | The facts say the form ("as text"); the tooltip says why | None |
| Needs a choice | The same | The short reason in `text` ("too long for this chat") | An `alert` glyph 12 in `warning` before it |
| Cannot go as it is | The icon in `text_disabled` | The reason in `text` | An `error` glyph 12 in `error`; the name in `text_muted` |

Colour stays on the glyph; the outline does not change with the state. A tile arrives
rising `rise` and fading in over `base_ms`; a removed one fades over `fast_ms` and its
neighbours close up on `snappy` (both at once in the reduced tier). Its menu: Preview ·
Send as (a PDF: Automatic, The original, Text only, Pages as images…) · Choose pages… ·
Image size (an image: Automatic, Standard 1568 px, Small 1024 px) · Show in the file
manager · Remove. While a tile reads or needs a choice, Send is off and its tooltip says
which ("Waiting for report.pdf", "Choose how to send manual.pdf").

**The choice row.** A file that can go only after a choice gets a banner between the tray
and the text: radius `r.sm`, fill `warning_soft` (`error_soft` when nothing but removing it
or another model helps), padding 6 x 8; `alert` at 14 and the sentence in `small` `text`,
at most two lines; then at most three small soft buttons, 6 apart, "Remove" last as a ghost
button. Each applies at once; the row fades over `fast_ms`. At most `limits.choice_rows`
(2), then "2 more files need a choice" in `small` `text_muted`. The sentences and buttons
are `low_view::attach::Choice` and `offer`.

**Dropping and pasting** (7.4). A paste of an image without text becomes a tile named
"Pasted image"; file references paste as a drop; text of at most `limits.paste_file_lines`
(60) lines and `paste_file_chars` (6,000) characters is inserted, longer text becomes a
"Pasted text" tile. A file LOW cannot read is not added; the status line gives the reason
for the last one at the `warn` level, and a toast counts the others.

**The status line and the meter.** With files in the tray the idle text is the total
(`low_view::attach::total_line`): "3 files · ≈ 45K tokens · about $0.18 to read once", or
"about 6 min to read" for a local model, or "0.5 of 0.7 MB" on the ChatGPT plan route. The
meter shows the pending share after the used fill, the same colour at 40 % (stripes 2 apart
in high contrast), labelled "18.2K + 45K / 1M"; when used plus pending reaches
`compact_at` the share is `meter_warn` and the label ends "· compacts first".

**In the transcript.** A message's files are a group above its bubble, at the column's
right edge, 6 above it. Images: one at its own shape within `gallery_one_w` x
`gallery_one_h` (320 x 240), no side under `gallery_min` (96); two to four as squares of
`gallery_tile` (120), `sp6` apart; five or more as three and a "+2" tile (`ui_strong` on
`surface`). Other files are cards stacked `sp6` apart: `file_card_w` (280) wide,
`size.file_card` 56 [48] high, the well 8 from the edges; the facts say the form sent, no
tokens. More than `limits.file_cards` (4): three, then a ghost "Show 3 more files". A file
that is gone shows its icon in `text_disabled`, its name in `text_muted` and "Removed" or
"No longer on this computer". The card's menu: Preview · Copy reference · Quote in reply ·
Attach again · Save a copy… · Remove from LOW…. The handle (`#6.f1`) shows in the gutter on
hover. In low-memory mode an image is a card with the `image` icon.

**Thumbnails** are textures of JPEGs the host wrote (`limits.thumb_px`, 512), never the
user's bytes; the egui app keeps at most `limits.thumb_textures` (24), decoded off the UI
thread; the Mac makes `CGImageSource` thumbnails off the main actor and a PDF's first page
with `QLThumbnailGenerator`. None in low-memory mode (`low_memory.thumbnails`).

**Names** are in 8.3 ("{file name}, attachment", "Remove {file name}", "Attachments",
"{file name} needs a choice"); the parity outline is `outline-attach.txt`.

### 5.27 Sub-agents

The words are `low_view::agents` and `low_view::words`; `tests/fixtures/ui/agents.json` and
the sub-agent cases of `steps.json` hold them for both apps. "sub-agent" is the thing, in
every sentence, row and count; "Agents" is the place (the tab, the terminal's screen, "Show
agents", `/agents`). Marks are still pictures but for what runs: a running sub-agent's
spinner turns, as the working indicator moves (5.9).

**The chip** (`agents::chip`), in the header after the Allow everything chip: the `Chip`
component (5.8), 20 high, side padding 6, `r.xs`, a 12 pt glyph, 4 to the label, `small`,
tabular; hit area `hit_min`. It shows only while the turn has sub-agents and leaves when
the turn ends.

| State | Variant | Glyph | Label | Compact (below 640) | Value |
|---|---|---|---|---|---|
| Live, nobody waits | `accent` | `ring_dot` `accent` | "3 sub-agents", "1 sub-agent" | "3" | "3 working", "4 working, 2 queued" |
| One waits for the user | `warn` | `diamond_filled` `warning` | "3 sub-agents · 1 waiting" | "3" | "2 working, 1 waiting for you" |
| All ended | `quiet` | `check` `success_quiet` | "3 sub-agents" | "3" | "3 done" |
| All ended, one failed | `quiet` | `cross` `error_quiet` | "3 sub-agents · 1 failed" | "3" | "2 done, 1 failed" |
| All ended, one stopped | `quiet` | `dash` `text_muted` | "3 sub-agents · 1 stopped" | "3" | "2 done, 1 stopped" |

Click, Enter or Space shows the Agents tab (opening the inspector); when Agents already
shows, it closes the inspector, as the Review chip does. Tooltip: the value, the time and
the keycap. It appears with opacity and `pill_scale` in `base_ms`, leaves in `fast_ms`; a
new figure cross-fades; a new state pops its glyph (`pop_scale`); the reduced tier changes
at once; it never schedules a frame.

**The transcript** (5.20). One sub-agent is a step "Sub-agent · Find where tokens are
made": live, its newest steps as trace rows (`trace_live_rows`); done, meta "12 steps · 48K
tok · 0:32", opened, a card with the report and a 28-high foot "Report · 2 lines", "Open
transcript", "Show in Agents", "Open log". Adjacent `task` calls are one step, "3
sub-agents", with one line each always shown while live; ended, "36 steps · 142K tok · 1:12"
or "1 done · 1 failed · 1 stopped · 1:12", the batch's own wall time. A sub-agent's line is
a trace row whose name is the task in `ui`, then details (`NodeWords::row_details`):
"queued", "grep Token:: src · 0:42", "waiting to retry · 0:08", "waiting for approval", "12
steps · 48K tok · 32.0 s", "failed · the provider limited requests", "stopped · step limit
of 25". A click, Enter or Space on a sub-agent's line (each line of a "3 sub-agents" step,
and the line of a "Sub-agent · {task}" step) opens its transcript in the sub-agent sheet
(6.18). Once it ended, its report card opens and closes by the line's chevron (hit area
`hit_min`) and by "Show report" in its menu. Its menu: "Open transcript", "Show report"
(once it ended), "Show in Agents", "Stop this sub-agent" (while live), "Open log", "Copy
report". A sub-agent step never folds into "Explored". A `task` cell from before sub-agents
had nodes draws as "Sub-agent · {task}" with its summary's details.

**The status line** (5.18, `agents::status_words`), while the turn's sub-agents are live:

| Live | Glyph | Text | Then |
|---|---|---|---|
| Several working | working indicator | "3 sub-agents working" | "· 0:42" |
| Working and queued | working indicator | "4 sub-agents working" | "· 2 queued · 0:42" |
| Some wait to retry | working indicator | "2 sub-agents working" | "· 2 waiting to retry · 1:05" |
| All wait to retry | working indicator | "3 sub-agents waiting to retry" | "· 0:08" |
| One working | working indicator | "1 sub-agent working" | "· grep parse src · 0:12" |
| Some wait for the user | `diamond_filled` `warning` | "3 sub-agents working" | "· 1 waiting for you" |
| Several, all wait for the user | `diamond_filled` `warning` | "2 sub-agents waiting for you" | "· 4 min" |
| The only one waits | `diamond_filled` `warning` | "Waiting for your approval" | "· 4 min" |

"working" counts those that run and wait for nothing. The time is the batch's. No clock
runs while someone waits.

**The sidebar.** The row's second line is the host's: "3 sub-agents working" (from
`AgentCounts::working_words`, which the host and the views share); when one needs the user,
"Needs approval · bash cargo test lexer" in `warning`. At the line's right end, the
`agents` glyph at 12 in `accent` and the live count in `micro` `text_muted`, 3 between
them (`AppEvent::Status.agents`); in compact density before the time. Spoken: "…, 3
sub-agents working, …".

**Approvals** (5.21) queue in the order asked, each naming its sub-agent; "for this session"
answers the other sub-agents' matching requests at once.

**Background commands** (plan-windows-shell 2.3) share the Agents place. The words are
`low_view::procs` and `low_view::words` (the Mac app's `ProcessWords`);
`tests/fixtures/ui/agents.json` holds the rows for both apps. A command is "background
command" in every sentence; its id (`b1`) is the one the model uses.

- **The section** is the first thing in the Agents tab and the terminal's Agents screen,
  above the turns: a row "Background commands · 2 running" ("Background commands" when
  none runs), open by default, then a row per command in the order they started, on the
  tree's trunk. The tab (6.1.6) is there in a session that has had a sub-agent or a
  background command.
- **A command's row**: its glyph; its label in `ui`, or the command's first line when it has
  none (a script of several lines shows its first and "…"); with a label, the command
  under it in `small` `quiet`; at the right in `micro`, tabular, its state and its id.
  States (`procs::state_words`): "running · 3:12 · 42 lines", "exited 0 · 1:12", "exit code
  1 · 0:07", "stopped", "stopped when the session closed". Glyphs: running `ring_dot`
  `accent`, exited `check` `success_quiet`, a failing exit `cross` `error_quiet`, stopped
  `dash` `text_muted`. Spoken: the title, then the state with commas ("running, 3:12, 42
  lines").
- **The detail** of a selected command: its glyph and title; "Command", the whole command
  in `code_small`; the facts ("Status", "Output" with its lines and size); after **Show
  output**, its last lines (at most 64 KB, read from its log, again only when its counters
  changed). **The foot**: **Stop** (soft, at the left, while it runs; no confirmation), then
  **Show output**, **Show in chat** (when its `bash` call is in the transcript), **Copy
  command** and **Open log** (ghost, at the right; "Open log"'s menu has "Reveal in Finder"
  and "Copy path"). The section's own foot: **Stop all**, when two or more run.
- **Keys**, with a command selected: `S` stops it, `O` shows its output, `C` shows it in
  the chat, `L` opens its log (`Y` copies the command in the LOW app and the terminal); `S`
  on the section's row stops all, when two or more run. The terminal's own keys are in
  [tui.md](../tui.md#background-commands).
- **The `bash` step** that started one: details "started · b1" ("background · b2" for a call
  moved there); its card "Started in the background · b1" with **Show output**, which opens
  the Agents tab on that command. A `bash` call running in the foreground offers **Keep
  running in the background** (`Op::BackgroundCall`); its approval card adds "Runs in the
  background until you stop it or the session closes."
- **The status line**: "1 background command running", "3 background commands running"
  (`procs::status_words`).
- **Quitting** the terminal while one runs: "This session has 2 background commands
  running. Closing it stops them." with "Close and stop" and "Cancel". The notice once they
  stopped: "Stopped 2 background commands."
- **Motion.** A running command's time turns once a second only while its row is on
  screen; a quiet command sends nothing and draws nothing.

## 6. Screens

Each screen lists its layout, its content, its states and what the user can do. Mockups:
`mockups/workspace.html`, `terminal.html`, `onboarding.html`, `settings-providers.html`,
`models.html`, `palette.html`.

### 6.1 Workspace

The `workspace` route: sidebar, header, chat area, inspector (4.1).

#### 6.1.1 Sidebar

```
+----------------------------+
| (mark) low                 |  brand row 36: the mark 20 wide, the wordmark
| [+ New session       Mod+N]|  8 padding; button `control` high, full width
| [(search) Search sessions ]|  8 below; small search field
|                            |
| v api-server               |  project row 28
|  <> Fix flaky parser test  |  session rows 48
|     Needs approval · edit… |
|  (c) Add retry to the fetch|
|     Queued                 |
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

**Brand row.** 36 high, at the top (macOS: under the toolbar inset; egui: above "New
session"): the mark 20 wide and the wordmark "low", drawn from their paths (3.9). The
mark's hole is the app's status light: a ring at rest; filled `accent` while any session
works; `warning` while one needs the user; `error` after a failure not yet seen; needing
the user wins over a failure, and a failure over work (`low_view::brand::Light`). It is a
status named "LOW" whose value says the same ("1 session needs you", "2 sessions working",
"1 session failed"; none at rest). The new-session state shows
the 2x dot map at 12 % opacity above its title.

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
[=]  api-server  >  Fix flaky parser test   [3 sub-agents]  [ Rich | Terminal ]  [Review 4]  [|=]  [...]
```

Height `header`, side padding 8, 8 between groups, 4 between the controls at the right.
One solid band in `background` with one bottom hairline (4.1): nothing scrolls under it.
The crumb leads; the controls sit at the chat column's trailing edge whether or not the
inspector is open.

On macOS the band is the window's toolbar (52):

```
+--------------+---------------------------------------------------------------------------+
| o o o   [=]  | api-server > Fix flaky parser test    [Rich|Terminal] [Review 4] [|=] [...] |  52
+--------------+---------------------------------------------------------------------------+
```

- The system's sidebar toggle is removed (`.toolbar(removing: .sidebarToggle)`), and LOW's
  `IconButton(.sidebar)` takes the navigation placement, so there is one toggle on every
  route, visible in light and dark.
- The trailing items are placed at the primary-action end, not after the title.
- macOS 26 and later: the items' shared glass background is hidden and the top scroll
  edge is hard. macOS 14 and 15: a visible toolbar background. Either way the transcript's
  text never shows under the items.

| Part | Spec | Does |
|---|---|---|
| Sidebar toggle | Icon button `sidebar`; pressed look while the sidebar is open. LOW's own on both apps; the only one on the band. | Mod+B |
| Project | `ui`, `text_muted`. | Click: a menu with "New session here", "Show in the file manager", "Copy path". |
| Separator | `chevron_right` at 12, `text_disabled`. | |
| Session title | `ui_strong`, `text_strong`, cut with an ellipsis; "New session" until the session has a title. | Double click, or Enter with focus on it: rename in place (a small field; Enter saves, Esc cancels). |
| Sub-agents chip | Shown only while the turn has sub-agents, after the Allow everything chip: "3 sub-agents", "3 sub-agents · 1 waiting" (5.27). | Opens the inspector on Agents; closes it when it is already there (the Review chip's rule). ⇧⌘G, Ctrl+Shift+G |
| View switch | Segmented control: "Rich" (`chat`), "Terminal" (`terminal`). | F2 (6.2) |
| Review chip | Shown when the session has changed files: "Review 4" (the number of files) in `small` at weight 500, neutral, in a ghost button `control` high. No coloured counts in the chrome: "+50 −8" is in its tooltip ("4 files, 50 added, 8 removed"). | Opens the inspector on Review; closes it when it is already there. Mod+Shift+D |
| Inspector toggle | Icon button `inspector`; pressed look while open. | ⌥⌘B, Ctrl+Shift+B |
| More | Icon button `more`. | Menu: Rename, Copy resume command (`low --resume <id>`), Export…, Archive, and after a separator Delete… |

With no session selected the header holds only the sidebar toggle and the word LOW.

#### 6.1.3 Transcript

The scrolling part of the chat area. The column has 16 above its first block and 16 below
its last. Blocks are those of 5.19 to 5.21, in the order of the session's cells.

- The whole session is one scroll range, from its first message to its last. The macOS
  app opens with the last 200 cells (100 in low-memory mode) and loads the earlier ones
  as they are scrolled to (5.19, "Earlier history"); the egui app and the terminal hold
  every cell.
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
(5.18); the composer (5.17), with its plan shelf when there are to-dos; queued messages when
there are any. The "Jump to latest" pill floats 12 above the dock.

#### 6.1.5 Inspector

Four tabs: **Review** (badge: number of changed files), **Plan** (badge: "3/5"),
**Context**, **Model**, and a fifth, **Agents** (6.1.6), in a session that has had a
sub-agent. Each is in the palette; Review also has its own key (Mod+Shift+D, 7.1), and
Agents its own (Mod+Shift+G). The tab bar shows icons only below
`inspector_icon_tabs_below` or when the labels with their badges do not fit it. The inspector's width and tab are remembered; its tab content cross-fades
(`fast_ms`) and its width moves on `smooth` (3.8).

**Review.** What this session did to files, measured from each file's content before the
session first touched it, and the place to keep or revert it hunk by hunk. (Changes are
already on disk, so the words are Keep and Revert, not Accept and Reject.)

Principles:

1. **Triage at 360, read in review mode.** The side panel answers "what changed, is it
   fine, what do I undo, what do I tell it". Deep reading is one key away, at the chat
   area's width.
2. **Mono is for code only.** File names, folders, counts, ranges and words are in the
   interface font; the symbols in hunk labels are code and stay mono.
3. **One accent mark: the cursor.** The accent rail marks the hunk the keys act on. Green
   and red appear only on markers, counts and line tints.
4. **Nothing is cut silently.** A line wraps with a continuation mark, or scrolls under a
   veil (5.23). It is never clipped.
5. **Every control is visible at rest, quietly.** Hover adds contrast and words, never the
   control itself.
6. **Layout is deterministic.** Rows are a fixed 18 pt, wraps are computed by column, and
   both apps get the same result from a fixture. There are no idle frames.

```
 0   12                                               348 360
+------------------------------------------------------------+
| Review 4    Plan 3/5    Context    Model              [<>] | 36  tab bar; [<>] = review mode (E)
+------------------------------------------------------------+
| ==== == -- --   2 of 6 kept                          [...] | 40  summary bar: review track, words, view menu
+------------------------------------------------------------+  the scroll starts here
| (   lexer.rs        src/                         +21  -6   | 28  file index: scrolls away with the content
| v   token.rs        src/                          +4  -1   |
| o   lexer_peek.rs   tests/   new          (1)    +24       |     (1) = one comment drafted
| o   parser.rs       tests/                        +1  -1   |
+------------------------------------------------------------+
| v lexer.rs  src/                        +21 -6   1/3 [...] | 32  file header, sticks to the top
|     impl Lexer . peek   40-46                    kept  [v] | 24  a kept hunk: one line
|#    impl Lexer . next   58-68   >4         +5 -3  [v] [<-] | 24  hunk header; # = the cursor's accent rail
|# 58   pub fn next(&mut self) -> Option<Token> {            | 18  each row
|# 62 -     self.skip_trivia();                              |     removed: tint, "-" marker
|# 62 +     // scan() skips trivia once, so a                |     added: tint, "+" marker
|#  ~           comment that ends a                          |     continuation row
|# 63 +     // chunk is not skipped a second time.           |
|#       | Can skip_trivia stay out of next() entirely?      |     saved comment: a note
|# 65 +     self.last = Some(tok.kind);                      |
+------------------------------------------------------------+
| [Send 2 comments to LOW]                      2 drafts  v  | 44  send bar: only while there are drafts
+------------------------------------------------------------+
```

`(` some hunks kept (half ring), `v` all kept (check) or a chevron, `o` none kept (ring),
`[v]` Keep, `[<-]` Revert, `>4` four columns of shared indentation trimmed, `~` the line
continues. With one file the index is left out, so the first code line is at y = 132.

| Part | Height | Padding | Fill and lines |
|---|---|---|---|
| Summary bar | `review_summary` 40 [34] | 0 8 0 12 | `background`; bottom hairline `border_subtle` |
| Index row | `review_index_row` 28 [24] | 0 8 0 12 | `hover` and `selected` layers, radius `r.sm`, inset 4 |
| File header | `review_file` 32 [28] | 0 6 0 4 | `surface`; bottom hairline; sticky |
| Hunk header | `review_hunk` 24 [22] | 0 6 0 24 | none; top hairline `border_subtle`, except right under a file header |
| Code row | 18 | 5.23 | tints across the full width |
| Hunk foot (long hunks) | 28 | 0 8 | none |
| Send bar | `review_send` 44 [38] | 0 12 | `surface`; top hairline |

**Summary bar.**

- **The review track**: one segment per hunk, grouped by file; a row of discrete, still
  blocks, so it cannot read as a spinner. Segments are 6 high with radius 2, each
  `clamp((max − gaps) / n, 4, 12)` wide; 2 apart within a file, 6 between files; at most
  `review_track_w` (96) wide below 420 and `review_track_w_wide` (144) from 420. Kept in
  `text_muted`, not kept in `border`, the cursor's hunk in `accent`; all kept, every
  segment `success`. Above `review_track_segments` (28) hunks it is one determinate bar of
  the same size, filled to the kept share. High contrast: kept `text`, not kept outlined in
  `border_strong`.
- **Words**, 8 after the track, `small` at weight 500, tabular: "2 of 6 kept", "0 of 6
  kept", "All 6 kept"; "4 files" until a count is known
  (`low_view::app::review::summary_short(kept, hunks)`, the fixture's `summaries_short`).
  The drafted-comment count is in the send bar and the index, so the line fits at 300.
  The totals come from each file's `hunks` (`FileChangeSummary.hunks`), not from the diffs
  that happen to be loaded.
- **Track and words are one button**, named "Next hunk to review" (N), its value the full
  summary (`summary`). On hover the `hover` layer and an `arrow_down` 12 after the words;
  tooltip "Next hunk to review (N)".
- **`[...]` is the view menu**, icon button `more`, "Review options": Keep all · Revert
  all…; Wrap long lines (W) · Trim shared indentation; Fold kept hunks · Expand all; Go to
  the file list (F) · Review mode (E) · Keyboard shortcuts (?).
- From 420 pt (`review_keep_all_from`), a ghost small "Keep all" before the menu.
  "Revert all…" stays in the menu at every width: it is destructive and rare.

**File index.** Shown when the session changed two files or more: the first block inside
the scroll, so it gives the overview on opening and costs nothing once the user scrolls.

- A row, left to right: the state glyph 12 (ring, half ring, or check in `success_quiet`);
  the file name in `ui` (`ui_medium` for the cursor's file); the folder in `small`
  `text_muted`, which truncates at its head ("…/lexer/") and gives way first; the kind
  word in `micro` `text_muted` ("new", "deleted", "renamed", "binary"; nothing for a
  modified file); a comment mark (`chat` 12 and the count in `micro`, `accent`) when the
  file has drafts; the counts in `small`, tabular, right-aligned in a 64 pt column, `+21`
  in `diff_add_quiet` and `−6` in `diff_del_quiet`.
- **Name first, folder second** (`index_row(path) -> (name, folder)`): truncation eats the
  folder, never the name.
- A click scrolls to the file's section and puts the cursor on its first hunk not kept.
  Its context menu is the file's menu.
- More than 10 files (`review_index_files`): the first 10, then a ghost row "Show all 23
  files". From 420 pt: a 32 x 4 weight bar before the counts, split into added and
  removed, scaled by square root to the largest file.

**File section header** (sticky): a chevron 12 in a 20 x 32 hit box, rotating 90° in
`fast_ms`; the name in `ui_medium` `text_strong`, a button that opens the file at its
first change (underlined in `accent` on hover); the folder in `small` `text_muted`; the
kind word; flexible space, where a click folds the section; the counts, quiet; the hunk
fraction in `micro`, tabular ("1/3"), or a `check` in `success_quiet` when all are kept;
a `more` icon button 24, "File actions". The menu: Open in the editor (O) · Copy path ·
Mention in the message; Keep file (⇧A) · All lines / Only added lines / Only removed lines
(a radio group); Revert this file… (Delete this file… for a new file, Restore this file…
for a deleted one). From 480 pt (`review_file_actions_from`), ghost small "Keep file" and
"Revert…" (or "Delete…", "Restore…") before `more`. There is no boxed kind mark on
modified files and no count toggles.

**Hunks** are diff views (5.23) with their header, actions and comments.

**Kinds of file** (`FileKind { Modified, Created, Deleted, Renamed, Binary }`, from
`FileChangeSummary`'s `created`, `deleted` and `binary`; until a host sends them,
"deleted" is read from a loaded diff, `rev == "absent"`, and "renamed" does not appear):

| Kind | Header | Body | Actions |
|---|---|---|---|
| New | Name and "new"; counts `+24` | No hunk header. Plain numbered lines with no tint and no "+". Above 80 lines (`review_new_file_lines`): the first 40, then "Show all 240 lines" | Keep file · Delete… |
| Deleted | Name and "deleted"; counts `−86` | Folded: one 28 pt row, "86 lines deleted", ghost "Show". Opened: plain lines in `text_muted` | Keep file · Restore… |
| Renamed | "old.rs → new.rs" (the arrow in `text_disabled`) and "renamed" | Hunks as usual; with none, "Renamed. No lines changed." | Keep file · Revert… |
| Binary | Name and "binary" | One row: "Binary file changed", or "Binary file · 48.2 KB → 51.0 KB" when the host sends sizes; ghost "Open" | Keep file · Revert… |
| No line changes, or too large | Name | "No lines changed", or "Too large to show (2.4 MB)" with ghost "Open in the editor" | Keep file · Revert… |

**States.**

| State | What shows |
|---|---|
| No changes | `diff` icon (20, `text_disabled`), "No changes yet", "Files this session edits appear here." During a turn also, in `small` `quiet`: "LOW is working. Edits appear as they are made." |
| The list is loading | Four skeleton index rows after 150 ms |
| A diff is on its way | The file header at once; after 150 ms three skeleton code rows (62 %, 80 %, 45 % of the code column), one shimmer sweep per `shimmer_ms` |
| A diff failed | A 28 pt row: `alert` 14 in `warning_quiet`, "Could not load the diff.", ghost "Try again", and a "Details" disclosure with the reason |
| The file changed since | A 24 pt row at the section's top, "Changed since you opened it. Showing the new diff.", gone after 4 s on a one-shot timer. Kept marks of changed hunks clear |
| Changes arrive while scrolled away | The "Jump to latest" pill's component at the panel's bottom: "1 file changed · Show". Nothing moves under the reader |
| A revert was refused (content changed) | The engine's notice as a toast, and the fresh diff |
| All kept | The track turns `success`; the scroll ends with `check` and "All 6 hunks kept." in `small` `text_muted` |
| Engine not connected | Keep, Revert and Send are disabled, with the reason in their tooltips |

**Widths** (`ReviewWidth::of(width)`, one shared function, so both apps switch at the same
points):

| Class | Width | Tab bar | Summary | Index row | File header | Hunk header | Lines |
|---|---|---|---|---|---|---|---|
| `Xs` | 300–339 | Icons only | Track 72, "2/6", menu | Name, counts | Name, counts, menu | Label, icons | 1 number column; trim and wrap; 34 columns |
| `S` | 340–419 (default 360) | Labels | Track 96, words, menu | + folder, kind | + folder, fraction | + range, counts | 42 columns |
| `M` | 420–559 | Labels | Track 144, + "Keep all" | + weight bar | + inline buttons from 480 | Words on hover | Trim below 480; 51 to 70 columns |
| `L` | 560–640 | Labels | as `M` | as `M` | Inline buttons | as `M` | 2 number columns; 66 to 77 columns |
| Review mode | The chat area | Its own header band | In the band | A rail, 240 | as `L` | as `L` | Split from an 880 pt diff pane |

The inspector is always unified: a split view at 640 would give 33 columns a side.

**Review mode** takes the chat area's width, in place, on both apps (the Mac's sheet is
gone).

```
+--------------------------------------------------------------------------------------------------+
| [< Chat]  Review   ==== == -- --  2 of 6 kept         [Unified|Split]   [Keep all]  [...]        | 44
+------------------------+-------------------------------------------------------------------------+
| (  lexer.rs    +21 -6  | v lexer.rs  src/                   +21 -6  1/3  [Keep file] [Revert…]   | 32
| v  token.rs     +4 -1  |    impl Lexer . next  58-68                 +5 -3  [Keep] [Revert]      | 24
| o  lexer_peek.rs  +24  | 58  pub fn next(&mut self) -> …     | 58  pub fn next(&mut self) -> …   |
| o  parser.rs    +1 -1  | 62 - self.skip_trivia();            | 62 + // scan() skips trivia once… |
|                        | 63 - let start = self.pos;          | 63 + // chunk is not skipped a …  |
|   rail 240 (200..320)  | 64 - self.read_token(start)         | 64 + let tok = self.scan()?;      |
|                        |                                     |      | Can skip_trivia stay out…  |
|                        |  (quiet fill: nothing on this side) | 65 + self.last = Some(tok.kind);  |
+------------------------+-------------------------------------------------------------------------+
| (mark) Writing · 0:12              [Send 2 comments to LOW]   2 drafts v                         | 28 + 44
+--------------------------------------------------------------------------------------------------+
```

- Review takes the chat area and the inspector's pane closes and gives its room back. On
  the Mac the transcript stays in the tree, hidden (opacity 0, no hit testing, hidden from
  assistive technology), so its scroll position survives. The chat status line stays, so a
  running turn is still visible. If a card starts waiting, the pill "Approval needed"
  shows above the status line and returns to the chat.
- **Entering and leaving.** The tab bar's review mode button (icon `expand`, not
  `inspector`) or E enters. "‹ Chat" (icon `collapse`), Esc or the header's inspector
  toggle leaves. A cross-fade with a 12 pt slide in `slow_ms`; at once in the reduced
  tier.
- **The file rail**, `review_rail` (240) wide, resizable from 200 to 320 with the same
  grip (4.4). It holds the index rows, grouped by top-level folder from 13 files
  (`review_rail_group_from`; 24 pt folder heads in `micro`). Hidden below a 720 pt area
  (`review_rail_from`) and with F.
- **Unified or split.** Split is automatic from a diff pane of 880 pt
  (`review_split_from`), with a "Unified | Split" control ("Diff layout") that remembers
  the choice (`auto`, `unified`, `split`). In split, each side wraps on its own and a
  pair is as tall as its taller side. A one-sided hunk (a new file, only additions, only
  removals) is one full-width column, never an empty half. In a mixed hunk a cell with no
  line gets `surface` at half strength. A comment sits in its own side's column, old on
  the left and new on the right; it never spans both.

**Preferences.** Wrapping, trimming and the split choice are `ReviewPrefs { wrap, trim,
split }` (`low_view::app::review`), changed by `ReviewAction::Prefs` and saved with the
window state (`app.toml`; the Mac's `WindowState`).

**Motion.** All of it ends, and the reduced tier does it at once. Keep: the check pops
(`pop_scale`) and the hunk folds by height in `base_ms`. Revert: the lines fold, then the
hunk leaves; a file with no hunk left folds and its index row fades. The cursor's rail
slides on `snappy`; track segments fill in `fast_ms`; the send bar rises in `base_ms`.
Nothing here is ambient.

**Accessibility.** Kept is always a check plus a word; markers are always "+" and "−";
state glyphs differ by shape. Every target is at least 24 x 24; `quiet` icons at rest are
4.9 : 1 on `surface`. High contrast: fills at 0.24, word marks at 0.45, no shadows. At
150 % text size the row height and the column counts scale, and below 420 an index row
puts the folder under the name. Names are in 8.3. VoiceOver reads a hunk as "Hunk 2 of
3, impl Lexer next, lines 58 to 68, 5 added, 3 removed", and a line as "line 62,
removed: self.skip_trivia();".

**Performance.**

- One scroll of files and hunks, windowed: only the rows near the view are built, so 78
  changed files cost what the visible ones cost. A file's diff is asked for
  (`Op::FileDiff`) as its section nears the view. Totals come from `hunks`, not from what
  is loaded.
- Mac: a hunk's rows are drawn by one `Canvas`, rows found by y arithmetic and
  `onContinuousHover`, not one view with a hover tracker per line; the comment button and
  the notes are a few overlay views. If the p95 frame build passes 4 ms on a 400-row hunk,
  one CoreText-backed `NSView` per hunk instead. egui: the painter in fixed rows
  (`HunkLines`).
- Wraps are cached by (line, columns, trim); syntax classes and word marks by line.
- Timers are one-shot only: the hover dwell, the stale notice and the toast.
- When a shown file changes again, its diff is asked for again and stays scrolled where it
  was if that line still exists.

Keys are in 7.1. Reverting and commenting are described in 6.9.

**Plan.** An outline of the session, interactive.

```
+------------------------------------------------------------+
| Step 4 of 5                                       3 done   |  40
| ====================------                                 |  4 high: done in ink, live in accent
+------------------------------------------------------------+
| v  Reproduce the failure                     0:41 · 6   >  |  32  a click opens what it did
| |    Explored 2 files, 1 search                            |
| v  Find the cause                            1:12 · 9   >  |
| @  Update the parser test's expectation      live · 0:18   |  the live step, its last 3 trace rows
| |    edit  tests/parser.rs                                 |
| o  Run the whole suite                           ::  [...] |  pending: drag handle and menu, quiet
|    + Add a step…                                           |
+------------------------------------------------------------+
| [Ask LOW to revise the plan…]                              |  44, pinned at the foot in both apps
+------------------------------------------------------------+
```

The head (40, padding 12), then the to-do list (5.24) with each step's time and action
count from the steps that ran while it was in progress, and its activity as rows; a click on a row scrolls the transcript there; hover offers Edit, Skip, Move up,
Move down, Remove; "+ Add a step…" adds one; "Ask LOW to revise the plan…" at the foot.
Edits send `Op::EditTodos`. In plan mode the tab also shows the plan card's two approve
buttons, and a neutral line under the list: "Plan mode: nothing is changed until you
approve a plan." Empty: the `plan` icon, "No plan yet", "When LOW makes a to-do list for a
task, it appears here."

**Context.** What fills the model's window, and what reading it costs. The total is in
`metric`; the bar is one stacked meter, 8 high, its category segments in the ink ramp
(3.3) with the two marks; each category is a row of a swatch, a label, a value and a
share. "epoch 0" is not shown; from the first compaction the head reads "Compacted 2
times". One soft button, "Compact…", and a `more` menu: Clear…, Reload memory files, Full
report. The drawing below is the content; the rule here wins where they differ.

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

**Model.** What the session runs on. What is not known reads "—", never 0 and never
"Stopped" (the tab falls back to the app's model overview before it says "—"). "This
session" is a 2 x 2 grid of stat tiles (5.10): turns, requests, input (with the cached
share as a 4 pt bar under its value) and output; below it one 6 pt time bar split into
reading, writing and tools, with a legend. Both actions ("Copy resume command", "Open in
Usage") are ghost buttons of the same shape.

- Card "Model": the name in `ui_strong`; a quiet chip with the provider; the effort. For a
  local model: a state chip ("Ready", "Loading", "Stopped", "Could not load"); a line in
  `small` `text_muted`, "port 51234 · 64K context · q8_0 KV cache"; the memory-fit bar
  (5.10); "Input 118 tok/s" and "Output 12.4 tok/s"; "1 other session is waiting for this
  model" when that is so; buttons "Open the model manager" and a ghost "Stop model". For a
  cloud model: where the key comes from ("Key in the keychain"), the window LOW uses, and
  the session's cost.
- Disclosure "Server log" (local models): the last 50 lines in `code_small` `text_muted`
  on a `surface` card at most 240 high, and a ghost button "Open the log file".
- Card "This session": rows of label and value: turns; requests; "Input tokens", with the
  part the cache served ("48.9K · 48K cached"); "Output tokens"; "Cache writes" and
  "Reasoning tokens", when above 0 (`low_view::format::token_facts`); time spent reading,
  writing and in tools; cost, in the words of 7.9 by who pays (`Status.billing`: "$0.042",
  "$0.042 · 3 requests have no price", "No price for this model", "Included in your
  ChatGPT plan", "Local"); price ("$4 in / $20 out per million tokens · as of 29 Nov
  2026", when `Status.price` is there); started; folder; session id (mono, with a small
  `copy` button). Ghost buttons "Copy resume command" and "Open in Usage" (this session's
  drill-down, 6.13).

#### 6.1.6 The Agents tab

A session's sub-agents (docs: the plan for parallel sub-agents, 4.3), last of the
inspector's tabs so no tab moves. It is there in a session that has had a sub-agent, from
the first one on, and when the user asks for it (Mod+Shift+G, "Show agents" in the palette,
`/agents`). Label "Agents", icon `agents`; while a sub-agent is live a 6 pt dot in `accent`
follows the label, 6 after it. A window that remembers Agents shows Review in a session
without the tab.

```
┌ ◉ Fix flaky parser test                 2 working · 1 waiting · 1 queued ┐  head 40
│ ▾ Turn 6                                                          0:42  │
│ ├─● Find where tokens are made                                    0:42  │  agent_row 44
│ │    grep Token:: src · 18.2K tok                                       │
│ ├─◆ Check the lexer tests                                         0:40  │  (selected)
│ │  ├ ✓ glob tests/**/*.rs                                     6 files   │  step rows 22
│ │  └ ◆ bash cargo test lexer                       waiting for approval  │
│ └─◷ Summarise the open issues                                           │
│ ▸ Turn 4                                             2 sub-agents · 0:54 │
├──────────────────────────────────────────────────────────────────────────┤
│ ◆ Check the lexer tests                                                  │  detail
│ [Needs approval · bash cargo test lexer]              [Review in chat]   │
│ TASK  Run the lexer tests under tests/lexer.rs and say which fail…       │
│ SO FAR  Status · Steps 2 of 25 · Input tokens 12.4K of 300K · Cost       │
├──────────────────────────────────────────────────────────────────────────┤
│ [Stop this sub-agent]        [Open transcript] [Show in chat] [Open log] │  foot 44
└──────────────────────────────────────────────────────────────────────────┘
```

| Part | Size | Content |
|---|---|---|
| Head | 40 high, side padding 12, bottom `border_subtle` line | the turning `spinner` in `accent` while a turn runs (else a ring in `text_muted`), the session's title in `ui_strong`, then at the right in `small` `text_muted`, tabular: "2 working · 1 waiting · 1 queued" while live, "5 sub-agents in 2 turns" after |
| Tree | its content's height, at most half the panel while a row is selected; scrolls | `low_view::agents::tree`: turn rows, sub-agent rows, step rows |
| Detail | the rest; scrolls; top `border_subtle` line; padding 12 | `low_view::agents::detail` for the selected row; nothing selected: the tree takes the panel |
| Foot | 44 high, side padding 12, top `border_subtle` line | "Stop this sub-agent" (soft, small, at the left, while live; no confirmation); "Open transcript", "Show in chat" and "Open log" (ghost, small, at the right, in that order; "Open transcript" opens the sub-agent sheet, 6.18; "Open log"'s menu has "Reveal in Finder" and "Copy path") |

**Rows.** Indent `layout.agents_indent` (20) a level. The trunk is a `stroke.hairline`
`border_subtle` line 16 from the tree's left edge, each sub-agent's elbow 8 long, its steps
on a second line 20 further in, drawn from each row's `rails` and `last`. Rows have radius
`r.sm` and the `hover` layer; the selected one the `selected` layer and a 2 pt `accent`
rail at its left edge; the focus ring 1 pt inside.

| Row | Height | Anatomy |
|---|---|---|
| Turn | `row` | Chevron 12 in `text_disabled`; "Turn 6" in `small_strong` `text_muted`; at the right in `micro`: live, the batch's time; ended, "3 sub-agents · 1:12". The newest turn with sub-agents is open, the others closed. |
| Sub-agent | `size.agent_row` (44 [28]) | Glyph 12 in a 16 column on the elbow; the task in `ui` (selected: `ui_medium` `text_strong`); its time at the right in `micro`, tabular; line 2 in `small` `quiet`, `NodeWords::doing` ("grep Token:: src · 18.2K tok"); a chevron once it has a step. Compact: one line, line 2 in the tooltip. |
| Step | the trace row's 22 [20] | As 5.20's trace rows: glyph column 16, the verb in `code_small` 600 `tool`, the argument in `code_small` `quiet`, details in `small` `text_muted` |
| Earlier | 22 [20] | "Show 9 earlier steps" in `small` `accent`, above the newest `limits.agent_steps_shown` (8) |

Glyphs are still pictures but for what runs: queued `clock` `text_muted`; running the
turning `spinner` in `accent` (a step too, and the head's mark while the turn's sub-agents
work, 5.9); waiting `diamond_filled` `warning`; done `check` `success_quiet`; failed `cross`
`error_quiet`; stopped or denied `dash` `text_muted`. What the user opened stays open for the
session; nothing else opens by itself. A click on a row selects it; a double-click on a
sub-agent row opens its transcript (6.18), as "Open transcript" does.

**Detail of a sub-agent**, in order: its glyph and task in `ui_strong`; when it waits, a
`warning_soft` strip, radius `r.sm`, padding 8, "Needs approval · bash cargo test lexer"
and a small soft button "Review in chat" (brings that request to the front of the card's
queue and scrolls to it); "Task" (head in `micro` `text_muted`), the prompt in `small` at
most `limits.agent_task_lines` (6) lines, then "Show all"; "Report" once it ended, plain
text, at most `limits.agent_report_lines` (12) lines; "So far" while live, "In all" after:
fact rows 22 high ("Status", "Stopped by", "Steps" "2 of 25", "Input tokens" "12.4K of
300K", "Output tokens", "Cost": "$0.006", "$0.006 +", "ChatGPT plan", "no price", "—");
a failure as "Failed: " and its first lines in `small` `text`, no red fill. **Detail of a
step**: its title in `code_small` 600, "Sub-agent" and "Step" ("10 of 12 · 0.1 s") as fact
rows, "Result" in a sentence.

**States.** No sub-agent yet: the `agents` icon at 20 in `text_disabled`, "No sub-agents
yet", "When LOW hands part of a task to sub-agents, they appear here." Not offered: "Sub-
agents are off for this model" / "A model on this computer answers one request at a time,
so LOW does not offer it sub-agents." with "Open Settings"; or "Sub-agents are turned off" /
"Turn them on in Settings › Advanced › Sub-agents." A finished sub-agent's steps not in
memory are read from its log off the UI thread (`session.agent`), a skeleton row after 150
ms; a log that is gone reads "Its steps are not shown: this sub-agent's log was removed.
Its report is in the chat." In a narrow window the tab opens in the drawer, and "Show in
chat" closes the drawer first.

**Keys** (one Tab stop for the tree): ↑ ↓ move; → opens or goes to the first child; ←
closes or goes to the parent; Home, End; Enter or Space opens and closes; with a sub-agent
selected `T` opens its transcript (6.18), `S` stops it, `C` shows it in the chat, `L` opens
its log. Tab reaches the detail and its buttons. **Motion**: a row's glyph changing state
cross-fades with the `pop_scale` pop in `fast_ms`; opening a row turns its chevron and
reveals its children by height and opacity (`base_ms`); the detail cross-fades in
`fast_ms`; the tab's dot fades in `fast_ms`; times change once a second only while the turn
runs. With nothing live nothing asks for a frame. The outline is `outline-agents.txt`, on
the fixture screen `Screen::Agents`.

### 6.2 Terminal view

LOW's terminal program is a complete interface of its own. The terminal view puts that
real interface, the same code, inside the chat area for people who prefer it. It is a way
of looking at one session, chosen per session.

```
+--------------+------------------------------------------------+----------------------+
| SIDEBAR      | [=] api-server > Fix flaky…  [Rich|TERMINAL] … | Review Plan Context  |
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

**What it replaces.** The chat area: transcript, queued messages, composer and its plan shelf,
chat status line and the "Jump to latest" pill. The terminal program draws its own
versions of all of these.

**What stays, unchanged and live.** The sidebar with its states; the header with the
title, the view switch, the Review chip and the inspector toggle; the inspector and all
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

**The material of the pages (D2).** The welcome shows the brand lockup from `[brand.mark]`
in `text_strong`, 40 pt wide, never the mark in `accent` beside the word "LOW" in type.
Each step's title is in `display` (28/34). The catalog's models that do not fit fold into
one row, "5 larger models need more memory than this computer has · Show", as the
catalog does. Below 560 pt (`suggested_wrap_below`) the Suggested row puts its Download
button on its own second line, so its description is never cut. The Model picker shows
its placeholder (5.5): "Sign in to list models" or "Choose a model".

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

**Groups and rows (D2).** Each card of a page has a group title in `heading` ("Start",
"Notifications", "The low command"). Rows are `settings_row` (40 [32]) high. A row's note
is one line in `small` `text_muted` ("The rich view is the accessible one."); anything
longer moves behind an `info` icon button that opens a popover. The provider cards below
take their state line from `KeyStatus.checked` ("tested today, 420 ms"; "never tested"
without it) and their "Models" menu writes `[providers.<id>] hide`.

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
| Check for updates | A button "Check now" (no picker: LOW never checks on its own). Help: "LOW asks its releases page only when you click." Disabled, with "LOW has no public address yet.", while the build has no releases address. After a check, the update area below it (same as About's). | `[app] check_updates` (only `"never"`) |

**Appearance.**

| Row | Control | Stored as |
|---|---|---|
| Theme | A grid of theme cards, 148 x 92, each a still preview drawn in that theme's own colours (a `background` field, a `surface` bar, two lines of `text`, an `accent` dot), its name below. The built-in four, then themes from the themes folder. Selected: a 2 pt `accent` outline. A ghost button "Open the themes folder". With `NO_COLOR` set: a neutral banner "NO_COLOR is set: the mono theme is used." | `ui.toml` `theme` |
| Follow the system's light or dark setting | Toggle, off. On: two pickers, "Light theme" and "Dark theme". | `[ui] follow_system`, `theme_light`, `theme_dark` |
| Density | Segmented: Comfortable, Compact. | `[app] density` |
| Text size | Segmented with six steps: 85 %, 92 %, 100 %, 110 %, 125 %, 150 %. | `[app] text_scale` |
| Wide transcript | Toggle, off: the column is 960 instead of 760. | `[app] wide_transcript` |
| Show reasoning | Toggle. | `ui.toml` `show_thinking` |
| Tool steps | Picker: Steps, Each on its own row, Open (5.20). | `[app] tool_steps` |
| Wrap code | Toggle, off. | `[app] wrap_code` |
| Reduce motion | macOS: follows the system, shown as a fact. Elsewhere: toggle. | `[app] reduce_motion` |
| Motion | Picker: Automatic, Full, Balanced, Reduced (3.8). Help: the tier in effect and why ("Balanced: a local model is loaded on this computer"). | `[app] motion` |
| Launch animation | Picker: Every launch, Once, Never (6.14). | `[app] intro` |
| Low-memory mode | Picker: Automatic, On, Off. Help: what it turns off (10.3), and the current state: "On: this computer has 8 GB of memory." | `[app] low_memory` |

**Providers.** One card per provider, then a row of tiles to add one:

```
 +----------------------------------------------------------------------------+
 | [A]  Anthropic                 (dot) Connected · tested today, 420 ms       |
 |      Key in the keychain · 14 models · caching 5 min / 1 h                  |
 |      [Test]  [Replace key]  [Models v]  [Usage this month >]      [Remove…] |
 +----------------------------------------------------------------------------+
 | [C]  ChatGPT plan              (dot) Signed in as ada@example.com           |
 |      6 models · usage included in your plan                                 |
 |      [Manage usage]  [Models v]                                  [Sign out] |
 +----------------------------------------------------------------------------+
 | Add a provider                                                              |
 | [ChatGPT plan] [Anthropic key] [OpenAI key] [OpenRouter] [A server I run]   |
 +----------------------------------------------------------------------------+
```

- A card: a monogram tile (ink, one letter; no third-party logos), the name in
  `ui_medium`, a state line with a dot and the status below, a line of facts in `small`
  `text_muted`, and actions as small buttons. "Models" opens the provider's models, each
  with a toggle (shown in the picker or not) and its price line. "Usage this month" opens
  Usage filtered to it. Tests run only on a click; nothing polls.
- "Add a provider" is a row of tiles; each opens its setup in place.
- The status line of each state, with its actions:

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
- "Sandbox" (`[sandbox]`; a change applies to sessions opened afterwards):

  | Row | Control | Stored as |
  |---|---|---|
  | Run commands in the OS sandbox | Toggle. Help: "Commands can write only to the project, LOW's session and temporary folders and the folders below." | `sandbox.enabled` |
  | Network for sandboxed commands | Picker: Off, On, Allowlist. Help: "Off: none. On: any address. Allowlist: only the domains chosen below, through LOW's proxy; a program that does not use the proxy cannot connect." Allowlist cannot be chosen where the sandbox cannot hold commands to the proxy, and says why: "The allowlist needs bubblewrap." (Landlock), "The allowlist is not available on Windows yet: this sandbox cannot hold commands to the proxy." | `sandbox.network` (`false`, `true`, `"allowlist"`) |
  | Sites commands may reach | A switch per set, each with its domains: Rust, npm, Python, Go, Maven, RubyGems, NuGet, GitHub ("GitHub can also receive data"); all off. | `sandbox.allow_sets` |
  | Other domains | Rows of domains with a remove button, and "Add a domain…". | `sandbox.allow_domains` |
  | Sandbox status | A fact: the state, then lines for the allowlist ("network allowlist (2 sets, 3 domains)"), the readers ("Attached-file readers: appcontainer + job"), and on Windows "LOW has no OS sandbox on Windows yet. For full isolation, run LOW inside WSL 2."; "Check again" and "Details" (the probes). | n/a |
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
| Commands: A command's time limit | Number, s, 1 to 3600, default 120. Help: "How long a command may run when the model sets no limit. Anything longer belongs in the background." (`shell.timeout_secs`) |
| Commands: The longest a command may ask for | Number, s, 1 to 3600, default 600. Help: "The most a command may ask for, up to an hour." (`shell.max_timeout_secs`) |
| Commands: Background commands at once | Number, default 8. Help: "The most that run at once in a session; another is refused until one stops." (`shell.background_max`) Under the three: "A change applies at once, also in an open session." |
| Commands: Shell on Windows | Windows only. Picker: Automatic, Git Bash, PowerShell 7, Windows PowerShell 5.1, cmd. Help: "Automatic takes Git Bash, then PowerShell 7, then Windows PowerShell 5.1; cmd only when chosen. It applies to new conversations, and to an open one from its next context." (`shell.windows`) |
| Commands: Where the shell is | Windows only. Text, placeholder "Found by LOW". Help: "Only when LOW cannot find the chosen shell: its program, such as C:\Program Files\Git\bin\bash.exe." (`shell.path`) |
| Rewind: Rewind covers commands | Toggle, on. Help: "Rewind and Review also undo what commands change in the project. Your own ! commands, background commands and changes outside the project are never tracked." Under it, the bounds in effect: "Not tracked in a project with more than 20,000 files that are not ignored, or for a command whose scan takes over 1.5 s. A file over 2 MB is noted as changed but not kept. Set in config.toml's [rewind]." (`rewind.commands`) |
| Diagnostics | "Copy diagnostics": what `low doctor` prints. |
| Setup | "Run setup again": opens onboarding. |

**About.** The mark and LOW, the version, "MIT or Apache-2.0"; "Check for updates" and
the update area (below); links that open in the browser (Documentation, Source, Report a
problem); "No telemetry. Requests go only to the providers you set up, and to Hugging Face
when you download a model."; a disclosure with the licences of bundled components.

**The update area** (`low_view::settings::updates_view`; About, and General's "Check for
updates" row). One line, a quieter second line, at most one primary button, and
"What's new" (a link to the release page) last. Nothing is automatic: each step starts
from a click, except the restart below.

| Phase | Line | Second line | Controls |
|---|---|---|---|
| Newer release found | "LOW {X} is available." | "LOW restarts when the update is ready." | Update · What's new |
| Someone else updates it (Homebrew, cargo, source, a system package) | "LOW {X} is available." | the reason, then the command in `mono` | Copy · What's new |
| Downloading | "Downloading LOW {X}…" | "{a} of {b}", a progress bar (indeterminate until the size is known) | Cancel |
| Checking | "Checking the download…" | | |
| Preparing | "Getting LOW {X} ready…" | | |
| Ready | "LOW {X} is ready. Restart LOW to finish." | "It is also installed when you quit." | Restart now · What's new |
| Restarting | "Restarting LOW…" | | |
| Downloaded, a command to run (`.deb`) | "LOW {X} is downloaded. To install it, run:" | the command in `mono` | Copy · What's new |
| Failed | "Could not update: {reason}" | "Nothing was changed." when true | Try again · What's new |
| Up to date | "LOW {X} is the latest version." | | |
| Check failed | "Could not check: {reason}" | | |

When the update is ready and no session is working and no composer holds unsent text, the
app restarts by itself; otherwise it waits for Restart now or a quit. After the restart, a
toast: "Updated to LOW {X}.", or, when the old version was put back, "LOW could not finish
updating to {X}: {reason}". The terminal, after a plain quit put the update in place,
prints "LOW {X} is installed."

### 6.5 Model manager

**Sizes (F4).** Library cards are at least `model_card_min` (280) wide, three across at
880. A card opens the detail panel, `model_detail_w` (420) wide, from the right. Its
context control asks the host for a fit plan (`models.plan { model, ctx, kv }` →
`MemoryPlan`) `plan_debounce_ms` (150) after the last move and redraws the fit bar and the
verdict from the answer. The composer's model picker is `picker_w` (320) wide; a row's
hint is `ModelRow.hint`. A provider's hidden models (`[providers.<id>] hide`) are left out
of the picker, not of this page.

The `models` route (4.2). The sidebar stays; the page takes the rest. Three views:
**Library** (what is installed and what runs, together), **Discover** (the catalog) and
**Activity** (downloads, loads and benchmarks in time order).

```
+----------+------------------------------------------------------------------------+
| SIDEBAR  | Models                                  [Library 3|Discover|Activity 1] |
|          +------------------------------------------------------------------------+
|          | This Mac · Apple M5 · 16 GB        [####### 7.9 of 10.6 GB ######....]  |
|          | llama.cpp b6123 (check)                                    [Check again]|
|          | +---------------------------+ +---------------------------+ +---------+ |
|          | | bonsai-2.5-27b   (@) Live | | granite-4.2-8b    Stopped | |    +    | |
|          | | 7.7 GB · Q2_0 · 64K       | | 6.0 GB · Q4_K_M · Fits    | | Add a   | |
|          | | [###### 7.9 GB ####..]    | | [...... would use 3.1 GB] | | model   | |
|          | | reads 118 · writes 12.4   | | last used 2d              | |         | |
|          | | 2 sessions · 1 waiting    | |                           | |         | |
|          | | [Stop]        [Details >] | | [Run >] [Default] [...]   | |         | |
|          | +---------------------------+ +---------------------------+ +---------+ |
|          | Cloud                                                                   |
|          |  Anthropic · key in keychain · 14 models   default: claude-opus-5-5 [v] |
|          |  ChatGPT plan · ada@example.com · 6 models                              |
+----------+------------------------------------------------------------------------+
```

- **Page head**, `header` high: the sidebar toggle, "Models" in `subheading`, and at the
  right a segmented control with the three views and their counts.
- **Body**: padding 24, one column of at most 880, 16 between blocks.
- **Machine line**, on every view: "This Mac · Apple M5 · 16 GB", one live memory rail with
  a segment per running model, the llama.cpp version, and a small ghost "Check again".
  While probing: the spinner glyph and "Looking at this computer". llama.cpp missing: a
  warning banner with "How to install", "Locate…", "Check again".
- **Library.** Local models as cards, at least 280 wide, three across at 880, and an "Add a
  model" card. A card opens a detail panel 420 wide, sliding in from the right
  (`slow_ms`): the large memory-fit bar (5.10); a context-size control that redraws the fit
  bar and the verdict as it moves (the host computes the plan; 150 ms debounce); the KV
  cache type; read and write speeds over the last 20 turns as two sparklines; the sessions
  using it; the server log; Benchmark; Remove. Below the cards, the cloud providers, one
  line each, with their default model.
- **Discover.** The catalog. Rows lead with the verdict ("Fits · 64K context · about 14
  tok/s"). Filter chips: Fits this Mac, Small, Coding, Vision. The search field also takes
  a Hugging Face address. The Download button becomes its own progress ring, then "Run".
- **Activity.** Downloads, loads and benchmarks in time order. A download row: the name; a
  thin bar with the transfer rate drawn as an area behind it (60 samples); "2.1 of 3.4 GB ·
  14 MB/s · about 4 min left"; Pause and Cancel (`JobEvent::Progress.rate`).

**The load sequence**, one component for the status line, the model card, the sidebar foot
and the new-session state:

```
 Loading bonsai-2.5-27b · about 9 s left                                  [Cancel]
 [ Start ####|# Read ####|## Load ###......|.. Warm .... ]
 Memory  [##### weights ####...........|.. KV ..|c|              ]  5.1 of 7.9 GB
```

- Four stages: Start (the process), Read (the header; the projection is known), Load (the
  weights), Warm (the prompt pre-warm). Then Ready. `LocalState::Loading` carries `stage`,
  `progress` and `eta_ms`.
- Progress in Load comes from llama-server's log when it prints progress. Otherwise from
  this model's recorded load time: a bar eased towards 90 %, labelled with the time left.
  Time is the unit; there is no false percentage.
- The memory-fit bar fills as the stages pass: weights, then KV cache, then compute
  buffers. Values move on `smooth` and change at most 4 times a second.

**Sidebar foot.** One transfers row with a ring and a count ("2 downloads · 62 %") opens a
popover tray, so watching a download needs no route change.

**Model picker** (composer, 5.17). A popover with a filter field. Each row: the place icon,
the name, a state or fit chip, and a hint ("$4 / $20", "Plan", "Local · 118 tok/s"). Recent
models first.

The parts below keep their content inside the three views: a model card's states and
buttons are the Library's; the catalog's rows are Discover's; download rows are
Activity's; a running model's sessions and log are in its detail panel.

**Model cards** (Library). Downloads in progress first, as download rows in a card. Then one card per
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
- Running: the facts in `small` `text_muted`, a line each, in `low_view`'s words: "reads
  118 tok/s · writes 12.4 tok/s", "2 sessions · 1 waiting".

"Stop" on a model that sessions are using asks first, in a popover: "2 sessions use this
model. A running turn is interrupted." "Remove…" opens a dialog: "Remove granite-4.2-3b?
The 1.9 GB file is deleted from this computer." with a solid danger button. "Benchmark"
measures reading and writing speed; the button shows the spinner glyph meanwhile, and the
facts update.

At the end: secondary buttons "Add from Hugging Face…" and "Add a .gguf file…", and "Files
are kept in ~/.local/share/low/models." in `small` `text_muted`. Empty: the `chip` icon,
"No local models yet", "Pick one from the catalog. LOW chooses the file that fits this
computer.", a primary "Browse the catalog" and a secondary "Add a .gguf file…".

**Catalog rows** (Discover). A card listing the suggested models, smallest first. Each row is 48 high:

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

**Download rows** (Activity). A card of rows; 74 high with a bar, 60 without. Left: the file name in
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

**Running models** (Library, the detail panel). For each running model: its card; then "Sessions using this
model", a card of rows 40 high with the session's status glyph, its title, its project in
`text_muted`, and at the right, in `small` `text_muted`, "Has the model · waiting for
approval" or "Waiting · will re-read 18K tokens, about 2.5 min" (a row opens its session);
then "Server log", a card with the last 50 lines in `code_small` `text_muted`, at most 240
high, and a ghost "Open the log file". Empty: "No model is running", "A local model starts
when a session needs it.", and a secondary "Show installed models".

Keys: Mod+Shift+M opens the route; Left and Right on the view switch; Esc returns to the
workspace.

### 6.6 Command palette

**D2 fixes.** A session row leads with its status glyph (5.9), not a shared chat icon;
its meta (project, state) is right-aligned. The field shows a placeholder in `text_muted`
in both apps ("Search sessions, actions and settings"). The list's height is a whole
number of rows, so the last row is never half under the footer.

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
(a session that needs the user, if any, first; then New session, the view switch, Review,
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
3. **In total**, in the inspector's Review tab: each file compared with its content before
   the session first changed it. The header chip, "Review 4", gives the count and opens
   it; E, or the tab bar's `expand` button, opens review mode at the chat area's width.

**Reviewing.** The summary bar's button (N) puts the cursor on the next hunk not kept.
Read each hunk and keep it (A) or revert it (X); a kept hunk folds to its header. The mark
is cleared if the hunk's text changes. "Keep file" (⇧A) and "Keep all" keep everything at
once. The review track and the words count from each file's `hunks`, so the total does
not change as sections scroll into view.

**Commenting.** The gutter's button, C on the selected lines, or a long hunk's "Comment"
opens a comment on those lines. Esc keeps what was typed as a draft; only "Cancel"
discards. Drafts are notes under their lines and are counted in the send bar and the
index; "Send n comments to LOW" sends them as one message (5.23), queued during a turn.

**Reverting one hunk.** The hunk header's Revert (always drawn, quiet at rest), a long
hunk's foot, or X: `Op::RevertHunks { path, rev, hunks }`. The engine applies the inverse of those hunks, records it as a change (so a
rewind undoes it), and tells the model ("The user reverted lines 40–47 of src/lexer.rs").
If the file changed since the diff was made, it answers with a fresh diff and a notice, and
reverts nothing. During a turn it waits for the turn's end; the hunk shows "revert
queued".

**Reverting one file.** "Revert this file…" in the file's menu (`more` on its header, or
its index row's context menu), or the inline "Revert…" from 480 pt, opens a popover:
"Revert src/lexer.rs? It goes back to its content before this session. LOW tells the
model." with "Cancel" and "Revert". For a file the session created: "Delete
tests/lexer_peek.rs? This session created it." and "Delete file" (danger). It sends
`Op::RevertFile`. During a turn the popover adds "It is reverted when the current turn
ends.", and the row shows "revert queued" until then. Afterwards the row is gone and a
toast confirms.

A file the session deleted offers "Restore this file…" in the same place: "Restore
src/old.rs? It goes back to its content before this session." with "Restore".

**Reverting everything.** "Revert all…", in the Review options menu at every width, opens
a dialog listing the files and what happens to each ("restored", "deleted"), with "Cancel" (default) and a solid danger "Revert 2
files". It sends one `Op::RevertFile` per file.

**What commands changed** (plan-windows-shell 2.4). With `[rewind] commands` on, a file a
`bash` command changed is a row like an edited one: its diff, Keep, Revert and comments
work the same. Its index row and file header add a quiet tag in `small` `text_muted`
(`review::command_tag`): "by a command", "by 3 commands" when only commands changed it, "2
edits · 1 command" when edits did too; spoken with commas. A file a command changed while
it was too large to keep (`unkept`) shows, in place of its lines, "Changed by a command; too
large to keep (14 MB), so it cannot be reverted." and offers no Revert.

There is no staging and no commit; they are listed in 13.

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
- Under the files, the preview's notes (`RewindPreview.notes`), each a line in `small`
  `text_muted`: "Also undoes what 2 commands changed (5 files).", "Stops 1 background
  command started after this message.", "Cannot be put back: data.bin (too large to keep,
  14 MB).", "Not undone: build output and other ignored files.", "A command in this range
  made a commit or changed the branch. Rewind puts the files back but does not change git
  history." With "Conversation only" only the background commands' line stays
  (`review::rewind_notes`).
- The main button is a solid danger "Rewind" when files change, a primary "Rewind" when
  they do not. "Cancel" is the default.
- During a turn the main button is disabled, with "Stop the turn first" and a ghost "Stop
  turn" beside it.

**Afterwards.** The transcript ends before that message; a divider "rewound" follows; the
message's text is put in the composer, unless a draft is there (then a toast offers
"Insert the old message"); a toast reads "Rewound · 2 files restored"; the Review tab
shows the new list. The engine's notice says what it kept: "restored 5 files. What they
held is kept with this session." A file it could not put back stays in the list, named
with its reason ("could not restore app.db: in use by another program"), so the same
rewind can be run again.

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
| Inspector, Review | No changes | `diff` | No changes yet | Files this session edits appear here. | n/a |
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

- Nothing above the composer: it is ready to type. A session without a project (started
  from "No project") works in a scratch folder under `<data>/scratch/`
  (`projects.scratch`), listed under "No project" in the sidebar.

**A new session is a draft** until something is said in it: New session opens this view
and writes nothing. The first message (or a `!command`, a send with files, or a slash
command that runs a turn) writes the session, gives it its title and keeps its row.
Choosing a model or a mode keeps it a draft. Its row, "New session", lives only while it
is open: leaving it (another session, New session in another project, closing it,
quitting) discards it without a word, and New session on a draft of the same project only
shows it again. Sessions saved by earlier versions with nothing said in them are not
listed.

After onboarding was skipped: a neutral app banner, "No model is set up.", with "Set up a
model".

### 6.13 Usage

The tokens and cost of every model request, kept on this computer (docs/usage.md). The
host answers from its usage history (bridge-protocol.md 7.7); the page never asks a
provider.

**Route.** `usage`, a peer of `models`: the sidebar stays and the page takes the rest.

**D2 rules**, which win over the drawing and the text below where they differ:
- The tiles are the one metric selector: the chosen tile has a 2 pt `accent` underline;
  the segmented "Cost | Tokens | Cache | Requests" control goes. The chart's title names
  the metric ("Cost by day").
- No sparkline for a series with fewer than three distinct values. A tile's note is two
  lines from the model (5.10).
- Bars are `clamp(slot × 0.6, 6, 40)` wide with 2 pt top corners. Three gridlines (0,
  half, max) in `border_subtle`, labelled in `micro` `text_disabled`. A date under every
  bar up to 14 bars ("Mon 23"), every nth beyond.
- A single series is `ink`, the hovered bar `accent`. The legend lists only series above
  zero in the metric; a footnote says what is left out ("3 models have no cost here:
  plan, local, no price").
- Cache health: cached is `accent`, uncached `ink`, avoidable misses `warning`.
- The billing lines are one strip titled "Not in the total", with "Add a price…".
- The drill-down: a 120 pt stacked bar inside each table row (5.10); columns with no value
  in any row are hidden; Model at least 120 wide without the vendor prefix, Kind at least
  84; "Open session" and "Copy resume command" have the same shape. The table has "Per
  turn" (`UsageTotals.turns`); a cache write the route does not report reads "—"
  (`Usage.cache_write_reported`).
- On the Mac the title, the range and "Export…" are in the window toolbar; the in-page
  head goes.

- Reached by the navigation row "Usage" (`usage` icon) in the sidebar foot, between
  "Local models" and "Settings"; by Mod+Shift+U (`app.usage`); by the palette; by "Open in
  Usage" in the inspector (this session's drill-down); and by `/usage` in the composer
  (`session.send` answers `{"action":"usage","arg":"week"}`; `session` opens this
  session's drill-down).
- Left by clicking a session, or Esc.
- macOS: the same page in the main window, and View › Usage.

```
+----------+----------------------------------------------------------------------------+
| SIDEBAR  | Usage                       [Today|7 days|30 days|Year|All]      [Export…] |
|          +----------------------------------------------------------------------------+
|          | +-Spend-------+ +-Tokens------+ +-Cache--------+ +-Speed------+ +-Work-----+ |
|          | | $7.41       | | 4.2M        | | 93 % cached  | | 41 tok/s   | | 412 requ…| |
|          | | ▁▂▅▃▁▆▄     | | ▁▂▅▃▁▆▄     | | saved $18.20 | | 1.2 s to f…| | 1 h 25 m…| |
|          | +-------------+ +-------------+ +--------------+ +------------+ +----------+ |
|          | [Cost|Tokens|Cache|Requests]        stack by [None|Model|Project|Kind]     |
|          |        ▆                    ▇                                    $1.92     |
|          |   ▃    █    ▂         ▅     █    ▄        hover: crosshair and tooltip     |
|          |  23 Nov                          29 Nov   drag: select a range, Esc undoes |
|          | +-Where it went------------------+ +-When you work-----------------------+ |
|          | | claude-opus-5-5  ████████ $7.41| | a year of days as a grid of cells,  | |
|          | | gpt-6.2-sol      ███  Plan ~$.5| | four strengths; a click picks a day | |
|          | | bonsai-2.5-27b   ██     Local  | |                                     | |
|          | +--------------------------------+ +-------------------------------------+ |
|          | +-Cache health-----------------------------------------------------------+ |
|          | | 93 % of input cached · 6 avoidable misses · $1.14 re-read              | |
|          | | Expired  4 requests · 192K tok re-read · $0.864        [What is this?] | |
|          | +------------------------------------------------------------------------+ |
|          | Table: Name, Requests, Input, Cached, Output, Time, Cost (Per turn later)  |
+----------+----------------------------------------------------------------------------+
```

- **Page head**: the sidebar toggle, "Usage" in `subheading`, a segmented control for the
  range (Today, 7 days, 30 days, Year, All; radio group "Range"), and "Export…".
- **Tiles**: five (Spend, Tokens, Cache, Speed, Work), each a button with a value in
  `title`, a note in `small` `text_muted`, and a sparkline of the range's series (at most
  92 points); tabular. A click sets the chart's metric, and the metric's tile shows pressed.
  Speed has no metric: its click opens a popover, "Speed by who pays", a line each
  ("Metered · 39 tok/s · 1.4 s to first token"), and the chart stays as it is. The hover
  lists the range's exact figures. Every word of the tiles is
  `low_view::usage::tiles`' (`tests/fixtures/ui/usage-format.json`, `tiles`): "$2.45",
  "6.1M" with "5.9M input · 185K output", "62 % cached" with "saved $13.95" (else "3.7M
  cached", else "nothing cached"), "27 tok/s" with "1.4 s to first token" ("Not
  measured" without a speed), "412 requests" with "1 h 27 min · 3 retried".
  - Spend is what is billed: metered requests at their price. Its note, when a ChatGPT
    plan was used: "ChatGPT plan: about $0.548 at API prices", never added to the cost.
    Under the tiles, one line per class that has usage: Local, the plan (ending with the
    link "See your limits", `CHATGPT_USAGE_URL`), and no price, with "Add a price…" (a
    popover with the `[[prices]]` snippet for the first model none of whose requests has a
    price, else the first with an unpriced request, with "Copy" and "Open config.toml").
  - Cache: the share of input cached and what it saved.
- **Chart**: a metric (Cost, Tokens, Cache, Requests) and a stacking (None, Model, Project,
  Kind: the top five and "Other", from `[chart] series` and `other`, with a legend that
  also filters). Bars per day up to 92 days, per ISO week up to two years, then per month.
  - Hover shows a crosshair and a tooltip with every series. A drag selects a range; Esc
    undoes it. Clicking a bar narrows the range to it. One focus stop: Left and Right move,
    Enter narrows.
  - Bars grow from the baseline on first show and on a change of range (3.8 #18).
  - No grid. One max label at top right, and the first and last dates below.
  - Its accessible name is a sentence: "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed
    25 Nov". The table carries the numbers.
- **Where it went**: horizontal bars for the grouping, largest first. A click filters.
- **When you work**: a calendar of days, 53 x 7, four strengths, for Year and All. A click
  picks a day.
- **Cache health**: "62 % of input cached · 6 avoidable misses · $1.08 re-read" (a
  miss's cost is what it re-read); a bar of the range's input (cached, uncached input,
  cache writes) with the exact figures; "3.7M of the 3.9M tokens expected from the cache
  were cached (95 %)"; "Saved $13.95 against uncached prices"; then a row a reason
  (`expired`, `effort`, `model`, `tools`, `system`, `epoch`, `rewind`, `unknown`):
  "Expired · 4 requests · 192K tok re-read · $0.864", an unknown cause with the warning
  glyph and "nothing LOW did explains it". "What is this?" says `docs/caching.md` in
  short. `low usage` prints the same first line.
- **Data**, all additive: `UsageQuery.series_by` and `.unit`; `UsageSummary.series_groups`
  and `.cache_misses`; `UsageTotals.cache_expect`, `.saved_usd`, `.ttft_ms`, `.out_tps`.
- **Filters**: four pickers (5.5); the toggle "Current prices" (the Cost column shows the
  figure at today's prices with the recorded one beside it in `text_muted`); `refresh`;
  "Export…" (a save dialog, then `usage.export`, CSV or JSON).
- **Table**: a segmented control for the grouping (radio group "Group by").
  - Columns (`low_view::usage::TABLE_COLUMNS`): Name, Requests, Input, Cached (the share
    of the input that was cached, "94 %"), Output, Time ("58 min", "1 h 27 min"), Cost.
    They are tabular and right-aligned; a header click sorts; a header's tooltip says what
    it counts. A row's hover lists its exact figures; its accessible value is every
    figure, "Requests 289, Input 3,281,000, Cached 94 %, Output 52,000, Time 58 min,
    Cost $2.45".
  - The Cost cell uses the words of 7.9: "$7.41", "no price", "Local", and for the plan
    "Plan · ~$0.548" (or "ChatGPT plan" without an API price).
  - A quiet chip "Approximate" marks rows that hold `approx` records. Tooltip: "From
    sessions saved before LOW kept each request. Totals per turn; the day is the
    session's."
  - "not reported" replaces tokens where every record is `partial`.
  - Windowed; 200 rows, then "Show more". A Per turn column is for later: counting
    distinct turns through the daily rollups is not cheap.
  - A Model, Project or Provider row sets that filter. A Day row sets the range. A Session
    row opens the drill-down.
- **Session drill-down**, in place:
  - A back row "‹ Usage"; the title, project, models and the session's totals; "Open
    session" (disabled with a tooltip when its log is gone); "Copy resume command".
  - A waterfall: one bar per request on the turn's time axis, split into cached tokens,
    uncached input tokens, cache writes and output tokens. A healthy session shows the
    cached part growing and the uncached part staying small; a miss stands out. Its
    title is "Requests", or "The latest 78 of 140 requests".
  - One row per request, named by its kind and model ("Turn 4 · claude-opus-5-5"), in the
    columns of `low_view::usage::REQUEST_COLUMNS`: Time, Kind (Turn 6, Sub-agent,
    Compaction, Pre-warm, Benchmark), Model (the served model), Input, Cached ("48,000 ·
    95 %"), Output, Reasoning, Took, First token, Speed, Retries, Cost. Its accessible
    value is every figure.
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

**Narrow windows.** Columns go in this order: Time, Requests, then Input and Output merge
into "Tokens" ("3,281,000 / 52,000"). The drill-down drops Retries, Reasoning, Speed,
First token, then Took.

**Cheap by rule (section 10):**

- The page asks once when it opens, and again on a change of range, filter or grouping, on
  `refresh`, when the import job ends, and when a session's status leaves "running" while
  the page is the route (at most once every 5 seconds).
- No timers, no animation, no polling.
- The chart is at most 400 flat rectangles with whole-point heights. Its geometry is cached
  by data version, width, metric and theme. The tooltip repaints only when the hovered bar
  changes. egui: `painter.rect_filled`; SwiftUI: one `Canvas`, no Swift Charts, no implicit
  animation.

The data, the words and the outline are fixed by `tests/fixtures/ui/usage-summary.json`,
`usage-format.json` and `outline-usage.txt`; the mockup is `mockups/usage.html`.

### 6.14 Launch

The launch is the one moving brand element, and the one transition longer than `page_ms`.
The same pure function animates both apps and the terminal (`low_view::motion::intro`):
the mark's lit dots leave the four corners and spiral clockwise into place, inner dots
first (the algorithm and its constants are in `motion.rs`; `tests/fixtures/ui/
intro-vectors.json` pins positions for 8 dots at 6 moments, which every port must match
within 0.001).

**The apps** (the 2x map, at the display's rate):

| Phase | Time | What |
|---|---|---|
| Assemble | 0–1.10 s | 910 dots as circles, from the window's corners to the middle of the chat area: the room between the sidebar and the inspector at the widths they open to (not the window's middle, which lies under the sidebar's half). Pitch `min(w / 90, h / 40)` of the chat area, so the mark is at most 520 pt wide. Each dot grows from 0.4 to 1.0 of its radius and fades in; colour `text_disabled` to `text_strong` |
| Lock | 1.10–1.35 s | Radii grow until the gaps close, and the matrix cross-fades to the solid vector mark over 200 ms; the hole gives one ring pulse in `accent` |
| Dock | 1.35–1.85 s | Mark and wordmark move and scale on `gentle` to the sidebar's brand row; the interface fades in beneath over 300 ms |
| Hand-off | 1.85–2.00 s | Landed exactly on the brand row's lockup, the overlay holds while the row draws its own beneath (30 ms, a frame or two), then the overlay's copy fades out over 120 ms; nothing jumps or flashes |

- The intro's first frame is the app's first frame; the host connection and the session
  index load behind it. It never delays readiness by more than its length. A click or a
  key jumps to the docked state within 120 ms.
- `[app] intro`: `"always"` (default: every cold launch, never on reopening a window),
  `"once"`, `"never"`. Reduced tier: a 200 ms fade of the still mark, in the middle of the
  chat area too. Low-memory mode: nothing.
- The dock lands on the brand row's laid-out frame, not on a guess of it. The path is the
  shared `gentle` spring (`low_view::motion`), which has not quite settled after 500 ms
  (about 0.6 % short): that rest is spread evenly along the way, so the lockup ends exactly
  on the row's lockup, at its size, with no last-frame jump.
- macOS: `LowUI/Shell/LaunchOverlay.swift`. The sidebar's `BrandRow` reports its lockup's
  frame (`LaunchStage.dockFrame`) in the content view's coordinates; the overlay has AppKit
  convert it into its own (so the toolbar, the safe areas and the sidebar's width are
  whatever they are), and the dock is spring keyframes pinned to land on it within half a
  point. A closed sidebar clears the frame (`onDisappear`), so it is never a stale target;
  without a frame the lockup fades where it is. The layers run on the render server.
- egui: `crates/low-app/src/ui/intro.rs`, painted as an overlay through the scheduler
  (`Cause::Intro`), landing on the brand row's rect of the frame before, with the same
  hand-off: the row's own mark is hidden until the hand-off's first frame, then drawn
  beneath while the copy fades. The self-test's `launch_ms` (10.5) includes the 150 ms
  hand-off.
- A session that is working at launch may light its working indicator during the hand-off;
  it fades in with the interface beneath, and nothing else waits for the launch.
- `--self-test` skips the intro except in its `launch` case (10.5).

**The terminal** (`crates/low-tui/src/intro.rs`, the 1x map, 30 frames a second, 60 frames;
the alternate screen already entered):

| Phase | Time | What |
|---|---|---|
| Assemble | 0–1.20 s | 219 dots leave the four corners and spiral in, each `·` below half way, `•` below 0.9, `●` after, with two trailing `·`; `text_disabled` to `text_muted` to `text` (with 16 colours: dim, normal, bold) |
| Lock | 1.20–1.45 s | The mark steps from `text_muted` to `text_strong`; the hole's ring lights in `accent` |
| Dock | 1.45–1.90 s | The mark travels to the header's place while shrinking, drawn on a Braille canvas (2 x 4 sub-dots a cell); "low" types in beside it |
| Reveal | 1.90–2.00 s | The interface appears dim, then normal; the header's mark, which the dock landed on its exact cells and colours, is never dimmed, so it stays steady; the main loop takes over and no timer is left |

- Any key ends it at once on its last frame: Esc, Enter and Space are consumed; any other
  key and a paste go on to the composer, so typing is never lost. A resize ends it.
- `[ui] intro`: `"once"` (default: once per LOW minor version), `"always"`, `"never"`;
  `LOW_INTRO=0` turns it off. Not played with `-p`, when stdout is not a terminal, with
  `TERM=dumb`, on `--resume` or `--continue` unless `"always"`, with reduce-motion, or in
  the apps' terminal view. With `NO_COLOR`: one colour, dim, normal and bold. Smaller than
  64 x 20: the header mark types in over 6 frames; smaller than 40 x 12: nothing. Over SSH:
  15 frames a second, the same length.
- At most 657 cell writes a frame, then the buffer's diff: under 0.3 ms a frame.

### 6.15 Allow everything

A fifth permission mode, `allow-all` (aliases `bypass`, `yolo`), at the top of the ladder:
Plan · Ask · Accept edits · Auto · Allow everything. It allows without asking every edit
inside the write roots, every command (classifier risks included), `fetch`, MCP tools and
reads outside the workspace. What still stops or asks, and the dialog says so:

| Guard | In Allow everything |
|---|---|
| Sensitive stores (`~/.ssh`, keychains, …) | Denied, as always |
| The user's `deny` rules | Denied |
| The user's `ask` rules | Still ask |
| Edits outside the write roots | Denied |
| The OS sandbox, when on | Commands still run inside it; leaving it still asks |
| A short "cannot be undone" set: `rm` of `/`, `~` or `*` at a root; `mkfs`, `dd` to a device, `diskutil`, `fdisk`, `parted`; `shutdown`, `reboot`, `halt` | Still ask |
| Pre-tool hooks | Still run and can block |
| Questions and plan approvals | Still shown: they are not permissions |

**Entering it is deliberate.** The mode picker lists it last, under a separator; it is in
the palette and `/mode allow-all`; it is not in the Shift+Tab cycle. The first time in a
project, a dialog (4.3):

```
+----------------------------------------------------------+
| Allow everything in api-server?                          |
| LOW will edit files and run commands in this session     |
| without asking.                                          |
|                                                          |
|  (shield) Sandbox on: commands can write only inside     |
|           this project and cannot use the network.       |
|           Leaving the sandbox still asks.                |
|  (!)      Still asked: erasing a disk or your home       |
|           folder; your 2 "ask first" rules.              |
|  (x)      Still blocked: keys and credentials; your      |
|           deny rules.                                    |
|                                                          |
| It lasts until you change the mode or this session       |
| closes. It is never a default.                           |
|                         [Cancel]  [Allow everything]     |
+----------------------------------------------------------+
```

- With the sandbox off, the first line is a warning strip, "Sandbox off: commands can
  change anything you can", with a ghost "Turn on the sandbox".
- Cancel is the default button; the scrim does not close the dialog.
- The answer is kept per project in `<state>/acks.toml`; Settings › Permissions has
  "Forget confirmations". The engine changes the mode only for an acknowledged project;
  the model has no tool that changes it.
- It lasts for the session in this run: it is never written to the session's log, so a
  restart resumes in the default mode. It is never a default (`permissions.default_mode =
  "allow-all"` is a config error). A headless run needs `--dangerously-allow-all`.

**Indication**, the one place where salience is deliberate:

| Where | Shown |
|---|---|
| Composer | The mode chip "Allow everything" with a filled `warning` dot; a 2 pt `warning` rail on the composer's top edge |
| Header | A chip "Allow everything"; a click returns to Ask |
| Sidebar row | A `warning` ring around the session's glyph |
| Status line, idle | "Allow everything · sandbox on" |
| Tool rows | Calls a lower mode would have asked about carry "allowed by mode" in `text_muted` |
| End of turn | One notice: "Allow everything: 14 actions ran without asking, 2 of them flagged (runs as administrator; writes outside the workspace)" |
| Terminal | Header block ` ALLOW ALL ` in `warning`, reversed; the composer's border in `warning`; a modal with the same three lines, `y` confirms |

### 6.16 Preview

Opened by a click, Enter or Space on a tile, a card or a gallery image, and by "Preview" in
their menus.

**On the Mac: Quick Look** (`QLPreviewPanel`): its items are the files of that message, or
of the tray; the arrow keys move between them; Space and Esc close it. The app asks the host
for a path under the file's own name (`attach.preview`).

**In the egui app: the preview sheet**, at the `modal` level over the `scrim`:
`min(960, window − 64)` by `min(720, window − 64)`, radius `r.xl`, fill `overlay`, 1 pt
`border`, the `modal` shadow, arriving at `palette_scale` with a fade over `base_ms`.

| Part | Drawn as |
|---|---|
| Head, 44 | The name in `heading`; the facts in `small` `text_muted`; a ghost "Open" (the system's application) and a `close` icon button |
| Body: an image | Fitted, on `background`; a click switches between fitted and actual size |
| Body: a PDF | With the renderer, the page as an image, drawn on demand, one texture at a time (`limits.preview_px`); without it, the page's text in `body` |
| Body: text, a sheet, Word, slides | The text in `code_small` with line numbers in `text_disabled`; the first `limits.preview_lines` (2,000) lines, then "Show all 13,000 lines" |
| Foot, 28 | Where it is ("Page 3 of 12", "2 of 5", "Lines 1–2,000 of 13,000") and the keys, in `micro` `text_muted` with keycaps |
| Keys | Left and Right: the page of a PDF, else the next file. Up, Down, Page Up, Page Down, Home, End scroll. Space and Esc close; focus returns to what opened it |

In low-memory mode the sheet shows text only; an image goes to "Open". Its names are in
8.3 ("Preview of {file name}", "Previous", "Next", "Open in the default app", "Close
preview").

### 6.17 The terminal's settings area

The terminal's own Settings, Model manager and Usage, in one full screen (`crates/low-tui`
`settings/`, its pages in `low_view::app::terminal`). It runs the apps' reducer
(`AppModel`), rows (`ROWS`, and the 24 rows of `ROWS_TERMINAL` no app has yet; Advanced ›
Sub-agents has "Run at once", "Most input tokens per turn", "Time limit per turn" and "Most
cost per turn" beside the older four) and words
(`low_view::words`), and its effects through `low_fx::Executor` on a host: in `low`, the
embedded host that shares the session's local models hub, MCP servers and file store and
starts the first time Settings opens; in `low settings`, one of its own. docs/tui.md
describes it for users.

**Opening.** `/settings [section or words]` (alias `/config`) opens a section by name, a
row by its key (`/settings context.warn_pct`) or a search; `/models [discover|activity]`
the Model manager; `/usage [range|session]` Usage; `/theme` alone Appearance. The keymap's
`app.settings`, `app.models` and `app.usage` do the same where the chord reaches the
terminal. `low settings [SECTION]` opens it with no session; Esc quits. The session goes on
underneath; Settings never closes by itself, and the chat is as it was when it does.

**Layout.** The header: the mark and the session's light, `low`, the breadcrumb
("Settings › General", "Model manager", "Usage"), the scope chip ("your settings") and the
mode chip (neither light nor mode in `low settings`). Then three parts at 100 columns and
more (sections 24, rows, inspector 36), two at 72 to 99 (sections 20, rows; a two-line foot
holds the inspector's help and facts), one under 72 (each section a page), and under
40 × 10 "Make the terminal larger for Settings (40 × 10 at least)." The last line is the
key hints of where the cursor is. The sections: General, Appearance, Providers, Local
models, Permissions, MCP servers, Hooks, Skills, Keybindings, Context, Projects, Desktop
app, Advanced, About; a rule; Model manager, Usage.

**A row** is its label and its value in words (`[x] on`, a choice and `▾`, a number with
its unit, `( Check now )`, `›`); a tag when someone other than the file in scope set it
("this project", "this project, only you", `--model`, `NO_COLOR`); and a mark: `●` changed
from the default, `~` being saved, `✗` not saved. No state is told by colour alone, and
`LOW_ASCII=1` draws every glyph in ASCII. The terminal's cursor sits on the selected row.

**Keys.** ↑ ↓ move; PgUp PgDn, Home End; → or Enter into a section's rows, ← back; Tab the
other part; `[` `]` the previous and next section; Enter the row's action; Space a toggle;
`r` reset to the default (the key leaves the file in scope); `e` open the file in the
editor at the row's key (`settings::line_of`); `s` scope; `i` everything about the row;
`/` search; F5 read again; `?` the keys; Esc back one level; `q` close. A block adds its
own letters, listed in the hints; `x` always removes or cancels, and a deletion asks first.

**Scope.** What is shown is the value in effect in this folder (LOW's defaults,
`config.toml`, `.low/settings.toml`, `.low/settings.local.toml`, the command line) and who
set it. What is written is the scope: "your settings" (`config.toml`, and `ui.toml` for
the theme and "Show reasoning"), or "this project, only you" (`.low/settings.local.toml`,
made on the first write after "Create .low/settings.local.toml in {name}?", with "Writing
to this project, only for you: {file}. Rows a project cannot hold are dimmed." across the
top). A project's shared `.low/settings.toml` is shown and opened in the editor, never
written.

**When a change applies** (`Row.applies`): "now", "from a session's next context", "to
sessions opened afterwards", "the next time a model loads", "when LOW restarts", "in the
LOW app". The inspector and the foot say it for every row, and after a save that does not
apply at once the status line says it in a sentence ("Saved. It applies to sessions
opened afterwards, not to this one."). An open session takes the first two through
`Op::Reconfigure`.

**The editor and setup.** `e` (and Advanced › Setup) leave the screen, run `$VISUAL`, else
`$EDITOR`, else `[app] editor`, else `vi` at the line where the editor takes one, wait,
take the terminal back and read the files again; a file that no longer reads shows its
banner with the reason.

**The Model manager** is the apps' (6.5) full width: Library, Discover and Activity (`1`
`2` `3`), the machine line and the memory bar, a model's details beside the list at 110
columns and more and as a page below that. **Usage** is the apps' (6.13) full width, in
`low_view::usage`'s words; its chart and bars are block characters, and a stacked series
is a fill (`█ ▓ ▒ ░ ▞`) as well as a colour.

**Without a full screen**, `low settings list [--changed] [--section S] [--json]`, `get
KEY`, `set KEY VALUE [--local]` and `unset KEY [--local]` read and write the same rows
(docs/config.md, "`low settings`"); `low settings --self-test` draws every page at four
sizes against a host in a temporary folder and prints a JSON report.

**In the apps' terminal view** there is no settings area: `/settings`, `/models` and
`/skills` ask the app to open its own page (`Request::Link`), and `/usage` keeps its text
report unless the app takes the link.

### 6.18 The sub-agent sheet

One sub-agent's conversation, as it runs or as it ended: a modal of 4.3, in the family of
the preview sheet (6.16). "sub-agent" is the thing; "transcript" is what the sheet shows;
the control that opens it is "Open transcript". The Mac and the egui app draw the same
sheet, LOW's own over `scrim` (not a system sheet), so a click outside closes it. Its words
are `low_view::agents::sheet`, `sheet_notice` and `sheet_ended`, checked against
`tests/fixtures/ui/agents.json`'s `sheets`; its transcript is the view
`session.agent_attach` serves (docs/bridge-protocol.md 7.3), drawn by the chat's own
transcript as a guest.

```
┌────────────────────────────────────────────────────────────────────────────────────┐
│ ● Find where tokens are made                  [● Live]   ‹  2 of 3  ›          [×] │ head 60
│   Sub-agent · Turn 6 · fable-5.2 · 0:42 · 12 of 25 steps · 18.2K of 300K tok       │
├────────────────────────────────────────────────────────────────────────────────────┤
│                                   ┌──────────────────────────────────────────────┐ │
│                                   │ Find where `Token` values are constructed.   │ │ the task,
│                                   │ Name each file and line.                     │ │ a user bubble
│                                   └──────────────────────────────────────────────┘ │
│  I'll search the lexer first.                                                      │
│  ▸ Explored · 3 files                                                       0:04   │ the chat's own
│  ▾ bash cargo test lexer                                                    0:11   │ rows and cards
│    │ running 14 tests                                                              │
│  The tokens are made in two places: `Lexer::next` (src/lexer.rs:88) and ▍          │
│                                                           [↓ Jump to latest]       │
├────────────────────────────────────────────────────────────────────────────────────┤
│ ◆ Needs approval · bash cargo test lexer                        [Review in chat]   │ only while it waits
├────────────────────────────────────────────────────────────────────────────────────┤
│ ◉ grep Token:: src · 18.2K tok      [Stop this sub-agent]  [Show in chat] [Open log]│ foot 44
└────────────────────────────────────────────────────────────────────────────────────┘
```

| Part | Size | Content |
|---|---|---|
| Sheet | `min(layout.agent_sheet_w 840, window − 64)` by `min(layout.agent_sheet_h 820, window − 64)`; below 640 wide, `window − 32` | Radius `r.xl`, 1 pt `border`, the `modal` shadow, over `scrim`. Head and foot on `overlay`, the body on `background`, so the messages look as they do in the chat. |
| Head | 60, side padding 16, bottom `border_subtle` line | Line 1: the status glyph (12, the Agents tab's glyphs), the task in `heading` on one line with an ellipsis and a tooltip; a chip (`SheetChip`): "Live" (`accent`, `ring_dot`), "Queued" (`quiet`, `clock`), "Needs approval" (`warn`, `diamond_filled`), "Done" (`quiet`, `check`), "Failed" (`quiet`, `cross`), "Stopped" (`quiet`, `dash`); when its turn has other sub-agents, two icon buttons and "2 of 3" in `small` tabular; the `close` icon button. Line 2 (`SheetHead::line`), `small` `text_muted`, tabular: "Sub-agent · Turn 6", the model, the time (once a second, only while live), "12 of 25 steps", "18.2K of 300K tok", and a stop's reason ("step limit of 25"). Below 640 wide line 2 keeps the model and the time. |
| Body | the rest | The transcript view itself, as a guest: column `layout.column` inside `column_pad`; follows its end (7.6) with its own "Jump to latest"; tool cards, steps, reasoning, code blocks, "Show all", Copy and text selection as in the chat. No composer, no approval card, no reply line's cost, no gutter handles, no Rewind, Fork, Quote or reference items in its menus, never the new-session state. Earlier cells load by themselves as in the chat (5.19). |
| Strip | 36, `warning_soft`, only while it waits | "Needs approval · bash cargo test lexer" and a small soft "Review in chat": closes the sheet and brings that request to the front of the card's queue, as the Agents tab's does. The sheet never answers a request. |
| Foot | 44, side padding 12, top `border_subtle` line | Left (`SheetHead::foot`): while live the working indicator and `NodeWords::doing`; ended, the glyph and `NodeWords::row_details` ("12 steps · 48K tok · 32.0 s", "stopped · step limit of 25", "failed · the provider limited requests"). Right: "Stop this sub-agent" (soft, small, while live, no confirmation), "Show in chat" (ghost; closes the sheet and scrolls to its row), "Open log" (ghost, with "Reveal in Finder" and "Copy path"). Below 560 wide, "Open log" goes into a `more` menu. |

**How it opens.**
- The chat: a click, Enter or Space on a sub-agent's line (each line of a "3 sub-agents"
  step, and the line of a "Sub-agent · {task}" step). A finished one's report card opens by
  the line's chevron and by "Show report" in its menu; the report card's foot has "Open
  transcript" before "Show in Agents" (5.27).
- The Agents tab (6.1.6): a click selects as before. "Open transcript" is the first button
  of the foot's right group; a double-click on a sub-agent row, or `T` with one selected,
  does the same. Enter keeps opening and closing rows.
- The approval card's "From the sub-agent" link keeps showing the Agents tab.

**States** (`agents::sheet_notice` has the body's words):

| State | The sheet shows |
|---|---|
| Opening | The head from the node at once; in the body three skeleton blocks after 150 ms ("Loading" in low-memory mode). |
| Queued | `clock` at 20 in `text_disabled`, "Queued", "It starts when another sub-agent finishes." It attaches by itself when the node starts. |
| Never started | "This sub-agent was not started" and the node's reason as a sentence ("The turn's token limit of 1M.", "More than 16 in one step."). |
| Live | The transcript streams. The chip says "Live"; the foot's indicator is the one thing that moves besides the text. |
| It ends while open | Nothing closes and nothing scrolls except by following. The chip and the head's glyph change (cross-fade and `pop_scale` in `fast_ms`), "Stop this sub-agent" leaves, the foot shows the ended words. Announced once (`agents::sheet_ended`): "Sub-agent finished", "Sub-agent failed" or "Sub-agent stopped". |
| Finished, from its log | The whole conversation, at its end. |
| Its log is gone | "Its conversation is not shown: this sub-agent's log was removed. Its report is in the chat." and "Show in chat". |
| The session is left, or a rewind removes the sub-agent | The sheet closes. It does not reopen on return. |
| The palette opens | The sheet closes (4.3: one modal). |
| Another sub-agent is chosen (‹ ›) | The same sheet, its content cross-faded in `fast_ms`; the old view is detached. |
| Nesting | None exists (sub-agents are one level deep). A deeper tree would make the title a path. |

**Keys and focus.** Opening moves focus to the transcript list, so Up, Down, Page Up, Page
Down, Home, End, Enter, Space and Mod+C work as in the chat (6.1.3); `transcript.latest`
(End, ⌘↓; End, Ctrl+End) jumps to the latest. Esc closes it (the topmost modal, before
anything else). Anywhere in the sheet: `S` stops it, `C` shows it in the chat, `L` opens
its log, `[` and `]` go to the previous and next sub-agent of the turn (the keys that step
through requests on the approval card, 5.21). Tab order: the list, Stop, Show in chat, Open
log, previous, next, close. Focus returns to what opened the sheet (7.2). While it is open
the app's global keys (7.1, G) are held back, as for any modal.

**Accessibility** (8.3): the sheet is a dialog named "Sub-agent: {task}" whose value is the
node's spoken value (`NodeWords::value`); the list is "Sub-agent conversation"; the buttons
are "Previous sub-agent", "Next sub-agent", "Close sub-agent transcript", and "Stop this
sub-agent", "Show in chat" and "Open log" as in the Agents tab; "Open transcript" is the
opener's name. The chip is text, not colour alone. The rest of the window is hidden from
assistive technology while it is open. The outline is `outline-agent-sheet.txt`.

**Motion.** It arrives at `palette_scale` with a fade over `base_ms` and leaves in
`fast_ms`. In the reduced tier and low-memory mode it appears at once, the view is pinned
instead of gliding, and there is no ink edge (the transcript's own rules). Nothing asks for
a frame while a finished sub-agent is shown. In low-memory mode the sheet has its opaque
fills and no shadow.

**The terminal** (the Agents screen, Ctrl+G or `/agents`): `t` on a sub-agent row, or Enter
on its details page, opens its transcript as a page over the screen.

```
 Agents › Find where tokens are made   2 of 3        ● running · 0:42 · 12 of 25 steps · 18.2K tok
────────────────────────────────────────────────────────────────────────────────────────────────────
 > Find where `Token` values are constructed. Name each file and line.

 I'll search the lexer first.
 ✓ grep Token:: src                                                                    12 matches
 ✓ read src/lexer.rs:1-150                                                               1.4K tok
 ● bash cargo test lexer                                                                     0:11
 The tokens are made in two places: Lexer::next (src/lexer.rs:88) and

────────────────────────────────────────────────────────────────────────────────────────────────────
 ↑ ↓ PgUp PgDn scroll · End latest · [ ] other sub-agents · s stop · c chat · l log path · Esc back
```

It is drawn by the chat's own renderer from the sub-agent's state, follows its end, and
holds its place when scrolled. Keys: ↑ ↓ `k` `j`, PgUp, PgDn, Home, End; `[` `]`; `s`, `c`,
`l` as on the tree; Ctrl+T shows reasoning; Esc, `q` or ← go back to the tree, on the same
row. A request that arrives is drawn over it and takes its keys first, as on the tree.
Queued, never started and a missing log say the sheet's words. Below 40 × 10 it says what
the Agents screen says.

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
| `inspector.changes` Open the Review tab | ⇧⌘D | Ctrl+Shift+D | G |
| `view.agents` Show agents: the Agents tab; again, closes the inspector (6.1.6). The terminal: Ctrl+G and `/agents` open its Agents screen. | ⇧⌘G | Ctrl+Shift+G | G |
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
| `session.fork` Fork this session (from its last message) | none | none | G |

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
| `composer.attach` Attach files (`composer.attach_image` still names it in `[keys]`) | ⇧⌘I | Ctrl+Shift+I |
| `composer.files` Go to the attached files | none | none |
| `queued.send_now` Send the first queued message now (steer) | none | none |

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

**Sub-agents** (6.1.6, 6.18). Letters and brackets, without modifiers, act only where focus
is and have no action name in `[keys]` (`low_view::keymap::local`). The terminal's Agents
screen takes the same letters in lower case (6.18).

| Key | Where | Does |
|---|---|---|
| T | The Agents tab, a sub-agent selected | Opens its transcript in the sub-agent sheet; a double-click on its row does the same |
| S, C, L | The Agents tab with a sub-agent selected; the sub-agent sheet | Stops it; shows it in the chat; opens its log |
| [, ] | The sub-agent sheet | The previous and next sub-agent of the turn |
| [, ] | An approval card with requests behind it (5.21) | The request before; the next request |
| End, ⌘↓ (End, Ctrl+End) | The sub-agent sheet | Jumps to its latest (`transcript.latest`) |
| Esc | The sub-agent sheet | Closes it; focus returns to what opened it |

**Review** (6.1.5), with focus in the Review tab or review mode. The tab is one Tab stop
for the diff; the order is tab bar, summary button, view menu, file index (one stop,
arrows inside), diff, send bar. Letters act only while the diff has focus and no field
does.

| Key | Does |
|---|---|
| N, P | Next and previous hunk; unfolds its file and scrolls it clear of the sticky header |
| ⇧N, ⇧P, or ], [ | Next and previous file |
| ↓, ↑ | Move the line cursor in the cursor hunk; at its ends, on to the next or previous open hunk |
| ⇧↓, ⇧↑ | Extend the line selection |
| A · ⇧A | Keep the hunk (again: not kept) · keep the file |
| X | Revert the hunk |
| C | Comment on the selected lines, else on the hunk's first changed line |
| O | Open the file at the cursor line |
| Enter, Space | On a hunk header: fold or open |
| W · F · E · ? | Wrap on or off · go to the file list · review mode · keyboard shortcuts |
| Mod+Enter | Send the comments (in the comment editor: add the comment) |
| Esc | Close the comment editor (keeping its text as a draft), then clear the line selection, then leave review mode |

**Esc**, everywhere, in this order: close the topmost floating surface (4.3); leave a
route other than the workspace; in Review, the order above; with an empty composer or
focus on a pending card, stop the running turn. Esc never discards text: a comment's text
is kept as a draft, and only its "Cancel" discards it.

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
  project, title, view switch, Review chip, inspector toggle, more); transcript (one
  stop; arrows inside); the buttons of a waiting card; plan shelf; composer text; its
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
| An image, a PDF, an Office file, or a text file outside the project | The chat area | Attached: tiles in the composer's tray (5.26). Ten at most; beyond that a toast: "A message takes at most 10 files; 3 were left out". |
| A text file inside the project | The chat area | An `@path` mention at the caret, as before. |
| A folder | The chat area | An `@path/` mention. |
| A mix | The chat area | Each by its rule: "Drop to attach 2 files and mention 1". |
| A `.gguf` file | Anywhere outside the composer; the model manager | The "Add this model" dialog (6.5). |
| Text | The composer | Inserted at the caret. |
| Files | The terminal view | Pasted as `@path` mentions. |
| A file LOW cannot read (audio, video, an archive, 48 MB) | The chat area | Not added; the status line says why (5.26). |

While something that can be dropped is over a target, the target has a 2 pt dashed
`accent` outline 4 inside its edge, and the status line (or, outside the workspace, a
neutral chip centred in the target) says what will happen: "Drop to mention 2 files". For
files over the chat area the drop target is the whole chat area and the visible target is
the composer (5.26): its content fades to 40 %, and the `paperclip` and the words
("Drop to attach 2 files", `low_view::attach::drop_words`) sit centred in it. Nothing is
drawn over the transcript, and nothing is read until the drop.
Nothing inside the app is dragged in version 1: lists are not reordered by hand.

### 7.5 Context menus

Opened with the secondary button, the menu key, or Shift+F10 on the focused item.

| On | Items |
|---|---|
| Session row | Open · Rename · Fork · Copy resume command · Archive · Delete… |
| Project row | New session here · Show in the file manager · Copy path · Pin (Unpin) · Remove from LOW… |
| User message | Copy · Copy reference · Quote in reply · Fork from here · Rewind to here… |
| Assistant message | Copy selection · Copy reply · Copy reference · Quote in reply · Fork from here |
| Link | Open link · Copy link |
| Code block | Copy code · Wrap lines |
| Tool row or card | Open (Close) · Copy command, or Copy path · Copy output · Show all output · Copy reference · Quote in reply |
| Reference chip | Go to · Copy reference |

"Copy reference" copies the handle (`#6.3`); "Quote in reply" inserts it with the block's
first line as a quote in the composer. "Fork from here" sends `sessions.fork { project,
id, at }` with the block's item and opens the fork. Its first request reads the parent's
cache: the log is copied up to that item with the same model and bytes.
| File chip | Open · Show in the file manager · Copy path · Mention in the composer |
| File header (Review) | Open the file · Copy path · Keep file · Revert this file… |
| Diff | Copy · Comment on this hunk |
| Composer | Cut · Copy · Paste · Select all · Mention a file · Command |
| Terminal grid | Copy · Paste · Select all · Switch to the rich view |
| Model card | Run (Stop) · Make default · Show the file · Copy the model's id · Remove… |

Destructive items are last, after a separator, in `error`, and always end in an ellipsis
because they ask before acting.

### 7.6 Streaming and following

- The transcript **follows** when its end is within 24 of the bottom of the view. While
  following, new content keeps the end in view: the view's offset springs to the end on
  `smooth`, at most 3000 pt a second, rather than snapping a line at a time (3.8 #7). The
  glide sets the base offset the scroll detector compares with, so it is never taken for
  the user's scroll.
- Any upward scroll by the user pauses following at once: what is being read must not
  move. The "Jump to latest" pill shows only by the rules of 5.25, not on every upward
  scroll.
- Following resumes when the user scrolls back to within 24 of the end, uses the pill,
  presses End, or sends a message, or when the whole transcript fits in the view, or when
  the view comes back to the end by itself a few frames after the last scroll up (the
  app's own moves). Content that shrinks under the view right after a scroll up does not
  resume it.
- While not following, what the user is reading does not move: the top visible block
  stays where it is when blocks above or below change height, and new blocks are added
  out of sight. An approval or question that arrives does not scroll the view; the pill
  says so.
- A page of earlier messages never moves what is read: the top visible block stays within
  a point of where it was, whether the view follows or not. A page is no new content and
  no scroll: it neither stops nor resumes following, and it brings no pill.
- Streamed text is laid out at most 30 times a second, and only for the session on screen;
  the ink edge moves between layouts (3.8 #6).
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
| The transcript | 200 cells when it opens (100 in low-memory mode) | Loaded as it is scrolled to: 200 at a time (100), from 150 cells ahead (75) (5.19). |
| A line in code, tool output | The width | Sideways scrolling; never wrapped unless "Wrap code" is on. |
| A line in a diff | The width | Wrapped with a hanging indent, at most 6 rows (5.23); with wrapping off, sideways scrolling under a veil. |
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
- The five sessions shown last (one in low-memory mode) are kept ready. A kept session that
  is not on screen is parked: nothing is sent to it or drawn for it. Going back to it shows
  it on the next frame exactly as it was left (the place read, whether it followed, what
  was opened), then one update brings what changed meanwhile. A session that is not kept
  opens again at its end, with three skeleton blocks until its cells arrive.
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
- "sub-agent" is the thing ("3 sub-agents working", "Stop this sub-agent"); "Agents" is
  the place (the tab, "Show agents"). A limit in a row: "step limit of 25", "token limit of
  300K", "the turn's token limit of 1M", "the turn's time limit of 30 min".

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
- **Motion**: nothing flashes; the only repeated movement is the working indicator while
  a turn runs; "Reduce motion" removes every transition and steps the indicator (3.8).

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
| Review chip (was Changes, D18) | button | Review | "4 files, 50 added, 8 removed" |
| More | button with menu | More actions | |
| Transcript | list (a log) | Conversation | |
| User message | item | You | {text} |
| Assistant message | item | LOW | {text} |
| Brand row (6.1.1) | status | LOW | the light in words: "1 session needs you", "2 sessions working", "1 session failed"; none at rest |
| Reasoning row | button, expandable | Reasoning | "{n} words"; expanded or collapsed |
| Tool row; a Plan step's call (its activity row in the inspector, a button) | button, expandable | {verb} {argument} | "{state}, {details}" |
| Group row | button, expandable | Explored | "4 files, 2 searches" |
| Step line (5.20) | button, expandable | {title} | its meta, "3 actions, 0:08", "live" or "waiting"; expanded or collapsed |
| Approval card | group | Approval needed: {title} | |
| Its buttons; the session button names its default scope (5.21), and the items of its menu are named by their labels | button (Allow for this session: a button with a menu when it offers more than one scope) | Allow once; Allow for this session; Deny; Stop turn | the rule, for Allow for this session |
| Question card | group | LOW asks: {question} | |
| Its options | button | {n}: {option} | |
| Composer text | multi-line text field | Message | |
| Composer controls | button with menu | Add; Permission mode; Model; Reasoning effort | the current choice |
| Allow everything (6.15): the mode menu's last item and the dialog's button; the header chip that returns to Ask | menu item, button; button | Allow everything; Stop allowing everything | |
| Send, Stop | button | Send; Stop | disabled when so |
| A queued message's remove button | button | Take back | |
| Plan shelf | button | Plan | "Step 4 of 5: {step}. 3 done" |
| Chat status line | status | {its text} | the rest of the line (see below) |
| Context meter | button | Context | "28 percent used, 18.2K of 64K tokens, re-reading takes about 2.5 minutes" |
| "Jump to latest" | button | Jump to latest; Approval needed; Question waiting | |
| Inspector tabs | tab list; tabs | Inspector; Review, Plan, Context, Model | selected; the badge as "2 files", "3 of 5" |
| The summary bar's track and words, which go to the next hunk not kept | button | Next hunk to review | the summary, "2 of 6 hunks kept, 1 comment" |
| The summary bar's view menu | button with menu | Review options | |
| Its items, and the file menu's | menu item; radio group of menu items | Keep all, Revert all, Wrap long lines, Trim shared indentation, Fold kept hunks, Expand all, Go to the file list, Review mode, Keyboard shortcuts; All lines, Added lines, Removed lines | checked, for the switches and the radios |
| Review's file index (6.1.5) | list; button | Files; {path} | "changed, 21 added, 6 removed, 1 of 3 hunks kept, 1 comment"; "new", "deleted", "renamed" or "binary" in place of "changed" |
| Review's file section | group | {path} | as its index row |
| The file header's name, which opens the file at its first change | button | Open {path} | the line, "line 41" |
| The file header's menu | button with menu | File actions | |
| Keep: the summary's, the file's, the hunk's | button, or menu item | Keep all; Keep file; Keep hunk | pressed when kept |
| Revert: the summary menu's, the file's, the hunk's; the file's for a new or a deleted file | menu item or button | Revert all; Revert this file; Revert hunk; Delete this file; Restore this file | "revert queued" while a turn runs |
| Hunk | group | Hunk at line {n} | "2 of 3, impl Lexer next, lines 58 to 68, 5 added, 3 removed"; "kept", "revert queued" |
| Diff view | text area, read-only | Diff of {path} | lines read as "line 62, removed: self.skip_trivia();" |
| A line's comment button (the gutter's, C) | button | Comment on line {n} | |
| Comment editor, and its buttons ("Add comment", "Cancel") | multi-line text field; button | Comment; Save comment; Discard comment | |
| A saved comment's buttons | button | Edit comment; Delete comment | |
| Send the comments | button | Send comments to LOW | "1 comment" |
| The send bar's drafts button | button with popover | Drafts | "2 drafts" |
| Review mode (the tab bar's `expand` button) | toggle button | Review mode | pressed |
| Review mode's way back ("‹ Chat") | button | Back to chat | |
| Review mode's unified or split control | radio group; radios | Diff layout; Unified, Split | checked |
| To-do item, in the Plan tab a button that scrolls the transcript there | item; button | {text} | pending, in progress, done; in the Plan tab also "0:41, 6 actions" |
| Its hover menu (Edit, Skip, Move up, Move down, Remove) | button with menu | Step actions | |
| Adding or editing a step | button; text field | Add a step; Step | |
| The Plan tab's foot | button | Ask LOW to revise the plan | |
| Memory-fit bar | image | Memory | "7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7" |
| Progress bar | progress indicator | {what it measures} | percent |
| Spinner | progress indicator | Working | |
| Fit chip | text | Fits; Tight; Too big | |
| Command palette | dialog; text field; list | Command palette; Search; Results | |
| Toast, banner | alert (errors, warnings) or status | {its text} | |
| Terminal grid | text area | Terminal view | the visible text |
| Settings navigation (6.4): "Back to sessions" (egui only), then the eleven sections (MCP servers from v0.2) | button | Back to sessions; General, Appearance, Providers, Local models, Permissions, MCP servers, Keybindings, Context, Projects, Advanced, About | selected |
| Settings search | text field | Search settings | |
| Settings › Permissions: forget the Allow everything confirmations (6.15) | button | Forget confirmations | |
| Onboarding stepper | group | Step {n} of 3 | the steps, "Welcome done, Model current, Project next" |
| Model manager view switch | radio group; radios | Local models view; Library, Discover, Activity | checked; the count, "2 models" |
| Machine card (6.5) | group | This computer | its line, "16 GB memory · Apple M5 · 10.6 GB usable for models" |
| Model card (6.5) | group | {model id} | its chips and meta line, "Running, Default, port 51234, 64K context" |
| Provider row (6.4), named by its provider (ChatGPT plan, Anthropic, OpenAI, OpenRouter, a server's name); the ChatGPT offer card | group | {provider}; Use your ChatGPT plan | its status line, "Key in the keychain" |
| An approval card's diff preview | text area, read-only | Diff of {path} | as the diff view |
| Send, for a `# ` note | button | Remember | |
| Queued row's Send now | button | Send now | "{first line}" |
| A block's handle | button | Copy reference {handle} | |
| A block's menu (5.19): its handle, and a quote of it in the composer | menu item | Copy reference; Quote in reply | |
| Reference chip | link | {target}, reference | "{handle or path:line}" |
| Fork from here, Fork | menu item | Fork from here; Fork | |
| Load sequence | progress indicator | Loading {model} | "{stage}, about {n} seconds left" or "{stage}, {n} seconds" |
| Usage tiles (6.13) | button | Spend; Tokens; Cache; Speed; Work | the value and its note, "$7.41, ChatGPT plan: about $0.548 at API prices"; pressed for the chart's metric (Speed has none: it opens "Speed by who pays") |
| The chart's metric | radio group; radios | Chart; Cost, Tokens, Cache, Requests | checked |
| The chart's stacking | radio group; radios | Stack by; None, Model, Project, Kind | checked |
| The chart's legend, which also filters | list; toggle button | Legend; {series} | pressed while shown |
| Where it went | list; button | Where it went; {label} | its value, "$7.41, 76 percent" |
| When you work: one focus stop, arrows move, Enter picks the day | image | When you work | "212 active days. Busiest: Wed 25 Nov, $0.534" |
| Cache health | group | Cache health | its first line, "93 percent of input cached, 6 avoidable misses, $1.14 re-read" |
| Usage table row | row | {label} | every figure, "Requests 289, Input 3,281,000, Cached 94 %, Output 52,000, Time 58 min, Cost $2.45" |
| A session's waterfall | image | Requests of this session | "14 requests. Request 6 missed the cache: expired" |
| A block's menu (5.19): a link to the block, the reply, a tool call's output | menu item | Copy link; Copy reply; Copy output | |
| The Context tab's menu | button | More context actions | |
| The Changes tab's notice of files changed since it was read ("1 file", "3 files") | button | {files} changed · Show | |
| The Library's last tile (6.5) | button | Add a model | |
| The sidebar foot's transfers row, and its tray | button | Downloads | "2 downloads, 62 percent" |
| The model detail panel's close, and its context sizes | button; radio group | Close details; Context size | the chosen size |
| A settings row's info button, and its popover | button | About {label} | |
| The Providers page's add tiles | group | Add a provider | |
| A Discover model's look-up of its files | button | Look up on Hugging Face | |
| "Add a model from Hugging Face" (6.5): Discover's button that opens it, the dialog, its address field | button; dialog; text field | Add from Hugging Face…; Add a model from Hugging Face; Hugging Face address | the address read, "Qwen/Qwen3-VL-4B-Instruct-GGUF", or why not |
| A web search's row in the transcript, the results it opens to (links) | button, expandable; link | Web search: {query}; {title}, {domain} | "5 results", or "failed, search limit reached"; expanded or collapsed |
| The pages an answer cited, and each (one per domain) | group; link | Sources; Source {domain} | |
| The add menu's first item (5.26) | menu item | Attach files | |
| The tray; a message's files (5.26) | group | Attachments | "3 files, about 45K tokens"; a message's: "3 files" |
| A file's tile; a sent file's card | button | {file name}, attachment | the facts in words, "PDF, 12 pages, sent as text, about 9.1K tokens"; "reading, page 37 of 120"; "needs a choice: too long for this chat" |
| A sent image in the gallery | button | {file name}, image | "2 of 5" |
| A tile's close | button | Remove {file name} | |
| The gallery's "+2" tile; the cards' "Show 3 more files" | button | Show {n} more images; Show {n} more files | |
| A choice row (5.26); its buttons are named by their labels, with "to" for a dash ("Send pages 1 to 58") | group | {file name} needs a choice | the sentence |
| The preview sheet (6.16, egui) | dialog | Preview of {file name} | |
| The preview sheet's buttons | button | Previous; Next; Open in the default app; Close preview | |
| The Context tab's files, and each row | list; button | Files in context; {file name} | the row's: "PDF, 12 pages, sent as text, 9.1K tokens" |
| A file reference's popover | dialog | {file name}, page {n} | |
| The header's sub-agents chip (5.27) | button | Sub-agents | "2 working, 1 waiting for you" |
| The inspector's Agents tab, and its panel (6.1.6) | tab; tab-panel | Agents | "live" while one is live |
| The Agents tab's tree | list | Sub-agents | |
| A sub-agent's row in the tree, its line in the transcript | row; button | Sub-agent: {task} | "waiting for approval, 12.4K tokens, 0:40"; expanded or collapsed |
| A batch's step in the transcript | button | {n} sub-agents | its meta, as spoken |
| A turn's row in the tree | row | Turn {n} | "3 sub-agents, 0:42"; expanded or collapsed |
| The Agents tab's foot, a sub-agent row's menu | button | Stop this sub-agent; Show in chat; Show in Agents; Open log | |
| The approval card's queue badge (5.21) | button | Next request | "2 more waiting" |
| What opens the sub-agent sheet (6.18): the Agents tab's foot, a sub-agent line's menu, the report card's foot | button; menu item | Open transcript | |
| The sub-agent sheet (6.18) | dialog | Sub-agent: {task} | the node's spoken value, "waiting for approval, 12.4K tokens, 0:40" |
| Its transcript | list (a log) | Sub-agent conversation | |
| Its head's buttons; its foot's are the Agents tab's (Stop this sub-agent, Show in chat, Open log) | button | Previous sub-agent; Next sub-agent; Close sub-agent transcript | |

**The Review tab's outline** (12.4, `outline-workspace.txt`), for the workspace fixture:

```
tab-panel Review
  button Next hunk to review
  menu-button Review options
  list Files
    row src/lexer.rs
    row tests/lexer_peek.rs
  group src/lexer.rs
    button Open src/lexer.rs
    menu-button File actions
    group Hunk at line 40
      button Keep hunk
      button Revert hunk
      text-area Diff of src/lexer.rs
  group tests/lexer_peek.rs
    button Open tests/lexer_peek.rs
    menu-button File actions
```

The chat status line's name, `{its text}`, is the words of the "Text" column of 5.18
("Waiting for your approval", "Writing", "Loading bonsai-2.5-27b"; for an idle session the
first part, "Last turn 0:42"); what follows in `text_muted` ("4 min", "12.4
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
| Header | Toolbar items: LOW's sidebar toggle (the system's is removed), project and title as the principal item, then the view switch, Review chip, inspector toggle and more at the chat column's trailing edge, over one solid band (6.1.2). | Drawn by LOW (6.1.2). |
| Sidebar | The sidebar column, with `.scrollContentBackground(.hidden)` and an opaque `sidebar` fill. No translucent material. Width limits through `navigationSplitViewColumnWidth(min:ideal:max:)`. | `egui::Panel::left`, resizable within the same limits. |
| Inspector | `.inspector(isPresented:)` with `inspectorColumnWidth(min:ideal:max:)`. Its tabs are a 36 pt bar under the toolbar. | `egui::Panel::right`. Its tabs are the 44 pt band beside the header. |
| Narrow windows | Minimum 640 x 400; panes stay docked, one at a time (4.5). | Minimum 480 x 360; panes become drawers (4.5). |
| Menu bar | A full menu bar built from the keyboard map: LOW (About, Settings…, Quit), File (New Session, New Session In…, Add Project…, Close Window), Edit (the standard items), View (Sidebar, Inspector, Rich View, Terminal View, Review, text size, density), Session (Stop, Next Mode, Model…, Effort…, Compact…, Rewind Last Turn…, Rename, Archive), Window, Help (Keyboard Shortcuts, Documentation). | No menu bar. The palette lists every action. |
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

Motion, depth and materials are allowed within 3.7 and 3.8. What stays forbidden:

1. **Animation without a cause or without an end.** Every transition ends within
   `page_ms` (the launch within `intro_max_ms`); ambient motion lives only while its cause
   does (3.8).
2. **Large or stacked shadows**: one shadow per raised surface, of blur 3, 12 or 24, never
   under scrolling content.
3. **Images, illustrations, avatars, animated pictures** besides the mark and its launch
   animation (3.9, 6.14). Icons are vectors of a few points. Gradients only as 3.7 allows
   (two stops, 3 %). A file the user attached is content: 5.26 bounds how it is drawn.
4. **Decorative pointer-following**: no spotlight, parallax or magnification. A pointer
   effect must carry information (the chart's crosshair, the diff gutter's comment
   button).
5. **Translucency behind scrolling text.** System materials (macOS) and the state layers of
   3.3 only, never behind text that scrolls.
6. **Layout animation that moves what the user is reading**: above the reading anchor,
   sizes change at once (3.8, principle 5).
7. **Timers while idle**: no blinking, no clock, no polling that redraws. Relative times
   refresh when something else causes a redraw.
8. **Wide repaint for a small change**: a streaming reply changes one block; a download
   changes one bar by whole points; a status change redraws one row.
9. **Unbounded lists**: every list that can grow is windowed (the transcript, session
   lists, logs, diffs, catalog files).
10. **Frames once nothing is live**: the scheduler asks for none (3.8).

### 10.2 Budgets

| What | Limit | Token |
|---|---|---|
| Frames while nothing changes, or while hidden or covered | 0; animations pause when hidden | n/a |
| A transition | the display's rate for its length (balanced: at most 60 a second); ends within `page_ms` (the launch: 2200 ms) | `motion.page_ms`, `motion.intro_max_ms` |
| Frames after the last event or input | 0 once `settle_ms` has passed | `motion.settle_ms` |
| Ambient motion (the working indicator, running marks) | 30 a second, 15 balanced; no more than `ambient_duty_pct` of one core, but never fewer than 20 a second (15 balanced); 12 in a window without focus | `motion.ambient_fps`, `ambient_fps_balanced`, `ambient_duty_pct`, `ambient_floor_fps`, `ambient_fps_unfocused` |
| Text layouts for a stream | 30 a second, 20 in low-memory mode | `motion.stream_fps` |
| Reading progress of a local model | the value at most 4 a second; the bar eases to it | `motion.spinner_fps_reading` |
| Background sessions | 4 state changes a second, all together; no animation | `motion.status_fps_background` |
| Redraws for a download | when the bar gains a point or the text changes; at most 2 a second | n/a |
| Cells laid out in the transcript | those in view plus one screen above and below | n/a |
| Cells kept per session (macOS; egui and the terminal hold every cell) | the last 200, then every cell scrolled through while the session is on screen; a session left at its end is cut back to 200 | `limits.transcript_window` |
| Earlier cells, fetched by themselves | 200 a page, from 150 cells ahead; 500 a page at the top | `limits.transcript_page`, `transcript_runway`, `transcript_page_max` |
| Row layouts kept in the egui transcript | the 256 rows used last, and any used in the last two frames | `limits.layout_cache_rows` |
| Sessions kept ready for instant return | 5, parked while not on screen | `limits.kept_sessions` |
| Frame build time, 95th percentile, 10,000-cell session | 4 ms; a frame that only animates (nothing laid out) 2 ms | n/a |
| Thumbnail textures alive in the egui app | 24, each at most 512 px on its long side, decoded off the UI thread from the host's own JPEG, dropped when their row's layout leaves the kept layouts | `limits.thumb_textures`, `limits.thumb_px` |
| The preview's texture | one, at most 2,576 px, while the sheet is open | `limits.preview_px` |
| Thumbnails in low-memory mode | none | `low_memory.thumbnails` |
| Frames while a tray and a gallery are on screen and nothing changes | 0 | n/a |
| Frames after a drag leaves the window | 0 once `settle_ms` has passed | `motion.settle_ms` |
| Reading an attached file | never on the UI thread; the tile appears at once and fills in | `limits.stage_quiet_ms` |

Measured figures and the method are in `docs/app-perf.md`.

### 10.3 Low-memory mode

On by default when the machine has 8 GB of memory or less; a setting otherwise (6.4). It
is a set of switches (`[low_memory]`), and the user is told once, by a neutral toast:
"Low-memory mode is on to leave room for the model. Change it in Settings."

| Normally | In low-memory mode |
|---|---|
| Syntax colours in code blocks | Off: plain `code` colour |
| Shadows under floating surfaces | Off: a `border_strong` outline instead |
| Transitions (3.8) | Off: the reduced motion tier |
| The working indicator glides | The stepped glyph, 4 times a second |
| Streamed text is laid out 30 times a second | 20 times a second, no ink edge |
| macOS system materials | Opaque fills |
| The launch animation | A 200 ms fade of the still mark (`launch_fade_ms`); no particles |
| 200 cells when a session opens, 200 more a page, fetched 150 cells ahead | 100 cells, 100 a page, 75 cells ahead |
| 256 row layouts kept (egui) | 64 |
| 5 sessions kept ready, parked | 1 |
| Skeletons while loading | The word "Loading" |
| Idle sessions sleep after 10 minutes | After 3 minutes |
| Theme previews in Settings drawn for every theme | Drawn for the visible rows only |

The model manager also warns in this mode when a plan leaves less than 1 GB for the rest
of the system: a warning banner on the model's card, "This model leaves 614 MB for
everything else. LOW and other applications may become slow." (sizes as 7.9 writes
them; the sum is in 12.7).

### 10.4 What each toolkit must do

**egui.**

- Animation goes through the scheduler of 3.8 (`ui/motion.rs`): `Motion::value`,
  `Motion::ambient` and `Motion::end_frame`, which asks for the next frame only while
  something is live. Never call `Ui::spinner` or `Context::request_repaint` for animation
  directly; repaints for layout causes keep their own calls.
- `visuals.text_cursor.blink = false`; `style.animation_time = base_ms`, and 0 in the
  reduced tier; `visuals.window_shadow` and `popup_shadow` set from `[elevation]`, or none.
- egui does not slow an unfocused window: the scheduler drops ambient registrations when
  the window is hidden or covered.
- The transcript is the virtual list: heights cached by cell version, width, theme and
  text scale; only visible cells are laid out; `LayoutJob`s cached per cell version.
- Icons and glyphs are tessellated once per size and colour and reused. Gradients are
  `Shape::gradient_rect` (two stops); there are no radial ones.
- A closed pane or a covered route is not laid out at all.
- Textures: the font atlas, and thumbnails of attached files within the budget of 5.26
  and 10.2 (none in low-memory mode).

**SwiftUI.**

- Each cell is its own observable object, so a streaming update re-evaluates one row.
- `LazyVStack` in the transcript and lists; no `GeometryReader` inside rows.
- `Material` only for the sidebar, the palette and popovers (3.7), opaque in low-memory
  mode and under "Reduce transparency". `.shadow` only on a raised surface's background
  shape. `.drawingGroup` is not needed and not used.
- `withAnimation` and the springs of `Look.spring(_:)` for the interactions of 3.8; no
  implicit animation on transcript and status updates.
- The ambient indicator is a `CALayer` animation the render server runs; a `TimelineView`
  exists only inside the launch overlay. When the window is covered or minimised, the app
  tells the host to stop sending updates.

### 10.5 Checks

`--self-test` on both apps (12.4) reports, and fails on: frames or host updates in two
idle seconds, for each of: the workspace with the composer focused, the terminal view,
the model manager with a paused download, the settings page, the Usage page, the
workspace while a background session runs a scripted turn (allowed: state changes only),
and these two:

- `settle`: toggle a pane, show the pill, hover a row, wait `settle_ms`, then count two
  seconds: 0. (Today the case toggles the inspector; the pill and the hover join with
  their lanes.)
- `launch`: the intro ends within 2200 ms (`launch_ms`), leaves `Motion::live() == 0`
  (`launch_live`), and `first_frame_ms` is no worse than the recorded figure by more than
  10 ms.

Also: text layouts a second during a scripted stream (`stream_layouts_per_s`, at most 30;
frames stop within `settle_ms` of the stream's end) and redraws during a scripted read (at
most 4); the number of shadows drawn in low-memory mode (0); memory with one session; time
to the first frame. A run in the reduced tier draws no animation frame. The report's
fields are `low_view::selftest::Report` (`docs/app-perf.md`).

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
| E4, M4 | The composer's placeholder and buttons match the tables of 5.17 for every situation. Enter, Shift+Enter, Up, Tab and Esc behave as specified. Completion opens on `/` and `@`, filters, inserts. Each approval button and key sends the exact `Op`; the approval keys do nothing while the composer has focus and text. The status line's text matches 5.18 for each phase. The meter's state and label change at `warn_at` and `compact_at`. Diff line numbers are right on fixtures; the one-number form is used below 560 (`diff_one_number_below`; it was 420 before the D1 design pass). |
| E5, M5 | The Changes list follows `changes`. Selecting a file sends `file_diff`. Revert sends `revert_file` after confirmation; "Revert all" sends one per file. The reviewed mark clears when the file changes. The rewind dialog sends `rewind_preview`, shows its files, and sends `rewind` with the flags of the chosen radio; it is disabled during a turn. The Context tab's numbers equal the meter fixture; the compaction popover contains the formatted re-read time. |
| E6, M6 | Each path of step 2 reaches the end with the expected effects through fakes: a pull job started; a key stored and tested; a server detected and a model chosen. "Continue" and "Start" are enabled exactly as 6.3 says. Every job event maps to the stated download state. Skipping leads to the workspace with the banner. |
| E7, M7 | For every row of 6.4, changing the control issues the stated key and value (one table-driven test). An invalid rule shows the parser's message. A shortcut already in use shows the conflict. Search dims and highlights. Choosing a theme changes the look. |
| E8, M8 | The overview fixture yields the expected outline of Installed, Catalog, Downloads and Running. Fit-bar segment widths equal `round(part / budget * width)`. Verdicts map to the three chips. Each download state of 6.5 follows from its job events. Buttons start, pause, cancel and remove through the right calls. The sidebar foot follows jobs and servers. |
| E9, M9 | The shared fuzzy vectors pass. The palette's groups, order and limits for the queries "", "com", ">th" and "/co" equal the expected lists. The switcher orders by recent use. A notification is produced once per change of state and never for the session on screen. |
| E10, M10 | F2 and the header control switch the view and back, mid-turn, keeping the draft. Every G key of 7.1 is taken by the app and every other key reaches the terminal program (one table-driven test). The grid size for an area and a cell size follows 6.2. While the terminal view is on, the inspector's Changes, Plan and Context still follow the session. |
| X1 | Both apps produce the expected outline for each of the six mockup screens from the shared fixture, so their structure is the same (the rules below). The palette's results on the palette screen equal `tests/fixtures/ui/palette.json`. `--self-test` reports zero frames (egui) or updates (macOS) in two idle seconds for each case of 10.5, stays within the redraw limits, draws no shadow in low-memory mode, and prints memory and first-frame time, which are recorded in `docs/app-perf.md`. |
| D1 (design pass: Review and the frame) | `wrap_code`, `word_marks`, `hunk_label`, `summary_short` and `ReviewWidth` equal `diff-wrap.json`, `diff-words.json`, `review-labels.json` and `review-message.json` in Rust and in the Swift ports. A text-narrated step is titled by its calls; a note without calls is a note row; `elapsed` says hours in words. A window opened at 800 shows one pane. The Review totals come from `FileChangeSummary.hunks`. The Mac's inspector item is 300 to 640 opening at 360, the sidebar's 216 to 420 opening at 264; a double click restores the default; the saved width is the drawn width. No Review row is wider than its column at 300, 360, 480 and 640, and egui's rows wrap and never clip at the same widths. Esc keeps a comment's text. One-sided hunks are one column in split; egui's review mode has a rail from 720. The header's controls are at the chat column's trailing edge with the inspector open and closed, with one sidebar toggle on every route. A focused card does not light its buttons' focus rings; the approval buttons flow at 430. The Review outline equals 8.3's. `--self-test` (both apps) passes its `review` case: `inspector_min` 300, `inspector_max` 640, and a width that moved by the 200 pt it was dragged, with `idle_2s` 0. |

**Captures (D1 and later design rounds).** Each app renders its key screens to PNG in the
repository: `LowApp --screens DIR` on the Mac, and an ignored egui test
(`crates/low-app/tests/screens.rs`). Each design round re-captures the set and checks it
against its wireframes: an inspector of 360 and a sidebar of 264 in every full-window
capture; no truncated file name; no clipped line; no progress ring in Review; no text under
the header; one sidebar toggle; no focus ring on a card's buttons; no step that repeats the
prose above it; and, in light theme, added lines clearly tinted.

**Parity outlines (X1).** The six screens are `workspace`, `terminal`, `onboarding`,
`settings-providers`, `models` and `palette`. Their state is built once, in
`low_view::fixtures` (the egui tests draw it), and written in bridge form by `low-bridge`'s
`ui_fixtures` example to `tests/fixtures/ui/screens/<screen>.jsonl` (the macOS tests replay
it; a golden test keeps the files equal to the generator). What the user does on a screen
(opening the inspector on Review, the terminal view, the palette, a route) is not a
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
  down: queued messages, the composer's plan shelf, its text, its controls, the status line, the context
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
| Model inspector tab, "Input tokens" (6.1.5) | All the input the model took: uncached input, cache reads and cache writes (`Usage::prompt_total`), then "· {n} cached". |
| Context categories (6.1.5, 5.18) | System prompt, Tool definitions, Memory and summary, Pinned notes, Your messages, Replies, Reasoning, Tool results, Images, Attached files. |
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
| A sub-agent that hit a limit | Its result ends with one marker: "[stopped: step limit of {n}]", "[stopped: time limit of {s} s]", "[stopped: token limit of {n}]" or "[stopped: interrupted by the user]". With parallel sub-agents also "[stopped: this turn's sub-agents reached their token limit of {n}]" (time, cost) and "[stopped by the user: do not start it again unless asked]"; one never started says "This sub-agent was not started: …" (`subagent::Limit`). |
| An approval asked by a sub-agent | The approval card's question starts with "From the sub-agent: ", then the sub-agent's task. |
| An MCP server that changed its tools | Notice: "server `{name}` changed its tools; this session uses the new list after /compact or /clear". Shown once per change. |
| Settings › MCP servers, card states | "Ready", "Needs trust", "Turned off". Controls are named "Enabled", "Key for {server}", "Tools ({n})", "Refresh tools", "Set key…", "Remove key", "Show log" / "Hide log"; on macOS also "Project". |
| Default mode (6.6) | "Auto mode is offered when the sandbox is on and its check passes; otherwise only when LOW is started with --dangerously-auto." |
| Check for updates | See the General row in 6.6: "Check now" only, never on a timer. Then the update area of About (6.4): "LOW {X} is available.", "Downloading LOW {X}…", "Checking the download…", "Getting LOW {X} ready…", "LOW {X} is ready. Restart LOW to finish.", "It is also installed when you quit.", "Could not update: {reason}", and the toast "Updated to LOW {X}." |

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

### 12.8 Settled in the finish round

| Where | Words |
|---|---|
| The new-session state (5.17, 6.12) | No profile choice (since the one-profile round): LOW works the same for every task. A new session is a draft until something is said in it, and leaving it discards it, in both apps. |
| A queued message (5.17) | "Send now" steers the running turn with it (`queued.send_now`); the user cell it becomes is marked steered. ⇧⌘I (Ctrl+Shift+I) was "Attach an image" (`composer.attach_image`) with a vision model. |
| The Review tab's changes pill (D2-18) | "1 file changed · Show", "3 files changed · Show"; named the same (8.3, `{files} changed · Show`). |
| The model detail panel | Its close is "Close details" in both apps (the Mac said "Close the details"). |
| A settings row's info button (D2-11) | Named "About {label}", the row's label ("About Theme"); the Mac said "More about this setting". |
| The sidebar foot's transfers row | Named "Downloads"; its value is the count and the share done, "2 downloads, 62 percent". |
| An image chip's close | Was "Remove image" (the Mac used "Take back"); with attachments a tile's close is "Remove {file name}" (5.26). |
| Models › Activity, empty | "No activity yet", then "Downloads, model loads and benchmarks appear here." |
| A model card's meta | Ends "· default" for the default model. |
| Settings › Providers, a card's state | "Connected · tested today, 420 ms", "Not working · the last test failed yesterday", "Never tested", "No key", from the last key test. |
| The composer's model picker | Recent models first, then each provider's under its heading, with the host's hints ("Local · 118 tok/s"). |
| The terminal's plan line | "todo 3/5 · ◐ <the step in progress>", fitted as the queued row is. |

**Behaviour.**

- The transcript keeps its scroll state under its own scope's id, so the inspector opening
  or closing beside it neither moves it nor brings in the jump pill; the `settle` case
  holds still (`idle_2s` 0).
- Switching sessions on the Mac (`switch_ms`, and back, `switch_back_ms`) and opening
  Review cold (`review_open_ms`) are measured by the self-test against the real host
  (`LOW_HOST_BIN`); the limit is 150 ms, the target for the return 60 ms. The figures are
  in [app-perf.md](../app-perf.md).
- Every outline of `tests/fixtures/ui/outline-*.txt` is checked in both apps;
  `outline-paused.txt` is empty.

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
5. **The mark.** Closed: the owner's mark (two bars and a light) is traced into
   `docs/design/brand/mark.toml`, and the application icon is drawn from it (3.9).
6. **Finished steps fold by default** to one titled line. People who want every step can
   change "Tool steps". Is folded the right default? (5.20)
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
11. **Left out**: staging and committing, search inside a conversation, reordering by drag,
    translations and right-to-left layout. Scheduled: reverting single hunks (the Review
    tab, wave F3); steering a running turn and images in messages (F5).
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
