# The OS sandbox

LOW can run the commands of `bash`, your own `!` commands and background commands inside
the operating system's sandbox. **It is off until you turn it on** (`[sandbox] enabled =
true`, or Settings › Permissions › Sandbox › "Run commands in the OS sandbox"); while it is
off, commands run with your own rights, and every session says "sandbox off" beside its
mode ([below](#what-each-session-says)).

A sandboxed command can write only to:

- the project folder;
- the session's folder;
- the temporary folders (`$TMPDIR` and `/tmp`);
- the project's own folder for tool caches, `<cache>/commands/<project>`
  ([below](#tool-caches));
- the folders in config.toml's `[permissions] add_dirs`.

Inside those folders it still cannot write `.low/`, `.git/hooks`, `.git/config`, the
session's `snapshots/` and `agents/`, its `spill/` (where LOW writes long outputs and the
background commands' logs, so a link put there could send LOW's writes elsewhere), or the
files LOW reads back outside the sandbox:
the session's `procs.json` (the background commands LOW stops when the session opens
again) and `manifest.json` (the checkpoints), with the names each is written under first.
On macOS it cannot rename the folders that hold these either (`.git`, the project, the
session's folder, and a folder above them that another of these folders holds, such as a
project inside an `add_dirs` folder): a folder moved away could be replaced by a copy with
a forged `procs.json` or hook in it. Files and folders inside them are created, renamed
and deleted as usual. On Linux this differs ([below](#linux-bubblewrap-then-landlock)).

What LOW itself writes or reads there, outside the sandbox, never goes through a link a
command put in place:

- a long output's spill file is written as a new file: what is at its path is removed
  first, and a `spill/` that is a link gets nothing;
- a background command's log is read for "Show output" only as a plain file in the
  session's folder, reached through no link;
- a rewind or a revert puts nothing back through a folder that a command replaced with a
  symbolic link (in the project or an `add_dirs` folder): the file is not restored, and
  the rewind dialog and the notice say "a folder on its way is a symbolic link now".

It cannot read:

- `~/.ssh`, `~/.aws`, `~/.azure`, `~/.gnupg`, `~/.config/gcloud`, `~/.config/gh`,
  `~/.kube`, `~/.docker`, `~/Library/Keychains`, `~/.netrc`, `~/.git-credentials` and the
  browsers' profiles (the credential stores of [permissions.md](permissions.md#credential-stores));
- LOW's own secrets: `credentials.toml` in LOW's config folder (your keys and sign-ins
  when the keychain is not used) and the sign-in state in `<state>/auth`;
- other tools' token files: `~/.cargo/credentials.toml` and `~/.cargo/credentials` (also
  under `$CARGO_HOME`), `~/.pypirc`, `~/.gem/credentials`, `~/.config/hub`,
  `~/.terraform.d/credentials.tfrc.json`, `~/.vault-token` and `~/.pgpass`. Each tool
  reads its file only to publish or sign in, and works without it otherwise.

`~/.npmrc` and `~/.m2/settings.xml` stay readable: npm and Maven read their settings
there on every run, not only their tokens. npm without its file drops them without a
word, the registry it names too, and would install from the public one.

It has no network unless you turn the network on, or allow some domains through LOW's
proxy ([the allowlist](#the-network-allowlist)). (On Linux's Landlock path some of this
does not hold; [below](#linux-bubblewrap-then-landlock).)

A project's own `.low/settings.toml` `add_dirs` let LOW's edit tools write there, but they
never widen the sandbox.

LOW itself is not sandboxed, and neither are `fetch`, MCP servers or hooks, so they still
go through permission rules and trust ([permissions.md](permissions.md),
[trust.md](trust.md)). The readers of attached files are sandboxed on macOS, Linux and
Windows whatever `[sandbox]` says ([below](#the-reader-child)). Windows has no sandbox for
commands yet ([below](#windows)).

```toml
[sandbox]            # config.toml only
enabled = false
network = false      # true: sandboxed commands use the network; "allowlist": only the domains allowed
allow_sets = []      # with "allowlist": LOW's named sets ("rust", "npm", …)
allow_domains = []   # with "allowlist": "internal.example.com", "10.1.2.3:8443"
```

Settings › Permissions › Sandbox has the same rows: "Run commands in the OS sandbox",
"Network for sandboxed commands" (Off, On, Allowlist), "Sites commands may reach" (a switch
per set) and "Other domains", then the status, "Check again", and the probes under
"Details" (`/settings permissions` or `low settings permissions` in the
terminal, where `d` opens the details). `low doctor` says first whether commands run
inside the sandbox now, then what its check found. It checks the sandbox every time it
runs, as if it were on when it is off, so it also tells you whether turning it on would
work:

```
sandbox: on · commands run inside seatbelt · network off
  check: seatbelt · verified (14 probes) · network off
  macOS 27.2.1 · /usr/bin/sandbox-exec
