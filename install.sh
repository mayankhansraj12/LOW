#!/bin/sh
# Install LOW's terminal command, `low`, on macOS or Linux:
#
#   curl -fsSL https://raw.githubusercontent.com/mayankhansraj12/LOW/main/install.sh | sh
#
# It downloads the `low-lite` archive of a release for this computer and the release's
# SHA256SUMS, checks the archive's SHA-256 against it, and puts `low` in ~/.local/bin
# (no sudo). Nothing else is changed: not your shell's startup files (unless
# LOW_MODIFY_PATH=1), and never LOW's settings or sessions. docs/install.md says more.
#
#   sh install.sh [--version vX.Y.Z] [--dir DIR] [--app] [--uninstall] [--help]
#
# Environment:
#   LOW_VERSION        the release to install (default: the latest)
#   LOW_INSTALL_DIR    where to put `low` (default: ~/.local/bin)
#   LOW_MODIFY_PATH=1  add that folder to PATH in your shell's startup file
#   LOW_API_BASE       another releases API, and
#   LOW_RELEASES_BASE  another download address, for tests and mirrors
#
# A file curl or wget downloads is not quarantined on macOS, so Gatekeeper does not
# prompt for `low`.
#
# Everything is in functions and `main` runs on the last line, so a download cut short
# runs nothing.

set -eu

LOW_REPO="mayankhansraj12/LOW"

say() {
    printf '%s\n' "$*"
}

die() {
    printf 'low install: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Install LOW's terminal command, `low`.

Usage: install.sh [options]

  --version VERSION  install this release (e.g. v0.2.0) instead of the latest
  --dir DIR          install into DIR instead of ~/.local/bin
  --app              also install the desktop app, `low-app` (macOS and Linux)
  --uninstall        remove `low` (and `low-app`) from the folder; settings and
                     sessions stay
  -h, --help         show this help

Environment: LOW_VERSION, LOW_INSTALL_DIR, LOW_MODIFY_PATH=1 (edit your shell's
startup file to add the folder to PATH). See docs/install.md.
EOF
}

# ---------------------------------------------------------------------------------------
# Temporary files: one folder, removed on exit, on failure and on Ctrl-C.
# ---------------------------------------------------------------------------------------

TMP_DIR=""
STAGED=""

cleanup() {
    if [ -n "$STAGED" ]; then
        rm -f "$STAGED"
    fi
    if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
        rm -rf "$TMP_DIR"
    fi
}

make_tmp() {
    TMP_DIR=$(mktemp -d 2>/dev/null || mktemp -d -t low-install)
    [ -d "$TMP_DIR" ] || die "cannot make a temporary folder"
}

# ---------------------------------------------------------------------------------------
# Downloads: curl, or wget when there is no curl.
# ---------------------------------------------------------------------------------------

DOWNLOADER=""
PROTO="=https"
HTTP_CODE=""

pick_downloader() {
    if command -v curl >/dev/null 2>&1; then
        DOWNLOADER=curl
    elif command -v wget >/dev/null 2>&1; then
        DOWNLOADER=wget
    else
        die "LOW needs curl or wget to download a release; install one and try again"
    fi
    # Plain HTTP only when a test or mirror address asks for it.
    case "$API_BASE $RELEASES_BASE" in
        *http://*) PROTO="=http,https" ;;
    esac
}

# http_get URL FILE: download URL into FILE and set HTTP_CODE. Fails (status 1) only when
# nothing answered at all.
http_get() {
    HTTP_CODE=""
    if [ "$DOWNLOADER" = curl ]; then
        if HTTP_CODE=$(curl -sSL --proto "$PROTO" --proto-redir "$PROTO" --connect-timeout 20 \
            --retry 2 -H "User-Agent: low-install" -o "$2" -w '%{http_code}' "$1" \
            2>"$TMP_DIR/http.err"); then
            return 0
        fi
        return 1
    fi
    wget -q -S -T 30 -t 2 -U "low-install" -O "$2" "$1" 2>"$TMP_DIR/http.err" || true
    HTTP_CODE=$(sed -n 's/^ *HTTP\/[0-9.]* \([0-9][0-9][0-9]\).*/\1/p' "$TMP_DIR/http.err" \
        | tail -n 1)
    [ -n "$HTTP_CODE" ]
}

