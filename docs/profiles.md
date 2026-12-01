# Profiles

## LOW works the same for every task

There is one way of working, and nothing to choose before you start. The same LOW
works on code, on documents and data, and on research: it reads, edits and runs things
in the session's folder, and when a question needs sources it searches the web, reads
the pages and cites them. A new session is ready to type in.

LOW's one built-in profile, `low`, is that way of working:

| | |
|---|---|
| Who the prompt says LOW is | "an AI agent that works in the user's folder through tools: on code, documents, data and research, and that finds, reads and cites sources when a question needs them" |
| Tools | all of them: files, commands, `fetch`, the provider's web search where the model and `[tools] web_search` allow it, sub-agents (`task`), `todo`, `ask`, `recall`, and `skill` when there are skills ([skills.md](skills.md)) |
| Starts in | your default mode (`[permissions] default_mode`) |

The rules in its prompt are the same for every task: look before answering, edit in
small exact steps, cite evidence by its handle, `path:line` or a page's address, and
say what changed in the file's own terms (a function, a section, a row).

Earlier versions had three built-in profiles, Code, General and Research. They are this
one now:

- A session saved as `code`, `general` or `research` resumes as LOW, quietly.
- `[profiles] default = "general"` (or `code`, `research`) in `config.toml` means LOW.
- `low --profile code|general|research` runs as LOW, without a word.
- Research's folder for notes is gone: LOW writes where the permission mode lets it, as
  in any session ([permissions.md](permissions.md)).

The first part of the system prompt changed with this, once: an existing session's next
request reads its cached prefix afresh ([caching.md](caching.md)).

## Advanced: your own profiles

If you want a session that works differently, for example one that only reads, or that
speaks as a writing assistant, you can write a profile of your own. There is no control
for it in the apps; you use it from the terminal or `config.toml`.

A file in `<config>/profiles/<id>.toml` adds a profile with that id. The id is lower-case
letters, digits and `-`, and cannot be `low` or one of the earlier built-ins (`code`,
`general`, `research`). Every key is optional; a file with an unknown key, or one that
does not parse, is left out.

```toml
name = "Writer"
about = "Drafts and edits prose in Markdown"
prompt = "LOW, a writing assistant that works on the documents in this folder"
default_mode = "accept-edits"
tools = ["read", "glob", "grep", "edit", "write", "todo", "ask"]
memory = ["STYLE.md"]
skills = ["release-notes"]
```

- `name` and `about` say what it is (`profiles.list` on the wire lists them).
- `prompt` is who LOW is: "LOW, a writing assistant…" becomes "You are LOW, a writing
  assistant…". The rest of the prompt is LOW's own. Without it the profile speaks as
  LOW does.
- `default_mode` is the mode its sessions start in (`plan`, `ask`, `accept-edits`,
  `auto`).
- `tools` names the built-in tools it offers; leave it out for all of them. Add
  `"web_search"` to keep the provider's web search and `"task"` to keep sub-agents.
- `memory` names extra memory files, relative to the session's folder, read after
  `LOW.md` and the others.
- `skills` names the skills it offers; leave it out for all of them.

To use one:

- `low --profile writer` starts a terminal session as it. An id no profile has is an
  error that lists the ids there are.
- `[profiles] default = "writer"` in `config.toml` makes new sessions start as it, in the
  terminal and in the apps.

A session keeps the profile it started with, also when it is resumed. A profile file
that is gone falls back to LOW.

## What it costs

The first part of the system prompt is the profile's own text, the same for every
project and day, so each profile has one cache entry that all its sessions share.
Changing a profile file changes that text for new sessions only.
