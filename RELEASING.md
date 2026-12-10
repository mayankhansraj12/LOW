# Making a release

This page is for maintainers. A release is a tag on `main`; GitHub Actions builds every
download from that tag and opens a draft release, and a maintainer checks it and publishes
it. Nothing is built on a maintainer's computer.

**In short:** open a pull request that bumps the version and the changelog, and merge it.
When CI passes on `main`, the [Tag release workflow](.github/workflows/tag-release.yml) tags
that commit `vX.Y.Z` and starts the release build. About an hour later a draft release
holds every download: check it and publish it.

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

The apps' **Update** downloads from the latest release too ([docs/updates.md](docs/updates.md)),
so every kind of installation needs its file in it: LOW.app the disk image, the Windows
installer's folder and the zips the `.zip` archives, `install.sh` and the `.tar.gz` the
archives, an AppImage the AppImage, and the `.deb` the `.deb`. Each must be listed in
`SHA256SUMS` under the name above. A release without one of them cannot update that kind:
Update says "Could not update: …" and changes nothing.

## The release pull request

1. **`main` is green.** Every job of the [CI workflow](.github/workflows/ci.yml) passes on
   `main`.
2. **Try the release build** when the release changes how it is built. Run the Release
   workflow by hand on `main` (Actions › Release › Run workflow, or
   `gh workflow run release.yml --ref main`). It builds everything and uploads it as
   workflow artifacts, without making a release.
3. **A branch for the release,** `release/vX.Y.Z`, opened as a pull request into `main`,
   with:
   - **The version.** The workspace version in [`Cargo.toml`](Cargo.toml)
     (`[workspace.package] version`) is the version of every crate, of LOW.app's bundle,
     and of the Windows installer. Change it there and in the internal crates' entries of
     `[workspace.dependencies]` (`low-types = { path = …, version = "X.Y.Z" }` and the
     rest), run `cargo build` so `Cargo.lock` follows, and commit both. LOW uses [Semantic Versioning](https://semver.org/); before
     1.0 a minor version may break things.
   - **The changelog.** In [CHANGELOG.md](CHANGELOG.md), move what is under `[Unreleased]`
     into a new `## [X.Y.Z] - YYYY-MM-DD` section, leave `[Unreleased]` empty, and update
     the compare links at the bottom. The Tag release workflow will not tag a version
     without its section.
   - **The docs.** Anything that changed for users is in `docs/`, and the README's tables
     still match the downloads.

## Merge: the tag and the build

Merge the release pull request. CI runs on `main`; when it passes, the
[Tag release workflow](.github/workflows/tag-release.yml):

- reads the workspace version from `Cargo.toml`;
- does nothing when that version is tagged already (every other merge);
- stops with an error when the changelog has no `## [X.Y.Z]` section, so a version bumped
  by mistake never becomes a release;
- otherwise tags the commit CI passed on as `vX.Y.Z` and starts the
  [Release workflow](.github/workflows/release.yml) on that tag.

A tag made by a workflow starts no other workflow on GitHub, which is why the Tag release
workflow starts the Release workflow itself. When CI fails on the merge, nothing is tagged:
fix `main`, and the next push whose CI passes tags it. To tag `main`'s head without a new
push, run the Tag release workflow by hand (Actions › Tag release › Run workflow, or
`gh workflow run tag-release.yml --ref main`).

The release build takes about an hour, most of it the Mac and Windows builds. When every
job is done, a **draft** release named "LOW vX.Y.Z" holds the files and `SHA256SUMS`, with
notes that say which download is which.

By hand, as before, still works: a tag pushed from a computer starts the Release workflow
directly.

```sh
git switch main && git pull
git tag -a vX.Y.Z -m "LOW vX.Y.Z"
git push origin vX.Y.Z
```

A tag that contains a hyphen (`v0.2.0-rc.1`) is a pre-release by convention: tick
"Set as a pre-release" when you publish it. The Homebrew workflow skips pre-releases.

## Check the draft

- Every file in the table above is attached, for every target, and `SHA256SUMS` lists
  them all.
- Download `low-lite-…` for your system and `SHA256SUMS`, check it with
  `shasum -a 256 -c SHA256SUMS --ignore-missing`, and run `low --version`.
- On a Mac, open the disk image, drag LOW to Applications, and open it.
- Try an update by hand on a Mac: download the draft's disk image and `SHA256SUMS` into
  a folder (`gh release download vX.Y.Z --pattern '*.dmg' --pattern SHA256SUMS --dir DIR`)
  and run `scripts/e2e-update-mac.sh --release DIR`. It runs a copy of `dist/LOW.app` (or
  `--app` an older LOW.app) as if it were 0.0.1, against that release on `127.0.0.1`:
  click Check for updates, then Update, and see it swap itself and open again with
  "Updated to LOW X.Y.Z." Windows and Linux are tried after publishing (below).
- Paste the changelog section for this version at the top of the release notes.

Then publish the draft. Publishing makes it the latest release, which is what the
one-line installers, `low update` and the apps' "Check for updates" and Update look for.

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
- **Check that an older LOW updates** to the new release, on Windows (the installer's
  folder) and Linux (an AppImage and a `.tar.gz`) at least: Settings › About › Check for
  updates, then Update, and `low update` in a terminal.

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

- **A job failed before the draft was made.** Fix it on `main`, then delete the tag
  (`git push origin :refs/tags/vX.Y.Z`, and `git tag -d vX.Y.Z` if you have it locally)
  and the draft, if one was made. The next merge whose CI passes tags the fixed commit and
  builds again; or run the Tag release workflow by hand. Only do this while the release is
  still a draft.
- **A published release is broken.** Do not move its tag; people may have installed it.
  Fix it and release the next patch version. If a download is dangerous, delete that file
  from the release and say so in its notes.