# redirect_of URL: where URL redirects to, without following it ("" when it does not).
redirect_of() {
    if [ "$DOWNLOADER" = curl ]; then
        curl -sS --proto "$PROTO" --connect-timeout 20 -H "User-Agent: low-install" \
            -o /dev/null -w '%{redirect_url}' "$1" 2>/dev/null || true
    else
        wget -q -S --max-redirect=0 -T 30 -t 1 -U "low-install" -O /dev/null "$1" 2>&1 \
            | sed -n 's/^ *[Ll]ocation: *//p' | tail -n 1 | tr -d '\r' || true
    fi
}

no_network() {
    die "could not reach $1 (check your network, or set HTTPS_PROXY for a proxy)"
}

# ---------------------------------------------------------------------------------------
# This computer
# ---------------------------------------------------------------------------------------

TARGET=""

# The glibc version (e.g. 2.35), "musl", or "" when there is neither.
libc_of() {
    out=$(ldd --version 2>&1 || true)
    case "$out" in
        *musl*) say musl; return 0 ;;
    esac
    ver=$(printf '%s\n' "$out" | sed -n '1s/.* \([0-9][0-9]*\.[0-9][0-9]*\).*/\1/p')
    if [ -z "$ver" ]; then
        ver=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc \([0-9][0-9]*\.[0-9][0-9]*\).*/\1/p')
    fi
    say "$ver"
}

# Whether glibc version $1 is 2.35 or newer (the release builds on Ubuntu 22.04).
glibc_ok() {
    major=${1%%.*}
    minor=${1#*.}
    minor=${minor%%.*}
    [ "$major" -gt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -ge 35 ]; }
}

detect_target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$arch" in
        x86_64 | amd64) arch=x86_64 ;;
        arm64 | aarch64 | armv8*) arch=aarch64 ;;
        *) die "LOW has no release for $arch processors; build it from source (docs/install.md)" ;;
    esac
    case "$os" in
        Darwin)
            # An Intel shell under Rosetta on Apple silicon: take the native build.
            if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
                arch=aarch64
            fi
            TARGET="$arch-apple-darwin"
            ;;
        Linux)
            libc=$(libc_of)
            if [ -n "$libc" ] && [ "$libc" != musl ] && glibc_ok "$libc"; then
                TARGET="$arch-unknown-linux-gnu"
            elif [ "$arch" = x86_64 ]; then
                # Alpine, or a glibc older than 2.35: the static build runs anywhere.
                TARGET="x86_64-unknown-linux-musl"
            else
                die "LOW for $arch Linux needs glibc 2.35 or newer (found ${libc:-none}); build it from source (docs/install.md)"
            fi
            ;;
        MINGW* | MSYS* | CYGWIN* | Windows_NT)
            die "on Windows, install LOW from PowerShell: irm https://raw.githubusercontent.com/$LOW_REPO/main/install.ps1 | iex"
            ;;
        *)
            die "LOW has no release for $os; build it from source (docs/install.md)"
            ;;
    esac
}

# ---------------------------------------------------------------------------------------
# The release
# ---------------------------------------------------------------------------------------

TAG=""

resolve_tag() {
    if [ -n "$VERSION" ] && [ "$VERSION" != latest ]; then
        case "$VERSION" in
            v*) TAG="$VERSION" ;;
            *) TAG="v$VERSION" ;;
        esac
        return 0
    fi
    api_code=""
    if http_get "$API_BASE/latest" "$TMP_DIR/latest.json"; then
        api_code="$HTTP_CODE"
        if [ "$api_code" = 200 ]; then
            TAG=$(tr -d '\r\n' <"$TMP_DIR/latest.json" \
                | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
            [ -n "$TAG" ] && return 0
        fi
    fi
    # GitHub's API allows 60 requests an hour without a token. The releases page's
    # `latest` redirects to the latest release's tag, without a limit.
    location=$(redirect_of "$RELEASES_BASE/latest")
    case "$location" in
        */tag/*)
            TAG=${location##*/tag/}
            return 0
            ;;
    esac
    if [ -z "$api_code" ] && [ -z "$location" ]; then
        no_network "$API_BASE"
    fi
    case "$api_code" in
        403 | 429) die "GitHub's API limit was reached and the releases page named no release; try again later, or choose one with LOW_VERSION=vX.Y.Z" ;;
    esac
    die "LOW has no published release yet; see https://github.com/$LOW_REPO/releases, or build it from source (docs/install.md)"
}

# The SHA-256 of file $1, in lower case.
sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    elif command -v openssl >/dev/null 2>&1; then
        openssl dgst -sha256 "$1" | sed 's/.*= *//'
    else
        die "LOW needs sha256sum, shasum or openssl to check the download"
    fi
}

