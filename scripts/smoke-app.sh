#!/bin/bash
# Check the egui app the way a release does: `low-app --version`, `low app --dry-run`
# finds the app beside `low`, and `low-app --self-test` opens a real window, draws a
# scripted session and prints its measurements as JSON (under xvfb-run on Linux without a
# display). A window on this screen opens only with LOW_UI_TESTS=1 or on CI (where CI is
# set); otherwise the self-test is skipped and the script says so.
#
#   scripts/smoke-app.sh                     test target/release (build it first:
#                                            cargo build --release -p low -p low-app)
#   scripts/smoke-app.sh --bin-dir DIR       test the programs in DIR
#   scripts/smoke-app.sh --no-self-test      skip the window (no display, no GPU)
#   scripts/smoke-app.sh --report FILE       also write the self-test's JSON to FILE
#
# Nothing here reads or writes your ~/.config/low or ~/.local/state/low: LOW_HOME points
# at an empty temporary folder for everything this starts, and no keychain is used.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
bin_dir="$root/target/release"
self_test=1
report=""
while [ $# -gt 0 ]; do
    case "$1" in
        --bin-dir) bin_dir="${2:?--bin-dir needs a folder}"; shift 2 ;;
        --no-self-test) self_test=0; shift ;;
        --report) report="${2:?--report needs a file}"; shift 2 ;;
        -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "smoke: unknown argument $1 (see --help)" >&2; exit 2 ;;
    esac
done

# Step 2 runs `low` from another folder, so a relative --bin-dir is made absolute first.
[ -d "$bin_dir" ] || { echo "smoke: no folder $bin_dir" >&2; exit 1; }
bin_dir="$(cd "$bin_dir" && pwd)"

exe=""
case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) exe=".exe" ;;
esac
low="$bin_dir/low$exe"
app="$bin_dir/low-app$exe"
for program in "$low" "$app"; do
    [ -x "$program" ] || { echo "smoke: no $program (build it first)" >&2; exit 1; }
done

tmp="${TMPDIR:-/tmp}"
home="$(mktemp -d "${tmp%/}/low-smoke-app.XXXXXX")"
trap 'rm -rf "$home"' EXIT
export LOW_HOME="$home/low-home"
export LOW_KEYCHAIN=off
mkdir -p "$home/project"

fail() {
    echo "smoke: $*" >&2
    exit 1
}

echo "smoke: checking $bin_dir"

# 1. Both programs say who they are, with the same version.
low_version="$("$low" --version)"
app_version="$("$app" --version)"
echo "  $low_version, $app_version"
case "$app_version" in
    "low-app "*) ;;
    *) fail "low-app --version printed '$app_version'" ;;
esac
[ "${low_version#low }" = "${app_version#low-app }" ] \
    || fail "low says ${low_version#low } but low-app says ${app_version#low-app }"

# 2. `low app` would start the app beside it, for this folder, and starts nothing.
plan="$(cd "$home/project" && "$low" app --dry-run .)" || fail "low app --dry-run failed: $plan"
echo "  $plan"
case "$plan" in
    "low app: would start "*low-app*) ;;
    *) fail "low app --dry-run did not find the app beside low: $plan" ;;
esac

# 3. A real window: the self-test prints JSON and exits 0 when every case passes. Under
# xvfb-run nobody sees it; on a screen it runs only with LOW_UI_TESTS=1 or on CI.
if [ "$self_test" = 1 ]; then
    run=("$app" --self-test)
    on_screen=1
    if [ "$(uname -s)" = Linux ] && [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ]; then
        command -v xvfb-run > /dev/null || fail "no display and no xvfb-run (apt install xvfb)"
        run=(xvfb-run -a -s "-screen 0 1440x900x24" "${run[@]}")
        on_screen=0
    fi
    if [ "$on_screen" = 1 ] && [ "${LOW_UI_TESTS:-}" != 1 ] && [ -z "${CI:-}" ]; then
        self_test=0
        echo "  skipped low-app --self-test: it opens a window on this screen (LOW_UI_TESTS=1 runs it)"
    fi
fi
if [ "$self_test" = 1 ]; then
    status=0
    json="$("${run[@]}")" || status=$?
    echo "$json"
    if [ -n "$report" ]; then
        printf '%s\n' "$json" > "$report"
    fi
    [ "$status" = 0 ] || fail "low-app --self-test exited $status"
fi

echo "smoke: ok"
