#!/bin/bash
# Inspect both payload and systemd enablement without touching the running manager.
set -euo pipefail
package=$(realpath "$1")
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
dpkg-deb --info "$package"
dpkg-deb --raw-extract "$package" "$root"
for script in postinst prerm postrm; do
    test -x "$root/DEBIAN/$script"
    /bin/sh -n "$root/DEBIAN/$script"
done
test -x "$root/usr/bin/litelink"
if [[ $(dpkg-deb -f "$package" Architecture) == "$(dpkg --print-architecture)" ]]; then
    test "$("$root/usr/bin/litelink" --version)" = "litelink $(dpkg-deb -f "$package" Version)"
fi
for target in sysinit basic network-online multi-user shutdown sockets; do
    printf '[Unit]\nDescription=Test target\nDefaultDependencies=no\n' > "$root/usr/lib/systemd/system/$target.target"
done
cp /usr/bin/test "$root/usr/bin/test"
unit=litelink@1000.service
systemd-analyze verify --root="$root" "$unit" litelink-mesh@1000.socket litelink-mesh@1000.service
ctl=(systemctl --root="$root")
test "$("${ctl[@]}" is-enabled "$unit")" = disabled
"${ctl[@]}" enable "$unit"
test "$("${ctl[@]}" is-enabled "$unit")" = enabled
test "$("${ctl[@]}" is-enabled litelink@1001.service)" = disabled
"${ctl[@]}" disable "$unit"
test "$("${ctl[@]}" is-enabled "$unit")" = disabled
adapter=litelink-mesh@1000.socket
"${ctl[@]}" enable "$adapter"
test "$("${ctl[@]}" is-enabled "$adapter")" = enabled
test "$("${ctl[@]}" is-enabled litelink-mesh@1001.socket)" = disabled
"${ctl[@]}" disable "$adapter"
test "$("${ctl[@]}" is-enabled "$adapter")" = disabled
echo "PASS: package, user isolation and systemd enable/disable"