download_release() {
    name="$1"
    base="$RELEASES_BASE/download/$TAG"
    http_get "$base/SHA256SUMS" "$TMP_DIR/SHA256SUMS" || no_network "$RELEASES_BASE"
    case "$HTTP_CODE" in
        200) ;;
        404) die "there is no release $TAG (no SHA256SUMS at $base); see https://github.com/$LOW_REPO/releases" ;;
        *) die "could not download SHA256SUMS of $TAG (HTTP $HTTP_CODE)" ;;
    esac
    want=$(awk -v f="$name" '$2 == f || $2 == "*" f { print tolower($1); exit }' "$TMP_DIR/SHA256SUMS")
    [ -n "$want" ] || die "release $TAG has no $name for this computer (SHA256SUMS does not list it)"

    http_get "$base/$name" "$TMP_DIR/$name" || no_network "$RELEASES_BASE"
    case "$HTTP_CODE" in
        200) ;;
        404) die "release $TAG has no $name (404)" ;;
        *) die "could not download $name (HTTP $HTTP_CODE)" ;;
    esac
    got=$(sha256_of "$TMP_DIR/$name" | tr 'A-F' 'a-f')
    if [ "$got" != "$want" ]; then
        die "$name does not match SHA256SUMS (expected $want, got $got); nothing was installed"
    fi
    mkdir "$TMP_DIR/x"
    tar -xzf "$TMP_DIR/$name" -C "$TMP_DIR/x" || die "cannot unpack $name"
}

# ---------------------------------------------------------------------------------------
# Installing
# ---------------------------------------------------------------------------------------

# put SOURCE NAME: copy SOURCE into $DIR beside the old NAME, check that it runs, and
# rename it over the old one (atomic: no half-written `low` is ever there).
put() {
    [ -f "$1" ] || die "the archive has no $2"
    STAGED="$DIR/.$2.install.$$"
    cp "$1" "$STAGED" || die "cannot write to $DIR"
    chmod 755 "$STAGED"
    if [ "$2" = low ] && ! "$STAGED" --version >/dev/null 2>&1; then
        die "the downloaded low does not run on this computer; nothing was installed"
    fi
    mv -f "$STAGED" "$DIR/$2" || die "cannot replace $DIR/$2"
    STAGED=""
}