```

The first line is one of:

- `on · commands run inside seatbelt · network off` (or `network on`, `network allowlist`);
- `on · not checked yet: the first command waits for the check`;
- `on · commands are refused: the check failed (network_refused (…))`;
- `off · commands run unsandboxed ([sandbox] enabled = false in config.toml)`;
- `unavailable · commands run unsandboxed (…)`, with why there is no sandbox here.

With the sandbox off, the check's line ends `(as if it were on)`. When a probe fails,
`low doctor` prints a `failed:` line for each, and what to do. "Copy diagnostics" in the
apps copies the same lines; it runs no probe, so with the sandbox off and never checked it
says `check: not run yet (low doctor runs it)`.

When "Run commands in the OS sandbox" is on and there is no sandbox on this computer, the
status under it reads "On, but there is no sandbox on this computer: commands run
unsandboxed".

A change of `[sandbox]` applies to sessions you open afterwards.

## What each session says

A session keeps the sandbox it was opened with, so it says its own, never the one
Settings has now. The LOW app, the Mac app and the terminal say it in the same words:

- **Beside the mode** (the chip after the mode picker in the LOW app and the Mac app,
  after the mode in the terminal's header), in every mode: "sandbox on", "sandbox on ·
  network", "sandbox on · allowlist", "sandbox checking", "sandbox off", and, in the
  warning colour, "sandbox unavailable" and "sandbox check failed". In the LOW app and the
  Mac app its tooltip says what that means for the session's commands, and, when Settings
  has changed since the session opened, that the change applies to new sessions. The LOW
  app hides the chip in a window narrower than 640; the Mac window is never that narrow.
- **The Allow everything confirmation**: with the sandbox on, "Sandbox on: commands start
  inside it and can write only inside this project and cannot use the network. One the
  sandbox stops may run again outside it without asking, unless it reads credentials, runs
  as administrator or runs what LOW cannot read." (with the allowlist: "and reach
  only the allowed domains"; with `always_ask_to_leave`: "Leaving the sandbox still
  asks."). Otherwise a warning: "Sandbox off: commands can change anything you can", "No
  sandbox on this computer: …", or "Sandbox check failed: commands are refused until it
  passes". The idle status line in Allow everything says the same chip ("Allow everything ·
  sandbox on").
- **A command that ran outside the sandbox** in a session whose commands start inside it
  ends its row's details with "outside the sandbox"; so does a background command's status
  in the Agents tab (in both apps) and the terminal's Agents screen.

`low doctor` says whether commands run inside the sandbox as Settings has it now, for
sessions opened from now on.

## How it is checked

LOW never trusts the sandbox on faith. Before it relies on it, LOW starts itself again
inside the real wrapper and runs a probe battery in a scratch folder. LOW then checks the
results from outside as well:

| Probe | Must |
|---|---|
| `runs` | the probe starts and reports |
| `write_inside` | create, append, rename and delete in the project, the session and temp |
| `write_outside_refused` | writing outside the roots and in your home folder fails |
| `symlink_refused` | writing through a project symlink to a file outside fails |
| `rename_out_refused` | moving a project file out fails |
| `read_system` | `/etc/hosts` can be read |
| `read_denied` | a planted secret on the deny list, and `~/.ssh`, cannot be read (not Landlock) |
| `protected_refused` | writing `.low/`, `.git/hooks`, `.git/config` fails (not Landlock); on macOS, `.git` and the session's folder cannot be renamed either |
| `network_refused` (or `network_allowed`) | TCP and UDP to LOW's own listeners on 127.0.0.1 |
| `allowlist_reached`, `allowlist_refused` (allowlist) | through a proxy of the check's own, a name it maps to its listener on 127.0.0.1 arrives, and another gets 403 |
| `child_inherits` | a grandchild's write outside fails |
| `escape_refused` (Linux) | a new user and mount namespace and a remount do not help |
| `kill_works` | the process-group kill `bash` uses stops a grandchild |
| `apple_events_refused`, `launch_services_refused`, `keychain_refused` (macOS) | `osascript`, `open -a` and the keychain services are out of reach |

Every probe must pass for the sandbox to count as verified. When a probe disagrees, the
sandbox is **failed** and commands are refused, never run unsandboxed:

> The sandbox check failed (network_refused); commands are not run. Turn the sandbox off
> in Settings › Permissions or see `low doctor`.

The result is cached in `sandbox-probe.json` in LOW's cache folder
([files.md](files.md)). The cache key covers LOW's version,
the OS build, the wrapper programs (with their modification time and size), LOW's own
program, the profile templates and the network switch. LOW checks again whenever the key
changes, when the cache is older than 7 days (in the background), on "Check again", and
in `low doctor`. A cache hit starts no process.

Each state of the sandbox affects `bash`, `!` and auto mode:

- **off:** commands run unsandboxed. Auto mode needs `--dangerously-auto`.
- **checking:** a session's first command waits for the check to finish. Auto mode is not
  offered.
- **verified:** commands run in the sandbox, and auto mode is offered.
- **failed:** commands are refused. Auto mode is not offered.
- **unavailable** (no mechanism): commands run unsandboxed and the status says so. Auto
  mode needs `--dangerously-auto`.

If the wrapper itself fails at run time (it does not start, or prints its own error), that
call fails and is never run again unsandboxed. LOW also deletes the cache and treats the
sandbox as failed until a check passes.

## The network allowlist

With `network = "allowlist"` sandboxed commands reach the network only through a proxy
inside LOW, and only the domains you allow:

```toml
[sandbox]
enabled = true
network = "allowlist"
allow_sets = ["rust", "npm"]
allow_domains = ["internal.example.com", "10.1.2.3:8443"]
```

- **What an entry covers.** A domain and its subdomains (`example.com` covers
  `api.example.com`; `*.example.com` means the same), on ports 80 and 443 unless the entry
  names a port. An address covers only itself, and needs its own entry.
- **The sets**, all off until you choose them (Settings › Permissions › Sandbox):

  | Set | Domains |
  |---|---|
  | `rust` | crates.io, static.crates.io, index.crates.io, static.rust-lang.org |
  | `npm` | registry.npmjs.org |
  | `python` | pypi.org, files.pythonhosted.org |
  | `go` | proxy.golang.org, sum.golang.org |
  | `maven` | repo.maven.apache.org, repo1.maven.org |
  | `rubygems` | rubygems.org |
  | `nuget` | api.nuget.org, globalcdn.nuget.org |
  | `github` | github.com, githubusercontent.com. GitHub can also receive data. |

- **Decided by name.** The proxy does not decrypt anything. After a name is allowed the
  proxy looks it up itself and refuses an address on this computer or its network
  (loopback, private, link-local): a domain cannot be pointed at them. To reach such an
  address, allow the address itself. A tunnel to port 443 must start with a TLS hello
  that names the same host.
- **A limit.** A server that hosts many sites (a CDN) can pass data to any of them: the
  allowlist decides which names a command connects to, not what the server does next.

**A new domain.** While a command you are watching runs, the proxy holds the connection
for up to 30 seconds and LOW asks on the approval card: "Let sandboxed commands reach
registry.npmjs.org?", with Allow once (this command), For this session, and Deny. "For
this session" is kept in the session's log, so a resumed session allows it again; to
always allow it, add it in Settings › Permissions › Sandbox. With no one to ask (headless,
a sub-agent, a background command) or no answer in time, the connection is refused (HTTP
403 with `X-LOW-Blocked`), and the command's result ends:

> [sandbox] The allowlist blocked: registry.npmjs.org, objects.githubusercontent.com.

**How tools find the proxy.** Sandboxed commands get `HTTP_PROXY`, `HTTPS_PROXY` and
`ALL_PROXY` (`socks5h://`, so the proxy looks names up), in upper and lower case, an
empty `NO_PROXY`, `NODE_USE_ENV_PROXY=1`, and Java's proxy properties in
`JAVA_TOOL_OPTIONS`. curl, git over HTTPS, cargo, pip, npm and Go use them. **A program
that ignores them fails to connect**, and so does git over SSH: the sandbox, not the
proxy, refuses it, and the result ends:

