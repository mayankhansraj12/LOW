#!/bin/sh
# Run SwiftPM in apps/macos with the full Xcode toolchain, e.g.
#
#   scripts/swift.sh build
#   scripts/swift.sh test
#   scripts/swift.sh run LowApp --demo
#   scripts/swift.sh format lint --strict -r Sources Tests
#
# The Command Line Tools cannot build or run the Swift tests, so DEVELOPER_DIR points at
# Xcode unless it is already set. xcode-select is never changed.
set -eu

if [ -z "${DEVELOPER_DIR:-}" ]; then
    DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
    export DEVELOPER_DIR
fi

cd "$(dirname "$0")/../apps/macos"
exec swift "$@"
