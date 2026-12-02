#!/bin/sh
# Test install.sh against a fake release on 127.0.0.1 (tests/install/server.py), under
# each shell there is: sh, dash, bash and zsh. No network, no real release: the archives
# hold shell scripts that print their version and target, and LOW_API_BASE and
# LOW_RELEASES_BASE point install.sh at the fake. Everything happens under a temporary
# HOME; the real ~/.local/bin and ~/.config/low are never touched.
#
#   tests/install/run.sh            every shell found
#   tests/install/run.sh bash zsh   only these
#
# Needs python3 (for the server), tar and shasum or sha256sum. Runs shellcheck on
# install.sh and this file when it is installed, and says so when it is not.

set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
SCRIPT="$REPO/install.sh"

command -v python3 >/dev/null 2>&1 || { echo "skip: tests/install needs python3"; exit 0; }

WORK=$(mktemp -d 2>/dev/null || mktemp -d -t low-install-test)
SERVER_PID=""
finish() {
    if [ -n "$SERVER_PID" ]; then kill "$SERVER_PID" 2>/dev/null || true; fi
    rm -rf "$WORK"
}
trap finish EXIT
trap 'exit 130' INT TERM

PASS=0
FAIL=0
CASE=""

ok() {
    PASS=$((PASS + 1))
}

bad() {
    FAIL=$((FAIL + 1))
    printf '  FAIL [%s] %s: %s\n' "$SH" "$CASE" "$*"
    if [ -f "$WORK/out" ]; then sed 's/^/      | /' "$WORK/out"; fi
}

# expect CONDITION... : the test command succeeds, or the case fails with it written out.
expect() {
    if "$@"; then ok; else bad "$*"; fi
}

has() {
    grep -qF -- "$1" "$WORK/out"
}

lacks() {
    ! grep -qF -- "$1" "$WORK/out"
}

sha() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d ' ' -f 1; else shasum -a 256 "$1" | cut -d ' ' -f 1; fi
}

# ---------------------------------------------------------------------------------------
# The fake release: v9.9.9 and v9.9.10, every Unix target, lite and full
# ---------------------------------------------------------------------------------------

ROOT="$WORK/root"
TARGETS="aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-unknown-linux-musl"

release() {
    tag=$1
    dir="$ROOT/releases/download/$tag"
    mkdir -p "$dir"
    for target in $TARGETS; do
        for variant in low-lite low; do
            if [ "$variant" = low ] && [ "$target" = x86_64-unknown-linux-musl ]; then continue; fi
            stage="$variant-$tag-$target"
            mkdir -p "$WORK/stage/$stage"
            printf '#!/bin/sh\necho "low %s (%s)"\n' "${tag#v}" "$target" >"$WORK/stage/$stage/low"
            chmod 755 "$WORK/stage/$stage/low"
            echo "LOW" >"$WORK/stage/$stage/README.md"
            if [ "$variant" = low ]; then
                printf '#!/bin/sh\necho app\n' >"$WORK/stage/$stage/low-app"
                chmod 755 "$WORK/stage/$stage/low-app"
            fi
            (cd "$WORK/stage" && tar -czf "$dir/$stage.tar.gz" "$stage")
        done
    done
    (cd "$dir" && for f in *; do printf '%s  %s\n' "$(sha "$f")" "$f"; done >SHA256SUMS)
}

release v9.9.9
release v9.9.10

latest() {
    mkdir -p "$ROOT/api/releases" "$ROOT/releases"
    # Pretty-printed, as GitHub answers.
    cat >"$ROOT/api/releases/latest" <<EOF
{
  "url": "https://api.github.invalid/repos/x/releases/1",
  "html_url": "https://github.invalid/x/releases/tag/$1",
  "tag_name": "$1",
  "name": "LOW $1",
  "assets": [{"name": "SHA256SUMS"}]
}
EOF
    echo "/releases/tag/$1" >"$ROOT/releases/latest.location"
}

# A clean slate for each case: the latest is v9.9.10, nothing fails.
reset() {
    latest v9.9.10
    rm -f "$ROOT/api/releases/latest.status"
    for tag in v9.9.9 v9.9.10; do
        (cd "$ROOT/releases/download/$tag" && for f in *; do printf '%s  %s\n' "$(sha "$f")" "$f"; done | grep -v ' SHA256SUMS$' >SHA256SUMS)
    done
    rm -rf "${WORK:?}/home"
    mkdir -p "$WORK/home/.config/low"
    echo 'default_model = "local/x"' >"$WORK/home/.config/low/config.toml"
}

python3 -I "$HERE/server.py" "$ROOT" "$WORK/port" &
SERVER_PID=$!
i=0
while [ ! -f "$WORK/port" ]; do
    i=$((i + 1))
    [ "$i" -lt 100 ] || { echo "the fake release server did not start"; exit 1; }
    sleep 0.1