> [sandbox] This command tried to reach the network directly. In allowlist mode only
> programs that use the proxy get through.

**How each sandbox holds commands to the proxy.**

- **Seatbelt** (macOS): the profile allows an outgoing connection only to
  `localhost:<port>`, the proxy's port, plus the certificate-check services. It allows no
  name service, so only the proxy looks names up; UDP and every other port are refused.
- **bubblewrap** (Linux): the network namespace stays empty. LOW starts itself first in
  the sandbox as a small relay that listens on `127.0.0.1:<port>` inside the namespace and
  forwards to the proxy's Unix socket (in LOW's cache folder), then runs the command.
- **Landlock** (Linux) cannot hold it, since its network rules allow a port on any
  address. The check fails with "The allowlist needs bubblewrap." and commands are
  refused.
- **Windows**: "The allowlist is not available on Windows yet: this sandbox cannot hold
  commands to the proxy."

`low doctor` and the status in Settings then say `network allowlist (2 sets, 3 domains)`.

**What it costs.** The proxy starts with the session's first sandboxed command, not
before, as a listener on `127.0.0.1` in LOW's own runtime: no thread of its own, and
nothing wakes while it waits. It stops with the session. LOW's own `fetch` runs outside
the sandbox and does not use it.

## Auto mode

Auto mode is offered when the sandbox is on and its check passes. Under it:

- commands and edits inside the project run without asking;
- the command classifier's risks still ask;
- `fetch` and MCP tools still ask unless a rule allows them, because they run outside the
  sandbox.

With `--dangerously-auto`, auto mode does not rest on the sandbox, and `fetch` and MCP
tools are allowed too ([permissions.md](permissions.md)).

## Leaving the sandbox

With a cloud model, `bash` has an `outside_sandbox` field. A call that sets it asks you,
before any allow rule:

> runs outside the sandbox: it can write wherever you can and use the network

- **Allow everything** runs it without asking: you confirmed that mode for the folder. What
  cannot be undone and your own `ask` rules still ask there, and so, once, does a command
  flagged with a risk the sandbox keeps out: administrator, a credential store or saved
  passwords, a download piped into a shell, a script or program LOW cannot see, the
  registry, Windows settings, tasks and services, a command LOW cannot parse.
- **Ask, Accept edits and Auto** ask, and offer **this pattern, for this session**: one
  `bash-outside(…)` rule per part of the command (`bash-outside(npm install*)`), and the
  exact command line too when the command is flagged. Commands that match then leave the
  sandbox without asking until the session ends. The grant is never saved to the project,
  and an ordinary `bash(…)` rule, in a config file or granted, never lets a command leave
  the sandbox.