# How to show $1: with $HOME as `$HOME`, so the line works when pasted.
portable() {
    case "$1" in
        "$HOME"/*) printf '%s\n' "\$HOME/${1#"$HOME"/}" ;;
        *) printf '%s\n' "$1" ;;
    esac
}

# A tilde to show, never to expand: the home folder as people write it.
TILDE='~'

# How to show $1 in a sentence: with $HOME as ~.
tilde() {
    case "$1" in
        "$HOME"/*) printf '%s\n' "$TILDE/${1#"$HOME"/}" ;;
        *) printf '%s\n' "$1" ;;
    esac
}

on_path() {
    case ":$PATH:" in
        *":$1:"* | *":$1/:"*) return 0 ;;
    esac
    return 1
}

path_hint() {
    shown=$(portable "$DIR")
    shell=$(basename "${SHELL:-sh}")
    case "$shell" in
        zsh) rc="$HOME/.zshrc"; rc_shown="$TILDE/.zshrc"; line="export PATH=\"$shown:\$PATH\"" ;;
        bash)
            if [ "$(uname -s)" = Darwin ]; then
                rc="$HOME/.bash_profile"; rc_shown="$TILDE/.bash_profile"
            else
                rc="$HOME/.bashrc"; rc_shown="$TILDE/.bashrc"
            fi
            line="export PATH=\"$shown:\$PATH\""
            ;;
        fish) rc="$HOME/.config/fish/config.fish"; rc_shown="$TILDE/.config/fish/config.fish"; line="fish_add_path \"$shown\"" ;;
        *) rc="$HOME/.profile"; rc_shown="$TILDE/.profile"; line="export PATH=\"$shown:\$PATH\"" ;;
    esac
    if [ "${LOW_MODIFY_PATH:-0}" = 1 ]; then
        mkdir -p "$(dirname "$rc")"
        if [ -f "$rc" ] && grep -qF "$line" "$rc"; then
            say "$rc_shown already adds $shown to PATH; open a new terminal to use it."
        else
            printf '\n# Added by the LOW installer\n%s\n' "$line" >>"$rc"
            say "Added $shown to PATH in $rc_shown; open a new terminal to use it."
        fi
        return 0
    fi
    say ""
    say "$(tilde "$DIR") is not on your PATH. Add it for $shell with:"
    say ""
    say "  echo '$line' >> $rc_shown"
    say ""
    say "then open a new terminal."
}

install_low() {
    detect_target
    if [ "$APP" = 1 ]; then
        case "$TARGET" in
            *-musl) die "the app needs glibc 2.35 or newer; install the terminal \`low\` alone (without --app)" ;;
        esac
        name_prefix="low"
    else
        name_prefix="low-lite"
    fi
    pick_downloader
    make_tmp
    resolve_tag
    stage="$name_prefix-$TAG-$TARGET"
    name="$stage.tar.gz"

    was=""
    if [ -x "$DIR/low" ]; then
        was=$("$DIR/low" --version 2>/dev/null | head -n 1 || true)
    fi
    if [ -n "$was" ]; then
        say "Updating LOW in $(tilde "$DIR") ($was) to $TAG for $TARGET..."
    else
        say "Installing LOW $TAG for $TARGET in $(tilde "$DIR")..."
    fi
    download_release "$name"
    say "Checked $name against SHA256SUMS."

    mkdir -p "$DIR" || die "cannot make $DIR"
    put "$TMP_DIR/x/$stage/low" low
    if [ "$APP" = 1 ]; then
        put "$TMP_DIR/x/$stage/low-app" low-app
    fi

    say "$("$DIR/low" --version 2>/dev/null || say "low $TAG")"
    if on_path "$DIR"; then
        found=$(command -v low 2>/dev/null || true)
        if [ -n "$found" ] && [ "$found" != "$DIR/low" ]; then
            say "Note: $found comes first on your PATH, not $DIR/low."
        fi
        say "Run \`low\` to start."
    else
        path_hint
        say "Run \`low\` to start (or $(tilde "$DIR")/low now)."
    fi
}

uninstall_low() {
    removed=""
    for program in low low-app; do
        if [ -e "$DIR/$program" ] || [ -L "$DIR/$program" ]; then
            rm -f "$DIR/$program" || die "cannot remove $DIR/$program"
            removed="$removed $program"
        fi
    done
    if [ -z "$removed" ]; then
        say "LOW is not installed in $(tilde "$DIR"); nothing was removed."
        return 0
    fi
    say "Removed$removed from $(tilde "$DIR")."
    say "Your settings and sessions stay; remove them yourself if you want: ~/.config/low, ~/.local/share/low, ~/.local/state/low, ~/.cache/low."
}

main() {
    VERSION="${LOW_VERSION:-}"
    DIR="${LOW_INSTALL_DIR:-}"
    APP=0
    UNINSTALL=0
    while [ $# -gt 0 ]; do
        case "$1" in
            --version) [ $# -ge 2 ] || die "--version needs a version, e.g. --version v0.2.0"; VERSION="$2"; shift 2 ;;
            --version=*) VERSION="${1#*=}"; shift ;;
            --dir) [ $# -ge 2 ] || die "--dir needs a folder"; DIR="$2"; shift 2 ;;
            --dir=*) DIR="${1#*=}"; shift ;;
            --app) APP=1; shift ;;
            --uninstall) UNINSTALL=1; shift ;;
            -h | --help) usage; return 0 ;;
            *) die "unknown option $1 (see --help)" ;;
        esac
    done
    [ -n "${HOME:-}" ] || die "HOME is not set"
    if [ -z "$DIR" ]; then
        DIR="$HOME/.local/bin"
    fi
    case "$DIR" in
        "$TILDE") DIR="$HOME" ;;
        "$TILDE"/*) DIR="$HOME/${DIR#"$TILDE"/}" ;;
        /*) ;;
        *) DIR="$(pwd)/$DIR" ;;
    esac
    DIR=${DIR%/}
    API_BASE="${LOW_API_BASE:-https://api.github.com/repos/$LOW_REPO/releases}"
    API_BASE=${API_BASE%/}
    RELEASES_BASE="${LOW_RELEASES_BASE:-https://github.com/$LOW_REPO/releases}"
    RELEASES_BASE=${RELEASES_BASE%/}

    if [ "$UNINSTALL" = 1 ]; then
        uninstall_low
    else
        install_low
    fi
}

# At the top level: zsh runs a trap set inside a function when that function returns.
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

main "$@"
