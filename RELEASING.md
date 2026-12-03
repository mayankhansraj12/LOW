# Making a release

This page is for maintainers. A release is a tag on `main`; GitHub Actions builds every
download from that tag and opens a draft release, and a maintainer checks it and publishes
it. Nothing is built on a maintainer's computer.

## What a release contains

| File | Built by | What it is |
|---|---|---|
| `low-<tag>-<target>.tar.gz` / `.zip` | `build` job | The desktop app `low-app` with the `low` command beside it |
| `low-lite-<tag>-<target>.tar.gz` / `.zip` | `build` job | The `low` command alone; what `install.sh`, `install.ps1` and `low update` download |
| `LOW-<tag>-macos-universal.dmg` | `macos-app` job | LOW.app, the native Mac app, for Apple silicon and Intel |
| `LOW-<tag>-linux-<arch>.deb` | `build` job | Debian and Ubuntu package |
| `LOW-<tag>-linux-<arch>.AppImage` | `build` job | Runs on most Linux systems |
| `LOW-<tag>-windows-x64-setup.exe` | `build` job | Per-user Windows installer |
| `SHA256SUMS` | `release` job | The SHA-256 of every file above; the installers refuse a file that does not match |

The targets are `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`,
`aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-musl` (terminal only, static) and
`x86_64-pc-windows-msvc`. The `.deb`, AppImage and Windows installer are extras: a step
that fails to make one does not stop the release, so check that they are there.

## Before the tag

1. **`main` is green.** Every job of the [CI workflow](.github/workflows/ci.yml) passes on
   the commit you will tag.
2. **Try the release build.** Run the Release workflow by hand on `main` (Actions ›
   Release › Run workflow, or `gh workflow run release.yml --ref main`). It builds
   everything and uploads it as workflow artifacts, without making a release. Fix
   whatever fails before you tag.
3. **The version.** The workspace version in [`Cargo.toml`](Cargo.toml)
   (`[workspace.package] version`) is the version of every crate, of LOW.app's bundle, and
   of the Windows installer. Change it there, run `cargo build` so `Cargo.lock` follows,
   and commit both. LOW uses [Semantic Versioning](https://semver.org/); before 1.0 a
   minor version may break things.
4. **The changelog.** In [CHANGELOG.md](CHANGELOG.md), move what is under `[Unreleased]`
   into a new `## [X.Y.Z] - YYYY-MM-DD` section, leave `[Unreleased]` empty, and update the
   compare links at the bottom.
5. **The docs.** Anything that changed for users is in `docs/`, and the README's tables
   still match the downloads.

## Tag and build

```sh
git switch main && git pull
git tag -a vX.Y.Z -m "LOW vX.Y.Z"
git push origin vX.Y.Z
```

The tag starts the [Release workflow](.github/workflows/release.yml). It takes about an
hour, most of it the Mac and Windows builds. When every job is done, a **draft** release
named "LOW vX.Y.Z" holds the files and `SHA256SUMS`, with notes that say which download
is which.

A tag that contains a hyphen (`v0.2.0-rc.1`) is a pre-release by convention: tick
"Set as a pre-release" when you publish it. The Homebrew workflow skips pre-releases.

## Check the draft

- Every file in the table above is attached, for every target, and `SHA256SUMS` lists
  them all.
- Download `low-lite-…` for your system and `SHA256SUMS`, check it with
  `shasum -a 256 -c SHA256SUMS --ignore-missing`, and run `low --version`.
- On a Mac, open the disk image, drag LOW to Applications, and open it.
- Paste the changelog section for this version at the top of the release notes.

Then publish the draft. Publishing makes it the latest release, which is what the
one-line installers, `low update` and the apps' "Check for updates" look for.

## After publishing

- **Homebrew.** Publishing starts the [Homebrew workflow](.github/workflows/homebrew.yml),
  which writes the formula (`low`) and the cask (`low-app`) into the tap,
  `mayankhansraj12/homebrew-low`, from the templates in
  [`packaging/homebrew`](packaging/homebrew) and the release's `SHA256SUMS`. It needs the
  `HOMEBREW_TAP_TOKEN` secret, a fine-grained token with Contents read and write on the
  tap repository; without it the job does nothing and says so. To run it again for a
  published tag: Actions › Homebrew › Run workflow, with the tag.
- **Check the installers** on a clean machine or account:
  `curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh`
  and `low update --check`.

## Signing and notarization

Without secrets, the Mac app is signed ad hoc and not notarized, and the Windows
installer is not signed. People can still open them: the README and the release notes
say how. To sign and notarize the Mac app, add these repository secrets; the `macos-app`
job then signs with your Developer ID, notarizes the disk image and staples the ticket:

| Secret | What it is |
|---|---|
| `MACOS_CERTIFICATE_P12` | Your "Developer ID Application" certificate and key, exported as a `.p12` and base64-encoded |
| `MACOS_CERTIFICATE_PASSWORD` | The `.p12`'s password |
| `NOTARY_KEY_P8` | An App Store Connect API key (the `.p8` file's text) |
| `NOTARY_KEY_ID` | That key's ID |
| `NOTARY_ISSUER` | The key's issuer ID |

The repository variable `LOW_BUNDLE_ID` overrides the bundle identifier
(`io.github.mayankhansraj12.low` by default). Change it only before the first signed
release: macOS keys an app's saved data and permissions by its identifier.

The same steps run locally on a Mac with Xcode: `cargo xtask bundle-mac --release
--universal`, `cargo xtask dmg`, and `cargo xtask notarize` (see
[docs/mac-app.md](docs/mac-app.md)).

## If something goes wrong

- **A job failed before the draft was made.** Fix it on `main`, then move the tag to the
  fixed commit and push it again:
  `git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z`, then tag and push as above.
  Only do this while the release is still a draft.
- **A published release is broken.** Do not move its tag; people may have installed it.
  Fix it and release the next patch version. If a download is dangerous, delete that file
  from the release and say so in its notes.