done
BASE="http://127.0.0.1:$(cat "$WORK/port")"
CLOSED="http://127.0.0.1:9"
# A tilde as install.sh shows it, never expanded.
TILDE='~'

# Stubs that make this computer look like another: uname and ldd on PATH.
stub() {
    d="$WORK/stubs/$1"
    mkdir -p "$d"
    # shellcheck disable=SC2016 # $1 is the stub's own argument, written out unexpanded.
    printf '#!/bin/sh\ncase "$1" in -s) echo Linux ;; -m) echo %s ;; *) echo Linux ;; esac\n' "$2" >"$d/uname"
    printf '#!/bin/sh\n%s\n' "$3" >"$d/ldd"
    chmod 755 "$d/uname" "$d/ldd"
}
stub musl x86_64 'echo "musl libc (x86_64)" >&2; echo "Version 1.2.4" >&2; exit 1'
stub oldglibc x86_64 'echo "ldd (GNU libc) 2.31"'
stub newglibc x86_64 'echo "ldd (Ubuntu GLIBC 2.39-0ubuntu8) 2.39"'
stub armold aarch64 'echo "ldd (GNU libc) 2.28"'
stub armnew aarch64 'echo "ldd (GNU libc) 2.36"'

NATIVE_PATH="$PATH"

# run [VAR=value...] -- ARGS...: install.sh under $SH with the fake release and the
# temporary HOME; its output in $WORK/out, its exit status in $CODE.
run() {
    set +e
    env HOME="$WORK/home" SHELL=/bin/zsh PATH="$NATIVE_PATH" \
        LOW_API_BASE="$BASE/api/releases" LOW_RELEASES_BASE="$BASE/releases" \
        LOW_VERSION= LOW_INSTALL_DIR= LOW_MODIFY_PATH= \
        "$@" >"$WORK/out" 2>&1
    CODE=$?
    set -e
}

BIN="$WORK/home/.local/bin"
config_kept() {
    [ "$(cat "$WORK/home/.config/low/config.toml")" = 'default_model = "local/x"' ]
}
no_leftovers() {
    [ -z "$(find "$BIN" -name '.*install*' 2>/dev/null)" ]
}

case $(uname -m) in
    arm64 | aarch64) HOST_ARCH=aarch64 ;;
    *) HOST_ARCH=x86_64 ;;
esac
case $(uname -s) in
    Darwin)
        if [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then HOST_ARCH=aarch64; fi
        NATIVE="$HOST_ARCH-apple-darwin"
        ;;
    *) NATIVE="" ;;
esac

