# Changelog

All notable changes to LOW are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.4] - 2026-12-22

Chats open even when their local model is gone.

### Fixed
- **A chat opens even when its local model is gone.** A chat last used with a local model
  that is no longer in your models failed with "cannot open local model: unknown local
  model". It now opens on another one and says so: your default when that is a local model,
  else another local model, else your default. When only a cloud model is left, the note
  says that your next message sends it the conversation. `low -p` with `--resume` still
  stops with the error.

## [0.3.3] - 2026-12-21

Links to files open, the agent works a task through, Allow everything stops asking, the
sandbox says the truth about itself, up to 24 sub-agents at once, and a calmer look.

### Added
- **`read` shows image files.** Reading a PNG, JPEG, GIF or WebP gives a model that reads
  images the image itself, made smaller as an attached image is, so it can look at what
  it made (a chart, a page, a frame of a video). A model that reads no images is told so.
- **Open todo items keep the turn going.** When the model ends its turn with items of its
  todo list not done, LOW names them to the model once and it goes on: it finishes them,
  or updates the list and answers.
- **The sandbox's state beside the mode, in every mode.** "sandbox on", "sandbox on ·
  network", "sandbox off"; "sandbox unavailable" and "sandbox check failed" in the warning
  colour, in the Mac app, the LOW app and the terminal. A command that ran outside the
  sandbox says "outside the sandbox" on its row, and so does a background command.
- **Sub-agents on a local model run as many at once as the computer allows.** With
  `[agents] local = true`, LOW starts its llama-server with one slot for the conversation
  and one for each sub-agent that fits beside it with the same context window, at most
  half the CPU threads and at most 24. The conversation keeps its own slot and prompt
  cache. With `local` off the server starts exactly as before. Settings › Advanced ›
  Sub-agents › On this computer shows the number for the model loaded now.
- **Settings rows: Most steps for one message, and Allow everything as the default mode.**
  Context › Most steps for one message sets `[agent] max_steps`. `[permissions]
  default_mode` may be `allow-all`: it applies only in folders where Allow everything was
  confirmed, and only from your own `config.toml`, never from a project's settings;
  elsewhere a chat starts in Ask and says why.
- **Links in the terminal open with a click.** With the mouse on, a click on a link in an
  answer opens it: a file, or a `path:line` reference, with its default application; a web
  or mail address in the browser.

### Changed
- **Allow everything no longer asks before a command leaves the sandbox.** You confirmed
  the mode for the folder, so a command the sandbox stopped runs again outside it without
  a prompt. It still asks once for what the sandbox is there to keep out: reading a
  credential store or saved passwords, running as administrator, a download piped into a
  shell, and what LOW cannot read. What cannot be undone, your own `ask` rules and a new
  domain under the network allowlist still ask; `deny` rules, credential stores for LOW's
  own tools and edits outside the project are still refused. Set `[sandbox]
  always_ask_to_leave = true` to be asked every time, in every mode.
- **Leaving the sandbox, a flagged command and a read outside the project can be allowed
  for the session.** In the other modes "this pattern" allows the same pattern outside
  the sandbox ("Allow npm install outside the sandbox for this session"), the same command
  line, or the folder (not yet on Windows), until the session ends. Nothing is saved to
  the project, and running as administrator or what cannot be undone is still asked every
  time. The approval says what its session grant covers, and why it is limited when it is.
- **Sub-agents that ask the same thing are asked once.** One answer, "once" and "deny"
  included, goes to each of them, and each shows as waiting while the question is open.
- **A rule covers its command behind `timeout`, `nice`, `time`, `nohup`, `stdbuf`,
  `command` and `env NAME=value`.** `timeout 120 cargo test` offers `bash(cargo test*)`,
  which then allows `timeout 60 cargo test -p x` and plain `cargo test`. An option a
  wrapper's table does not know, or one that changes what runs (`env -S`, `-C`, `-i`,
  `time -o`, `xargs -J`), keeps the command as written.
- **More read-only commands run without a rule.** `sed -n` and `sed` that only prints,
  `awk` that only prints, `ps`, `lsof`, `xxd`, checksums, `sysctl` and `defaults read`,
  `plutil -p`, `ffprobe` on files with display options, a tool's `--version`, and git's
  listing forms (`git -C dir status`, `stash list`, `tag`, `config --get`, `reflog`,
  `worktree list`).
- **The agent works a task through.** The prompt for cloud models now tells the model to
  understand each requirement, plan with `todo`, finish the whole task rather than a first
  draft, hand independent parts to sub-agents, check the result against the request
  (looking at images, charts and pages it made) and fix what falls short. The last answer
  says what was done, how it was checked and what is left. Local models get one line on
  checking the result; sub-agents check that their report covers the task. The `task`
  description says what sub-agents are good for and how to brief one.
- **200 steps a message, and a report at the limit.** The step limit is `[agent]
  max_steps` (200, was 50; `--max-steps` still overrides it). At the limit the model is
  asked once more, without running tools, to say what is done, what is not and what it
  would do next. Sub-agents get 40 steps (was 25) and give the same report.
- **Claude models may write 32,000 tokens a request.** A long `write` is no longer cut off
  at 8,192 on Anthropic's API; other routes keep 8,192, and `--max-tokens` sets it exactly.
- **Up to 24 sub-agents at once on a cloud model.** `[agents] parallel` and
  `[providers.<id>] parallel` take 1 to 24 (8 by default, was 4 and at most 8), one step
  starts up to 24, and `low settings set` refuses a number outside the range. The ChatGPT
  plan follows the setting too; a rate limit still halves the number and a quiet minute
  gives one back. `[agents] turn_max_tokens` defaults to 3,000,000, so many at once each
  have room for a real job.
- **What runs moves, and the working indicator is easy to see.** Running tools and
  sub-agents turn their spinner in the Mac app, the LOW app and the terminal. The working
  indicator draws the mark in the text colour, with a bright light, a glow and a short
  trail. On a long transcript the LOW app keeps at least 20 frames a second (12 when the
  window has no focus); before, it could fall under 3.
- **The built-in themes have no yellow left.** Warnings use a calmer apricot (`#e6b48c`
  dark, `#8a5826` light, `#ffb866` high contrast), numbers in code take the tool colour,
  the high-contrast theme's user and tool colours are periwinkle and lavender, and the
  third chart series is violet. Every contrast target still holds. Accept edits shows a
  neutral ring: it is a setting, not a caution. The terminal's Settings says the context
  meter takes the warning colour, no longer that it turns yellow.
- **Tests run in the background.** A local `scripts/swift.sh test` no longer shows
  windows or takes focus: the Mac app's UI tests lay their views out in windows that are
  never brought on screen, and the test process never becomes an active app.
  `LOW_UI_TESTS=1` opts into on-screen windows, as CI runs them; the smoke scripts run the
  app's self-test window only with it. The Mac app's capture modes never take focus. CI
  requires the sandbox in the macOS test job.

### Fixed
- **A link to a file in an answer opens the file.** A link such as `[clip](out/my
  clip.mp4)`, `out/my%20clip.mp4`, `~/…` or `file:///…` reached the apps as written, so
  clicking it said no application could open it, or opened the browser. A link to a local
  file is now a file reference found in the session's folder: the Mac app and the LOW app
  open it with the file's default application, a folder in the file manager, a file no
  application takes is shown there, and a file that is gone says so. A video or an image
  the session made opens as the file too, not as its diff, which has no lines. A link or
  `path:line` chip in the LOW app's plan opens its file.
- **The LOW app shows folders in the file manager, not the web browser.** Show in the file
  manager, Open logs, a sub-agent's or a command's log, the model's server log and an
  attachment's file went to the browser as `file:` addresses. They now open with the
  system's own opener: a folder or a selected file in the file manager, a file with its
  default application.
- **Each session says its own sandbox.** A session keeps the sandbox it was opened with,
  but the apps showed Settings as they are now, so a session opened with the sandbox off
  could read "Allow everything · sandbox on". The status line and the Allow everything
  confirmation now say the session's own sandbox; the confirmation no longer says "cannot
  use the network" with the allowlist, nor "Sandbox off" while commands are refused.
  Settings says when the sandbox is switched on but there is none on the computer.
- **`low doctor` says first whether commands run in the sandbox.** It printed "verified"
  even with the sandbox off. It now leads with on, off, unavailable or refused, and why,
  then what the check found; Copy diagnostics carries the same lines. The README and
  SECURITY.md say that the sandbox is off until you turn it on.
- **Sandboxed commands can no longer read LOW's own credentials or other tools' tokens.**
  `credentials.toml`, the sign-in state, and the token files of cargo, pip, gem, hub,
  Terraform, Vault and psql are on the sandbox's deny list.
- **Sandboxed commands can no longer forge what LOW reads back outside the sandbox.** The
  background commands' list, the checkpoints' manifest and the `spill/` folder are
  read-only inside it, and on macOS a folder that holds a protected path cannot be
  renamed away and replaced. A rewind or a revert writes nothing through a folder that
  became a link, and logs and long outputs are never read or written through one.
- **Compilers work inside the sandbox.** `clang -fmodules` and `swiftc` failed on a cold
  module cache. Sandboxed commands now get `CLANG_MODULE_CACHE_PATH` and `GOCACHE` in a
  cache folder of the project's own; your own cache folders stay closed.
- **`diskutil list`, `fdisk -l`, `parted -l` and `find … -exec grep` in the home folder
  no longer stop Allow everything.** Only destructive disk verbs, and a `find` that
  deletes, count as cannot be undone.
- **The command classifier is read-only only where it is sure, for GNU and BSD tools
  alike.** These now ask: git options that write or run a program in every spelling
  (`grep -O`, `--open`, `remote -v add`, `branch <name>`); `sort -o`, `tree -o`, `find
  -fprint`, `rg --pre`, `uniq`'s second file, `less -o`; a program named by a path
  outside the system folders (`./node --version`); and a command behind a variable that
  makes a program run another (`GIT_*`, `RUSTC_WRAPPER`, `NODE_OPTIONS`, pagers and
  editors).
- **Reduce motion is honoured everywhere.** `[app] reduce_motion` and `motion =
  "reduced"` keep the working indicator and running marks still in the terminal and the
  LOW app, and the Mac app now reads `reduce_motion` as well as the system's setting.
