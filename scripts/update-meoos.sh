#!/bin/sh
# Copies the MeoOS code that Mail uses into meoos/, unmodified, and records where it came from:
#   meoos/vcard, meoos/textfold   the contacts library (rust/vcard, rust/textfold), same relative layout
#   meoos/theme_tokens.rs         the generated design tokens (rust/meokit/src/theme_tokens.rs)
# Reads the MeoOS repository with `git archive` only; it changes nothing there.
# Usage: scripts/update-meoos.sh <MeoOS repository> <commit for vcard> <commit for the theme tokens>
set -eu
[ $# -eq 3 ] || { sed -n 2,7p "$0"; exit 2; }
repo=$1 vref=$2 tref=$3
root=$(cd "$(dirname "$0")/.." && pwd)
vfull=$(git -C "$repo" rev-parse --verify "$vref^{commit}")
tfull=$(git -C "$repo" rev-parse --verify "$tref^{commit}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git -C "$repo" archive "$vfull" rust/vcard rust/textfold | tar -x -C "$work"
git -C "$repo" show "$tfull:rust/meokit/src/theme_tokens.rs" > "$work/theme_tokens.rs"
cp "$root/meoos/README.md" "$work/README.md"
rm -rf "$root/meoos"
mkdir -p "$root/meoos"
mv "$work/README.md" "$root/meoos/"
mv "$work/rust/vcard" "$work/rust/textfold" "$work/theme_tokens.rs" "$root/meoos/"
# The copies build inside Mail's workspace, not as workspaces of their own.
rm -f "$root/meoos/vcard/Cargo.lock" "$root/meoos/textfold/Cargo.lock"
cat > "$root/meoos/VERSION" <<V
vcard textfold $vfull
theme_tokens.rs $tfull
V
echo "meoos/ now holds vcard and textfold of $vfull and the theme tokens of $tfull"
