#!/bin/sh
# Make Mail's MeoOS package (docs/packages.md of MeoOS): app.elf from scripts/build-meoos.sh, the icon, and the
# NOTICES file with every licence (scripts/notices.py). The id meo-mail is one of the OS vendor's, so it must be
# signed with the vendor key (a development build of MeoOS has a test one in <build dir>/keys/).
# Needs python3 and MeoOS's tools/c3pkg.py (one that takes PNG icons: MeoOS with ABI 11 or later).
#   scripts/package-meoos.sh <c3pkg.py> <key> [x86_64|aarch64] [out dir]
set -eu
c3pkg=${1:?usage: scripts/package-meoos.sh <c3pkg.py> <key> [x86_64|aarch64] [out dir]} key=${2:?key}
arch=${3:-x86_64} out=${4:-target/meoos}
root=$(cd "$(dirname "$0")/.." && pwd)
elf=$root/target/$arch-unknown-linux-musl/release/meo-mail
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/app/Cargo.toml" | head -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/files" "$out"
python3 "$root/scripts/notices.py" "$arch-unknown-linux-musl" meoos > "$work/files/NOTICES"
cp "$root/app/meoos/icon.png" "$work/icon.png"
cat > "$work/mail.conf" <<CONF
id = meo-mail
name = Mail
version = $version
icon = icon.png
CONF
python3 "$c3pkg" build --key "$key" --conf "$work/mail.conf" --elf "$elf" --files "$work/files" --arch "$arch" \
    -o "$out/meo-mail.c3pkg"
python3 "$c3pkg" info "$out/meo-mail.c3pkg"