cases() {
    CASE="fresh install"
    reset
    run "$SH" "$SCRIPT"
    expect [ "$CODE" = 0 ]
    expect [ -x "$BIN/low" ]
    if [ -n "$NATIVE" ]; then expect has "low 9.9.10 ($NATIVE)"; fi
    expect has "Checked low-lite-v9.9.10-"
    expect has "Run \`low\` to start"
    expect has "is not on your PATH"
    expect has "echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.zshrc"
    expect [ ! -e "$WORK/home/.zshrc" ]
    expect no_leftovers
    expect config_kept

    CASE="update in place, and a chosen version"
    run "$SH" "$SCRIPT" --version 9.9.9
    expect [ "$CODE" = 0 ]
    expect has "Updating LOW"
    expect has "to v9.9.9"
    expect [ "$("$BIN/low" | cut -d ' ' -f 2)" = 9.9.9 ]
    run LOW_VERSION=v9.9.10 "$SH" "$SCRIPT"
    expect [ "$CODE" = 0 ]
    expect [ "$("$BIN/low" | cut -d ' ' -f 2)" = 9.9.10 ]
    expect no_leftovers

    CASE="read from stdin, as curl | sh runs it"
    reset
    set +e
    env HOME="$WORK/home" SHELL=/bin/bash LOW_API_BASE="$BASE/api/releases" \
        LOW_RELEASES_BASE="$BASE/releases" "$SH" -s -- --dir "$WORK/home/piped" <"$SCRIPT" >"$WORK/out" 2>&1
    CODE=$?
    set -e
    expect [ "$CODE" = 0 ]
    expect [ -x "$WORK/home/piped/low" ]
    expect has "echo 'export PATH=\"\$HOME/piped:\$PATH\"' >>"

    CASE="a checksum mismatch aborts and changes nothing"
    reset
    run "$SH" "$SCRIPT" --version v9.9.9
    expect [ "$CODE" = 0 ]
    sums="$ROOT/releases/download/v9.9.10/SHA256SUMS"
    awk '{ $1 = "00000000000000000000000000000000000000000000000000000000000000ff"; print $1 "  " $2 }' "$sums" >"$sums.new" && mv "$sums.new" "$sums"
    run "$SH" "$SCRIPT"
    expect [ "$CODE" = 1 ]
    expect has "does not match SHA256SUMS"
    expect has "nothing was installed"
    expect [ "$("$BIN/low" | cut -d ' ' -f 2)" = 9.9.9 ]
    expect no_leftovers

    CASE="an archive SHA256SUMS does not list"
    reset
    sums="$ROOT/releases/download/v9.9.10/SHA256SUMS"
    grep -v 'low-lite' "$sums" >"$sums.new" && mv "$sums.new" "$sums"
    run "$SH" "$SCRIPT"
    expect [ "$CODE" = 1 ]
    expect has "SHA256SUMS does not list it"
    expect [ ! -e "$BIN/low" ]

    CASE="a missing asset and a missing release"
    reset
    mv "$ROOT/releases/download/v9.9.10" "$WORK/held"
    mkdir -p "$ROOT/releases/download/v9.9.10"
    cp "$WORK/held/SHA256SUMS" "$ROOT/releases/download/v9.9.10/"
    run "$SH" "$SCRIPT"
    expect [ "$CODE" = 1 ]
    expect has "has no low-lite-v9.9.10-"
    expect has "(404)"
    rm -rf "$ROOT/releases/download/v9.9.10"
    mv "$WORK/held" "$ROOT/releases/download/v9.9.10"
    run "$SH" "$SCRIPT" --version v1.0.0
    expect [ "$CODE" = 1 ]
    expect has "there is no release v1.0.0"

    CASE="the API's rate limit: the releases page's redirect names the tag"
    reset
    echo 403 >"$ROOT/api/releases/latest.status"
    run "$SH" "$SCRIPT"
    expect [ "$CODE" = 0 ]
    expect [ "$("$BIN/low" | cut -d ' ' -f 2)" = 9.9.10 ]

    CASE="no release yet"
    reset
    echo 404 >"$ROOT/api/releases/latest.status"
    echo "/releases" >"$ROOT/releases/latest.location"
    run "$SH" "$SCRIPT"
    expect [ "$CODE" = 1 ]
    expect has "LOW has no published release yet"

    CASE="no network"
    reset
    run LOW_API_BASE="$CLOSED/api" LOW_RELEASES_BASE="$CLOSED/releases" "$SH" "$SCRIPT"
    expect [ "$CODE" = 1 ]
    expect has "could not reach"
    expect [ ! -e "$BIN/low" ]

    CASE="--dir, and a folder already on PATH"
    reset
    mkdir -p "$WORK/home/tools"
    run PATH="$WORK/home/tools:$NATIVE_PATH" "$SH" "$SCRIPT" --dir "$WORK/home/tools"
    expect [ "$CODE" = 0 ]
    expect [ -x "$WORK/home/tools/low" ]
    expect lacks "is not on your PATH"
    expect has "Run \`low\` to start."
    expect [ ! -e "$BIN/low" ]
    run LOW_INSTALL_DIR="$WORK/home/viaenv" "$SH" "$SCRIPT"
    expect [ -x "$WORK/home/viaenv/low" ]

    CASE="the PATH line for bash and fish, and LOW_MODIFY_PATH=1"
    reset
    run SHELL=/usr/local/bin/fish "$SH" "$SCRIPT"
    expect has "fish_add_path \"\$HOME/.local/bin\""
    expect has "$TILDE/.config/fish/config.fish"
    run SHELL=/bin/bash "$SH" "$SCRIPT"
    expect has "export PATH=\"\$HOME/.local/bin:\$PATH\""
    run LOW_MODIFY_PATH=1 "$SH" "$SCRIPT"
    expect has "Added \$HOME/.local/bin to PATH in ~/.zshrc"
    # shellcheck disable=SC2016 # The line as written into .zshrc, unexpanded.
    expect grep -qF 'export PATH="$HOME/.local/bin:$PATH"' "$WORK/home/.zshrc"
    run LOW_MODIFY_PATH=1 "$SH" "$SCRIPT"
    expect has "already adds"
    expect [ "$(grep -c 'local/bin' "$WORK/home/.zshrc")" = 1 ]

    CASE="--uninstall removes the programs and keeps settings"
    reset
    run "$SH" "$SCRIPT" --app
    if [ -n "$NATIVE" ]; then
        expect [ "$CODE" = 0 ]
        expect [ -x "$BIN/low-app" ]
    fi
    run "$SH" "$SCRIPT" --uninstall
    expect [ "$CODE" = 0 ]
    expect has "Removed low"
    expect [ ! -e "$BIN/low" ]
    expect [ ! -e "$BIN/low-app" ]
    expect config_kept
    run "$SH" "$SCRIPT" --uninstall
    expect [ "$CODE" = 0 ]
    expect has "nothing was removed"

    CASE="Linux: glibc, musl fallback, aarch64"
    reset
    run PATH="$WORK/stubs/musl:$NATIVE_PATH" "$SH" "$SCRIPT"
    expect [ "$CODE" = 0 ]
    expect has "low 9.9.10 (x86_64-unknown-linux-musl)"
    run PATH="$WORK/stubs/oldglibc:$NATIVE_PATH" "$SH" "$SCRIPT"
    expect has "low 9.9.10 (x86_64-unknown-linux-musl)"
    run PATH="$WORK/stubs/newglibc:$NATIVE_PATH" "$SH" "$SCRIPT"
    expect has "low 9.9.10 (x86_64-unknown-linux-gnu)"
    run PATH="$WORK/stubs/armnew:$NATIVE_PATH" "$SH" "$SCRIPT"
    expect has "low 9.9.10 (aarch64-unknown-linux-gnu)"
    run PATH="$WORK/stubs/armold:$NATIVE_PATH" "$SH" "$SCRIPT"
    expect [ "$CODE" = 1 ]
    expect has "needs glibc 2.35 or newer (found 2.28)"
    run PATH="$WORK/stubs/musl:$NATIVE_PATH" "$SH" "$SCRIPT" --app
    expect [ "$CODE" = 1 ]
    expect has "the app needs glibc"

    CASE="options"
    reset
    run "$SH" "$SCRIPT" --help
    expect [ "$CODE" = 0 ]
    expect has "--uninstall"
    run "$SH" "$SCRIPT" --frobnicate
    expect [ "$CODE" = 1 ]
    expect has "unknown option --frobnicate"
}