- **Asked every time**, with only "once": in Plan mode, for a command that runs as
  administrator, cannot be read or cannot be undone, and in every mode, Allow everything
  included, with `[sandbox] always_ask_to_leave = true` ([config.md](config.md#sandbox)).

A headless run denies it. When the sandbox is not in use, the field means nothing.

When a sandboxed command fails and its output looks like a refusal ("Operation not
permitted", "Read-only file system", "Could not resolve host", "Connection refused", ...),
the result ends with:

> [sandbox] This command was kept from writing outside the project or from using the
> network. If the task needs that, run it again with outside_sandbox: true; the user may
> be asked first.

When a tool tries to start its own sandbox inside LOW's, the result says so instead and
names the usual way out (`swift build --disable-sandbox`).

## macOS: Seatbelt

Commands run as `/usr/bin/sandbox-exec -p <profile> -D ROOT_0=… -- /bin/bash -c <command>`.

- **The profile is generated per session and passed inline.** It is never a file, because
  a file in the writable session folder could be rewritten.
- **Every path is a canonical `-D` parameter.** No path is ever pasted into the profile
  text, so `/tmp`, `/var` and `$TMPDIR` resolve to `/private/…` first.
- **The profile starts from `(deny default)`.** Its `mach-lookup` list started empty and
  holds only what the commands below needed.
- **Nothing in it reaches the keychain services, LaunchServices or Apple Events.**
- **It grants no `pseudo-tty` and no ioctls on `/dev/tty`.** This keeps a command from
  pushing keystrokes into LOW's terminal (`TIOCSTI`).

SBPL is not documented for third parties, and `sandbox-exec` is deprecated by name. The
probe battery is what LOW relies on, and it runs again on every new OS build.

Checked on macOS 27.2.1 (build 26B131), Apple silicon:

- the battery passes with the network off and on;
- `sandbox-exec` accepts `-p`, `-D` and `--`;
- a `sandbox-exec` started inside the sandbox fails at once (`sandbox_apply: Operation not
  permitted`, exit 71) rather than hanging;
- the process-group kill reaches the command;
- one extra process per command, about 4.5 ms (`bash -c true`: 1.7 ms plain, 6.2 ms
  sandboxed);
- the battery takes about a second.

These commands ran cleanly in the sandbox (macOS 27.2, offline, in a new project):

- `git init`, `git status`, `git diff`, `git add`, `git commit`;
- `cargo build --offline` of a crate with no dependencies, `cargo test --offline`;
- `clang hello.c`, `clang -fmodules` and `swiftc hello.swift` with a cold module cache,
  `swift -e`, and `swift build --disable-sandbox` of a new package;
- `make`;
- `python3 -c`, `python3 -m venv`, and `pip install --no-index` of a local package into it;
- `node -e`, `npm --version`, `npm init`, `npm test`, and `npm install` of a local folder;
- `ls`, `cat` and `grep`.

Known limits on macOS:

- **Tools that keep caches in your home folder cannot write them**, so LOW points the
  ones that fail without theirs to the project's cache folder ([below](#tool-caches)).
  `swift build` also starts its own sandbox, which cannot run inside LOW's: use `swift
  build --disable-sandbox`.
- **cargo cannot update `~/.cargo`, and npm cannot write `~/.npm`.** Builds that need no
  download still work.
- **Setuid programs do not start.** This includes `ps` and `sudo`.
- **With the network on, Unix sockets are open too.** A command can then connect to any
  local socket it can name: the SSH agent's (and use the keys it holds), Docker's, and
  LOW's own `<state>/app.sock` (which can ask the running app to open a folder or a
  session). With the network off or the allowlist, they are refused.

### Tool caches

Some tools fail when they cannot write their cache. Before this folder, `clang -fmodules`
and `swiftc` failed on a cold module cache, which they keep in the per-user cache folder
(`getconf DARWIN_USER_CACHE_DIR`), and `go build` does not start without its build cache.
Sandboxed commands get these variables, unless LOW's own environment sets them:

| Variable | Points to |
|---|---|
| `CLANG_MODULE_CACHE_PATH` | `<cache>/commands/<project>/clang` |
| `GOCACHE` | `<cache>/commands/<project>/go-build` |

`<cache>/commands/<project>` is the project's own folder in LOW's cache folder
([files.md](files.md)), and the sandbox lets commands write it. The user's cache folders
(`~/Library/Caches`, the per-user cache folder, `~/.cargo`, `~/.npm`) stay closed: a
command could otherwise leave there what another project compiles or runs later.

## Linux: bubblewrap, then Landlock

**bubblewrap** is preferred whenever it passes the check. It works like this:

- the whole system is mounted read-only;
- the roots are bound writable, and the protected paths that exist when the session
  opens read-only inside them (one made later, such as the first `procs.json`, is not).
  A mount does not keep the folder above it in place: a command can rename `.git` (or a
  folder above the project that another writable folder holds) and make a new one with
  hooks of its own, which macOS refuses;
- secret folders are hidden behind empty tmpfs mounts, and `~/.netrc` behind `/dev/null`;
- the network is a new, empty namespace unless it is on (in allowlist mode with LOW's
  relay to the proxy inside it);
- `--die-with-parent --new-session` are always set, and `--disable-userns` when this
  bubblewrap has it.

LOW looks for `bwrap` in `/usr/bin`, `/bin` and `/usr/local/bin` first, then in `PATH`,
ignoring relative entries and the temporary folders. A session also refuses a `bwrap`
that sits in one of its own writable folders.

**If bubblewrap cannot make its namespaces**, LOW tries Landlock instead. On Ubuntu 24.04
and later, the default AppArmor setting blocks bubblewrap's namespaces. To let bubblewrap
work there, load its profile:

```
sudo apt install apparmor-profiles
sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
```

**Landlock** (kernel 5.13 and later) is applied with raw system calls in the child,
between `fork` and `exec`. It handles only the write class of access, so reads stay open,
and each root allows all writes beneath it. With the network off, LOW adds two more
limits:

- Landlock ABI 4 and later refuses TCP.
- A minimal seccomp filter (x86_64 and aarch64) makes `socket()` fail for every family but
  `AF_UNIX`, refuses `io_uring_setup` and the x32 numbering, and stops any foreign ABI.

On other architectures, Landlock can verify only with the network on.

Landlock cannot say "allow, then deny beneath", so on this path:

- the read-deny list (`~/.ssh` and the rest) is **not** enforced;
- `.low/`, `.git/hooks` and `.git/config` inside the project, and the session's
  `spill/`, `snapshots/`, `agents/`, `procs.json` and `manifest.json`, are **not**
  read-only. Trust still guards `.low/`: a server or hook a command adds there makes LOW
  ask about the folder again before it runs ([trust.md](trust.md)). `.git/hooks` stays
  writable;
- `/dev/shm` is shared, like `/tmp`.

For tests and CI, `LOW_SANDBOX_MECHANISM` (`seatbelt`, `bwrap`, `landlock` or `none`)
picks one mechanism, and `LOW_SANDBOX_REQUIRE=1` makes a missing mechanism a test failure.
CI runs the battery on both Linux paths.

## Windows

LOW has no OS sandbox for commands on Windows yet. The one planned, a write-restricted
token, did not hold in testing: a command under it could still start an unrestricted
program through Explorer's shell objects. So with `enabled = true` the status says
**unavailable** ("LOW has no OS sandbox on Windows yet"), commands run with your own rights,
and auto mode needs `--dangerously-auto`. `low doctor` prints `sandbox: none (LOW has no OS
sandbox on Windows yet)`, and the status adds: "Commands run unsandboxed; auto mode needs
--dangerously-auto. For full isolation, run LOW inside WSL 2."

What still holds a command on Windows:

- **A Job object.** Each command, with everything it starts, runs in a Job object that
  ends with LOW (even when LOW crashes), so a timeout, Stop or closing the session stops the
  whole tree. It is not a sandbox: it limits nothing the command may read or write.
- **No console.** Commands start without a console window and do not share the console
  LOW runs in, so they cannot type into its terminal.
- **Permissions.** The rules, the classifier's risks and its credential-store list apply
  as on every OS ([permissions.md](permissions.md)).

The network allowlist is not offered on Windows: "The allowlist is not available on
Windows yet: this sandbox cannot hold commands to the proxy."

**For full isolation, run LOW inside WSL 2.** There LOW is a Linux program and uses
bubblewrap (or Landlock) as on any Linux, the allowlist included.

## The reader child

Every reader that parses an attached file (pictures, PDFs, Office files) runs in a
short-lived copy of LOW started for one job, with a time limit and an empty environment
([attachments.md](attachments.md#safety)). That process boundary is the main defence: a
reader that panics, loops or allocates on a hostile file is killed, and LOW goes on.

On macOS the child also runs in Seatbelt, always, whatever `[sandbox]` says, under a
profile of its own that is stricter than the one commands get:

- `(deny default)`: no network, no Mach services (so no keychain, LaunchServices or Apple
  Events), no `process-fork`, and no program but LOW itself;
- writing only in the job's own folder under `<state>/files/tmp/`;
- reading only that folder, the one file the job reads, LOW's own program and the
  system's libraries (`/System`, `/usr/lib`); a path's metadata may be read anywhere, as
  the loader needs.

As for commands, every path is a canonical `-D` parameter and the profile is passed
inline. LOW checks the profile once a process by running `/usr/bin/true` under it; when
that fails (no `sandbox-exec`, or LOW is itself inside a sandbox, where `sandbox-exec`
cannot start), and when the wrapper fails to start for a job, readers run without it.
`LOW_SANDBOX_MECHANISM=none` turns it off.

On Linux the child is held twice, each layer enough on its own:

- **bubblewrap**, when it works here: new namespaces for everything (so no network), a
  root that holds only the loader's folders (`/usr`, `/lib*`, `/etc/ld.so.*`), LOW's own
  program and the job's two paths, then is made read-only; no home, no `/tmp`, and the
  child ends with LOW.
- **The child's own lock**, always: once it has read its job and before it opens the
  file, it applies a Landlock ruleset stricter than the commands' one (it handles reads
  and execute too: read the one file, read and write the job's folder, read `/dev/null`
  and `/dev/urandom`, execute nothing; TCP refused from ABI 4, abstract sockets and
  signals kept in from ABI 6) and a seccomp filter that refuses `socket()` of every
  family, `execve`, `execveat`, `ptrace` and `io_uring_setup` on every thread.

Without bubblewrap (not installed, or user namespaces refused, as on Ubuntu 24.04 without
its AppArmor profile) the lock stands alone; `LOW_SANDBOX_MECHANISM=landlock` skips
bubblewrap. Without Landlock either, the process boundary stands alone.

On Windows the reader child runs in an AppContainer with no capabilities, named
`low.reader`, in a Job object:

- **The container** has no network (loopback included), cannot read your profile or the
  registry beyond its own, and is granted only what the job needs, for as long as it
  runs: read on the one file it reads, modify on the job's folder. LOW takes both grants
  back when the job ends. LOW makes the container's profile the first time and keeps it.
- **The job** ends the child with LOW, admits one process (so no second program), and
  takes away the clipboard, the desktop and the system's settings; the child is also
  started with the policy that refuses it child processes. It has no console: its stdin,
  stdout and stderr are three anonymous pipes, the only handles it inherits.
- **LOW's own program** gets no grant: Windows opens it for the parent, so it starts from
  wherever LOW is installed.
- **Failing.** Once it has read its job, the child checks that it is in the container and
  says so before it opens the file. A child that ends before saying so was stopped by the
  jail, not by the file: that job runs again without the jail. One that ends after it
  crashed in the reader, and is answered as a crash.

On every system LOW checks the readers' sandbox once a process. When the wrapper or the
child's lock fails to start for a job (`sandbox-exec: …`, `bwrap: …`, `low-jail: …`), that
job runs again without it, later jobs skip it, and the status says so. `low doctor` and
Settings › Permissions › Sandbox › Details show how the readers are held: `readers:
seatbelt`, `readers: bubblewrap + landlock ABI 5 + seccomp`, `readers: landlock ABI 5 +
seccomp`, `readers: appcontainer + job`, or `readers: no sandbox (the process boundary
only): <why>`.

`crates/low-attach/tests/jail.rs` checks on each system that a job still works inside the
sandbox, that the child cannot write beside its folder, read a file next to it or list
your home, start a program or reach a listener on 127.0.0.1, and that a sandbox that
fails to start falls back and says so. The hostile-file tests run their readers inside
it too.
