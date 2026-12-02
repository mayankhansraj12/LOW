# Permissions

Before a tool call runs, LOW checks it against the session's **mode** and your **rules**.
The answer is one of three: it runs, it is refused with a reason the model reads, or LOW
asks you. This page covers the order of the checks, what each approval choice grants, how
shell commands are read, and the fifth mode, **Allow everything**. The rule syntax and
where rules live (`config.toml`, a project's `.low/settings.toml`) are in
[config.md](config.md#permissions).

## The order

1. **Credential stores** are never touched, in any mode: `~/.ssh`, `~/.aws`, `~/.gnupg`,
   `~/.config/gcloud`, `~/.kube`, `~/.docker`, the keychain, `~/.netrc`.
2. **Your `deny` rules** refuse the call.
3. **Leaving the sandbox** (`bash` with `outside_sandbox`, when the OS sandbox is on) asks,
   every time.
4. **Your `ask` rules** ask, every time, whatever was allowed before.
5. **Your `allow` rules**, and what you allowed in this session, let the call through.
6. Otherwise the **mode** decides.

A command's rules are checked against the whole command and against each part of it, so
the rule `bash(git push*)` also catches `cd app && git push`.

| Mode | Edits in the project | Commands | `fetch` | MCP tools | Reads outside the project |
|---|---|---|---|---|---|
| Plan | refused | read-only ones only | ask | refused unless a rule allows them | ask |
| Ask (default) | ask | read-only ones run; the others ask | ask | ask | ask |
| Accept edits | run | as Ask | ask | ask | ask |
| Auto | run | run, unless flagged | run with `--dangerously-auto`, else ask | as `fetch` | run |
| Allow everything | run | run, flagged ones too, except what cannot be undone | run | run | run |

Edits outside the project (and the folders added with `add_dirs`) are refused in every
mode. A flagged command (below) asks in every mode but Allow everything, and is refused in
Plan.

Every session follows the same table, whatever it works on: there is no folder of its
own that a session writes in without asking (the Research profile of earlier versions
had one, `notes/`; it is gone). `read`, `recall` and `skill` only read, and the
provider's web search, which LOW does not run itself, is offered or not for the whole
conversation ([context.md](context.md)): a `deny = ["web_search"]` rule turns it off.

## What an approval grants

An approval offers only what fits the request. Every request offers **once**. An ordinary
request also offers:

- **This pattern, for this session.** The rule the request names, such as
  `bash(cargo test*)` or `edit(src/a/**)`. A command with several parts carries one rule
  per part that is not allowed yet, and choosing this grants all of them, so
  `cargo build && cargo test` asks once.
- **Every call of the tool, this session.** For an edit, every edit and every new file
  (`edit` and `write`); for an MCP tool, every tool of its server (`mcp(tracker)`); for
  `bash` or `fetch`, every call of it.
- **This pattern, for this project.** The same rules, saved in the project's
  `.low/settings.toml`, and allowed for this session at once.

When no rule fits the request (a URL LOW cannot read a host from, a command whose first
word is not plain text), "this pattern" is not offered.

Some requests are **asked every time** and offer only "once". The line under the card's
header says why:

- a flagged command: "Asked every time: runs as administrator";
- a read outside the project, or of an `.env` file;
- leaving the sandbox: "Asked every time: runs outside the sandbox";
- your own `ask` rule: "Your rule `bash(git push*)` asks every time".

Nothing you allow for the session lets these through without asking. An older client that
answers "for the session" to such a request gets "once" and a notice; LOW never widens it
to the whole tool.

What you allow for the session is written to the session's log, so a session that
hibernates or is resumed allows it again. Sub-agents get the session's grants, and what you
allow for one is allowed for the session too.

The session's rules decide every sub-agent's request. Before a request reaches you it is
checked against the rules as they are now, so a rule you granted since the sub-agent
started answers it without asking. When several sub-agents run at once, "for this
session" (or "every call of the tool, this session", or "for this project") also answers
the other sub-agents' matching requests that already wait: they leave the queue at once.
A request asked every time is still asked for each sub-agent ([agents.md](agents.md#approvals)).

An `edit` rule covers new files as well: `edit(src/a/**)` lets `write` create
`src/a/new.rs`. A `write` rule covers only `write`.

An `.env` file is read only with a rule whose pattern names it, such as `read(.env)` or
`read(**/.env*)`. A bare `read` rule, or `read(**)`, is not enough.

## How a command is read

LOW splits a command on `&&`, `||`, `;`, `|`, `&`, parentheses and new lines, and reads
each part on its own.

- **Heredocs.** The body of `<<EOF` (also `<<-EOF`, `<<'EOF'`, `<<"EOF"`) is skipped to its
  terminator and kept with its command: it is data, not commands. A body fed to a shell
  (`bash <<'EOF'`) is read as commands. An unquoted body's `$(…)` runs, so it is read too.
- **Inline scripts.** An interpreter given its program inline, with a heredoc, `-c` or
  `-e` (`python3 - <<'EOF'`, `python3 -c '…'`, `node -e '…'`), runs an inline script: never
  read-only, and its rule is `bash(python3 *)`, which allows the next script as well.
- **Substitutions.** The commands inside `$(…)`, backticks and `<(…)` are read as parts of
  their own, up to three deep. `git commit -m "$(cat <<'EOF' … EOF)"` is a `git commit` and a
  `cat`. Only a substitution LOW cannot read, nested deeper, or one that names the program
  to run, is flagged.
- **A shell's `-c`.** The script of `bash -c '…'`, and what `eval` runs, are read as
  commands.
- **Neutral parts** need no rule: `cd`, `pushd` and `popd` inside the project, `export
  NAME=…`, `set -…`, `true` and `:`. `cd sub && npm test` asks only about `npm test`, and
  `bash(npm test*)` then allows it. A `cd` out of the project is not neutral, nor is setting
  a variable that changes which program runs (`PATH`, `LD_*`, `DYLD_*`, `BASH_ENV`, `IFS`
  and a few more): `PATH=./bin npm test` asks even with `bash(npm test*)` allowed.
- **Read-only parts** (`ls`, `cat`, `grep`, `git status`, `git log` and the like, without
  a redirection that writes a file) need no rule either, so `ls && cargo test 2>&1 | tail`
  needs only `bash(cargo test*)`.
- **Prefixes.** `RUST_LOG=debug cargo test` is matched as `cargo test`. `sudo`, `env`,
  `nice`, `nohup`, `time`, `timeout` and `xargs` are looked through, so what they run is
  read too.
- **Comments** (`# …` at the start of a word) are skipped.

### Flagged commands

These are flagged: running as administrator (`sudo`, `doas`, `su`, `pkexec`); piping a
download into a shell; deleting broadly (`*`, `.`, `..`); deleting recursively outside the
project; writing or pointing outside the project (`/tmp` is fine); searching the whole
disk; `chmod -R`, `chown -R`; `git push --force`; `dd`; and a command LOW cannot parse.

A short set **cannot be undone**. It asks in every mode, Allow everything included, and
Plan refuses it:

- `rm` of `/`, the home folder or a folder above it, or of everything (`*`) in one of
  them (`rm -rf ~`, `rm -rf /*`, `cd / && rm -rf *`), and `find` deleting from one of
  them (`find ~ -delete`, `-exec`);
- `mkfs` (and `mkfs.*`), `dd` to a device (`of=/dev/disk4`), `diskutil`, `fdisk`,
  `parted`;
- `shutdown`, `reboot`, `halt`, `poweroff`.

They are caught inside substitutions, `bash -c` scripts and behind `sudo` as well.

## Allow everything

The fifth mode, `allow-all` (also `bypass`, `yolo` on the command line and in `/mode`).
It runs every edit inside the project, every command (flagged ones included), `fetch`, MCP
tools and reads outside the project without asking. What still stops or asks:

| Guard | In Allow everything |
|---|---|
| Credential stores | Refused, as always |
| Your `deny` rules | Refused |
| Your `ask` rules | Still ask |
| Edits outside the project | Refused |
| The OS sandbox, when on | Commands still run inside it; leaving it still asks |
| What cannot be undone (above) | Still asks |
| Pre-tool hooks | Still run, and can block |
| Questions and plan approvals | Still shown: they are not permissions |

**Choosing it.** It is the last item of the mode picker, in the palette and in
`/mode allow-all`, never in the Shift+Tab cycle. The first time in a project, a dialog says
what still stops or asks; your answer is kept per folder in `<state>/acks.toml`, and
Settings › Permissions › "Forget confirmations" clears them. The engine changes the mode
only for a confirmed project; the model has no tool that changes it.

**How long.** The session, in this run of LOW. The mode is never written to the session's
log, so a resumed session starts in the default mode; a session that hibernates and wakes
keeps it. It can never be the default: `permissions.default_mode = "allow-all"` is a
config error. Sub-agents run in it too.

**Headless.** `low -p` cannot show the dialog: `low -p --mode allow-all` needs
`--dangerously-allow-all`, which also implies `--dangerously-auto`. What still asks is
refused there, with the reason, and the run exits with status 2.

**What you see.** Each call a lower mode would have asked about says "allowed by mode" on
its row. The turn ends with one notice: "Allow everything: 14 actions ran without asking,
2 of them flagged (runs as administrator; writes outside the workspace)".

## Output

`bash` output reaches the model and the apps as text: colour and cursor escapes, window
titles and links are taken out, and a line a progress bar redraws with `\r` keeps its last
state.
