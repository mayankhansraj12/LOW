# Installing and updating

The install scripts put the terminal command, `low`, on your computer from a release on
GitHub, for your user and without administrator rights. The desktop app has its own
downloads ([app.md](app.md), [mac-app.md](mac-app.md)); `install.sh --app` adds the
`low-app` desktop app beside `low` on Linux and macOS.

## macOS and Linux

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh
```

With options, pass them after `-s --`:

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh -s -- --version v0.2.0 --dir ~/bin
```

`install.sh` runs under `sh`, `dash`, `bash` and `zsh`. It:

1. finds the release target: `aarch64-apple-darwin` or `x86_64-apple-darwin` (an Intel
   shell under Rosetta on Apple silicon gets the native build); on Linux
   `x86_64-unknown-linux-gnu` or `aarch64-unknown-linux-gnu` when glibc is 2.35 or newer,
   and otherwise (Alpine, older systems) the static `x86_64-unknown-linux-musl`;
2. asks GitHub's API for the latest release (`tag_name`), or takes the one you name. When
   the API's limit of 60 requests an hour is reached, it reads the tag from where
   `github.com/mayankhansraj12/LOW/releases/latest` redirects;
3. downloads `low-lite-<tag>-<target>.tar.gz` and the release's `SHA256SUMS` with curl
   (or wget), and checks the archive (below);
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
| `--version v0.2.0` | `LOW_VERSION` | install this release instead of the latest (`0.2.0` works too) |
| `--dir DIR` | `LOW_INSTALL_DIR` | install into `DIR` instead of `~/.local/bin` |
| `--app` | | the full archive: `low-app` beside `low` (macOS and Linux with glibc) |
| `--uninstall` | | remove `low` and `low-app` from the folder |
| `--help` | | the options |
| | `LOW_MODIFY_PATH=1` | add the folder to PATH in `~/.zshrc`, `~/.bashrc` (`~/.bash_profile` on macOS), fish's `config.fish` or `~/.profile` |

## Windows

In PowerShell 5.1 or 7:

```powershell
irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1 | iex
```

`install.ps1` does the same with `low-lite-<tag>-x86_64-pc-windows-msvc.zip`, checked with
`Get-FileHash`. It puts `low.exe` in `%LOCALAPPDATA%\Programs\low` and adds that folder
to your user PATH (`HKCU\Environment` only; it says so), so open a new terminal
afterwards. Windows on Arm runs the x64 build.

With options, save the script first (`.\install.ps1 -Version v0.2.0`, `-Uninstall`), or:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1))) -Version v0.2.0
```

`LOW_VERSION` and `LOW_INSTALL_DIR` work as on macOS and Linux; `LOW_MODIFY_PATH=0`
leaves the user PATH alone. A folder that LOW's Windows installer (`setup.exe`) manages is
left to it.

## How a download is checked

Every release has `SHA256SUMS`, one `sha256sum` line per file. The scripts (and
`low update`) compute the archive's SHA-256 and compare it with its line. They stop, and
change nothing, when the line is missing (`SHA256SUMS does not list it`) or the hash
differs (`does not match SHA256SUMS`). This catches a broken or swapped download; both
files come from the same release over HTTPS, so it is not a signature.

By hand:

```sh
sha256sum -c SHA256SUMS --ignore-missing                 # Linux
shasum -a 256 -c SHA256SUMS --ignore-missing             # macOS
```

```powershell
(Get-FileHash .\low-lite-v0.2.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256).Hash
```

## Updating

Run the install line again, or:

```sh
low update --check       # is there a newer release? (one request, nothing else)
low update               # install it in place of this low
```

`low update` asks the releases API as "Check for updates" does
([updates.md](updates.md)), downloads the archive for this build's target, checks it
against `SHA256SUMS`, tries the new `low --version`, and renames it over the running
`low` (on Windows the old `low.exe` moves aside to `low.exe.old`, removed by the next
update). With `low-app` beside `low` it takes the full archive and replaces both. Nothing
ever checks or updates on its own.

It leaves alone a `low` that something else manages, and says what to do instead: the
one inside LOW.app (update the app), Homebrew's (`brew upgrade low`), a system package's
such as LOW's `.deb` in `/usr/bin` (install the new package), an AppImage's, one from
`cargo install`, one from LOW's Windows installer, and a build from source.

## Uninstalling

```sh
curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh -s -- --uninstall
```

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.ps1))) -Uninstall
```

Add `--dir` (or `LOW_INSTALL_DIR`) if you installed elsewhere. Only the programs go, and
on Windows the folder leaves your user PATH. Your settings, keys, sessions and models
stay; remove them yourself if you want: `~/.config/low`, `~/.local/share/low`,
`~/.local/state/low` and `~/.cache/low` (Windows: `%APPDATA%\low`, `%LOCALAPPDATA%\low`).
A PATH line you added to a startup file stays too.

## Homebrew (soon)

```sh
brew install mayankhansraj12/low/low                 # the terminal command
brew install --cask mayankhansraj12/low/low-app      # LOW.app
```

The tap is not published yet. Its formula and cask are made from
`packaging/homebrew/*.rb.template` by `scripts/update-homebrew-tap.sh VERSION SHA256SUMS
TAPDIR` when a release is published.

## Corporate proxies and mirrors

curl, wget and PowerShell use your proxy settings: `HTTPS_PROXY` (and `NO_PROXY`) for
curl and wget, the system proxy for PowerShell. `low update` reads the same variables and
the system proxy. A proxy that inspects TLS needs its certificate in the system's trust
store.

Behind a firewall that blocks `api.github.com`, set the version (`LOW_VERSION=v0.2.0`):
then only `github.com` and GitHub's download host are asked. For a mirror of the releases,
point the scripts and `low update` at it:

- `LOW_API_BASE`: the releases API, default
  `https://api.github.com/repos/mayankhansraj12/LOW/releases` (`<base>/latest` answers
  with the release's `tag_name`);
- `LOW_RELEASES_BASE`: the download address, default
  `https://github.com/mayankhansraj12/LOW/releases` (files at
  `<base>/download/<tag>/<file>`, and `<base>/latest` redirecting to `<base>/tag/<tag>`).

The tests use the same two variables with a fake release on `127.0.0.1`
(`tests/install/run.sh`, and `tests/install/run.ps1` on Windows).

## Building from source

See the [README](../README.md#install): `cargo build --release -p low`.
