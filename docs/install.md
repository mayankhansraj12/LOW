# Installing and updating

The install scripts put the terminal command, `low`, on your computer from a release on
GitHub, for your user and without administrator rights. The desktop app has its own
downloads ([app.md](app.md), [mac-app.md](mac-app.md)); `install.sh --app` adds the
`low-app` desktop app beside `low` on Linux and macOS.

After installing, run `low`. The first start walks you through choosing where models run
and saving a key (`low setup` runs the same guide again; [providers.md](providers.md),
[local-models.md](local-models.md)). Every command and flag
is in [cli.md](cli.md); where LOW keeps its settings, sessions and models is in
[files.md](files.md). If something goes wrong, see
[troubleshooting.md](troubleshooting.md).

## macOS and Linux

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh
```

With options, pass them after `-s --`:

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh -s -- --version v0.1.0 --dir ~/bin
```

`install.sh` runs under `sh`, `dash`, `bash` and `zsh`. It:

1. finds the release target: `aarch64-apple-darwin` or `x86_64-apple-darwin` (an Intel
   shell under Rosetta on Apple silicon gets the native build); on Linux
   `x86_64-unknown-linux-gnu` or `aarch64-unknown-linux-gnu` when glibc is 2.35 or newer,
   and otherwise (Alpine, older systems) the static `x86_64-unknown-linux-musl`. There is
   no static build for arm64 Linux: with an older glibc there, the script stops and points
   you to building from source;
2. asks GitHub's API for the latest release (`tag_name`), or takes the one you name. When
   the API's limit of 60 requests an hour is reached, it reads the tag from where
   `github.com/mayankhansraj12/LOW/releases/latest` redirects;
3. downloads `low-lite-<tag>-<target>.tar.gz` (with `--app`, the full
   `low-<tag>-<target>.tar.gz`) and the release's `SHA256SUMS` with curl (or wget), and
   checks the archive (below);
4. copies `low` into the folder as a temporary file, checks that it runs (`--version`),
   and renames it over the old one, so there is never a half-written `low`;
5. prints `low --version` and, when the folder is not on your PATH, the exact line to add
   for your shell (zsh, bash, fish or another `sh`).

It never edits your shell's startup files unless you set `LOW_MODIFY_PATH=1`, and never
touches LOW's settings and sessions. Its temporary files are removed when it finishes,
fails or is stopped.

A file curl or wget downloads is not quarantined by macOS, so Gatekeeper does not ask
about `low`.