if [ $# -gt 0 ]; then SHELLS="$*"; else SHELLS="sh dash bash zsh"; fi
RAN=""
for SH in $SHELLS; do
    if ! command -v "$SH" >/dev/null 2>&1; then
        echo "skip: $SH is not installed"
        continue
    fi
    before=$FAIL
    cases
    if [ "$FAIL" = "$before" ]; then echo "ok: $SH"; else echo "FAILED: $SH"; fi
    RAN="$RAN $SH"
done

# scripts/update-homebrew-tap.sh: the formula and cask from a release's SHA256SUMS.
SH="sh"
CASE="the Homebrew tap"
TAP="$WORK/tap"
mkdir -p "$TAP"
{
    for target in $TARGETS; do
        printf '%s  low-lite-v1.2.3-%s.tar.gz\n' "$(printf '%064d' 1 | sed "s/^0/$(printf %s "$target" | cut -c1 | tr 'ax' 'ab')/")" "$target"
    done
    printf '%s  LOW-v1.2.3-macos-universal.dmg\n' "$(printf 'ABCDEF%058d' 7)"
} >"$WORK/brew-sums"
sh "$REPO/scripts/update-homebrew-tap.sh" v1.2.3 "$WORK/brew-sums" "$TAP" >"$WORK/out" 2>&1 && CODE=0 || CODE=$?
expect [ "$CODE" = 0 ]
expect grep -qF 'version "1.2.3"' "$TAP/Formula/low.rb"
expect grep -qF 'download/v1.2.3/low-lite-v1.2.3-x86_64-unknown-linux-musl.tar.gz' "$TAP/Formula/low.rb"
expect grep -qF 'bin.install "low"' "$TAP/Formula/low.rb"
expect grep -qF 'sha256 "abcdef0000000000000000000000000000000000000000000000000000000007"' "$TAP/Casks/low-app.rb"
expect [ "$(grep -c '@' "$TAP/Formula/low.rb" "$TAP/Casks/low-app.rb" | awk -F: '{ n += $2 } END { print n }')" = 0 ]
if command -v ruby >/dev/null 2>&1; then
    expect ruby -c "$TAP/Formula/low.rb" "$TAP/Casks/low-app.rb"
fi
grep -v musl "$WORK/brew-sums" >"$WORK/brew-sums2"
sh "$REPO/scripts/update-homebrew-tap.sh" 1.2.4 "$WORK/brew-sums2" "$TAP" >"$WORK/out" 2>&1 && CODE=0 || CODE=$?
expect [ "$CODE" = 1 ]
expect has "lists no low-lite-v1.2.4-"
expect grep -qF 'version "1.2.3"' "$TAP/Formula/low.rb"
if [ "$FAIL" = 0 ]; then echo "ok: the Homebrew tap"; fi

if command -v shellcheck >/dev/null 2>&1; then
    if shellcheck -s sh "$SCRIPT" "$HERE/run.sh" "$REPO/scripts/update-homebrew-tap.sh"; then
        echo "ok: shellcheck"
    else
        FAIL=$((FAIL + 1))
        echo "FAILED: shellcheck"
    fi
else
    echo "skip: shellcheck is not installed"
fi

echo "shells:$RAN; $PASS checks passed, $FAIL failed"
[ "$FAIL" = 0 ]
