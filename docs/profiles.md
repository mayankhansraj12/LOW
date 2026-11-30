# Profiles

A profile says what a session is for. It sets who the system prompt says LOW is, the
rules that fit the work, the tools the model gets, the mode the session starts in, and
any skills and memory files it brings. You choose it when a session starts, and it stays
for the whole conversation: like the model, it is part of what the provider caches.

## The built-in profiles

| Profile | LOW is | Tools | Starts in |
|---|---|---|---|
| Code (the default) | an AI agent that works in your project, on code and files | all | your default mode |
| General | an assistant for the files in this folder: documents, data, notes and scripts | all | Ask |
| Research | a research assistant that finds, reads, compares and cites | `read`, `glob`, `grep`, `fetch`, web search, `todo`, `ask`, `task`, and `write` for its notes | Plan |

Research changes none of your files. It writes only under `notes/` in the session's
folder, and there it writes without asking even in Plan mode ([permissions.md](permissions.md)).

Every profile also gets `recall`, which reads an earlier message or tool result back by
its handle, and `skill` when there are skills ([skills.md](skills.md)).

## Choosing one

- In the apps, pick it in the new-session view.
- In the terminal, `low --profile research`.
- `[profiles] default = "general"` in `config.toml` sets what new sessions start with.

A resumed session keeps the profile it was started with.

## Your own profiles

A file in `<config>/profiles/<id>.toml` adds a profile with that id. The id is lower-case
letters, digits and `-`, and cannot be a built-in's. Every key is optional; a file with an
unknown key, or one that does not parse, is left out.

```toml
name = "Writer"
about = "Drafts and edits prose in Markdown"
prompt = "LOW, a writing assistant that works on the documents in this folder"
default_mode = "accept-edits"
tools = ["read", "glob", "grep", "edit", "write", "todo", "ask"]
memory = ["STYLE.md"]
skills = ["release-notes"]
```

- `name` and `about` are what the lists show.
- `prompt` is who LOW is: "LOW, a writing assistant…" becomes "You are LOW, a writing
  assistant…". The rest of the prompt is the Code profile's. Without it the profile
  speaks as Code does.
- `default_mode` is the mode its sessions start in (`plan`, `ask`, `accept-edits`,
  `auto`).
- `tools` names the built-in tools it offers; leave it out for all of them. Add
  `"web_search"` to keep the provider's web search and `"task"` to keep sub-agents.
- `memory` names extra memory files, relative to the session's folder, read after
  `LOW.md` and the others.
- `skills` names the skills it offers; leave it out for all of them.

## What it costs

The first part of the system prompt is the profile's own text, the same for every
project and day, so each profile has one cache entry that all its sessions share.
Changing a profile file changes that text for new sessions only.
