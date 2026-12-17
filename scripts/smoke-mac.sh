#!/bin/bash
# Build LOW.app and check it the way CI does: Info.plist parses, the signature verifies,
# and the app's self-test passes in a real window (it opens one for a few seconds). The
# window opens only with LOW_UI_TESTS=1 or on CI (where CI is set); otherwise the
# self-test is skipped and the script says so.
#
#   scripts/smoke-mac.sh                  cargo xtask bundle-mac, then test dist/LOW.app
#   scripts/smoke-mac.sh --release        other flags go to bundle-mac (--universal, --sign ID, ...)
#   scripts/smoke-mac.sh --app PATH       test an existing app instead of building one
#   scripts/smoke-mac.sh --dmg PATH       mount a disk image read-only and test the app in it
#   scripts/smoke-mac.sh --host           also run the self-test against the bundled
#                                         `low host` with a mock model
#
# Nothing here reads or writes your ~/.config/low or ~/.local/state/low: the demo replays
# a recorded conversation, the host self-test makes its own LOW_HOME, and this script
# points LOW_HOME at an empty temporary folder for everything it starts.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app=""
dmg=""
host=0
bundle_args=()
while [ $# -gt 0 ]; do
    case "$1" in
        --app) app="${2:?--app needs a path}"; shift 2 ;;
        --dmg) dmg="${2:?--dmg needs a path}"; shift 2 ;;
        --host) host=1; shift ;;
        -h | --help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) bundle_args+=("$1"); shift ;;
    esac
done

tmp="${TMPDIR:-/tmp}"
home="$(mktemp -d "${tmp%/}/low-smoke.XXXXXX")"
mount=""
cleanup() {
    if [ -n "$mount" ]; then
        hdiutil detach -quiet "$mount" || hdiutil detach -force -quiet "$mount" || true
    fi
    rm -rf "$home"
}
trap cleanup EXIT
export LOW_HOME="$home/low-home"
# The demo's recorded conversations, wherever the app was built.
export LOW_FIXTURES="${LOW_FIXTURES:-$root/tests/fixtures/bridge}"

if [ -n "$dmg" ]; then
    mount="$home/volume"
    mkdir -p "$mount"
    hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$mount" "$dmg" > /dev/null
    app="$mount/LOW.app"
    [ -L "$mount/Applications" ] || { echo "smoke: $dmg has no Applications link" >&2; exit 1; }
elif [ -z "$app" ]; then
    (cd "$root" && cargo xtask bundle-mac ${bundle_args[@]+"${bundle_args[@]}"})
    app="$root/dist/LOW.app"
fi
[ -d "$app" ] || { echo "smoke: no app at $app" >&2; exit 1; }

echo "smoke: checking $app"
plutil -lint "$app/Contents/Info.plist"
codesign --verify --deep --strict --verbose=2 "$app"
file "$app/Contents/MacOS/LOW" "$app/Contents/Helpers/low"

run_self_test() {
    local line
    echo "smoke: LOW $*"
    if ! line="$("$app/Contents/MacOS/LOW" "$@")"; then
        echo "$line"
        echo "smoke: the self-test failed" >&2
        exit 1
    fi
    echo "$line"
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        printf '`LOW %s`\n\n```json\n%s\n```\n\n' "$*" "$line" >> "$GITHUB_STEP_SUMMARY"
    fi
}

if [ "${LOW_UI_TESTS:-}" != 1 ] && [ -z "${CI:-}" ]; then
    echo "smoke: skipped the self-test: it opens a window on this screen (LOW_UI_TESTS=1 runs it)"
    echo "smoke: passed"
    exit 0
fi
run_self_test --self-test --demo
if [ "$host" = 1 ]; then
    run_self_test --self-test
fi
echo "smoke: passed"
