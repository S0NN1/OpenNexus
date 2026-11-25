#!/bin/sh
# Adds packaging/linux/postinst to built .deb files, since cargo-packager 0.11.8 cannot add maintainer
# scripts.
# Usage: packaging/linux/add-deb-postinst.sh target/packages/*.deb
set -eu
here=$(cd "$(dirname "$0")" && pwd)
for deb in "$@"; do
    tmp=$(mktemp -d)
    dpkg-deb -R "$deb" "$tmp"
    install -m 0755 "$here/postinst" "$tmp/DEBIAN/postinst"
    # xz (not zstd) so older dpkg versions can read it; root ownership without fakeroot.
    dpkg-deb --root-owner-group -Zxz --build "$tmp" "$deb" >/dev/null
    rm -rf "$tmp"
    echo "added postinst to $deb"
done
