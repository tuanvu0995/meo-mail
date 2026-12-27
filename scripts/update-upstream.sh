#!/bin/sh
# Replace upstream/ with the files of one Flectar Mail release tag, then apply patches/.
# Usage: scripts/update-upstream.sh <tag>      (see docs/upstream.md)
set -eu
tag=${1:?usage: update-upstream.sh <tag>}
root=$(cd "$(dirname "$0")/.." && pwd)
url=${UPSTREAM_URL:-https://github.com/flectar/mail.git}
# Everything taken from upstream. Nothing else in this repository comes from there.
paths='crates/flectar-mail-core crates/jmap-client crates/web_atoms patches/jmap-client
patches/web_atoms LICENSE LICENSES LICENSING.md THIRD_PARTY_NOTICES.md TRADEMARKS.md'

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git clone -q --depth 1 --branch "$tag" "$url" "$tmp/src"
rm -rf "$root/upstream"
mkdir -p "$root/upstream"
# shellcheck disable=SC2086
git -C "$tmp/src" archive HEAD $paths | tar -x -C "$root/upstream"
printf '%s %s\n' "$tag" "$(git -C "$tmp/src" rev-parse HEAD)" > "$root/upstream/VERSION"
for p in "$root"/patches/*.patch; do
    [ -e "$p" ] || continue
    git -C "$root" apply --directory=upstream "$p"
    echo "applied $(basename "$p")"
done
# Start from the dependency versions upstream tested; Cargo drops what we do not use.
cp "$tmp/src/Cargo.lock" "$root/Cargo.lock"
echo "upstream is now $tag"
echo "Compare [workspace.dependencies] and [patch.crates-io] with ours:"
sed -n '/^\[workspace.dependencies\]/,/^$/p' "$tmp/src/Cargo.toml"
echo "Then run: cargo test --workspace"
