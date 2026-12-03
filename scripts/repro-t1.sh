#!/bin/bash
# A manual check in a real terminal: scrolling up while a reply streams keeps it in place.
#
# Starts `low` on a paced scripted model (LOW_MOCK_SCRIPT: every message is answered with
# a long markdown text, one line every 40 ms, about 20 seconds; no network, no setup), in
# an empty project of its own. Send any message, then while the answer streams:
#
#   1. type half a message and leave it in the box;
#   2. scroll up with the wheel (or the trackpad) a few notches;
#   3. watch for a few seconds, then scroll back down, or press End.
#
# Expected: the lines being read hold still, "↓ N lines below · End" counts up as lines
# arrive, the half-typed message is still there, and at the bottom the view follows again.
# Record the result per terminal in docs/tui.md ("scrolls, chat stays, draft kept").
#
#   scripts/repro-t1.sh                  build target/debug/low first, then run it
#   scripts/repro-t1.sh --no-build       run the target/debug/low that is there
#   scripts/repro-t1.sh --no-mouse       LOW_TUI_MOUSE=0: the terminal keeps the wheel
#                                        (the "before" picture where the terminal turns
#                                        the wheel into arrows, or scrolls its own history)
#   scripts/repro-t1.sh --pace MS        milliseconds between lines (default 40)
#   scripts/repro-t1.sh --lines N        lines in the answer (default 400)
#
# Nothing here reads or writes your ~/.config/low or ~/.local/state/low: LOW_HOME points
# at a temporary folder, removed afterwards, and no keychain is used.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
build=1
mouse=1
pace=40
lines=400
while [ $# -gt 0 ]; do
    case "$1" in
        --no-build) build=0 ;;
        --no-mouse) mouse=0 ;;
        --pace) pace="$2"; shift ;;
        --lines) lines="$2"; shift ;;
        -h|--help) sed -n '2,25p' "$0"; exit 0 ;;
        *) echo "repro-t1: unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

if [ "$build" = 1 ]; then
    (cd "$root" && cargo build -p low)
fi
low="$root/target/debug/low"
[ -x "$low" ] || { echo "repro-t1: no $low; run without --no-build" >&2; exit 1; }

tmp="$(mktemp -d "${TMPDIR:-/tmp}/low-t1.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/home" "$tmp/project"

# The answer: headings, paragraphs, lists and code, numbered so a moving view shows.
script="$tmp/answer.md"
{
    n=1
    while [ "$n" -le "$lines" ]; do
        case $((n % 20)) in
            1) printf '## Part %d\n\n' "$n" ;;
            5) printf -- '- item %d: the parser keeps every position it reads\n' "$n" ;;
            6) printf -- '- item %d: an error names the line and the column\n\n' "$n" ;;
            10) printf '```rust\nlet line_%d = parse(input)?;\n```\n\n' "$n" ;;
            *) printf 'Line %d of the answer. Scroll up while this streams: what you read must stay where it is.\n\n' "$n" ;;
        esac
        n=$((n + 1))
    done
} > "$script"

echo "repro-t1: send any message, scroll up while the answer streams (mouse $([ "$mouse" = 1 ] && echo on || echo off))."
cd "$tmp/project"
LOW_HOME="$tmp/home" \
LOW_KEYCHAIN=off \
LOW_MOCK_SCRIPT="$script" \
LOW_MOCK_PACE_MS="$pace" \
LOW_TUI_MOUSE="$mouse" \
    "$low"
