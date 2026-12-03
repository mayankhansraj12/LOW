# Skills

A skill is a folder of instructions for one kind of task: how to write the release notes,
how this project names things. The model sees a one-line index of the skills and loads one
when a task matches it.

## Writing one

A skill is a folder with a `SKILL.md`. Its front matter names and describes it, and the
rest is the instructions:

```markdown
---
name: release-notes
description: Write release notes from the commits since the last tag
---
List each commit since the last tag, grouped by area. Lead with what users will notice.
```

- Without a `name`, the skill takes its folder's name.
- The `description` is what the index shows. It is read as one line, and one longer than
  200 characters is cut with "…". Write it so the model can tell when the skill applies.
- Other keys in the front matter are ignored, and quotes around a value are dropped.
- A folder without a readable `SKILL.md` is not a skill.

Other files the instructions refer to can sit in the same folder; the model is told
where it is.

## Where LOW finds them

- `<config>/skills/<folder>/SKILL.md`: your own, in every session. `<config>` is
  `~/.config/low` on macOS and Linux and `%APPDATA%\low` on Windows ([files.md](files.md)).
- `.low/skills/<folder>/SKILL.md` in the session's folder: only when you trust the
  project ([trust.md](trust.md)). A cloned repository's skills are not read until then.

When a name is in both places, yours wins. `[skills] disabled = ["release-notes"]` in
`config.toml` leaves a skill out of every session, and a profile can name the skills it
offers ([profiles.md](profiles.md)). `[skills]` belongs in `config.toml`; a project's
settings files cannot set it.

## Seeing and switching them

- `/skills` in a terminal session lists what that session offers.
- Settings › Skills in the terminal (`/settings skills`, or `low settings skills`) lists
  the skills found, each marked as yours or the project's. Space or Enter switches one on
  or off, which writes `[skills] disabled`; `o` shows its folder.
- The apps list them with a switch each that writes the same key: the LOW app in
  Settings › General, the Mac app in Settings › Context.

## How the model uses them

The system prompt carries the index, one line per skill sorted by name:

```text
Skills: when a task matches one, load its instructions with the `skill` tool first.
- release-notes: Write release notes from the commits since the last tag
```

The model then calls the read-only `skill` tool with the skill's name. It returns the
instructions after the front matter, followed by the folder the skill is in. Because it
comes back as a tool result, loading a skill only adds to the conversation and keeps the
cached part as it was.

The skills are found when a session starts, and the index is fixed for the context epoch
([context.md](context.md#append-only-epochs)): a skill added on disk shows in the next
session, and a change to `[skills] disabled` reaches an open session at its next epoch
(after a compaction, `/clear` or a model change). With no skills there is no index and no
`skill` tool. Sub-agents get neither ([agents.md](agents.md)).
