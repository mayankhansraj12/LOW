#!/bin/bash
# Make the README's animated picture of the Mac app: docs/assets/hero-mac-dark.gif and
# hero-mac-light.gif. LowApp draws each frame off screen (`LowApp --hero-frames DIR`: the
# launch animation, then a message typed, sent and answered while four sub-agents work, on
# FakeHost and the agents screen's fixture), and ffmpeg turns the frames into a GIF that
# loops forever.
#
#   scripts/hero-gif.sh                  build LowApp (debug) and make both GIFs
#   scripts/hero-gif.sh --release        build it in release instead
#   scripts/hero-gif.sh --width N        the GIFs' width in pixels (default 1200)
#   scripts/hero-gif.sh --keep DIR       keep the frames in DIR/dark and DIR/light
#
# Needs Xcode (scripts/swift.sh) and ffmpeg. Nothing here reads or writes your
# ~/.config/low or ~/.local/state/low, nor the keychain: the frames come from FakeHost
# with settings in memory, into a temporary folder.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
config=debug
width=1200
keep=""
while [ $# -gt 0 ]; do
    case "$1" in
        --release) config=release; shift ;;
        --width) width="${2:?--width needs a number}"; shift 2 ;;
        --keep) keep="${2:?--keep needs a folder}"; shift 2 ;;
        -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "hero-gif.sh: unknown argument $1" >&2; exit 2 ;;
    esac
done

ffmpeg="$(command -v ffmpeg || true)"
[ -n "$ffmpeg" ] || ffmpeg=/opt/homebrew/bin/ffmpeg
[ -x "$ffmpeg" ] || { echo "hero-gif.sh: ffmpeg not found" >&2; exit 1; }

"$root/scripts/swift.sh" build -c "$config" --product LowApp
bin="$("$root/scripts/swift.sh" build -c "$config" --show-bin-path)/LowApp"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The frames' fps, as HeroFrames.fps.
fps=20

for look in dark light; do
    frames="$work/$look"
    args=(--hero-frames "$frames")
    [ "$look" = light ] && args+=(--light)
    "$bin" "${args[@]}"
    out="$root/docs/assets/hero-mac-$look.gif"
    # One palette for the whole picture, then only the changed rectangle of each frame,
    # undithered: the window is flat colour and text, which dithering only blurs.
    "$ffmpeg" -loglevel error -y -framerate "$fps" -i "$frames/frame-%05d.png" \
        -vf "scale=$width:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=256:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" \
        -loop 0 "$out"
    echo "wrote $out ($(du -h "$out" | cut -f1 | tr -d ' '))"
    if [ -n "$keep" ]; then
        mkdir -p "$keep"
        rm -rf "${keep:?}/$look"
        cp -R "$frames" "$keep/$look"
    fi
done
