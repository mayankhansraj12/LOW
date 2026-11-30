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

Without a `name`, the skill takes its folder's name. Other files the instructions refer
to can sit in the same folder; the model is told where it is.

## Where LOW finds them

- `<config>/skills/<folder>/SKILL.md`: your own, in every session.
- `.low/skills/<folder>/SKILL.md` in a project: only when you trust the project, as with
  its hooks and MCP servers ([trust.md](trust.md)). A cloned repository's skills are not
  read until then.

When a name is in both places, yours wins. `[skills] disabled = ["release-notes"]` in
`config.toml` leaves a skill out, and a profile can name the skills it offers
([profiles.md](profiles.md)).

`/skills` in the terminal lists what a session offers, and the apps list them in Settings.

## How the model uses them

The system prompt carries the index, one line per skill sorted by name:

```text
Skills: when a task matches one, load its instructions with the `skill` tool first.
- release-notes: Write release notes from the commits since the last tag
```

The index is fixed for the session, so a skill added on disk shows in the next session.
The `skill` tool returns a skill's instructions as a tool result, so loading one only adds
to the conversation and keeps the cached part as it was.
