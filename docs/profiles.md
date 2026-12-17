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
| Tools | all of them: files, commands (with background commands), `fetch`, the provider's web search where the model, `[tools] web_search` and `[providers.<id>] web_search` allow it ([web-search.md](web-search.md)), sub-agents (`task`, [agents.md](agents.md)), `todo`, `ask`, `recall`, and `skill` when there are skills ([skills.md](skills.md)) |
| Starts in | your default mode (`[permissions] default_mode`) |

The rules in its prompt are the same for every task: look before answering, edit in
small exact steps, cite evidence by its handle, `path:line` or a page's address, and
say what changed in the file's own terms (a function, a section, a row).

The prompt for cloud models also says how to work a task through:

- Understand the request first: the result wanted, each requirement, and how to tell it
  is met. Plan work with several parts with `todo`.
- Do the whole task, not a first draft or a description of what could be done, and aim
  for what a careful professional would deliver.
- Hand independent parts to sub-agents (`task`), started together in one step.
- Check the result before saying it is done: run it and its tests, open what was made
  and compare it with the request. Look at what is meant to be seen: `read` shows an
  image file as the image, and a video is checked from frames and its properties. Fix
  what falls short and check again.
- When something fails, find out why and try another way.
- The last answer says what was done, how it was checked and what is left.

The prompt for local models has one line of it: check the result against what was asked
and fix what is missing before saying it is done. A sub-agent checks that its report
covers every part of its task.

The full prompt's first part is about 1,060 tokens (it was about 680 before this
guidance); the lean one about 420, the sub-agents' about 300 and 145.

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

A file in `<config>/profiles/<id>.toml` (`~/.config/low/profiles/` on macOS and Linux;
[files.md](files.md)) adds a profile with that id. The id is lower-case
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
  assistant…"; a prompt that starts with "You " stays as written. The rest of the prompt
  is LOW's own. Without it the profile speaks as LOW does.
- `default_mode` is the mode its sessions start in (`plan`, `ask`, `accept-edits`,
  `auto`), unless `--mode` or the app asks for another. Without it, sessions start in
  `[permissions] default_mode`. `auto` needs the OS sandbox ([sandbox.md](sandbox.md)).
- `tools` names the built-in tools it offers; leave it out for all of them. The names are
  `ask`, `bash`, `edit`, `exit_plan`, `fetch`, `glob`, `grep`, `read`, `todo` and
  `write`; add `"web_search"` to keep the provider's web search and `"task"` to keep
  sub-agents. `recall` always comes, and so does `skill` when there are skills.
  `bash_output` and `bash_kill` (background commands) come by themselves wherever `bash`
  does, so the list need not name them; named without `bash`, they are not offered.
  Sub-agents never get them ([agents.md](agents.md#background-commands)). MCP servers'
  tools are not affected by this list ([mcp.md](mcp.md)).
- `memory` names extra memory files, relative to the session's folder and inside it, read
  after `LOW.md` and the others ([context.md](context.md#keeping-things-in-view)).
- `skills` names the skills it offers; leave it out for all of them.

To use one:

- `low --profile writer` starts a session as it, in the terminal or with `low -p`. An id
  no profile has is an error that lists the ids there are ([cli.md](cli.md)).
- `[profiles] default = "writer"` in `config.toml` makes new sessions start as it, in the
  terminal and in the apps. A default that names no profile falls back to LOW.

A session keeps the profile it started with, also when it is resumed. A profile file
that is gone falls back to LOW.

## What it costs

The first part of the system prompt is the profile's own text, the same for every
project and day, so each profile has one cache entry that all its sessions share.
Changing a profile file changes that text for new sessions only.
