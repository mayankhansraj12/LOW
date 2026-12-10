# Checking for updates and updating

LOW never checks for updates on its own, and never updates on its own. It asks its
releases page only when you:

- click "Check for updates" in Settings › About, or "Check now" beside "Check for updates"
  in Settings › General, in the app;
- choose "Check for updates" in the app's command palette (which opens About and checks);
- press Enter on "Check for updates" under General or About in the terminal's Settings
  (`/settings`, or `low settings general`);
- run `low update --check` or `low update` ([install.md](install.md#updating)).

When the check finds a newer LOW, **Update** downloads it, checks it and puts it in place
of this one, and LOW restarts on the new version. Nothing is downloaded until you click
Update.

`[app] check_updates` takes only `"never"`, its default. Any other value is a config error
([config.md](config.md)). There is no schedule to turn on.

## What a check sends

One request, `GET <releases API>/latest`, with:

- `User-Agent: low`, with no version and no OS;
- `Accept: application/vnd.github+json`;
- no cookies, no key and no account.

It gives up after 10 seconds and follows no redirect. LOW reads the release's `tag_name`
and `html_url`, and downloads nothing. It goes through your proxy (`HTTPS_PROXY`, or the
system proxy) like every other request. [privacy.md](privacy.md) says what else LOW
sends, and where.

## What it says

| Found | In Settings | `low update --check` |
|---|---|---|
| A newer release | "LOW 0.3.0 is available." and "LOW restarts when the update is ready.", with **Update** and **What's new** | "LOW 0.3.0 is available (this is 0.2.1).", the release page, and what to run |
| The same version, or an older one | "LOW 0.2.1 is the latest version." | the same |
| No answer, or an answer that is not a release | "Could not check: …" with the reason | "low: could not check for updates: …", exit status 1 |

**What's new** opens the release page in your browser. It is the only place the page
appears.

When LOW cannot update this installation itself (Homebrew, `cargo install`, a build from
source, a system package), there is no Update button: Settings says why and shows the
command to run, with a Copy button ([below](#each-kind-of-installation)).

Versions are compared as dotted numbers after an optional `v`: `v0.10.0` is newer than
`0.9.3`, and `1.2` is the same as `1.2.0`. A suffix such as `-beta.1` is not compared, so
`0.3.0-beta.1` and `0.3.0` count as the same version. A tag that does not start with a
number (after the `v`) is not a release.

## Updating

Click **Update** after a check (in the terminal's Settings, Enter on the same row). Then:

1. **"Downloading LOW 0.3.0…"**, with how much has arrived and **Cancel**. LOW downloads
   the release's `SHA256SUMS` and the one file for this installation (the table below)
   from `https://github.com/mayankhansraj12/LOW/releases/download/<tag>/`, with
   `User-Agent: low`. GitHub sends the file from its download servers. The file's name says
   which system you have (macOS, Windows or Linux, and the processor); nothing else about
   your computer is sent. The download goes to LOW's cache folder ([files.md](files.md)).
2. **"Checking the download…"**: its SHA-256 must match its line in `SHA256SUMS`
   ([install.md](install.md#how-a-download-is-checked)). On a Mac, LOW also checks the
   new app's signature, that it is LOW, and its version.
3. **"Getting LOW 0.3.0 ready…"**: the new files are unpacked next to this installation.
   Your installation is not touched yet, so LOW keeps working while this runs.
4. **"LOW 0.3.0 is ready. Restart LOW to finish."** and "It is also installed when you
   quit." with **Restart now**. When nothing is working (no session is running and no
   message box holds text you have not sent), LOW does not wait: it restarts by itself.

On restart, LOW quits, puts the new files in place of the old ones, and opens again. The
terminal starts again on the session you had open. The first window then says "Updated to
LOW 0.3.0." If you quit instead, the update is put in place as LOW quits (the terminal
prints "LOW 0.3.0 is installed."), and the next start is the new version.

Only one update runs at a time. **Cancel** stops the download and leaves nothing behind.

### When it fails

The line reads "Could not update: …" with the reason, and **Try again**. A failure before
LOW quits ends with "Nothing was changed.": the download, the check and the preparation
all happen beside your installation. If putting the new files in place fails as LOW quits,
LOW puts the old ones back, opens the old version, and says "LOW could not finish updating
to 0.3.0: …" with the reason. The usual reasons and what to do are in
[troubleshooting.md](troubleshooting.md#updating-from-the-app).

## Each kind of installation

| Installed as | What Update downloads | What it does |
|---|---|---|
| LOW.app on a Mac | `LOW-<tag>-macos-universal.dmg` | Replaces LOW.app where it is, the `low` inside it included ([below](#the-mac-app)) |
| LOW's Windows installer (`setup.exe`) | `low-<tag>-x86_64-pc-windows-msvc.zip` | Replaces `low-app.exe` and `low.exe` in the install folder. The Start-menu shortcut and the uninstaller stay |
| The Windows `.zip`, or `install.ps1` | the same `.zip` (`low-lite-…` when there is no `low-app.exe` beside `low.exe`) | Replaces the files in place |
| A `.tar.gz` on macOS or Linux, or `install.sh` | `low-<tag>-<target>.tar.gz` (`low-lite-…` when there is no `low-app` beside `low`) | Replaces `low`, and `low-app` when it is there, in place |
| An AppImage | `LOW-<tag>-linux-<arch>.AppImage` | Replaces the AppImage file. Its name stays as it was, even when the name holds the old version |
| LOW's `.deb` | `LOW-<tag>-linux-<arch>.deb` | Downloads and checks it, then says "LOW 0.3.0 is downloaded. To install it, run:" with `sudo apt install <file>` (the file's full path) and a Copy button. Run it, then restart LOW |
| Homebrew | nothing | Shows `brew upgrade low`; no Update button |
| `cargo install` | nothing | Shows the same `cargo install` to run again; no Update button |
| A build from source | nothing | Says to pull and build again; no Update button |
| Another system package (`/usr`, `/nix/store`, `/snap`, …) | nothing | Says to update it with that package manager; no Update button |

On Windows a running program cannot be overwritten, so the old `.exe` moves aside to
`<name>.exe.old` first; the next update and the uninstaller remove it.

LOW needs to be able to write to the folder it is installed in. When it cannot (a folder
that belongs to another user or to the system), Settings says so and offers no Update
button.

### The Mac app

- **Where it is.** The new LOW.app takes the old one's place, wherever it is
  (`/Applications`, `~/Applications`, or another folder). LOW needs permission to write to
  that folder; in `/Applications`, an administrator account has it.
- **Not from the disk image.** LOW does not update itself while it runs from the disk
  image, or from the temporary place macOS runs a downloaded app from before it is moved
  (App Translocation). Drag LOW to Applications, open it from there, and check again.
- **App Management.** macOS may ask you to allow LOW to update apps, or block the update
  until you do: System Settings › Privacy & Security › App Management, turn on LOW, then
  click Try again.
- **Ad hoc builds.** A build without the project's Developer ID (signed ad hoc) has a
  signature that changes with every build, so after an update macOS may ask again for
  keychain access, and a Desktop, Documents or Downloads prompt may come back
  ([mac-app.md](mac-app.md#signed-unsigned-and-what-users-see)). To stop the keychain
  prompts, keep keys in a file (`[secrets] store = "file"`,
  [troubleshooting.md](troubleshooting.md#keys-and-the-keychain)).
- **Homebrew's cask.** LOW.app installed with `brew install --cask` updates itself the
  same way; Homebrew knows this and leaves it to the app.

### In the terminal

In the terminal's Settings (General › Updates, or About), Enter on the row does what the
row offers: Check now, then Update, then Restart now. `x` cancels a download, `o` opens
What's new, and `c` copies the command when there is one to run. Restarting leaves the
full-screen view, puts the update in place and starts the new `low` on the same session.

`low update` works as before: it checks, downloads, verifies and replaces `low` in one go,
without a restart step ([install.md](install.md#updating), [cli.md](cli.md#low-update)).

## The releases address

LOW asks `https://api.github.com/repos/mayankhansraj12/LOW/releases/latest`
(`low_core::update::RELEASES_API`) and downloads from
`https://github.com/mayankhansraj12/LOW/releases/download/<tag>/`. A build without a
releases address disables "Check for updates" with the reason "LOW has no public address
yet." and makes no request; the apps keep that state for hosts that do not say they have
one.

These variables change the addresses for the apps, the terminal and `low update` alike,
for mirrors and tests ([install.md](install.md#corporate-proxies-and-mirrors)):

| Variable | What it does |
|---|---|
| `LOW_API_BASE` | Another releases API; `<base>/latest` answers with the release |
| `LOW_RELEASES_BASE` | Another download address; files at `<base>/download/<tag>/<file>` |
| `LOW_UPDATE_AS` | A version, such as `0.0.1`, that a check compares with the release and reports as the current one, instead of LOW's own; for testing an update with a build that is already the latest |

An address must be `https`, or `http` to `127.0.0.1` or `localhost` only.
`scripts/e2e-update-mac.sh` uses all three to try an update of a copy of LOW.app against
a release served on `127.0.0.1`.

## For frontends

`app.check_updates {}` returns `{"current":"0.1.0","latest":"0.1.1","url":"https://…"}`
([bridge-protocol.md](bridge-protocol.md)):

- `latest` is the newer of this version and the release's, so `latest == current` means
  there is nothing newer;
- `latest` and `url` are left out when there is no releases address; `hello`'s
  `has_releases` says whether there is one (true for this LOW; left out when there is
  none, as older hosts do), and the buttons follow it;
- `install`, when there is something newer, says whether LOW updates this installation
  itself (`{"how":"own","kind":"mac_app"}`) or what to do instead
  (`{"how":"other","kind":"homebrew","why":"…","command":"brew upgrade low"}`);
- a failed request is the error `io`, with the reason as its message.

The `update` job (`{"kind":"update"}`) downloads, checks and prepares the update, with
progress, and finishes with `{"version":"0.1.1"}` (and `command` when the user must run
one). `app.update_restart {}` tells the host to put the update in place when the app
quits; the app then quits. After the restart, `hello`'s `update` (`{"from","to","error"}`)
says once how it went. [bridge-protocol.md](bridge-protocol.md) has the details.
