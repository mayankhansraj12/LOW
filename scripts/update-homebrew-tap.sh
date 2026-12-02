#!/bin/sh
# Fill in packaging/homebrew/*.rb.template for a release and write them into a checkout of
# the Homebrew tap (mayankhansraj12/homebrew-low):
#
#   scripts/update-homebrew-tap.sh VERSION SHA256SUMS TAPDIR
#
#   VERSION     the release, `0.2.0` or `v0.2.0`
#   SHA256SUMS  the release's SHA256SUMS file
#   TAPDIR      the tap's checkout: Formula/low.rb and Casks/low-app.rb are written there
#
# The formula needs the four `low-lite` archives it names; the cask is written only when
# SHA256SUMS lists the macOS disk image. Nothing is committed: the release workflow does
# that (or you do).
set -eu

if [ $# -ne 3 ]; then
    echo "usage: $0 VERSION SHA256SUMS TAPDIR" >&2
    exit 2
fi

version=${1#v}
sums=$2
tap=$3
here=$(cd "$(dirname "$0")/.." && pwd)
templates="$here/packaging/homebrew"

case "$version" in
    [0-9]*.[0-9]*) ;;
    *) echo "update-homebrew-tap: '$1' is not a version" >&2; exit 2 ;;
esac
[ -f "$sums" ] || { echo "update-homebrew-tap: no file $sums" >&2; exit 2; }
[ -d "$tap" ] || { echo "update-homebrew-tap: no folder $tap" >&2; exit 2; }

# The SHA-256 SHA256SUMS lists for file $1, or nothing.
sum_of() {
    awk -v f="$1" '($2 == f || $2 == "*" f) && length($1) == 64 { print tolower($1); exit }' "$sums"
}

# fill TEMPLATE OUT KEY=VALUE...: replace @KEY@ with VALUE in TEMPLATE, write OUT.
fill() {
    template=$1
    out=$2
    shift 2
    tmp="$out.tmp.$$"
    cp "$template" "$tmp"
    for pair in "$@"; do
        key=${pair%%=*}
        value=${pair#*=}
        sed "s|@$key@|$value|g" "$tmp" >"$tmp.next"
        mv "$tmp.next" "$tmp"
    done
    if grep -q '@[A-Za-z0-9_-]*@' "$tmp"; then
        echo "update-homebrew-tap: $(basename "$template") has a placeholder left:" >&2
        grep -n '@[A-Za-z0-9_-]*@' "$tmp" >&2
        rm -f "$tmp"
        exit 1
    fi
    mv "$tmp" "$out"
}

pairs="VERSION=$version"
for target in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-musl; do
    name="low-lite-v$version-$target.tar.gz"
    sum=$(sum_of "$name")
    if [ -z "$sum" ]; then
        echo "update-homebrew-tap: SHA256SUMS lists no $name" >&2
        exit 1
    fi
    pairs="$pairs SHA256_$target=$sum"
done
mkdir -p "$tap/Formula"
# shellcheck disable=SC2086 # $pairs is a list of words without spaces.
fill "$templates/low.rb.template" "$tap/Formula/low.rb" $pairs
echo "wrote $tap/Formula/low.rb ($version)"

dmg="LOW-v$version-macos-universal.dmg"
sum=$(sum_of "$dmg")
if [ -n "$sum" ]; then
    mkdir -p "$tap/Casks"
    fill "$templates/low-app.rb.template" "$tap/Casks/low-app.rb" "VERSION=$version" "SHA256_DMG=$sum"
    echo "wrote $tap/Casks/low-app.rb ($version)"
else
    echo "SHA256SUMS lists no $dmg: the cask is left as it is"
fi