| Option | Environment | What it does |
|---|---|---|
| `--version v0.1.0` | `LOW_VERSION` | install this release instead of the latest (`0.1.0` works too) |
| `--dir DIR` | `LOW_INSTALL_DIR` | install into `DIR` instead of `~/.local/bin` |
| `--app` | | the full archive: `low-app` beside `low` (macOS, and Linux with glibc 2.35 or newer) |
| `--uninstall` | | remove `low` and `low-app` from the folder |
| `--help`, `-h` | | the options |
| | `LOW_MODIFY_PATH=1` | add the folder to PATH in `~/.zshrc`, `~/.bashrc` (`~/.bash_profile` on macOS), fish's `config.fish` or `~/.profile` |
| | `LOW_API_BASE`, `LOW_RELEASES_BASE` | another releases API and download address ([below](#corporate-proxies-and-mirrors)) |

`--version` and `--dir` also take the `--version=v0.1.0` form. A relative `--dir` is taken
from the current folder, and a leading `~` is your home folder.

## Windows

In PowerShell 5.1 or 7:

```powershell
irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1 | iex
```

`install.ps1` does the same with `low-lite-<tag>-x86_64-pc-windows-msvc.zip`, checked with
`Get-FileHash`. It puts `low.exe` in `%LOCALAPPDATA%\Programs\low` and adds that folder
to your user PATH (`HKCU\Environment` only; it says so), so open a new terminal
afterwards. Windows on Arm runs the x64 build; 32-bit Windows has no release.

With options, save the script first (`.\install.ps1 -Version v0.1.0`, `-Uninstall`,
`-Help`), or:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1))) -Version v0.1.0
```

`LOW_VERSION`, `LOW_INSTALL_DIR`, `LOW_API_BASE` and `LOW_RELEASES_BASE` work as on macOS
and Linux; `LOW_MODIFY_PATH=0` leaves the user PATH alone. A folder that LOW's Windows
installer (`setup.exe`) manages is left to it: the script stops and tells you to run the
new installer instead, or click Update in the app (or, to uninstall, to use Settings ›
Apps).

**Git for Windows is recommended.** LOW runs the agent's commands in Git Bash when it
finds Git for Windows (<https://git-scm.com/download/win>, or `winget install --id
Git.Git`), so the POSIX commands models write work as they do on macOS and Linux. Without
it, commands run in PowerShell 7 when installed, else in Windows PowerShell 5.1.
`[shell] windows` chooses another, cmd included ([permissions.md](permissions.md#how-a-command-runs)),
and `low doctor` names the one in use. Windows has no OS sandbox for commands yet; for one,
run the Linux build of LOW inside WSL 2 ([sandbox.md](sandbox.md#windows)).

## How a download is checked

Every release has `SHA256SUMS`, one `sha256sum` line per file. The scripts, `low update`
and the apps' Update compute the download's SHA-256 and compare it with its line. They
stop, and change nothing, when the line is missing or the hash differs. The install scripts then say
"release … has no … (SHA256SUMS does not list it)"; `low update` says "SHA256SUMS of
{tag} lists no {name}: nothing was changed". A hash that differs reads "… does not match
SHA256SUMS" in both. This catches a broken or swapped download; both
files come from the same release over HTTPS, so it is not a signature.

By hand:

```sh
sha256sum -c SHA256SUMS --ignore-missing                 # Linux
shasum -a 256 -c SHA256SUMS --ignore-missing             # macOS
```

```powershell
(Get-FileHash .\low-lite-v0.1.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256).Hash
```

## Updating

In the apps and the terminal's Settings, click "Check for updates" (Settings › About), then
**Update**: LOW downloads the new version, checks it, and restarts on it. It updates
LOW.app, the Windows installer's folder, the archives (and what `install.sh` and
`install.ps1` installed) and AppImages in place; for the `.deb` it downloads and checks
the package and shows the `sudo apt install` to run. Nothing happens until you click
([updates.md](updates.md)).

In a terminal, run the install line again, or:

```sh
low update --check       # is there a newer release? (one request, nothing else)
low update               # install it in place of this low
```

`low update` asks the releases API as "Check for updates" does
([updates.md](updates.md)), downloads the archive for this build's target, checks it
against `SHA256SUMS`, tries the new `low --version`, and renames it over the running
`low` (on Windows the old `low.exe` moves aside to `low.exe.old`, removed by the next
update). With `low-app` beside `low` it takes the full archive and replaces both. It
follows a symlink to `low` and replaces the file itself. When this `low` is already the
latest, it says so and changes nothing. Nothing ever checks or updates on its own.

It leaves alone a `low` that something else manages, exits with status 1, and says what
to do instead:

| This `low` | What to do |
|---|---|
| inside LOW.app | update the app |
| Homebrew's | `brew upgrade low` |
| LOW's `.deb` | install the new `.deb` (`sudo apt install ./LOW-<version>-linux-<arch>.deb`) |
| another system package (`/usr`, `/bin`, `/nix/store`, `/snap`, but not `/usr/local`) | update it with that package manager |
| an AppImage's | download the new AppImage |
| from `cargo install` | run the same `cargo install` again |
| from LOW's Windows installer | run the new `LOW-<version>-windows-x64-setup.exe` |
| a build from source (`target/debug`, `target/release`) | pull and build again |

`low update --check` gives the same advice instead of "Run `low update` to install it."

## Uninstalling

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh -s -- --uninstall
```

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1))) -Uninstall
```

Add `--dir` (or `LOW_INSTALL_DIR`) if you installed elsewhere. Only the programs go, and
on Windows the folder leaves your user PATH (and is removed when empty). Your settings,
keys, sessions and models stay; remove them yourself if you want: `~/.config/low`,
`~/.local/share/low`, `~/.local/state/low` and `~/.cache/low` (Windows: `%APPDATA%\low`,
`%LOCALAPPDATA%\low`). If you set `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`,
`XDG_CACHE_HOME` or `LOW_HOME`, the folders are there instead ([files.md](files.md)). Keys
kept in the system keychain (`[secrets] store = "keychain"`, the default) stay there too:
run `low auth rm <provider>` for each key, and `low auth logout` for a ChatGPT sign-in,
before you uninstall. A PATH line you added to a startup file stays too.

## Homebrew (not published yet)

```sh
brew install mayankhansraj12/low/low                 # the terminal command
brew install --cask mayankhansraj12/low/low-app      # LOW.app
```

The tap is not published yet, so these commands do not work today. Its formula and cask
are made from `packaging/homebrew/*.rb.template` by `scripts/update-homebrew-tap.sh
VERSION SHA256SUMS TAPDIR` when a release is published. A `low` from Homebrew is updated
with `brew upgrade low`, never by `low update` or the apps. LOW.app from the cask updates
itself with **Update** in Settings, so `brew upgrade` leaves it alone (the cask says
`auto_updates`); `brew upgrade --greedy` updates it too.

## Corporate proxies and mirrors

curl, wget and PowerShell use your proxy settings: `HTTPS_PROXY` (and `NO_PROXY`) for
curl and wget, the system proxy for PowerShell. `low update` and the apps' Update read the
same variables and the system proxy. A proxy that inspects TLS needs its certificate in
the system's trust store.

Behind a firewall that blocks `api.github.com`, set the version (`LOW_VERSION=v0.1.0`):
then the install scripts ask only `github.com` and GitHub's download host. `low update`
and the apps always ask the releases API first, so they need `api.github.com` or a mirror.
For a mirror of the releases, point the scripts, `low update` and the apps at it:

- `LOW_API_BASE`: the releases API, default
  `https://api.github.com/repos/mayankhansraj12/LOW/releases` (`<base>/latest` answers
  with the release's `tag_name`);
- `LOW_RELEASES_BASE`: the download address, default
  `https://github.com/mayankhansraj12/LOW/releases` (files at
  `<base>/download/<tag>/<file>`, and `<base>/latest` redirecting to `<base>/tag/<tag>`).

LOW itself takes only `https` addresses here, or `http` to `127.0.0.1` and `localhost`.
The apps read the variables when they start. The tests use the same two variables with a fake release on
`127.0.0.1` (`tests/install/run.sh`, and `tests/install/run.ps1` on Windows), and
`scripts/e2e-update-mac.sh` tries an update of LOW.app the same way.

## Building from source

With Rust from [rustup.rs](https://rustup.rs) (the repository pins its toolchain in
`rust-toolchain.toml`):

```sh
git clone https://github.com/mayankhansraj12/LOW low && cd low
cargo build --release -p low            # target/release/low
```

Copy `target/release/low` to a folder on your PATH. `low update` leaves a build from
source alone; pull and build again to update it. The desktop app and the Mac app are
built as the [README](../README.md#build-from-source) says.
