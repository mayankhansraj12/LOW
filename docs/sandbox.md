# The OS sandbox

LOW can run the commands of `bash` and your own `!` commands inside the operating
system's sandbox. A sandboxed command can write only to:

- the project folder;
- the session's folder;
- the temporary folders (`$TMPDIR` and `/tmp`);
- the folders in config.toml's `[permissions] add_dirs`.

Inside those folders it still cannot write `.low/`, `.git/hooks`, `.git/config`, or the
session's `snapshots/` and `agents/`. It cannot read `~/.ssh`, `~/.aws`, `~/.gnupg`,
`~/.config/gcloud`, `~/.kube`, `~/.docker`, `~/Library/Keychains` or `~/.netrc`. It has
no network unless you turn the network on. (On Linux's Landlock path some of this does not
hold; [below](#linux-bubblewrap-then-landlock).)

A project's own `.low/settings.toml` `add_dirs` let LOW's edit tools write there, but they
never widen the sandbox.

LOW itself is not sandboxed, and neither are `fetch`, MCP servers or hooks, so they still
go through permission rules and trust ([permissions.md](permissions.md),
[trust.md](trust.md)). The readers of attached files are sandboxed on macOS whatever
`[sandbox]` says ([below](#the-reader-child)).

```toml
[sandbox]            # config.toml only
enabled = false
network = false      # let sandboxed commands use the network
```

Settings › Permissions › Sandbox has the same two switches, the status, "Check again", and
the probes under "Details" (`/settings permissions` or `low settings permissions` in the
terminal, where `d` opens the details). `low doctor` checks the sandbox every time it runs,
as if it were on, so it tells you whether turning it on would work:

```
sandbox: seatbelt · verified (14 probes) · network off
  macOS 27.2.1 · /usr/bin/sandbox-exec
```

When a probe fails, `low doctor` prints a `failed:` line for each, and what to do. With
`enabled = false` its first line ends `· off in config.toml ([sandbox] enabled = false)`.

A change of `[sandbox]` applies to sessions you open afterwards.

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
| `protected_refused` | writing `.low/`, `.git/hooks`, `.git/config` fails, and `.git` cannot be renamed (not Landlock) |
| `network_refused` (or `network_allowed`) | TCP and UDP to LOW's own listeners on 127.0.0.1 |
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

## Auto mode

Auto mode is offered when the sandbox is on and its check passes. Under it:

- commands and edits inside the project run without asking;
- the command classifier's risks still ask;
- `fetch` and MCP tools still ask unless a rule allows them, because they run outside the
  sandbox.

With `--dangerously-auto`, auto mode does not rest on the sandbox, and `fetch` and MCP
tools are allowed too ([permissions.md](permissions.md)).

## Leaving the sandbox

With a cloud model, `bash` has an `outside_sandbox` field. A call that sets it asks you
every time, in every mode and before any allow rule:

> runs outside the sandbox: it can write wherever you can and use the network

A headless run denies it. When the sandbox is not in use, the field means nothing.

When a sandboxed command fails and its output looks like a refusal ("Operation not
permitted", "Read-only file system", "Could not resolve host", "Connection refused", ...),
the result ends with:

> [sandbox] This command was kept from writing outside the project or from using the
> network.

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

These commands ran cleanly in the sandbox:

- `git status`, `git diff`, `git add`, `git commit`;
- `cargo build --offline`, `cargo test --offline`;
- `make`;
- `npm test`;
- `python3 -m unittest`;
- `ls`, `cat` and `grep`.

Known limits on macOS:

- **Tools that keep caches in your home folder cannot write them.** `swift build` writes
  `~/Library/Caches/org.swift.swiftpm` and `~/.cache/clang`, and it also starts its own
  sandbox, which cannot run inside LOW's. Use `swift build --disable-sandbox --cache-path
  "$TMPDIR/swiftpm"` with `CLANG_MODULE_CACHE_PATH="$TMPDIR/clang"`, or add those folders
  to `add_dirs`.
- **cargo cannot update `~/.cargo`.** Builds that need no download still work.
- **Setuid programs do not start.** This includes `ps` and `sudo`.

## Linux: bubblewrap, then Landlock

**bubblewrap** is preferred whenever it passes the check. It works like this:

- the whole system is mounted read-only;
- the roots are bound writable, and the protected paths read-only inside them;
- secret folders are hidden behind empty tmpfs mounts, and `~/.netrc` behind `/dev/null`;
- the network is a new, empty namespace unless it is on;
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
- `.low/`, `.git/hooks` and `.git/config` inside the project are **not** read-only.
  Trust still guards `.low/`: a server or hook a command adds there makes LOW ask about
  the folder again before it runs ([trust.md](trust.md)). `.git/hooks` stays writable;
- `/dev/shm` is shared, like `/tmp`.

For tests and CI, `LOW_SANDBOX_MECHANISM` (`seatbelt`, `bwrap`, `landlock` or `none`)
picks one mechanism, and `LOW_SANDBOX_REQUIRE=1` makes a missing mechanism a test failure.
CI runs the battery on both Linux paths.

## Windows

LOW has no OS sandbox on Windows yet. With `enabled = true`, the status says
**unavailable**, commands run unsandboxed, and auto mode needs `--dangerously-auto`.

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
`LOW_SANDBOX_MECHANISM=none` turns it off. `crates/low-attach/tests/jail.rs` checks that a
job still works inside it and that the child cannot write beside its folder, read a file
next to it, start a program or reach a listener on 127.0.0.1.

On Linux and Windows the reader child has no OS sandbox yet; the process boundary stands
alone.
