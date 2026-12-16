#!/bin/sh
set -eu
cd "$(dirname "$0")"
dest="$HOME/Applications/LiteLink.app"
mkdir -p "$dest/Contents/MacOS"
install -m 755 ./litelink "$dest/Contents/MacOS/litelink"
install -m 644 ./Info.plist "$dest/Contents/Info.plist"
/usr/bin/open -n "$dest" --args install
