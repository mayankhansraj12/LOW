#!/bin/bash
# Try LOW.app's in-app update by hand, against a fake release on 127.0.0.1. A copy of the
# app runs from a temporary folder; you click Check for updates and Update, and watch it
# download, swap itself and open again.
#
#   scripts/e2e-update-mac.sh                    the release is made from dist/: the
#                                                LOW-vX.Y.Z-macos-universal.dmg there, or
#                                                else a disk image of the app being tried
#   scripts/e2e-update-mac.sh --release DIR      serve DIR instead: SHA256SUMS and one
#                                                LOW-vX.Y.Z-macos-universal.dmg
#   scripts/e2e-update-mac.sh --app PATH         the app to copy and run (dist/LOW.app)
#   scripts/e2e-update-mac.sh --as VERSION       the version the copy takes itself for
#                                                (LOW_UPDATE_AS, default 0.0.1)
#
# Nothing here touches /Applications, ~/.config/low or your keychain: the copy runs with
# an empty temporary LOW_HOME and LOW_KEYCHAIN=off, and LOW_API_BASE and LOW_RELEASES_BASE
# point it at tests/install/server.py (the script says so if the reopened LOW did not get
# them). Needs python3. Quit LOW (or press Ctrl+C here) to stop; the copy, the server and
# the temporary folder go with it.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
release="$root/dist"
app="$root/dist/LOW.app"
as="0.0.1"
while [ $# -gt 0 ]; do
    case "$1" in
        --release) release="${2:?--release needs a folder}"; shift 2 ;;
        --app) app="${2:?--app needs a path}"; shift 2 ;;
        --as) as="${2:?--as needs a version}"; shift 2 ;;
        -h | --help) sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "e2e-update: unknown argument $1 (see --help)" >&2; exit 2 ;;
    esac
done

[ "$(uname -s)" = Darwin ] || { echo "e2e-update: this needs macOS" >&2; exit 1; }
command -v python3 > /dev/null || { echo "e2e-update: this needs python3" >&2; exit 1; }
[ -d "$app/Contents" ] || {
    echo "e2e-update: no app at $app (run cargo xtask bundle-mac first, or pass --app)" >&2
    exit 1
}
release="$(cd "$release" && pwd)"

tmp="${TMPDIR:-/tmp}"
work="$(mktemp -d "${tmp%/}/low-e2e-update.XXXXXX")"
server=""
copy="$work/Applications/LOW.app"
cleanup() {
    pkill -f "$copy/Contents/" 2> /dev/null || true
    if [ -n "$server" ]; then kill "$server" 2> /dev/null || true; fi
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# The release: a disk image named as the release names it, and SHA256SUMS.
dmg="$(ls -t "$release"/LOW-v*-macos-universal.dmg 2> /dev/null | head -n 1 || true)"
if [ -z "$dmg" ]; then
    version="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")"
    dmg="$work/LOW-v$version-macos-universal.dmg"
    echo "e2e-update: no LOW-v*-macos-universal.dmg in $release; making one of $app"
    mkdir -p "$work/dmg"
    ditto "$app" "$work/dmg/LOW.app"
    ln -s /Applications "$work/dmg/Applications"
    hdiutil create -quiet -volname LOW -srcfolder "$work/dmg" -format UDZO -ov "$dmg"
fi
name="$(basename "$dmg")"
tag="${name#LOW-}"
tag="${tag%-macos-universal.dmg}"

srv="$work/root"
dir="$srv/releases/download/$tag"
mkdir -p "$dir" "$srv/api/releases" "$srv/releases/tag"
ln -s "$dmg" "$dir/$name"
if [ -f "$release/SHA256SUMS" ] && grep -q " \*\{0,1\}$name\$" "$release/SHA256SUMS"; then
    cp "$release/SHA256SUMS" "$dir/SHA256SUMS"
else
    (cd "$(dirname "$dmg")" && shasum -a 256 "$name") > "$dir/SHA256SUMS"
fi
printf '<!doctype html><title>LOW %s</title><p>LOW %s, a test release served by %s.\n' \
    "$tag" "$tag" "scripts/e2e-update-mac.sh" > "$srv/releases/tag/$tag"

python3 -I "$root/tests/install/server.py" "$srv" "$work/port" &
server=$!
for _ in $(seq 50); do [ -s "$work/port" ] && break; sleep 0.1; done
[ -s "$work/port" ] || { echo "e2e-update: the server did not start" >&2; exit 1; }
base="http://127.0.0.1:$(cat "$work/port")"
# As GitHub answers: the tag and the release page.
cat > "$srv/api/releases/latest" << EOF
{
  "html_url": "$base/releases/tag/$tag",
  "tag_name": "$tag",
  "name": "LOW $tag",
  "assets": [{"name": "SHA256SUMS"}, {"name": "$name"}]
}
EOF

mkdir -p "$work/Applications" "$work/low-home"
ditto "$app" "$copy"
before="$(stat -f %i "$copy")"
old="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$copy/Contents/Info.plist")"

cat << EOF
e2e-update: the release $tag is at $base ($name)
e2e-update: running a copy of LOW $old as if it were $as: $copy

  1. Settings › About › Check for updates: "LOW ${tag#v} is available."
  2. Update: "Downloading…", "Checking the download…", "Getting LOW ${tag#v} ready…"
  3. LOW restarts by itself when nothing is working, or click Restart now.
     The copy is replaced and opens again with "Updated to LOW ${tag#v}."

EOF

env LOW_HOME="$work/low-home" LOW_KEYCHAIN=off \
    LOW_API_BASE="$base/api/releases" LOW_RELEASES_BASE="$base/releases" \
    LOW_UPDATE_AS="$as" "$copy/Contents/MacOS/LOW" || true

# The app has quit; the update is put in place as it exits, then LOW opens again.
for _ in $(seq 30); do
    [ "$(stat -f %i "$copy" 2> /dev/null || echo "$before")" != "$before" ] && break
    sleep 1
done
after="$(stat -f %i "$copy" 2> /dev/null || echo "")"
new="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$copy/Contents/Info.plist" 2> /dev/null || echo "?")"
if [ -n "$after" ] && [ "$after" != "$before" ]; then
    echo "e2e-update: LOW.app was replaced: $old -> $new"
    codesign --verify --deep --strict "$copy" && echo "e2e-update: its signature verifies"
else
    echo "e2e-update: LOW.app was not replaced (still $old)"
fi
for _ in $(seq 15); do
    pgrep -f "$copy/Contents/MacOS/LOW" > /dev/null && break
    sleep 1
done
pid="$(pgrep -f "$copy/Contents/MacOS/LOW" | head -n 1 || true)"
if [ -n "$pid" ]; then
    echo "e2e-update: the new LOW is open. Look for \"Updated to LOW ${tag#v}.\", then quit it."
    # It should run with this script's LOW_HOME; without it, it reads your own settings.
    if ! ps -wwE -p "$pid" -o command= 2> /dev/null | grep -qF "LOW_HOME=$work/low-home"; then
        echo "e2e-update: note: the new LOW did not get LOW_HOME, so it uses your own settings folder"
    fi
    while pgrep -f "$copy/Contents/MacOS/LOW" > /dev/null; do sleep 1; done
else
    echo "e2e-update: no LOW opened again"
fi
