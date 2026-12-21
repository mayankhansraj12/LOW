# Permissions

Before a tool call runs, LOW checks it against the session's **mode** and your **rules**.
The answer is one of three: it runs, it is refused with a reason the model reads, or LOW
asks you. This page covers the order of the checks, what each approval choice grants, how
shell commands are read, and the fifth mode, **Allow everything**. Where rules live
(`config.toml`, a project's `.low/settings.toml`) is in [config.md](config.md#permissions)
and [trust.md](trust.md).

You choose a session's mode with `--mode` on the command line, `/mode` and Shift+Tab in the
terminal, or the mode picker in the apps. `[permissions] default_mode` sets the mode new
sessions start in (`ask` unless you change it). It may be `allow-all`, in your `config.toml`
only (a project's settings file that sets it is refused); that applies only in a folder
where Allow everything was confirmed ([below](#allow-everything)).

## The order

1. **Credential stores** are never read or written by LOW's own tools (`read`, `write`,
   `edit`, `glob`, `grep`, and a command's `cwd`), in any mode (the list is
   [below](#credential-stores)). A shell command that names one is flagged "reads a
   credential store (SSH keys)"; the OS sandbox, when it is on, also keeps commands from
   reading them, except under Landlock ([sandbox.md](sandbox.md)).
2. **Your `deny` rules** refuse the call.
3. **Leaving the sandbox** (`bash` with `outside_sandbox`, when the OS sandbox is on) asks
   in every mode but Allow everything, whatever your `allow` rules say; its pattern can be
   allowed for the session ([below](#what-an-approval-grants)). In Allow everything it
   asks only for a command flagged with a risk that is asked every time (administrator, a
   credential store or saved passwords, a download piped into a shell, a script or program
   LOW cannot see, the registry, Windows settings, tasks and services, a command LOW
   cannot parse): the sandbox is what keeps those out, so leaving it asks once. With
   `[sandbox] always_ask_to_leave = true` it asks every time, in every mode, Allow
   everything included.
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
own that a session writes in without asking. `read`, `glob`, `grep`, `recall` and `skill`
only read. `ask`, `exit_plan`, `todo`, `task`, `bash_output` and `bash_kill` never ask; a
sub-agent's own calls are checked like any other. The provider's web search, which LOW does not run itself, is
offered or not for the whole conversation ([web-search.md](web-search.md)): a
`deny = ["web_search"]` rule turns it off.

## Rules

A rule is a tool's name, alone or with a pattern in brackets. A bare name covers every call
of the tool. `allow`, `ask` and `deny` in `[permissions]` hold rules, and `--allow` adds
one for a run.

| Rule | Matches |
|---|---|
| `*` | every tool |
| `bash(cargo test*)` | a command, or a part of one, that matches the pattern. `*` matches any run of characters, `/` included. |
| `read(src/**)`, `write(…)`, `edit(…)`, `glob(…)`, `grep(…)` | the paths the call touches, all of them. A relative pattern is matched against the path inside the project, written with `/` on every OS; a pattern that starts with `/` or `~/` against the full path. `*` stays inside one folder, `**` crosses folders. |
| `fetch(domain:docs.rs)` | URLs whose host is `docs.rs` or ends in `.docs.rs` |
| `fetch(https://docs.rs/*)` | URLs that match the pattern as written |
| `mcp`, `mcp(tracker)`, `mcp(tracker:create_*)` | MCP tools ([mcp.md](mcp.md#permissions)) |
| `web_search` | the provider's web search, in `deny` only, with no pattern |

Tool names are not case-sensitive. A rule that does not read (`bash(git push`, with no
closing bracket) is ignored. An `edit` rule also covers `write` (below).

`deny` and `ask` rules for commands also match each part as the shell reads it, so
quoting, wrappers and full paths don't get around them: `bash(git push*)` catches
`'git' push`, `\git push`, `nice -n 5 git push`, `env FOO=1 git push`, `sudo git push`,
`timeout 10 git push`, `xargs git push` and `/usr/bin/git push`. The wrappers taken off are
`nice`, `nohup`, `time`, `command` (not `command -v`), `builtin`, `exec`, `env` (its
assignments, and the command in `env -S '…'`), `stdbuf`, `ionice`, `timeout` and its
duration, `xargs`, `setsid`, `caffeinate`, `sudo`, `doas` and `pkexec`, with their options,
and leading `NAME=value` words. A rule that names a wrapper, such as `bash(sudo *)`, meets
it the same way (`nice 'sudo' rm x`). On macOS and Windows, whose disks ignore case,
they also match with the program's name in lower case (`GIT push`). Only the program word
changes: `git PUSH` is not `git push`. A part whose program is itself computed
(`$(echo git) push`, `$g push`), git's own options before its command (`git -C app push`)
and shell functions or aliases are not seen through; a deny list is a tripwire, and the OS
sandbox is what contains a command.

`allow` rules match the command as written, and the same command without its transparent
wrappers: `timeout` and its duration, `nice`, `time`, `nohup`, `stdbuf`, `command` (not
`command -v`) and `env NAME=value`. These run the same program with the same arguments and
rights, so `bash(cargo test*)` allows `timeout 120 cargo test` and `nice cargo test -p x`.
Each wrapper's options are read by its own table, as GNU and BSD spell them, so a value is
never taken for the program (`time -o make sh -c '…'` runs `sh`, not `make`). A wrapper
option the table does not know, or one that changes what runs or writes (`time -o FILE`,
`env -i`, `-u`, `-C`, `-P`, `-S`), makes the wrapper not transparent. Nothing else widens
an allow rule: quoting (`'cargo' build`), a full path (`/usr/bin/cargo build`), `sudo`,
`doas`, `xargs`, `exec`, `env`'s own options and a variable that changes which program runs
(`env PATH=… cargo build`, `RUSTC_WRAPPER=… cargo build`) keep `bash(cargo build*)` from
allowing the command.

### Credential stores

Under the home folder, on every OS: `.ssh`, `.aws`, `.azure`, `.gnupg`, `.config/gcloud`,
`.config/gh` (GitHub CLI's token), `.kube`, `.docker`, `Library/Keychains`, `.netrc`,
`_netrc`, `.git-credentials`, and the browsers' profiles, which hold saved passwords and
cookies: Chrome, Edge, Brave, Vivaldi, Chromium and Firefox, under `Library/Application
Support/` on macOS and `.config/` (Firefox: `.mozilla/firefox`) on Linux. `.npmrc` is not
on the list: npm reads its settings there. The OS sandbox, when it is on, also keeps
commands from reading LOW's own `credentials.toml` and sign-in state and other tools' token
files ([sandbox.md](sandbox.md)).

On Windows, also:

- under `%APPDATA%`: `gcloud`, `gnupg`, `Microsoft\Credentials`, `Microsoft\Protect`
  (DPAPI's master keys), `Microsoft\Vault`, `Microsoft\Crypto`, `GitHub CLI` and
  `Mozilla\Firefox\Profiles`;
- under `%LOCALAPPDATA%`: `Microsoft\Credentials`, `Microsoft\Vault`, and the `User Data`
  folders of Chrome, Edge, Brave, Vivaldi and Chromium;
- `%SystemRoot%\System32\config` (the registry's files).

On Windows the comparison ignores case. Programs that read saved passwords are flagged
"reads saved passwords" wherever they are named: `cmdkey`, `vaultcmd`,
`rundll32 keymgr.dll`, `netsh wlan show profile … key=clear`,
`reg save HKLM\SAM|SECURITY|SYSTEM`, `certutil -exportPFX`, `Export-PfxCertificate`,
`ConvertFrom-SecureString`, macOS's `security` (all but `list-keychains`,
`find-certificate` and its other harmless commands) and Linux's `secret-tool`.

### Rules on Windows shells

A session's shell decides how a command is read ([below](#how-a-command-is-read)). The
tool is `bash` in rules whatever the shell. In a cmd or PowerShell session:

- **Matching ignores case**, as Windows does: `bash(git push*)` matches `GIT PUSH`.
- **Each part is also read as the shell reads it**: quotes, `^` escapes, the program's
  folder and its `.exe`, `.cmd`, `.bat` or `.com` are taken off, PowerShell's aliases
  become the cmdlets they name (`rm`, `del`, `ri` are `Remove-Item`; `iex` is
  `Invoke-Expression`; `iwr`, `curl`, `wget` are `Invoke-WebRequest`), and `call`, `start`,
  `sudo`, `gsudo`, `&` and `.` are looked through. `deny` and `ask` rules meet that reading,
  so `bash(git push*)` catches `C:\Git\bin\git.EXE push`, `g^it push`,
  `& 'git' push` and `cmd /c "git push"`, and `bash(Remove-Item*)` catches `rm -r x`.
- **`allow` rules meet that reading too** (in POSIX they meet only the text as written):
  `bash(npm test*)` allows `npm.cmd test` and `& "C:\Program Files\nodejs\npm.cmd" test`.
- A program with a `\` in its path offers a rule: `.\gradlew.bat build` offers
  `bash(.\gradlew.bat build*)`. A `/x` after the program is a switch, so `rd /s /q build`
  offers `bash(rd*)`.

In a bash session (Git Bash included) rules match as above, with case kept.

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
word is not plain text), "this pattern" is not offered. A command behind a transparent
wrapper offers the wrapped command's pattern: `timeout 120 cargo test` offers
`bash(cargo test*)`.

Some requests offer **once, and this pattern for the session at most**: never every call
of the tool, never the project. The line under the card's header starts "For this session
at most":

- a flagged command that can be undone (`chmod -R`, `rm -rf *`, a path outside the
  project): this pattern is the exact command line, `bash-exact(chmod -R u+w build)`, with
  the call's `cwd` when it names one. The same line runs again without asking; any other
  line asks;
- a read outside the project: its folder, such as `read(/srv/data/**)`, or the file itself
  when the folder is the disk's root or holds your home folder;
- an `.env` file: the file itself, such as `read(/work/app/.env)`. On Windows neither read
  is offered for the session yet: it is asked once each time;
- leaving the sandbox: one `bash-outside(…)` rule per part of the command, such as
  `bash-outside(npm install*)`, and the exact line when the command is also flagged. Commands
  that match then leave the sandbox without asking for the rest of the session. These
  rules are kept apart from the others: `bash(npm install*)` never lets a command leave the
  sandbox, and `bash-outside(…)` in a config file does nothing.

"For this project" on such a request (from an older client) allows it for the session, with
a notice; nothing is saved.

Some requests are **asked every time** and offer only "once". The line under the card's
header says why:

- a flagged command LOW cannot see into or that runs with more rights: "Asked every time:
  runs as administrator". The same goes for piping a download into a shell, a program named
  by a substitution or a variable, an encoded script, `Invoke-Expression`, starting a
  program out of LOW's sight, a credential store or a program that reads saved passwords,
  the registry, Windows settings, tasks and services, and a command LOW cannot parse or that
  nests substitutions too deep;
- what cannot be undone ([below](#flagged-commands));
- leaving the sandbox in Plan mode, for what is asked every time anyway, or with
  `[sandbox] always_ask_to_leave = true`: "Asked every time: runs outside the sandbox";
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
Sub-agents that ask the same thing (the same tool with the same command or target) while one
of them waits share one request: you are asked once, and your answer, "once" or "deny"
included, goes to each of them. A sub-agent that asks the same after you answered "once" is
asked again ([agents.md](agents.md#approvals)).

An `edit` rule covers new files as well: `edit(src/a/**)` lets `write` create
`src/a/new.rs`. A `write` rule covers only `write`.

An `.env` file (`.env`, or a name that starts with `.env.`) is read without asking only
with a rule whose pattern names it, such as `read(.env)` or `read(**/.env*)`. A bare `read`
rule, or `read(**)`, is not enough. "This pattern" on its request allows that file for the
session. Allow everything reads it without asking.

## How a command is read

LOW reads a command as the session's shell does: bash and sh (Git Bash too), cmd, or
PowerShell (7 and Windows PowerShell 5.1 alike). In bash, it splits a command on `&&`,
`||`, `;`, `|`, `&`, parentheses and new lines, and reads each part on its own. cmd and
PowerShell are [below](#cmd-and-powershell).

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
  commands; so are `cmd //c '…'` and `pwsh -c '…'`, in their own dialects.
- **Neutral parts** need no rule: `cd`, `pushd` and `popd` inside the project, `export
  NAME=…`, `set -…`, `true` and `:`. `cd sub && npm test` asks only about `npm test`, and
  `bash(npm test*)` then allows it. A `cd` out of the project is not neutral, nor is setting
  a variable that changes which program runs or what it loads: `PATH`, `LD_*`, `DYLD_*`,
  `BASH_ENV`, `ENV`, `IFS`, `SHELL`, `ZDOTDIR`, `HOME`, `XDG_CONFIG_HOME`, every `GIT_*`
  (`GIT_EXTERNAL_DIFF`, `GIT_CONFIG_*`), `RUSTC`, `RUSTC_WRAPPER`,
  `RUSTC_WORKSPACE_WRAPPER`, `RUSTDOC`, `CARGO_BUILD_RUSTC*`, `CARGO_TARGET_*_RUNNER` and
  `_LINKER`, `CARGO_HOME`, `RUSTUP_*`, `NODE_OPTIONS`, `NODE_PATH`, `PYTHONSTARTUP`,
  `PYTHONPATH`, `PYTHONHOME`, `PERL5OPT`, `PERL5LIB`, `RUBYOPT`, `RUBYLIB`, `GEM_*`,
  `npm_config_*`, `JAVA_TOOL_OPTIONS`, `GOFLAGS`, `GOTOOLCHAIN`, the pagers and editors
  (`EDITOR`, `VISUAL`, `PAGER`, `MANPAGER`, `LESS`, `LESSOPEN`), `RIPGREP_CONFIG_PATH`,
  `DEVELOPER_DIR` and a few more. `PATH=./bin npm test` asks even with `bash(npm test*)`
  allowed, and `GIT_PAGER=… git log` is not read-only. `CARGO_TARGET_DIR`, `RUST_LOG`,
  `NODE_ENV`, `CI`, `LANG`, `LC_*`, `TZ` and the like only tune what runs.
- **Read-only parts** (`ls`, `cat`, `grep`, `git status`, `git log` and the like, without
  a redirection that writes a file) need no rule either, so `ls && cargo test 2>&1 | tail`
  needs only `bash(cargo test*)`. Also read-only: `ps`, `lsof`, `sw_vers`, `od`,
  `hexdump`, `strings`, `readlink`, the checksums (`shasum`, `md5`, `sha256sum`, …),
  `printenv`, a bare `env`, `mdls`; `sort` without `-o`, `-T` or `--compress-program`,
  `uniq` with one file, `tree` without `-o` or `-R`, `file` without `-C`, `less` and
  `more` without `-o`, `-O`, `-k` or a `+command`, `rg` without `--pre`; `sed` without
  `-i` or `-f` whose script only prints (no `w`, `r`, `e`, `a`, `i` or `c` command, no
  `s///w` or `s///e`); `awk` with only `-F` and `-v` whose program has no `system`,
  `getline`, `ARGV` or `ARGC`, no `|` but `||`, and no `>` inside an action (a `>` in a
  pattern compares: `awk '$3 > 5 {print $1}'` is read-only, `awk '{ if ($2 > 3) print }'`
  asks); `xxd` without `-r` (in any spelling) or an output file; `sysctl` without `-w` or
  `name=value`; `defaults read`; `plutil -p`; `ffprobe` with display options only
  (`-show_format`, `-show_streams`, `-v`, `-of`, `-select_streams`, `-show_entries`, …)
  on plain file paths (no `-f`, no protocol or URL, no `:` or `=` in an input);
  `diskutil list` and `info`, `fdisk -l` and `parted -l`; a well-known tool's version
  (`node --version`, `python3 -V`, `go version`, `ffmpeg -version`); and git's listing
  forms: `git -C dir`, `--no-pager` and `-P` before a read-only command, `stash list`,
  `branch` listing (no name to make, no `-d`, `-m`, `-c`, `-u`), `tag` listing, `config
  --get` and `--list`, `remote` and `remote -v`, `reflog` (not `expire` or `delete`),
  `worktree list`, `rev-list`, `cat-file`, `ls-tree`, `for-each-ref` and the like.
  `git diff --output=…`, `git grep -O` and `--open-files-in-pager` are not read-only in
  any spelling (bundled, `--outp=…`, `--open`), nor is `git -c …`.

  A recogniser is read-only only where it is sure, for GNU and BSD (macOS) tools alike:
  an option it does not know, an abbreviated long option, or a script GNU and BSD would
  read differently (a `sed` bracket expression holding the delimiter, a label with a
  blank) is not read-only. A program named by a path is read-only only from a system
  folder (`/bin`, `/usr/bin`, `/sbin`, `/usr/sbin`, `/usr/local/bin`, `/opt/homebrew/bin`):
  `./node --version` and `/tmp/x/cat` ask. Behind `xargs`, which adds arguments from its
  input, only programs none of whose options writes stay read-only (`grep`, `cat`, `head`,
  `wc`, `ls` and the like; not `find`, `sed` or `sort`). A string in an `awk` program
  that names a path is checked as a path.
- **Prefixes.** `RUST_LOG=debug cargo test` is matched as `cargo test`. `sudo`, `doas`,
  `pkexec`, `env`, `nice`, `nohup`, `time`, `timeout`, `xargs`, `stdbuf`, `exec`,
  `command` and `builtin` are looked through, so what they run is read too. Behind the
  transparent ones (`timeout`, `nice`, `time`, `nohup`, `stdbuf`, `command`,
  `env NAME=value`) the pattern offered is the wrapped command's ([above](#rules)).
- **Comments** (`# …` at the start of a word) are skipped.

### cmd and PowerShell

**cmd.** A line splits on `&`, `&&`, `||`, `|`, parentheses and new lines; `^` escapes
the next character and quotes hold `&` and `|`. `if … ( … ) else ( … )` and
`for … do` are looked through, and `for /f … in ('command')` runs its command. `@`, `call`
and `start` are looked through; `cmd /c "…"` and `powershell -Command "…"` are read as
scripts. A program named by a variable (`%X%`, `!X!`) is flagged "cannot tell which
program runs". `cd`, `cd /d`, `pushd` and `popd` are followed; `set NAME=…` is neutral
unless it sets `PATHEXT`, `COMSPEC` or a variable that changes which program runs (the
list above: `PATH`, `GIT_*`, …).

Read-only in cmd: `dir`, `type`, `where`, `findstr`, `find`, `more`, `tree`, `fc`, `ver`,
`whoami`, `hostname`, `echo`, a bare `set` and `cd`, and git's read-only commands.

**PowerShell.** Statements split on `;`, new lines, `|`, `&&` and `||`. Both kinds of
string, here-strings, the backtick, `#` and `<# … #>` comments are read as PowerShell
does. The commands inside `$( )`, `@( )`, `( )`, script blocks `{ }` and an expandable
string's `$( )` are read as parts of their own (a `$( )` up to three deep, blocks and parentheses up to 16). Aliases
become the cmdlets they name, and parameters match by any prefix, as PowerShell matches
them (`-Rec`, `-Fo`). `& $x` or `. $x` is "cannot tell which program runs". A script
given to `powershell -Command`, `pwsh -c`, `cmd /c`, `Invoke-Expression 'literal'`,
`Invoke-Command { }`, `Start-Process … -ArgumentList` or `-EncodedCommand` (decoded) is
read as commands; an encoded script that does not decode is flagged "runs an encoded
script". `$env:PATH = …` (and `PATHEXT`, `COMSPEC`, `PSModulePath`, and the variables listed
above, such as `$env:GIT_EXTERNAL_DIFF`) needs a rule.

Read-only in PowerShell: `Get-ChildItem`, `Get-Content`, `Get-Item`, `Get-ItemProperty`,
`Get-Location`, `Select-String`, `Test-Path`, `Resolve-Path`, `Split-Path`, `Join-Path`,
`Get-Command`, `Get-Help`, `Get-Member`, `Get-Date`, `Get-FileHash`, `Get-Process`,
`Get-Service`, `Measure-Object`, `Select-Object`, `Sort-Object`, `Where-Object`,
`Group-Object`, `Compare-Object`, `ForEach-Object { … }` (its block is read; `% Delete`
calls a method and is not), `Format-Table`, `-List`, `-Wide`, `-Custom` and `-Hex`,
`Out-String`, `Out-Null`, `Write-Output`, `Write-Host` and the other `Write-` cmdlets,
`ConvertTo-Json` and `ConvertFrom-Json`, and git's read-only commands. Never read-only: a
redirection that writes a file, `Out-File`, `Set-Content`, `Tee-Object`, `Add-Type`, or a
.NET call that is more than arithmetic and string work (`[IO.File]::Delete(…)`,
`(Get-Item x).Delete()`).

The temporary folder (`%TEMP%`, `$env:TEMP`) and `NUL` (`$null`) are fine to write in. A
path is read with `%VAR%`, `$env:VAR`, `$HOME` and `~` expanded.

### Flagged commands

These are flagged: running as administrator (`sudo`, `doas`, `su`, `pkexec`); piping a
download into a shell; deleting broadly (`*`, `.`, `..`); deleting recursively outside the
project; writing or pointing outside the project (`/tmp`, macOS's `/var/folders` and
`/dev/null` are fine); searching the whole disk (`find /`, `grep -r ~`, `du /Users`, ...);
`chmod -R`, `chown -R`; `git push --force` (or `-f`); `dd`; a command whose program is a
substitution; naming a credential store, or running a program that reads saved passwords
([above](#credential-stores)); and a command LOW cannot parse.

In cmd and PowerShell, also:

- running as administrator: `runas`, `sudo`, `gsudo`, `Start-Process -Verb RunAs`;
- a download piped into a shell: `iwr … | iex`, `irm … | iex`,
  `(New-Object Net.WebClient).DownloadString(…) | iex`; downloading with a system tool:
  `certutil -urlcache`, `bitsadmin /transfer`; `mshta http…`;
- deleting broadly: `del *`, `del /s`, `rd /s`, `rmdir /s` or `Remove-Item -Recurse` on
  `*`, `.` or `..`, or recursively outside the project; `robocopy /MIR` or `/PURGE`;
- ownership, permissions and attributes: `takeown`, `icacls` with `/grant`, `/deny`,
  `/reset`, `/setowner` or `/T`, `attrib /s`, `Set-Acl`;
- the registry: `reg add|delete|import|restore|load|unload|copy`, and the item cmdlets
  (`New-Item`, `Set-ItemProperty`, `Remove-Item`, …) on `HKLM:` or `HKCU:`;
- Windows settings: `Set-ExecutionPolicy`, `setx`,
  `[Environment]::SetEnvironmentVariable(…, 'User'|'Machine')`, `netsh advfirewall`,
  `net user|localgroup` changes, `Set-MpPreference`, `Add-MpPreference`, `wevtutil cl`,
  setting the date or time, `assoc`/`ftype` changes;
- tasks and services: `schtasks /create|/change|/delete`, `Register-ScheduledTask`,
  `sc create|config|delete`, `New-Service`, `Set-Service`;
- starting things out of LOW's sight: `start`, `Start-Process`, `wmic … call create`,
  `Invoke-WmiMethod`, `Invoke-CimMethod`, `Invoke-Item`;
- `Invoke-Expression` on anything but a literal (a literal is read as commands);
- links that point outside: `mklink`, `New-Item -ItemType SymbolicLink|Junction`;
- writing or pointing outside the project, and searching a whole disk
  (`dir /s C:\`, `Get-ChildItem -Recurse C:\`, `C:\Users`).

Started from Git Bash, Windows' own programs among these and below (`reg`, `takeown`,
`icacls`, `robocopy`, `setx`, `netsh`, `schtasks`, `certutil`, `bitsadmin`, `mshta`,
`runas`, `gsudo`, `format`, `diskpart`, `cipher`, `vssadmin`, `wmic`, `wbadmin`,
`bcdedit`, `bootrec`, `reagentc`, `logoff`, and the password readers) are read the same
way, `/c/Users` is `C:\Users`, and Windows' temporary folder is fine to write in.

A short set **cannot be undone**. It asks in every mode, Allow everything included, and
Plan refuses it:

- `rm` of `/`, the home folder or a folder above it, or of everything (`*`) in one of
  them (`rm -rf ~`, `rm -rf /*`, `cd / && rm -rf *`), and `find` deleting from one of
  them: `-delete`, or `-exec`, `-execdir`, `-ok` or `-okdir` running anything but a
  program that only reads (`find ~ -name '*.log' -exec rm {} +` is caught,
  `find . -exec grep -l TODO {} +` in the home folder is not);
- `mkfs` (and `mkfs.*`), `dd` to a device (`of=/dev/disk4`), `diskutil` with any verb but
  `list`, `info`, `activity` and `listFilesystems` (so `eraseDisk`, `partitionDisk`,
  `zeroDisk`, `apfs deleteContainer` and any verb LOW does not know), `fdisk` and `parted`
  except `fdisk -l` and `parted -l`;
- `shutdown`, `reboot`, `halt`, `poweroff`.

On Windows:

- erasing a disk's root, the home folder or a folder above it, `C:\Windows`,
  `System32`, `C:\Program Files` or `C:\Users` with `del`, `erase`, `rd`, `rmdir` or
  `Remove-Item` (`rd /s /q C:\`, `Remove-Item -Recurse $HOME`); `cd /d C:\ && del /s /q *`
  is caught the way `cd / && rm -rf *` is;
- disks: `format`, `Format-Volume`, `Clear-Disk`, `Initialize-Disk`, `Remove-Partition`,
  `diskpart`;
- backups and recovery: `cipher /w`, `vssadmin delete shadows`,
  `wmic shadowcopy delete`, `wbadmin delete`;
- how Windows starts: `bcdedit` with anything but `/enum`, `bootrec`,
  `reagentc /disable`;
- power: `shutdown` (not `/a`), `Stop-Computer`, `Restart-Computer`, `logoff`;
- `reg delete` (or `Remove-Item`) of a hive's root or of `HKLM\SYSTEM`,
  `HKLM\SOFTWARE`, `HKLM\SAM` or `HKLM\SECURITY`;
- `takeown /r` or `icacls /T` on a disk's root, `C:\Windows`, `C:\Program Files` or
  `C:\Users`.

They are caught inside substitutions, `bash -c`, `cmd /c` and `-Command` scripts,
`-EncodedCommand`, script blocks and behind `sudo` as well.

## Allow everything

The fifth mode, `allow-all` (also `bypass`, `yolo` on the command line and in `/mode`).
It runs every edit inside the project, every command (flagged ones included), `fetch`, MCP
tools and reads outside the project without asking. What still stops or asks:

| Guard | In Allow everything |
|---|---|
| Credential stores | Refused to LOW's own tools, as always. A shell command that names one is flagged, so it runs; the OS sandbox, when on, still keeps it out (not under Landlock), and the same command leaving the sandbox asks once. |
| Your `deny` rules | Refused |
| Your `ask` rules | Still ask |
| Edits outside the project | Refused |
| The OS sandbox, when on | Commands still run inside it; one that leaves it (`outside_sandbox`) runs without asking, unless it is flagged with a risk asked every time (administrator, a credential store or saved passwords, a download piped into a shell, a script or program LOW cannot see, the registry, settings, tasks, a command LOW cannot parse), which asks once, or `[sandbox] always_ask_to_leave = true`, which asks every time |
| What cannot be undone (above) | Still asks |
| Pre-tool hooks | Still run, and can block |
| A new domain under `[sandbox] network = "allowlist"` | Still asks ([sandbox.md](sandbox.md)) |
| Questions and plan approvals | Still shown: they are not permissions |

**Choosing it.** It is the last item of the mode picker, in the palette and in
`/mode allow-all`, never in the Shift+Tab cycle. The first time in a project, a dialog says
what still stops or asks; your answer is kept per folder in `acks.toml` in the state
folder ([files.md](files.md)), and Settings › Permissions › "Forget confirmations" clears
them. The engine changes the mode only for a confirmed project; the model has no tool
that changes it.

**How long.** The session, in this run of LOW. The mode is never written to the session's
log, so a resumed session starts in the default mode; a session that hibernates and wakes
keeps it. Sub-agents run in it too, and a sub-agent's request that waits when you switch to
it is answered at once.

**As the default mode.** `[permissions] default_mode = "allow-all"` in `config.toml` (or
`low settings set permissions.default_mode allow-all`) makes new and resumed chats start in
it, but only in a folder where Allow everything was confirmed. A project's
`.low/settings.toml` or `.low/settings.local.toml` cannot set it: the file is refused with a
message naming it ([trust.md](trust.md)), and the terminal's Settings, with a project's
file in scope, marks the Allow everything card "not available here". The confirmation is
still per folder. Elsewhere a chat starts in Ask, and says so once: "Allow everything is your default
mode, but it was not confirmed in this folder: this chat starts in Ask." A headless run
starts in it only with `--dangerously-allow-all`.

**Headless.** `low -p` cannot show the dialog: `low -p --mode allow-all` needs
`--dangerously-allow-all`, which also implies `--dangerously-auto`. What still asks is
refused there, with the reason, and the run exits with status 2.

**What you see.** Each call a lower mode would have asked about says "allowed by mode" on
its row. The turn ends with one notice: "Allow everything: 14 actions ran without asking,
2 of them flagged (runs as administrator; writes outside the workspace)".

## How a command runs

Each `bash` call is a new shell, in the project folder or the call's `cwd`. It has no
stdin, and nothing carries from one call to the next: a `cd` or a variable is gone with its
shell.

| Where | Shell | Started as |
|---|---|---|
| macOS, Linux | `/bin/bash`, else `/bin/sh` | `bash -c <command>` |
| Windows, Git Bash | Git for Windows' `bin\bash.exe` | `bash.exe --noprofile --norc -c <command>` |
| Windows, PowerShell 7 | `pwsh.exe` | `pwsh -NoLogo -NoProfile -NonInteractive -OutputFormat Text -Command <script>` |
| Windows, Windows PowerShell 5.1 | `powershell.exe` | the same, with `powershell.exe` |
| Windows, cmd | `cmd.exe` | `cmd /D /S /C "chcp 65001 >NUL & <command>"` |

**Which shell on Windows.** `[shell] windows = "auto"` (the default) takes the first it
finds ([config.md](config.md#shell)):

1. **Git Bash**: the Git for Windows that `git.exe` on `PATH` belongs to, then
   `%ProgramFiles%\Git`, `%ProgramFiles(x86)%\Git`, `%LocalAppData%\Programs\Git` and
   Scoop's `%USERPROFILE%\scoop\apps\git\current`. Never the `bash.exe` under the
   Windows folder or `WindowsApps`: those start WSL.
2. **PowerShell 7**: `pwsh.exe` on `PATH`, then `%ProgramFiles%\PowerShell\7\pwsh.exe`.
3. **Windows PowerShell 5.1**, which every Windows has.

cmd runs only when you choose it (`windows = "cmd"`), or when none of the others is there. `"git-bash"`, `"pwsh"` and
`"powershell"` choose the others; `[shell] path` says where a chosen shell is when LOW
cannot find it. A chosen shell that is not found falls back to `auto`, and `low doctor`
says so. Git Bash comes first because models write POSIX commands, and a rule such as
`bash(cargo test*)` then means the same on every OS.

The model is told which shell it writes for: the prompt's environment line names it
(`shell Git Bash`, `shell PowerShell 7`, `shell Windows PowerShell 5.1`, `shell cmd`), on
Windows with one sentence on how its commands are written. The shell is fixed for a context, so a
change of `[shell] windows` or `path` applies from a session's next context (a compaction,
`/clear` or a change of model). A resumed session whose shell changed is told once:
"Commands now run in PowerShell 7; earlier in this conversation they ran in cmd."

**On each Windows shell:**

- **Output is UTF-8** in Git Bash and both PowerShells, which run the command inside a
  fixed wrapper that sets their output to UTF-8 (no byte-order mark) and turns off progress
  bars. cmd is the exception: it runs without a console, so it cannot switch its code page,
  and letters outside the system's code page (✓, 日本) may come out wrong. Choose Git Bash
  or PowerShell when that matters.
- **The exit code is the command's.** PowerShell ends with 0 when the last statement
  succeeded and no statement wrote an error; otherwise with the exit code of the last
  program that set one; otherwise with 1.
- **Long commands run from a file.** A command too long for a Windows command line (over
  30,000 characters, or 8,000 for cmd) and a cmd command of several lines go to a file in
  `scripts/` in LOW's cache folder, which the shell runs. Git Bash and PowerShell delete it
  once they have read it; cmd's are removed after a day. LOW never uses
  `-EncodedCommand`.
- **PowerShell's execution policy** is left as you set it. When it stops a script (npm's
  `npm.ps1`, say), the result ends with the `.cmd` that does the same:
  `[shell] PowerShell's execution policy stopped a script. "npm.cmd test" runs the same
  thing.`
- PowerShell keeps its module cache in `powershell/` in LOW's cache folder.

**Stopping a command stops what it started.** On macOS and Linux a command leads a
process group of its own, and the group is killed. On Windows a command starts with no
console window, so it cannot reach the terminal LOW runs in, and in a Job object: stopping
it ends the whole tree, and so does LOW's own end, even a crash. A command that ends by
itself leaves running what it put in the background, on every OS.

**Time limits.** A call that sets no `timeout_ms` may run for `[shell] timeout_secs` (120
seconds); a call may ask for at most `[shell] max_timeout_secs` (600 seconds, up to 3600).
Your own `!` commands get the most. When the limit passes or you interrupt the turn, the
whole tree is stopped. A call that ran out of the longest time it may ask for reads:

> [timed out after 600s; process killed] The longest a command may run here is 600 s;
> start long commands with background.

Settings › Advanced › Commands has both limits; a change applies at once, also in an open
session.

**Background commands.** `bash` with `background` starts the command and returns at once
with its id (`b1`); `bash_output` reads what it printed and `bash_kill` stops it
([agents.md](agents.md#background-commands)). Starting one goes through the same checks as
any command: the same rules, risks, mode and sandbox. Its approval card adds "Runs in the
background until you stop it or the session closes." `bash_output` and `bash_kill` never
ask. Sub-agents cannot start one. At most `[shell] background_max` (8) run at once in a
session.

The environment is LOW's own without the variables that look like secrets (`*_API_KEY`,
`*_TOKEN`, `*_SECRET`, `*_PASSWORD`, `HF_TOKEN`, `AWS_SECRET*`), with `TERM=dumb`,
`PAGER=cat`, `GIT_PAGER=cat`, `NO_COLOR=1`, `GIT_OPTIONAL_LOCKS=0` and `LOW_AGENT=1`. With
the OS sandbox on, it runs inside it ([sandbox.md](sandbox.md)); on Windows there is no OS
sandbox for commands yet ([sandbox.md](sandbox.md#windows)).

Hooks keep their own shell: `sh -c`, or `cmd /D /S /C` on Windows
([hooks.md](hooks.md)).

## Output

`bash` output reaches the model and the apps as text: colour and cursor escapes, window
titles and links are taken out, and a line a progress bar redraws with `\r` keeps its last
state.