- **The launch mark is centred on the chat area**, in the Mac app and the LOW app. With
  the sidebar open it used to sit half a sidebar to the left of the chat.
- **The Mac app reaches Allow everything only through its confirmation**, and no longer
  shows a mode the engine refused.
- **No images to a model that cannot read them.** Images that `read` or `recall` put in
  tool results are replaced with a line for a model that reads no images, so a change of
  model does not break the request.
- **`low -p` and `low local plan` follow a local server's sub-agent slots**: each request
  names its slot, and the printed command is the one the launch uses.
- **An answer to a new domain's card while sub-agents run is no longer lost.** The
  command waiting on that domain now goes on, or is refused, as the answer says.

## [0.3.2] - 2026-12-17

Venice models offer the effort levels they take.

### Fixed
- **Venice models offer the efforts they take.** Venice models had no effort picker and
  reasoned at their own default. Each model now offers the levels Venice's model list
  names for it (Off, Extra high and Max where it takes them), and sends them as they are;
  a model whose effort cannot be set still has none.

## [0.3.1] - 2026-12-17

ChatGPT plan models offer the effort levels they take.

### Fixed
- **ChatGPT plan models offer the efforts they take.** Every plan model offered low,
  medium and high, and a higher level sent high. Each model now offers the levels OpenAI's
  list of your models names for it (Off, Extra high and Max where it takes them), and
  sends them as they are. A model the list does not name keeps low, medium and high. The
  list is read again when the model picker asks for it.
- **The command palette's Set effort offers only the levels the model takes**, in the Mac
  app and the LOW app, as the composer's effort picker does. Before, it listed all six,
  and a level the model lacked became the nearest one below without a word.

## [0.3.0] - 2026-12-15

Background commands, Git Bash and PowerShell on Windows, rewind that covers what commands
change, and a network allowlist for the sandbox.

### Added
- **Background commands.** A server, a watcher or a long build can keep running after its
  call: `bash` with `background` starts it and returns at once with its id (`b1`, `b2`, …),
  and the model reads its output with `bash_output` (with `wait_ms` and an `until`
  pattern) and stops it with `bash_kill`. At most `[shell] background_max` (8) run at
  once in a session. Each command's output goes to `<session>/spill/b1.txt` (up to 32 MB).
  A command and everything it started stop when you stop it, when a rewind goes back past
  it, and when the session closes; on Windows a Job object ends them even if LOW crashes,
  and on macOS and Linux `procs.json` lets the next open of the session stop what outlived
  a crash. Sub-agents cannot start one. A session with a background command running does
  not hibernate ([docs/agents.md](docs/agents.md#background-commands)).
- **Background commands in all three apps.** The Agents tab (the Mac app, the LOW app,
  and the terminal's Agents screen, Ctrl+G) opens with a "Background commands" section:
  each command's state, time and lines, with Stop, Show output, Show in chat, Copy command
  and Open log, and Stop all when two or more run. The status line, and in the apps the
  session's line in the sidebar, says "1 background command running". In the apps a
  running `bash` call offers **Keep running in the background**, which moves it there.
  Quitting while one runs asks first ("Close and stop"), as does archiving the session on
  the Mac.
- **Shells on Windows.** Commands run in Git Bash when it is installed, else PowerShell 7,
  else Windows PowerShell 5.1; cmd runs only when you choose it (`[shell] windows`, and
  `[shell] path` for a shell LOW cannot find). Each shell is started with its own quoting
  and UTF-8 output, PowerShell's exit code is the command's own, and a command too long for
  a Windows command line runs from a file. The model is told which shell it writes for,
  and a resumed session that now runs in another shell is told once. When PowerShell's
  execution policy stops a script such as `npm.ps1`, the result names the `.cmd` that runs
  the same thing; LOW leaves the policy as you set it
  ([docs/permissions.md](docs/permissions.md#how-a-command-runs)).
- **Rules and risks for cmd and PowerShell.** In a cmd or PowerShell session LOW reads
  commands as that shell does: scripts inside `cmd /c`, `powershell -Command` and
  `-EncodedCommand` are read too, aliases become the cmdlets they name, and matching
  ignores case. Each shell has its own read-only commands (`dir`, `type`, `Get-ChildItem`,
  `Select-String`, …), flagged ones (the registry, scheduled tasks, `Set-ExecutionPolicy`,
  `Start-Process -Verb RunAs`, a download piped into `iex`, …) and ones that cannot be
  undone (`format`, `diskpart`, `vssadmin delete shadows`, `bcdedit`, `Stop-Computer`,
  erasing `C:\`) ([docs/permissions.md](docs/permissions.md#cmd-and-powershell)).
- **Rewind and Review cover what commands change.** LOW looks through the project before
  and after each command the agent runs, so a file a command created, changed, deleted,
  made executable or turned into a link is put back by a rewind and listed in Review,
  tagged "by a command" or "2 edits · 1 command". What `.gitignore`,
  `.git/info/exclude` and a new `.lowignore` leave out is not tracked, nor are your own
  `!` commands or background commands. `[rewind]` sets the bounds: past `max_files`
  (20,000) or `max_scan_ms` (1.5 s) commands are not tracked in that project and LOW says
  so once; a file over `max_file_mb` (2 MB) is listed but cannot be put back. Content is
  kept once per project, in `sessions/<project>/pool/` ([docs/files.md](docs/files.md#what-commands-change)).
- **The rewind dialog says more.** "Also undoes what 2 commands changed (5 files).",
  "Stops 1 background command started after this message.", "Cannot be put back: data.bin
  (too large to keep, 14 MB).", and a warning when a command in the range made a commit or
  changed the branch (a rewind never changes git history).
- **A network allowlist for the sandbox.** `[sandbox] network = "allowlist"` lets
  sandboxed commands reach only the domains you allow, through a proxy inside LOW on
  `127.0.0.1`: LOW's sets for package registries (`allow_sets`: `rust`, `npm`, `python`,
  `go`, `maven`, `rubygems`, `nuget`, `github`, all off until you choose) and your own
  `allow_domains`. A new domain asks while you watch the command (Allow once, For this
  session, Deny). Seatbelt and bubblewrap hold commands to the proxy; Landlock and Windows
  do not, so the allowlist is not offered there
  ([docs/sandbox.md](docs/sandbox.md#the-network-allowlist)).
- **The terminal rings** when a turn that took over 5 seconds ends, or when an approval or
  a question waits: `[ui] bell` is `unfocused` (the default: only while the terminal is not
  in front), `always`, `notify` (a desktop notification through the terminal) or `off`
  ([docs/tui.md](docs/tui.md#the-bell)).
- **New settings in all three apps and in `low settings`.** Settings › Permissions ›
  Sandbox: Network for sandboxed commands (Off, On, Allowlist), Sites commands may reach
  and Other domains. Settings › Advanced › Commands: A command's time limit
  (`[shell] timeout_secs`, 120 s), The longest a command may ask for (`max_timeout_secs`,
  600 s, up to an hour), Background commands at once, and on Windows Shell on Windows and
  Where the shell is. Settings › Advanced › Rewind: Rewind covers commands. Settings ›
  General in the terminal: Ring when a turn ends or waits.
- `low doctor` prints the shell (`shell: Git Bash 2.47.1 · C:\Program Files\Git\bin\bash.exe`)
  and how attached-file readers are held (`readers: …`); Settings › Permissions › Sandbox
  shows the readers too.
- The host protocol carries background commands (the `process` event, `stop_process` and
  `background_call`, `session.process_output`, `processes` in a session's state and
  updates, `Cell.process`, `Status.processes`), rewind notes, command counts on changed
  files (`commands`, `unkept`), and the sandbox's network mode and readers (`net`,
  `readers`) ([docs/bridge-protocol.md](docs/bridge-protocol.md)).

### Changed
- **The tools and the prompt change once.** `bash` gets the same description on every OS
  and a `background` property, `bash_output` and `bash_kill` join the tool list wherever
  `bash` is, and the environment note names the shell (on Windows with a sentence on how
  its commands are written). The first request of each conversation after the update
  reads its instructions again; after that the prompt cache works as before.
- A command's time limit comes from `[shell] timeout_secs` (120 s) when the call sets
  none, and a call may ask for at most `max_timeout_secs` (600 s, up to 3600). Your own
  `!` commands get the most. A command that runs out of the longest time says so and
  suggests a background command.

### Fixed
- **A rewind never loses a file it could not put back.** A file the rewind could not
  restore (a folder in its place, no permission) stayed changed on disk but dropped out of
  the session's changes, so it could neither be rewound again nor reverted. It now stays
  in the list, also after a resume, and the notice names it with the reason ("could not
  restore a.txt: Is a directory"); the same rewind run again puts it back.
- **A rewind keeps what it overwrites.** Before it puts a file back, the content there now
  (an edit you made by hand after the agent's) is saved in the session's snapshots, as a
  revert already did. A file whose content cannot be saved is not overwritten.
- **A file a rewind or a revert creates again gets its mode back**, so an executable
  script stays executable. Changes recorded from now on keep the file's mode (a new
  optional field of the session log, which older versions skip).
- **A rewind never writes through a symbolic link.** A link found where a changed file
  was is left alone, with its target, and reported; the file keeps its record.
- **On Windows a rewind waits for a file in use.** A file another program has open is
  tried again for about a second, then reported "in use by another program" and kept in
  the list, so the rewind can be run again.
- **A command that ends in a backslash after a redirection** (`echo x > out\`) no longer
  stops the session while its permission is checked.
- **On Windows, stopping a command stops what it started.** A timeout, Stop or closing the
  session ended only `cmd.exe`, and the programs it had started (a build, a server, a
  test runner) kept running. Each command now runs in a Job object: the whole tree is
  stopped, and it also ends when LOW itself ends. On every OS, a session closed while a
  command runs now stops the command's whole tree, not only its shell.
- **On Windows, commands no longer run the AutoRun commands from the registry**
  (`cmd /D`), and a command that starts and ends with quotes (`"C:\Program Files\…\tool.exe"
  "my file.txt"`) runs as written (`cmd /S`); `cmd` used to drop its first and last quote.
  The same holds for hooks.
- **On Windows, commands and hooks no longer share LOW's console**, so they cannot write
  to or read from the terminal LOW runs in.
- **Command output that splits a character between two reads keeps it.** A multi-byte
  character (`é`, `→`, `世`, an emoji) cut at a read's edge became `��`; it is now joined
  again, on every OS.

### Security
- **Deny and ask rules for commands also catch the command as the shell reads it**: when
  it is quoted (`'git' push`, `\git push`), run through a wrapper such as `nice`, `env`,
  `timeout`, `xargs` or `sudo`, preceded by `PATH=…`, or named by its full path
  (`/usr/bin/git push`); on macOS and Windows also when its name is in capitals
  (`GIT push`). Before, `'git' push` got past `bash(git push*)`. Allow rules are
  unchanged: they still match only the command as written
  ([docs/permissions.md](docs/permissions.md#rules)). In cmd and PowerShell sessions all
  rules also match the command as the shell reads it (`g^it push`, `& 'git' push`,
  `C:\Git\bin\git.EXE push`, `cmd /c "git push"`).
- **The list of credential stores is longer, on every OS**: `.azure`, `.git-credentials`,
  `_netrc`, GitHub CLI's folder, and the profiles of Chrome, Edge, Brave, Vivaldi,
  Chromium and Firefox, which hold saved passwords and cookies; on Windows also Credential
  Manager's and DPAPI's folders and the registry's files. LOW's own tools never read or
  write them, and a command that names one is flagged "reads a credential store (…)".
  Programs that read saved passwords (`cmdkey`, `vaultcmd`, `certutil -exportPFX`,
  macOS's `security`, Linux's `secret-tool`, …) are flagged "reads saved passwords"
  ([docs/permissions.md](docs/permissions.md#credential-stores)).
- **The attached-file readers are sandboxed on Linux and Windows too.** On Linux the reader
  runs under bubblewrap where it works, and locks itself with Landlock and a seccomp
  filter (no network, no other programs, reading only its one file). On Windows it runs in
  an AppContainer with no capabilities, in a Job object that admits one process. When the
  sandbox cannot start, the reader runs without it and `low doctor` says why
  ([docs/sandbox.md](docs/sandbox.md#the-reader-child)).
- **Windows has no OS sandbox for commands yet.** The planned one, a restricted token,
  did not hold: a restricted command could start an unrestricted program through
  Explorer. Commands on Windows run with your own rights, in a Job object; for a full
  sandbox, run LOW inside WSL 2 ([docs/sandbox.md](docs/sandbox.md#windows)).

## [0.2.3] - 2026-12-11

The desktop app opens in the middle of the screen, whole, and its Settings sit in the
middle of the window.

### Fixed
- **The LOW app opens centred and whole on the screen.** On Windows it opened towards the
  bottom right, half off the screen. It now opens in the middle; when the window is larger
  than the screen (a laptop with display scaling) or runs off its edge, it shrinks to fit
  and is centred.
- **Settings sit in the middle of the LOW app's window.** The column stayed against the
  left edge of a wide or maximised window; it is now centred beside the list of sections.

### Changed
- The README's first picture is an animation: LOW's launch, then a message, the answer
  streaming in and four sub-agents at work. `scripts/hero-gif.sh` makes it again, through
  the Mac app's new `--hero-frames` capture mode.

## [0.2.2] - 2026-12-11

Update from the app: one click installs the new LOW and restarts into it.

### Added
- **Update from the app.** After "Check for updates" finds a newer LOW, **Update**
  downloads it from the GitHub release, checks it against the release's `SHA256SUMS` (on a
  Mac also the app's signature and version) and gets it ready while you keep working. Then
  LOW restarts on the new version by itself when nothing is working, or when you click
  **Restart now** or quit, and says "Updated to LOW X." LOW.app, the Windows installer's
  folder, the `.zip` and `.tar.gz` archives and AppImages update in place; for the `.deb`
  it shows the `sudo apt install` to run; Homebrew, `cargo install` and builds from source
  show their command. It works in the Mac app, the LOW app and the terminal's Settings
  (Enter on the row). Nothing is checked or downloaded until you click, and the download sends
  nothing but `User-Agent: low` ([docs/updates.md](docs/updates.md)).
- `LOW_UPDATE_AS` pretends to be another version when comparing, to try an update, and
  `scripts/e2e-update-mac.sh` tries one of LOW.app against a release on `127.0.0.1`.
- The `update` job, `app.update_restart` and `hello.update` in the host protocol, and
  `install` in `app.check_updates`' answer ([docs/bridge-protocol.md](docs/bridge-protocol.md)).

### Changed
- "Open the release page" after a check is now "What's new".
- `LOW_API_BASE` and `LOW_RELEASES_BASE` now also point the apps' "Check for updates" at a
  mirror, not only `low update`; they take `https`, or `http` to `127.0.0.1` and
  `localhost` only.
- The LOW.app Homebrew cask says `auto_updates`, so `brew upgrade` leaves the app to update
  itself. Uninstalling on Windows also removes what an update left behind (`*.exe.old`).

## [0.2.1] - 2026-12-11

Venice joins the providers.

### Added
- **Venice as a provider.** A Venice API key works like an OpenRouter one: `low auth set
  venice` or `VENICE_API_KEY`, the "Venice" tile in Settings › Providers and in onboarding
  in all three apps, and `low setup`. Models are `venice/<model>`. Once a key is set, the
  model pickers list Venice's models that call tools, by name; LOW reads each model's
  context and whether it reads pictures from Venice's list. LOW leaves Venice's own system
  prompt out, sends a cache key, and tests a key without spending tokens
  ([docs/providers.md](docs/providers.md#venice)).

### Fixed
- Two tool calls streamed with the same `index` but different ids are kept apart instead
  of being merged into one call (Venice numbers the answer, not the call).

### Security
- `serde_json` 1.0.157, for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659.

## [0.2.0] - 2026-12-04

Long chats scroll seamlessly and open faster, switching between chats is quicker, and a
sub-agent's whole conversation can be watched live.

### Changed
- **Long chats scroll seamlessly.** There is no "Show 100 earlier messages" any more.
  In the Mac app a chat you are reading at its end loads its earlier messages in the
  background (up to 10,000; not in low-memory mode), so scrolling up later finds every
  message already there. Scroll up before that is done and they load by themselves well
  before you reach them, and what you are reading stays where it is as they arrive; at the
  very top a placeholder shows only if you outrun them. In the LOW app the whole session is
  one scroll. The terminal already scrolled the whole history; it now has tests that prove
  it.
- **Opening a long chat is faster everywhere.** Rebuilding a session of 5,000 messages for
  the screen takes about 10 ms instead of 27: tool output is no longer copied a character
  at a time, and an answer's markdown is read only when it is first drawn. The host reads
  logs and builds a session's view off its main threads, so opening one never stalls the
  others, and the LOW app builds a session's state off the window's thread.
- **Switching between chats is faster.** The Mac app keeps the five most recent chats
  ready (it was three; one in low-memory mode). Going back to one shows it at once, as you
  left it: its scroll position, opened cards and drawn messages, with what changed meanwhile
  brought in by one update. The previous chat is set aside without waiting for the host.

### Added
- **A sub-agent's whole conversation, live.** A click on a sub-agent's line in the chat,
  **Open transcript** in the Agents tab, `T` or a double-click on its row opens a sheet over
  the window with everything it said and did (messages, reasoning, tool calls and results),
  streaming while it runs and read from its log after; `[` and `]` show the turn's other
  sub-agents. In the terminal, `t` in the Agents screen opens it as a page. It costs nothing
  while no sheet is open, and the requests sent to the model are unchanged
  ([docs/agents.md](docs/agents.md)).
- `session.agent_attach` in the host protocol: a sub-agent's conversation as a session view.
- `session.visible` in the host protocol: the app parks a session it keeps and shows it
  again, instead of detaching and attaching ([docs/bridge-protocol.md](docs/bridge-protocol.md)).
- The self-test's `history` case (scroll a long session to its first message and back) in
  both apps, and the `switch` case's cold and kept times ([docs/app-perf.md](docs/app-perf.md)).

### Fixed
- In the LOW app, a long jump to the latest message that fades through lands on the end at
  once, instead of starting a glide one screen above it.

## [0.1.0] - 2026-12-03

The first public release.

### Highlights

- **Three ways to work.** `low`, a terminal program and command line; `low-app`, the
  desktop app for Windows, Linux and macOS 11 and later; and LOW.app, the native app for
  macOS 14 and later. All three share sessions, settings and projects.
- **Local first.** GGUF models run on your computer through llama.cpp's `llama-server`,
  loaded on the first message and sized to your hardware, with a built-in catalog,
  downloads from Hugging Face and a low-memory mode
  ([docs/local-models.md](docs/local-models.md)).
- **Cloud when you want it.** Anthropic's Claude with an API key, the OpenAI API, your
  ChatGPT plan through OpenAI's sign-in, OpenRouter and any OpenAI-compatible server
  ([docs/providers.md](docs/providers.md)).
- **An agent that does the work.** Reading, searching and editing files, running
  commands, fetching pages, web search where the provider offers it
  ([docs/web-search.md](docs/web-search.md)), a plan you can edit, questions back to you,
  and parallel sub-agents with a live tree of who is doing what
  ([docs/agents.md](docs/agents.md)).
- **Attach anything readable.** Images, PDFs, Office documents, spreadsheets and text,
  pasted, dropped or picked ([docs/attachments.md](docs/attachments.md)).
- **Safe by default.** Every risky action asks first; an OS sandbox on macOS and Linux;
  workspace trust for project settings; LOW asks before working in a folder as broad as
  your home folder ([docs/permissions.md](docs/permissions.md),
  [docs/sandbox.md](docs/sandbox.md), [docs/trust.md](docs/trust.md)).
- **Review what changed.** Per-hunk keep or revert, line comments, and rewind to any
  earlier point of a session.
- **Context that lasts.** Compaction, recall, and prompt caching that keeps requests
  byte-stable ([docs/context.md](docs/context.md), [docs/caching.md](docs/caching.md)).
- **Know what it costs.** A usage history with tokens, cache health and what plan usage
  would have cost on the API ([docs/usage.md](docs/usage.md)).
- **Make it yours.** MCP servers, hooks, skills, your own commands and key bindings,
  themes, and a full Settings area in every interface, including the terminal.
- **Easy to install and update.** One-line installers, `low update`, a Mac disk image,
  Debian packages, AppImages and a Windows installer
  ([docs/install.md](docs/install.md)).
- **No telemetry.** LOW connects only to the services you use, when you use them
  ([docs/privacy.md](docs/privacy.md)).

Because this is the first release, the sections below record how LOW changed while it
was built; read them as a detailed description of how 0.1.0 behaves.

### Changed
- **LOW can be installed with one line.** `curl -fsSL
  https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh` on macOS
  and Linux, `irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1
  | iex` in Windows PowerShell: the latest release's terminal `low` for this computer
  (the static musl build on Alpine and older glibc), checked against the release's
  `SHA256SUMS`, put in `~/.local/bin` (`%LOCALAPPDATA%\Programs\low` on Windows, added to
  the user PATH) and replaced atomically. `--version`, `--dir`, `--app`, `--uninstall`;
  settings and sessions are never touched (docs/install.md).
- **`low update`** installs the latest release in place of the running `low` the same
  way, and `low update --check` says whether there is one. It leaves alone a `low` that
  LOW.app, Homebrew, a system package, an AppImage, cargo or the Windows installer
  manages, and says what to do instead. Nothing checks or updates on its own.
- **"Check for updates" is on:** LOW's releases address is GitHub's
  (`api.github.com/repos/mayankhansraj12/LOW/releases`), so About's and General's buttons
  are enabled and `hello` says `has_releases: true`. A check is still one request, only
  when you click (docs/updates.md).
- A Homebrew formula and cask are ready in `packaging/homebrew`, filled in for a release
  by `scripts/update-homebrew-tap.sh`; the tap is not published yet.
- **Hooks may run at the same time** for different sub-agents: `pre_tool_use` and
  `post_tool_use` run one process per call, so a hook that writes a shared file should
  append one line at a time ([docs/hooks.md](docs/hooks.md)). Stop hooks still run once a
  turn.
- **The `task` tool's description gains a sentence** telling the model to start
  independent sub-agents in the same step, so the first request of each conversation
  with sub-agents offered misses the prompt cache once after you upgrade.
- **LOW no longer works in your home folder without asking.** `low` started in a very
  broad folder (the home folder, `/`, `/Users`, a drive's root, the top-level Desktop,
  Documents or Downloads) asks first: "This is your home folder. LOW can read everything
  in it.", with Use a scratch folder (the default), Work here (remembered in `acks.toml`,
  so it is not asked again) and Cancel. `low -p` goes on and says so on stderr. In both
  apps, New session never starts in such a folder: when it is the last project, the chat
  starts in a new scratch folder instead; naming it, or adding it as a project, asks the
  same question. A home folder listed as a project by an earlier version is kept and asks
  the first time. The new-session view says where each chat works, and the header's
  project name shows its folder. `projects.update` gains `work_here` and `Project` gains
  `broad` on the bridge (docs/trust.md).
- The terminal's launch animation now plays on every start by default (`[ui] intro =
  "always"`), as the app's does; `"once"` keeps the old behaviour.
- **One-time cache miss at this release.** The system prompt's first part says who LOW is
  in new words (code, documents, data and research, citing its sources), gains sentences
  about handles, attached files and citing the pages it reads, and tool results start
  with their handle, so the first request of each conversation after you upgrade misses
  the prompt cache once.
- **The terminal loads a local model on the first message**, as the apps do: `low` and
  `low --resume` open at once, the status line says "Not loaded · the model loads when
  you send a message", and the load shows its stage and time left. `/app` hands a loaded
  model to the app, which does not load it again. `low -p` still loads it at once.
- **New sessions are drafts.** New session opens a view ready to type in and saves
  nothing until the first message, command or turn; leaving it before that discards it,
  and New session on such a draft only shows it again. Sessions saved by earlier versions
  with nothing said in them are no longer listed, and their files go when they hold
  nothing else.
- **Large requests on the ChatGPT plan route** are compressed (zstd) over 768 KiB
  (`[providers.chatgpt] body_encoding = "none"` turns it off); a conversation still too
  large is compacted, its long tool outputs and images cut in the summary request only.
- **The inspector's pages, redrawn** in both apps: Plan reads "Step n of m" over a
  progress bar, done steps open the calls they made, and "Ask LOW to revise the plan" sits
  at its foot; Context is one stacked meter with a row per part; Model shows four stat
  tiles and a dash for what is not known.
- **Usage**: the tiles choose the chart's metric, the chart names it with gridlines and a
  date under each bar, its legend lists only series above zero, and the table gains Per
  turn.
- **Settings › Providers** shows a card per provider with its state from the last key test
  and Add a provider tiles; General gains the web search row.
- **The model picker** puts recent models first, under their providers' headings, with the
  host's hints ("Local · 118 tok/s").
- **The terminal's plan line** reads "todo 3/5 · ◐ <the step in progress>".
- **Review, redesigned** (both apps). At the inspector's width the tab is for triage: a
  summary bar with a segmented review track ("2 of 6 kept"), a file index that scrolls
  away, sticky file headers in the interface font with "new", "deleted" and "binary" said
  in words, and quiet hunk headers named by the function they change ("impl Lexer ·
  next") with Keep and Revert always shown as small icons. Code is laid out for the width:
  shared indentation is trimmed below 480 pt (the "⇥4" chip), long lines wrap with a
  hanging indent and a continuation mark, changed words are marked in paired lines, and
  code has syntax colour. Comments are tinted notes; the send bar ("Send 2 comments to
  LOW") shows only while there are drafts, and deleting a comment offers Undo. Both apps
  break a line at the same column: wrapping, trimming, word marks and labels are shared
  functions pinned by fixtures.
- **Review mode** takes the chat area's place in both apps (no more sheet on the Mac),
  with a header band, a resizable file rail from 720 pt, and a split view from 880 pt that
  never leaves a side empty (one-sided hunks take the whole width). A waiting approval
  shows a pill that leads back to the chat. Wrap, trim and Unified | Split are saved.
- **One header band** on the Mac: a solid band with LOW's sidebar toggle, the session's
  place, and the controls at the chat column's trailing edge; nothing scrolls under it,
  and the Review chip is a neutral "Review 4" with its counts in its tooltip.
- **The transcript's rhythm**: prose, then a tight cluster of steps (`step_gap` 2), then
  prose; a user message opens a turn 32 pt [20] above it (`turn_gap`). Steps are titled by
  their calls, not by the prose above them, and a note with no calls is a note, not a
  step. A waiting step is quiet: no "live", no plan count, spoken as "waiting".
- **A calmer approval card**: lifted (`raised` with a shadow, no outline), its buttons
  flowing onto as many rows as they need, "Allow … for this session" naming its scope,
  "Stop turn" a quiet ghost with no keycap, and Allow once's keycap legible on the
  primary fill. The status line says how long it has waited in calm words ("Waiting for
  your approval · 4 min"), not a ticking clock.
- **The composer's top shelf**: the plan is part of the composer ("Step 4 of 5 · …" with
  five progress segments in `ink`, the live one in `accent`), so the dock is one object.
  The context meter's long label gives way before the status words in a narrow window.
- **Pane resizing works**: the sidebar (216 to 420, opening at 264) and the inspector (300
  to 640, opening at 360) resize by dragging, snap to their default within 8 pt, and a
  double click gives the default back. The saved width is the drawn width, and a window
  that opens narrow shows one pane from its first frame.
- **Two colour roles**: `control` (the soft secondary button's fill) and `ink` (data marks
  that are not live), derived for every theme and in custom themes' `[app]` table.
- **Tokens are input, output and cached**, never "read" and "wrote", everywhere they are
  counted: the foot under a reply ("0:42 · input 8.1K · output 412 · 97 % cached ·
  $0.012"), the idle status line ("Last turn …"), a local model's speeds ("input 118 tok/s
  · output 12.4 tok/s"), the Model tab ("Input tokens", "Output tokens", "Cache writes")
  and the model cards, the terminal's status line, the Usage page and `low usage`. The words
  come from `low_view::format` and are checked by both apps against `usage-format.json`.
- **LOW knows who it is.** The system prompt says it is LOW, a general agent harness, and
  names the session's model and provider ("You are running as LOW on the model gpt-6-luna
  through the ChatGPT plan (provider chatgpt)."), so asked who it is, the model says so.
  This changes the prompt's first bytes once: the first request of each conversation after
  you upgrade misses the cache, as with any prompt change.
- **On the ChatGPT plan route the system prompt is a developer message**, the first input
  item, instead of top-level `instructions`, which that route appends after the
  conversation and never caches (`af34ab4`). The route also gets no cache options
  (`prompt_cache_options`, explicit breakpoints, `configuration_update` items), which plan
  models refuse; it caches on its own. A miss there that nothing LOW did explains shows no
  notice any more: the server's routing causes it and LOW cannot change that (the usage
  record and Cache health still count it). Elsewhere such a miss is said plainly: "The
  provider did not reuse the cached prompt this time (re-read 48K tokens, $0.19)."
- **The inspector's Changes tab is now Review**, in both apps, the palette ("Open the
  Review tab") and the View menu. A saved window that was on Changes opens on Review.
  Charts get their own colours per built-in theme, checked for colour-blind readers, so
  status colours mean only status.
- **Every cached prompt misses once at this release.** The system prompt is now sent in
  two parts, `bash` gained its `description` parameter (which changes the tool list), the
  OpenAI Responses route sends cacheable items in their content-array form, and newer
  OpenAI models are asked for explicit cache mode. Each of these changes the bytes of
  every prefix a provider has cached, so the first request of each conversation after you
  upgrade reads its whole prompt at full price, and its usage record shows the miss. From
  the next request on, the cache is read as before, and more of it.
- **Ink, paper and one light.** Both apps and the terminal take a new palette from LOW's
  brand ink (`#15151f`): `low-dark` lifts the ink into its surfaces, `low-light` is paper
  with the ink as its text, and `accent` is the ink's own hue, lit (`#8f9dff` dark,
  `#3340c2` light): the colour of what is alive. Status colours are calmer, the tool verb
  is a neutral instead of gold, and the soft fills of errors, warnings and diff lines are
  lighter. Syntax colours follow: keywords in `accent`, types in `tool`, functions in
  `user`. `high-contrast` and `mono` are unchanged. Every text colour still reaches
  4.5 : 1, and the spec's contrast tables are recomputed from the tokens
  (`cargo run -p low-view --example design_tokens -- contrast`).
- **The mark.** The placeholder mark is replaced by LOW's own: two bars and a light,
  traced from the brand image into `docs/design/brand/mark.toml`, the one source of its
  geometry. The apps' logo icon, the window icon and the app icon all come from it.
- **The app icon** is drawn from the mark by `cargo xtask icon` (no image is committed):
  the mark in paper on an ink tile, with 16 and 24 px drawn at their size. The macOS bundle
  now always has an icon. A 1024 px PNG (`--png`, `LOW_ICON_PNG`,
  `apps/macos/Support/AppIcon.png`) still replaces it.
- **Motion tokens.** `[motion]` gains the durations, curves and springs of the new motion
  system (ui-spec.md 3.8); `fast_ms`, `base_ms` and `slow_ms` are now 140, 200 and 320 ms,
  and `micro_ms` (90) takes hover and press.
- **The UI specification** is rewritten for the frontier round: depth with restraint,
  the motion system, steps and trace, Review with hunk actions, the launch (6.14) and
  Allow everything (6.15).
- **A calmer transcript**, in both apps. Tool rows are quiet: a neutral verb, the argument
  and details muted, `+18 −4` in quiet diff colours until hovered, and a glyph that pops
  once when the call finishes. Read-only steps fold into one "explored" row. A failed call
  stays a closed log line while the turn goes on (the agent handled it); its card opens by
  itself only when it was the last thing a turn that failed did, or when it was your own
  `!command`. Reasoning rows are quiet, errors are a calm block with what to do, and the
  first two provider retries are silent. File changes are outlined marks with quiet
  counts. Session rows no longer repeat the model on their second line; the tooltip says
  it.
- **Motion.** Hovers fade in, presses scale, focus rings grow, toggles and segmented
  controls slide, disclosures turn their chevron and reveal by height. The transcript
  glides to its end while following, and the jump pill appears only when the end is far
  away (or something waits for you below), and stays until you are back. The one ambient
  motion is the working indicator: LOW's mark with its light gliding along the lower bar,
  on a `CALayer` on the Mac. Nothing is drawn once motion ends (the self-test's `settle`
  case checks it).
- **The terminal's header** draws LOW's mark and name, a light that says whether a turn
  runs or something waits, and ` ALLOW ALL ` in `warning` with a warning border in that
  mode.
- **Self-test**: the stream's redraws are reported without a limit (motion may draw at the
  display's rate; the text's own limit is `stream_layouts_per_s`), and the reading limit
  applies to the reading progress's new values (`read_updates_per_s`, was
  `read_redraws_per_s`).

### Added
- **Parallel sub-agents** ([docs/agents.md](docs/agents.md)). The model starts several
  sub-agents in one step by calling `task` several times; adjacent calls run as a batch,
  up to `[agents] parallel` at once (4 by default, 1 to 8), and the rest queue in call
  order. Results go back in call order, so the prompt cache does not depend on which
  finished first. A local model, and a server on this computer or a private network, run
  them one at a time (`[providers.<id>] parallel` overrides); the ChatGPT plan runs at most
  4. A batch shares one throttle: a rate-limit refusal holds every sub-agent back once and
  halves the number at once, which recovers by one a quiet minute. At most 16 start from
  one step. Each sub-agent keeps its own limits, and the sub-agents of one turn share three
  more: `turn_max_tokens` (1,000,000 input tokens), `turn_timeout_secs` (30 minutes, not
  counting time spent waiting for you) and `turn_max_cost_usd` (off); when one is reached
  the running ones stop, the queued ones do not start, and the turn goes on. Settings ›
  Advanced › Sub-agents gains "Run at once", "Most input tokens per turn", "Time limit per
  turn" and "Most cost per turn". Among a session's sub-agents a command that may write
  runs one at a time; reads, searches, fetches and read-only commands run together.
- **Seeing and stopping sub-agents.** In both apps a header chip, "3 sub-agents" ("3
  sub-agents · 1 waiting" when one needs you), shows while the turn has any and opens a
  fifth inspector tab, **Agents**: a tree of turns, sub-agents and their steps, with the
  selected one's task, report, steps, tokens and cost, and **Stop this sub-agent**, **Show
  in chat** and **Open log**. **Show agents** (⇧⌘G, Ctrl+Shift+G, the palette, `/agents`)
  opens it. The transcript titles a sub-agent "Sub-agent · {task}" instead of the raw
  `task`, and adjacent ones are one step, "3 sub-agents", with a line each; the status line
  says "3 sub-agents working · 1 waiting for you"; the sidebar's row carries the live count.
  The terminal says the same in its activity line and transcript, and opens a full-screen
  Agents tree on Ctrl+G or `/agents` (`s` stops a sub-agent, `c` shows it in the chat, `l`
  copies its log's path). "Stop this sub-agent" stops one and lets the turn go on; Esc
  still stops them all with the turn. A finished sub-agent's steps are read from its own
  log, and its final state is kept in the session's log, so the tree is there after a
  resume.
- **Approvals from several sub-agents** queue in the order asked, each named by its
  sub-agent, and only the sub-agent that asks waits. Each request is checked against the
  session's rules first, so "for this session" also answers the other sub-agents' matching
  requests already waiting. The card's "2 more waiting" badge is a **Next request** button
  (`]` and `[` with focus on the card, Tab in the terminal) that shows the next request
  without answering this one.
- **On the bridge**: `SessionState.agents`, the update's `agents` and `agent_steps`, an
  approval's `call`, the `session.agent` method, the `stop_agent` op, the `agents` action
  of `session.send`, and `agents` on the `status` app event
  ([docs/bridge-protocol.md](docs/bridge-protocol.md#910-sub-agents)). A sub-agent's usage
  records name its task (`agent`).
- **Settings in the terminal.** `/settings` (or `/config`), `/models` and `/usage` open
  Settings, the Model manager and Usage full screen in `low`, with the apps' rows and
  words, every row's value in words, who set it, and when a change applies ("now", "from a
  session's next context", "to sessions opened afterwards", …). `e` opens the file at the
  row's key in `$VISUAL`, `$EDITOR`, `[app] editor` or `vi` and reads it again after; `s`
  writes to this project's own `.low/settings.local.toml` instead of `config.toml`. A
  project's shared `.low/settings.toml` is shown, never written. `low settings [SECTION]`
  opens the same screen with no session ([docs/tui.md](docs/tui.md#settings)).
- **`low settings list | get | set | unset`**, the same rows without a full screen:
  `list` prints "Context › Warn at = 70 %  (default)  [context.warn_pct]" a row (`--changed`,
  `--section`, `--json`), `set` and `unset` check a write as Settings does and say when it
  applies, and `--local` writes this project's own file. Exit codes: 0 done, 1 refused, 2 a
  wrong command line ([docs/config.md](docs/config.md#low-settings)).
- **A settings change reaches an open session** as its key allows: permission rules,
  context limits and the like at once; reasoning, caching, memory, web search and MCP
  servers from the session's next context, so a prompt cache is not broken midway.
- **Attached files** ([docs/attachments.md](docs/attachments.md)). Any message can carry
  pictures, PDFs, text and code, Word documents, spreadsheets and slides: from the add
  menu (⇧⌘I, Ctrl+Shift+I), a drop, a paste, `@report.pdf`, `/attach` in the terminal or
  `low -p --attach`. LOW keeps one private copy of each in `<state>/files/`, read in a
  short-lived child process; shows each file's cost before sending; and sends it in the
  best form the model takes: the picture made smaller and stripped of location and camera
  details, the PDF itself or its text (big PDFs go as text unless you ask for the
  original), a scan's pages as pictures to a vision model, a document's or sheet's text.
  A file a model cannot take waits with a row of choices; one LOW cannot read is refused
  with the reason. The model cites files by handle (`#6.f1`, `#6.f1:p3`,
  `#6.f1:120-140`) and reads them again with `recall` after a compaction. Files are sent
  inline on every route, never to a provider's file storage. New settings under
  `[attachments]`; Settings › General › Attached files shows the store and cleans it up,
  and unused files go after `keep_days` (7). `low sessions export --files <dir>` copies a
  conversation's files.
- **Local models that read pictures.** `[[local.models]] mmproj` names a model's image
  projector, which llama-server is started with; `low local pull` downloads it with the
  model, and the catalog gains InternVL3 2B, Qwen3-VL 4B and Qwen3-VL 8B.
- **Web search on the ChatGPT plan, and every web search shown.** `[providers.chatgpt]
  web_search = true` (Settings › Providers › "Let ChatGPT search the web", off by default)
  offers the plan's own web search; a model that refuses it is sent the turn again once
  without it and remembered in `refusals.toml`. Searches from any provider now show as a
  step ("Searched the web · query · 5 results") that opens to the results as links, a
  failed one as "Web search failed · reason", and a cited answer gets a "Sources" row, in
  both apps and the terminal; usage records count `web_searches`.
- **Web searches show live.** A search the provider runs (Claude's web search, the
  ChatGPT plan's) appears as it starts, with the working indicator: "Searching the web ·
  query…" (Claude's query as it is typed; the plan says its query only once the search is
  done, so its row reads "Searching the web…" until then), "Opening docs.rs…", "Finding
  "fn main" on docs.rs…"; each further search adds its own row. Done, the row becomes the
  step it stays, in place. In both apps, the terminal and `low -p` (on stderr); the
  status line reads "Searching the web". Nothing sent back to the provider changes.
- **A command menu, and commands checked as you type.** `/` at the start of a message in
  the terminal opens a menu of the commands above the message box (↑ ↓ choose, Tab or
  Enter put one in, Enter on a name typed in full runs it, Esc closes it), as the apps'
  composers have. In all three, a known command is drawn in the accent colour and an
  unknown one in the warning colour with "No command /xyz · Tab to see them"; Enter keeps
  an unknown command in the box instead of sending it, Tab lists every command, and `//`
  sends the text as a message ([tui.md](docs/tui.md#the-command-menu)).
- **Paste an image or copied files.** Ctrl+V in the terminal reads the system clipboard:
  files copied in the Finder or a file manager attach, a screenshot goes to the tray as
  "Pasted image", and text is typed in. ⌘V or Ctrl+V does the same in both apps.
- **One way of working, and your own profiles.** LOW works the same for every task: one
  built-in profile with every tool (web search and sub-agents included) that starts in
  your default mode, and nothing to choose in the apps. Sessions, configs and
  `--profile` that name the earlier `code`, `general` or `research` get it, quietly. A
  profile of your own in `<config>/profiles/` sets who LOW is, its tools, mode, memory and
  skills, as an advanced option: `low --profile <id>` or `[profiles] default`
  ([profiles.md](docs/profiles.md)).
- **Skills.** Folders with a `SKILL.md` in `<config>/skills/` and, in a trusted project,
  `.low/skills/`; the model sees a one-line index and loads one when a task matches it.
  Settings lists them with a toggle each, `/skills` in the terminal, and `[skills]
  disabled` leaves some out ([skills.md](docs/skills.md)).
- **Handles and `recall`.** Every turn and tool result has a handle (`#6`, `#6.3`): the
  gutter shows it on hover, the block menu copies it, a link to it, or quotes it, and `#`
  in the composer completes turns and calls. `#6.3` and `src/x.rs:40` in an answer become
  chips that go to the block or the file. The model reads `[#6.3]` on a result's first
  line and can read a result or its lines back with `recall`.
- **Steering.** "Send now" on a waiting message (Enter in an empty box in the terminal)
  sends it into the running turn after the current step, instead of after the turn.
- **Fork from here.** A block's menu, the session row, the palette and `/fork` copy a saved
  session up to that point into a new one with the same model and profile, whose first
  request still reads the parent's prompt cache (`low sessions fork`).
- **Sessions without a project.** A session can start in a new scratch folder; the apps
  list those under "No project".
- **Images.** Attach PNG or JPEG images (up to 5 MB) from the add menu, by dropping or by
  pasting, when the model reads images; a model that reads none says so instead.
- **Web search** for cloud models that offer their provider's own (`[tools] web_search`),
  fixed for a context epoch, never for local models and not on the ChatGPT plan route yet.
- **The model manager in three views**, in both apps: Library (cards with a detail panel
  that plans memory for a context size, and an "Add a model" tile), Discover (filter
  chips, a Hugging Face look-up, a download ring that turns into Run) and Activity
  (downloads with their rate, loads and benchmarks). A loading model shows its four stages
  with the time the last load took, and the sidebar foot has one transfers row.
- **`providers.<id>.hide`** leaves models out of every picker (Settings › Providers ›
  Models). A built-in provider's table needs no `type` for it.
- **The bundled interface face**: a Latin subset of Inter 4.1 (OFL) draws the egui app's
  text the same on every system.
- **A screenshot harness** for design rounds: `LowApp --screens DIR` draws the Mac app's
  screens from fixtures (FakeHost, a fixed clock, in-memory settings) at 2x, with tall
  shots cut into tiles, and `LOW_SCREENS_DIR=DIR cargo test -p low-app
  --no-default-features --test screens -- --ignored` draws the egui set. Neither reads or
  writes your settings.
- **Review**, the inspector's tab for what the agent changed, in both apps: one scroll of
  files and hunks; Keep folds a hunk you have checked (kept marks survive a restart, and a
  hunk whose text changes is not kept any more); Revert undoes one hunk alone, guarded by
  the file's content hash, so a file that moved on since its diff is refreshed instead of
  reverted, and during a turn it waits for the turn's end; line comments, sent as one
  message ("Review comments: …"); the path opens the file at its line (`[app] editor`, or a
  toast says why it could not); keys N/P, Shift+N/P, A, X, C, O and Shift+A. Review mode
  gives the tab the chat area's width in place, in both apps (see "Review, redesigned"
  under Changed). Host protocol: `revert_hunks`, `Diff.rev`, and on each changed file
  `hunks`, `deleted` and `binary`.
- **Plan**, the inspector's tab for the agent's to-do list: progress, each step's time and
  actions, a click on a row scrolls the conversation to where it ran; edit, skip, move,
  remove or add steps (`edit_todos`; during a turn it applies at the next step), and "Ask
  LOW to revise the plan…". In plan mode it also shows the plan's two approve buttons. The
  composer's top shelf says the step ("Step 4 of 5 · …") and shows five progress segments.
- **The Usage page, rebuilt**, in both apps: five tiles (Spend, Tokens, Cache, Speed, Work;
  each a button that sets the chart's metric, Speed opens the speeds by who pays); a chart
  stacked by model, project or kind with a legend that filters, a crosshair and a tooltip
  with every series, and a drag that narrows the range (Esc undoes it); Where it went; a
  calendar of days for Year and All; Cache health (the cached share, avoidable misses by
  reason and what they cost, "What is this?"); and a waterfall of a session's requests.
  `low usage` prints the cache line. Host protocol: `UsageQuery.series_by` and `.unit`
  (hour bars over at most two days), `UsageSummary.series_groups` and `.cache_misses`,
  `UsageTotals.cache_expect`, `.saved_usd`, `.ttft_ms` and `.out_tps`. Both apps' words are
  locked by `usage-format.json`.
- **`[secrets] store = "file"`**: keep API keys and sign-ins in `credentials.toml`, readable
  only by you, and never touch the OS keychain (so macOS never asks for a password). Keys
  saved in the keychain before must be added again.
- **`[app] editor`**: the command the Review tab opens a changed file at a line with
  (`"code -g {path}:{line}"`); without it, the system's default application.
- **The agent says what it is doing.** On the Claude models that write progress notes
  (Fable 5.2, 5.1 and 5, Mythos 5.2 and 5.1, Opus 5.5, Sonnet 5.5), LOW asks for them
  (`thinking.display: "updates"`) and shows each note as the title of the step it starts;
  a model that refuses them gets reasoning summaries instead, remembered for the run.
  `[ui] reasoning` chooses notes (the default), summaries or nothing. The prompts ask the
  model to say in a line what it is about to do and to close with a recap, and after five
  silent tool steps the engine reminds it once (at most twice a turn; never in headless
  runs or with `[agent] narrate = "off"`). `bash` takes an optional `description` ("Run
  the parser tests"): it is the command's row, and its approval asks in those words, "Run
  the parser tests?", in the terminal and both apps (approval requests carry it as
  `label`).
- **Steps.** All three interfaces draw what the agent did as titled steps on a trace rail,
  with the prose between them as it is. A finished step is one line ("Checking the lexer's
  comment handling · 3 actions · 0:08"); the live one shows its last three trace rows; a
  `task` call is a step of its own. While a to-do is in progress the live step says
  "live · 2 of 5", and on the Mac that chip opens the Plan tab. In the terminal the trace
  glyphs are `◌` running, `◆` waiting, `✓` done, `✗` failed and `–` denied or stopped
  ([tui.md](docs/tui.md)).
- **The launch.** LOW's mark assembles from 219 dots, locks, and docks into its place in
  the header (the terminal) or the sidebar's brand row (the apps) in 2 seconds; any key
  ends it and still reaches the message box. The terminal plays it once per minor version
  (`[ui] intro`), at 15 frames a second over SSH, as a short mini form in a small window
  and not at all in a tiny one, and never with reduced motion, `LOW_INTRO=0` or
  `TERM=dumb`; the apps play it on every cold launch (`[app] intro`), and not in
  low-memory mode.
- **Prompt caching.** The tools, then the system prompt in two parts (the profile's own
  text, the same for every project and day, then the environment line, extra
  instructions and memory), then the conversation: on Anthropic with one-hour breakpoints
  on both system parts and the automatic five-minute one on the tail (`[cache]
  stable_ttl` and `tail_ttl`); MCP tools are sorted by server and name; OpenRouter's
  `anthropic/*` models get `cache_control`; newer OpenAI models get explicit breakpoints
  at 30 minutes or 12 hours. Inside a conversation an effort change rides as a control
  message just before your next message (Claude's per-message effort, OpenAI's
  `configuration_update`), so the cached prefix stays; elsewhere LOW says once that the
  conversation will be read again, and what that costs. Every request records what it
  expected to read from the cache and, when it read much less, why (`expired`, `effort`,
  `tools`, `system`, `rewind`, `unknown`); the first miss of each reason in a session is a
  quiet notice, `low doctor` lists the last ten `unknown` ones, and a turn's foot and the
  terminal's status bar say how much was cached ("97 % cached"). See
  [caching.md](docs/caching.md).
- **The rest of the motion.** The context meter glides to new values and pulses once on
  crossing a mark; an approval card rises in and, on Allow, folds into its tool row, whose
  glyph pops; a theme change cross-fades the whole window; side panes open on the smooth
  spring and the inspector's tabs cross-fade. On the Mac toasts slide in from the right
  and the stack reflows, the selected session row has a 2 pt accent rail, and `[app]
  motion` reaches the window's look.
- **Narration and caching, the groundwork.** The protocol carries progress notes (cells of
  kind `note`, `Event::BlockStart.note`, `Shown.notes`) and command labels (`label` on
  tool cells and `Event::ToolStarted`); usage records say what each request was expected
  to read from the cache and why it missed (`cache_expect`, `cache_miss`), and a turn's
  totals its cached share (`cached_pct`). Requests carry the system prompt in two cached
  parts, the reasoning display and the cache plan, and a control message can change the
  effort without touching the cached prefix. The transcript's titled steps are
  `low_view::group::steps`, with the parity cases of `tests/fixtures/ui/steps.json`.
- **New settings.** `[ui] reasoning` (`notes`, `summaries`, `off`), `[ui] intro` and
  `[app] intro` (the launch animation: `once`, `always`, `never`), `[app] motion` (`auto`,
  `full`, `balanced`, `reduced`), `[cache] stable_ttl` and `tail_ttl` (`5m`, `1h`), and
  `[agent] narrate`; both apps' Settings show them. Tool steps' "Grouped" is now
  "Steps".
- **The brand row** at the top of both apps' sidebars, a status named "LOW" whose value is
  its light in words ("1 session needs you").
- **Allow everything, the groundwork.** A fifth permission mode, `allow-all` (aliases
  `bypass`, `yolo`), taken by a session only in a project where the user confirmed it
  once (kept in `<state>/acks.toml`), and never a default: `permissions.default_mode =
  "allow-all"` does not read. A headless run needs `--dangerously-allow-all`, which also
  implies `--dangerously-auto`. Until its own rules land it allows what auto mode allows.
  The protocol gains `permissions.allow_all_info`, `permissions.ack_allow_all`,
  `permissions.forget_acks`, a status's `modes`, and an approval's `scopes`, `rules` and
  `why` with the `allow_tool` decision ("every bash call this session"; never offered for
  a risky call).
- **Allow everything.** The fifth mode runs every edit inside the project, every command,
  `fetch` and MCP tools without asking. Your `deny` rules, credential stores and edits
  outside the project are still refused; your `ask` rules, leaving the sandbox and a short
  set that cannot be undone (erasing a disk or your home folder, `mkfs`, `shutdown`, …)
  still ask. It is the mode menu's last item, in the palette and in `/mode allow-all`,
  never in the Shift+Tab cycle. The first time in a project a dialog (in the terminal, a
  modal where `y` confirms) says what still asks and what is blocked, and whether the
  sandbox is on; Cancel is the default and a click outside does not close it. While a
  session is in it: a 2 pt warning rail on the composer, a header chip "Allow everything"
  that returns to Ask, a warning ring on its sidebar row, "Allow everything · sandbox on"
  on the idle status line, "allowed by mode" on each call a lower mode would have asked
  about, and one notice at the end of the turn counting them. Settings › Permissions ›
  "Forget confirmations" asks again. See `docs/permissions.md`.
- **Approvals offer their scopes in words**: allow once, allow this pattern for this
  session, "Allow every bash call this session", or this pattern for this project (saved
  to `.low/settings.toml`), with a line saying why a request is asked every time. In the
  terminal, `t` allows the whole tool.
- **The mouse in the terminal.** The wheel scrolls the chat, 3 lines a notch, and a click
  on "↓ 42 lines below · End" follows again. Hold Shift (Option in iTerm2) to select text.
  `[ui] mouse = false`, `/mouse off` or `LOW_TUI_MOUSE=0` leave the mouse to the terminal.
  `docs/tui.md` lists what each terminal does.
- Host protocol: a tool summary's `allowed_by_mode` and `by_user` (the user's own
  `!command`), each left out when false (`tool_flags.jsonl`); `PROTOCOL` stays 1.
- **Derived colour roles** for custom themes, all mixed from the twenty base colours so
  existing themes need no change: `quiet` (trace and reasoning text), `error_quiet`,
  `warning_quiet`, `success_quiet`, `diff_add_quiet`, `diff_del_quiet`, `primary` and
  `on_primary` (the primary button), `raised` (the composer and cards), and the layers
  `highlight` and `glow`. Each can be set in a theme's `[app]` table (`docs/themes.md`).
- **Shared motion maths** in `low_view::motion`: springs, Bézier curves, the motion tier
  (`full`, `balanced` while a local model is loaded, `reduced`), the frame scheduler's rule
  (no frame once nothing is live, ambient frames within a share of one core), the working
  indicator's phase and the launch animation's dots. `tests/fixtures/ui/motion-vectors.json`
  and `intro-vectors.json` pin them for every port. Both apps' looks carry the tier.
- **Brand files**: `low_view::brand` (the mark, the 1x and 2x dot maps),
  `Brand.generated.swift` (the mark and wordmark as SwiftUI shapes) and
  `tests/fixtures/ui/logo-dots.json`, written by
  `cargo run -p low-view --example design_tokens -- brand`.
- **Self-test**: the `settle` and `launch` cases, and the fields `stream_layouts_per_s`,
  `launch_ms` and `launch_live` (`docs/app-perf.md`).
- **Usage history** (seam). Every model request's tokens, and its cost when a price applies,
  are kept on this computer in `<state>/usage/` and in the session's log, for the coming
  Usage screen and `low usage`. Nothing is sent anywhere; `[usage] record = false` turns it
  off. Prices come from a table shipped with LOW (Anthropic and OpenAI list prices, each
  with the date it was read and its page; cache writes at both lifetimes; OpenAI prompts
  over 272K tokens have no price), with `[[prices]]` in config.toml winning over it. A
  ChatGPT plan is "Included in your ChatGPT plan"; local models are "Local". `cargo xtask
  prices-check` lists prices older than 90 days. Host protocol: `usage.summary`,
  `usage.records`, `usage.export`, `usage.prices`, `usage.update_prices`, the
  `usage_import` job, `Status.billing` and `Status.price`, the error kinds `offline`,
  `not_configured` and `invalid`.
- **MCP servers.** LOW connects to Model Context Protocol servers over stdio and Streamable
  HTTP. It supports revision 2026-07-28 and the 2025-11-25 line, and finds out which one a
  server speaks. Their tools appear as `mcp__server__tool`, and the caps keep tool specs
  small for local models. Permission rules read `mcp(server:glob)`. A project's own servers
  run only when the project is trusted and the command is pinned. Settings › MCP servers in
  both apps, and `low mcp`, show each server's state, tools, key and log. See
  `docs/mcp.md`.
- **Hooks.** Commands run before and after tool calls and when a turn ends
  (`[[hooks.pre_tool_use]]`, `[[hooks.post_tool_use]]`, `[[hooks.stop]]`). Exit code 2
  blocks a call. Each hook has a 30 s timeout. A project's hooks run only when the project
  is trusted and they are pinned. See `docs/hooks.md`.
- **Sub-agents.** The `task` tool runs a read-only sub-agent with its own step, time and
  token limits. Its approvals reach you labelled "From the sub-agent: …", and its log is
  kept with the session. Cloud models only, unless `[agents] local = true`. See
  `docs/agents.md`.
- **OS sandbox** (`[sandbox] enabled`). Commands from `bash` and `!` run in Seatbelt on
  macOS, or bubblewrap, else Landlock with seccomp, on Linux. A probe battery checks the
  sandbox before LOW trusts it; if a probe fails, commands are refused. Auto mode is offered
  when the check passes. `low doctor` and Settings › Permissions show the result. See
  `docs/sandbox.md`.
- **Check for updates**, only when you click: one request to LOW's releases page, with
  nothing about you or your computer. See `docs/updates.md`.
- **Commands are found when the app starts from the desktop.** The egui app and the Mac
  app's helper adopt the login shell's PATH once, so MCP servers and hooks find `npx` and
  other tools. Host protocol: `hello.has_releases` says whether update checks can run.
- **The inspector's Model tab shows a local model's memory**, its KV cache type and how
  many other sessions wait for it, in both apps. The model manager's machine line names
  the llama.cpp version, and in low-memory mode a model that would leave less than 1 GB
  for everything else is marked.
- **The egui status line says "Compacting"** while a conversation is being compacted.
- **Settings › Advanced › Renderer** in the egui app (`[app] renderer`), and **Copy
  diagnostics** and **Choose a file…** in onboarding on the Mac.
- **low-app.exe carries a version and an icon** on Windows.
- **Prompt caching on OpenAI.** Requests to the ChatGPT plan and to api.openai.com carry a
  per-session `prompt_cache_key`, so a session's repeated prefix is read from the cache.
- **Sign in with ChatGPT**, so eligible requests use your ChatGPT plan (Plus or Pro):
  `low auth login chatgpt`, **Continue with ChatGPT** in both apps, and the provider
  type `chatgpt` (more accounts or workspaces as `[providers.<id>] type = "chatgpt"`).
  It follows OpenAI's documented flow for open-source apps: a one-time page on
  127.0.0.1, PKCE, checked ID tokens, LOW's own registration per account, rotating
  refresh tokens kept in the keychain (or `credentials.toml`), and revocation on
  `low auth logout`. Requests go to OpenAI's Responses API with `store: false`; the
  model list is your account's own. Usage is reviewed at
  https://chatgpt.com/settings/usage. Host protocol: the `sign_in` and `sign_out` job
  kinds, `Job.open_url` and `KeyStatus.account`.
- **Local models load when needed.** Opening, resuming or listing a session never starts
  llama-server: the model loads on the session's first message (or a compaction, or Run),
  the status line says "Loading" with what it needs of the memory, and a start that is
  cancelled kills a server still loading. Stop in the inspector's Model tab, the sidebar
  foot and the model manager stops a model (it asks first when sessions use it), and a
  model LOW started stops by itself after `[local] idle_minutes` without a turn.
- **Switch the model inside a session.** `/model provider/model` (terminal and apps) and
  the composer's model picker switch the session's model in place, keeping the
  conversation. The picker lists every model to choose from one list, grouped: this
  computer's, each ChatGPT plan, the API-key providers and your servers. Settings ›
  Default model sets the model for new sessions and offers "Use in this session".
- **Sessions share a local model fairly.** Sessions that use the same local model take
  turns (first come, first served; a turn waiting on you hands the model on after 20 s):
  the others say "Queued for <model>" and who is ahead. Idle sessions you are not looking
  at hibernate, the session you focus is pre-warmed, and the status line shows the price
  of switching a model's cache. `low local bench` and Benchmark in the model manager
  measure a model's reading and writing speeds and save them to config.toml.
- **`low app`** (alias `low gui`) opens the app, or the running one: `low app PATH`
  opens a folder, `--resume ID` a saved session, `-m MODEL` the model a newly started app
  uses, `--dry-run` says what it would do. `/app` in the terminal interface hands the
  session, and a local model's running server, over to the app. `low-app` runs one
  instance and forwards to the running one.
- **Key bindings and your own commands** (`docs/keys.md`): one `[keys]` table that the
  terminal interface and both apps read, and Settings › Keybindings writes in place; slash
  commands as Markdown files in `<config>/commands` and a trusted project's
  `.low/commands`, in `/help`, `/` completion and the command palette.
- **Project settings and workspace trust** (`docs/trust.md`): `.low/settings.toml` and
  `.low/settings.local.toml` layer over config.toml (a project may also name its own
  `default_model`), only in folders you trust. LOW asks "Trust this folder?" before the
  first session of an undecided folder that has something to trust (a dialog in both
  apps, a prompt in the terminal); answers live in `<state>/trust.toml`. A memory file's
  `@` imports are read only in trusted folders.
- **Banners for what goes wrong.** A session says, with the buttons that fix it, when its
  local model could not be loaded, does not fit (with "Use 32K", "Use q8_0" and other
  remedies that edit the model's entry in place), stopped, when there is no connection, a
  key was rejected, llama.cpp is missing, the context is full, or its folder is gone
  ("Locate…" moves the project and its sessions to the new folder). A config.toml that
  does not read shows an error banner with Open config.toml and Reload, and LOW runs on
  its defaults meanwhile.
- **Syntax highlighting** in code blocks, in both apps: a table-driven lexer for Rust, C
  and C++, the Java family, JavaScript and TypeScript, Python, Go, SQL, shell, JSON, TOML,
  YAML, HTML and XML, CSS and diffs. A block is coloured once it is complete, if it has at
  most 400 lines, and not in low-memory mode.
- **Low-memory mode** on machines with 8 GB or less, or by the setting: smaller transcript
  windows, no syntax colours, slower redraws, said once in a toast.
- Tool cards say how many lines a command's whole output had ("212 lines · last 60
  shown"); the inspector's Model tab shows the local model's server log; the session's row
  and status line say when the conversation is being compacted.
- **The LOW app**, built to one UI design (`docs/design/ui-spec.md`) in two builds: a
  native SwiftUI app for macOS 14+ (`LOW.app`, with `low host --stdio` as its helper)
  and `low-app` (egui) for Windows, Linux and macOS 11–13.
  - A window of many sessions: projects and sessions in a sidebar with their state
    (working, needs approval, asked, finished, failed), search, rename, archive, pins,
    and notifications for sessions in the background.
  - The chat view: messages, reasoning, grouped tool steps, code blocks, diffs with
    line numbers, file chips, and approval, plan and question cards in the conversation.
  - The composer: `/` commands and `@` file completion, mode, model and effort pickers,
    queued messages that can be taken back, and a plan strip; a status line with a live
    context meter.
  - The inspector: changed files with diffs, review marks and revert; the plan; the
    context window by category; the model and its server; rewind with a preview of the
    files it restores.
  - The local model manager: installed models, a catalog with a memory-fit bar for this
    machine, downloads that pause and resume, and the servers running now.
  - Onboarding (local model, API key, or a server you run), every setting of the app,
    the command palette, the session switcher and an editable keymap.
  - The terminal view: a session's chat area can show LOW's terminal interface instead.
- The host protocol (`docs/bridge-protocol.md`) between the Mac app and its helper, with
  shared fixtures that both sides test against.
- Release archives ship `low-app` beside `low`; a universal, notarisable disk image for
  the Mac app.
- Cargo workspace with `low-types`, `low-providers`, `low-local`, `low-core` and the `low` binary.
- OpenAI-compatible streaming adapter with llama-server support (reasoning text, timings,
  prompt-reading progress, exact token counting via `/apply-template` + `/tokenize`).
- `low doctor`: system, GPU budget from `llama-server --list-devices`, binary capabilities,
  configured providers.
- `low -p`: one-shot prompts with `text`, `json` and `stream-json` output.
- Local model manager: GGUF metadata reader (tolerates custom quantisation types), model
  shape analysis (full / sliding-window / recurrent / looped layers), memory-fit calculator
  matched to llama-server's own projection, and a detached llama-server manager with early
  abort, adoption across processes and clean stop (`low local inspect|plan|run|stop|ps`).
- Chat-template sniffing: tool support and thinking controls (`reasoning_effort`,
  `enable_thinking`) are detected automatically.
- Agent engine: streaming tool loop with approvals, interrupts, retries, loop detection,
  tool-call repair and compaction; tools `read`, `write`, `edit`, `glob`, `grep`, `bash`,
  `todo`, `fetch`, `ask`, `exit_plan`.
- Permission system: plan / ask / accept-edits / auto modes, allow-ask-deny rules, a path
  guard for credential folders, and a shell classifier for risky commands.
- Context engine: append-only epochs (prefix-cache friendly), tool-result caps sized to the
  model's reading speed with spill files, usage reconciliation, `/context` report, memory
  files (`LOW.md`, `AGENTS.md`, imports).
- Sessions: append-only JSONL logs, `low -c` / `--resume`, `low sessions`, `low export`, and
  `/rewind` that restores files changed since a checkpoint.
- Context extras: pins re-injected after compaction, `@file` / `@file:a-b` mentions,
  `/memory reload`, and `# note` to append to `LOW.md`.
- Claude through the Anthropic API (version 2026-10-21): adaptive thinking with effort,
  prompt caching, eager tool-input streaming, server-side refusal fallbacks, cost tracking;
  keys from env or `low auth set` (private `credentials.toml`).
- Terminal UI with four built-in themes, markdown rendering, approval dialogs, live reading
  progress, context meter and slash commands; UI preferences persist in `<state>/ui.toml`.
- `low local pull`: Hugging Face downloads that read the remote GGUF header first, show how
  each file would run on this machine and recommend one; resume interrupted downloads,
  verify SHA-256, skip draft models, and register the model in `config.toml` (comments
  kept). `HF_TOKEN` (huggingface.co only) and `HF_ENDPOINT` mirrors are supported.
- `low local catalog` and `low local ls`: suggested models (official, ungated, with tool
  calls) and the models already on disk.
- `low setup`: a guided first run for local models, Claude, OpenAI, OpenRouter, Ollama and
  other OpenAI-compatible servers; offered automatically the first time `low` starts.
- Release workflow: macOS, Linux (glibc and static musl) and Windows archives, with the
  app (`low-…`) and terminal-only (`low-lite-…`), plus `SHA256SUMS`, as a draft release
  on each tag.
- Documentation: local models, the context system, configuration, themes, architecture.
- API keys are saved in the OS keychain (macOS Keychain, Windows Credential Manager, the
  Secret Service on Linux), with `credentials.toml` as the fallback; `low auth status`
  shows where each key comes from, and `LOW_KEYCHAIN=off` keeps keys in the file.
- Background jobs in the session host for the app: model downloads with progress that
  pause (cancel) and resume, and survive a restart (`<state>/jobs.json`); API key checks
  and provider model lists. Setup and pull logic now live in `low-core`, shared by the CLI.

### Removed
- The single-window GUI that was the `gui` feature of `low`: the app is `low-app` or
  `LOW.app`, and `low` is built without egui. `low gui` is now an alias of `low app`.

### Fixed
- **Pasting a screenshot did nothing.** The Mac composer enabled Paste only for text, and
  the egui app read only TIFF images on macOS, so a PNG on the clipboard pasted nothing;
  both now paste PNG and TIFF images and copied files.
- **The terminal could stop a local model in the middle of a turn** when its idle timer ran
  out; it now stops one only between turns.
- **The transcript lost its place when the inspector opened or closed** in the egui app:
  it jumped to the top, the "Jump to latest" pill came in, and the window kept drawing
  frames for a moment after it should have been still. Its scroll state now keeps its id
  whatever is drawn beside it.
- **A session's "reads images" went stale after a model switch**: the switch now says
  whether the new model reads images, or that it is not known yet.
- **Switching chats in the macOS app redrew more than it needed to.** Going back to a chat
  kept in memory made every message again and re-parsed its markdown; the cells it already
  had are now kept, with their parsed markdown and what you opened. A chat just switched
  to shows at its end at once instead of gliding there while its rows are measured (up to
  a second on a long chat). The inspector is one panel across switches, filled in after
  the chat's first frames; before, a switch rebuilt it, and it could stay empty. The
  self-test's new `switch` case times a switch (`switch_ms`, at most 150 ms) and checks
  that a switch back re-parses nothing.
- **Dragging the sidebar's or the inspector's edge did not resize it** in the macOS app,
  and a narrow window could show the inspector the window had put away. Both panes now
  take their width ranges (216–420 and 300–640) and keep a dragged width.
- **A ChatGPT plan chat took a second or more to open.** Opening one asked OpenAI for the
  plan's model list (and renewed the sign-in first when it was due) only to learn the
  model's context window, so the transcript waited on the network, often past the launch
  animation. The apps now open it at once: the window comes from config.toml or the list
  as last read (`<cache>/chatgpt-models.json`), and a window neither names is settled
  before the session's first request.
- **Scrolling up while a chat ran could make it vanish in the terminal.** The terminal no
  longer shows its own scrollback in place of LOW's screen, the view holds still on what
  you are reading while lines arrive below (a label counts them), and the wheel or arrow
  keys no longer replace or clear what you were typing: Up keeps your draft and Down past
  the newest message brings it back. Only the lines in view are drawn, and a streaming
  answer re-parses only its tail. Tool output and model text reach the screen without
  escape sequences or control characters.
- **Permissions asked too often, or too broadly.** A command is read part by part:
  `cd sub && npm test` asks only about `npm test`, heredocs and `$(…)` are read for what
  they run, `git commit -m "$(cat <<'EOF' …)"` is not flagged, and a command with several
  new parts asks once. Your `deny` and `ask` rules match each part of a command. An `edit`
  rule covers `write`. Answering "for the session" to a request with no pattern allows it
  once instead of granting the whole tool. `bash` output loses colour codes and progress
  redraws before the model reads it.
- The Mac app now saves the context window you give a custom server's model. It used to
  send a value the host refused, and the error was hidden.
- **A live session counted each request twice.** Its requests now match what the session
  shows after a resume (`/stats`, the inspector, `stats.requests`).
- **Compaction's own request was not counted.** A turn that compacted, and the session's
  totals, now include the summary request; a `/compact` between turns counts at once and
  after a resume.
- Saved keys (`low auth set openai|openrouter`) are used for the built-in OpenAI and
  OpenRouter providers, not just environment variables.
- `headers` and per-model `context_window` in `[providers.<id>]` now take effect.
- gpt-oss, Gemma 2/3 and other models whose sliding-window layout llama.cpp hard-codes
  are sized correctly (half of gpt-oss's layers use full attention, not none).

[Unreleased]: https://github.com/mayankhansraj12/LOW/compare/v0.3.4...HEAD
[0.3.4]: https://github.com/mayankhansraj12/LOW/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/mayankhansraj12/LOW/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/mayankhansraj12/LOW/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/mayankhansraj12/LOW/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/mayankhansraj12/LOW/compare/v0.2.3...v0.3.0
[0.2.3]: https://github.com/mayankhansraj12/LOW/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/mayankhansraj12/LOW/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/mayankhansraj12/LOW/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/mayankhansraj12/LOW/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/mayankhansraj12/LOW/releases/tag/v0.1.0
