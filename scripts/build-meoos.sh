#!/bin/sh
# Build Mail for MeoOS: a static musl program linked at MeoOS's user base (ET_EXEC), as Lara's
# tools/browser-senos.sh does. Needs rustup's target <arch>-unknown-linux-musl and a C compiler for it
# (musl-gcc from musl-tools for x86_64; set CC and AR for another arch).
# Usage: scripts/build-meoos.sh [x86_64|aarch64]     -> target/<arch>-unknown-linux-musl/release/meo-mail
set -eu
arch=${1:-x86_64}
target=$arch-unknown-linux-musl
root=$(cd "$(dirname "$0")/.." && pwd)
case $arch in
    x86_64) export CC="${CC:-musl-gcc}" AR="${AR:-ar}" base=0x400000 extra=-static ;;
    # musl's crt1.o reaches _DYNAMIC (unused when static) PC-relative; 0 is too far from 4 GB.
    aarch64) export CC="${CC:-aarch64-linux-musl-gcc}" AR="${AR:-aarch64-linux-musl-ar}" base=0x100000000 \
        extra=--defsym=_DYNAMIC=0x100000000 ;;
    *) echo "unknown arch $arch" >&2; exit 2 ;;
esac
crt=$(rustc --print target-libdir --target "$target")/self-contained
# The font lookup's dlopen asks for libdl, which musl keeps inside libc: an empty libdl.a satisfies the link
# (a static program cannot load libraries; the lookup then finds no system fonts, as wanted).
tdir=${CARGO_TARGET_DIR:-$root/target}
stub=$tdir/meoos-link
mkdir -p "$stub"
[ -f "$stub/libdl.a" ] || "$AR" rc "$stub/libdl.a"
CARGO_ENCODED_RUSTFLAGS=$(printf '%s\037' -C linker=rust-lld -C relocation-model=static -C link-self-contained=no \
    -C link-arg=-static -C link-arg=-no-pie -C "link-arg=--image-base=$base" -C "link-arg=$extra" \
    -C "link-arg=$crt/crt1.o" -C "link-arg=$crt/crti.o" -C "link-arg=$crt/crtn.o" -L "$crt" -L "$stub")
export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS%?}"
cd "$root"
cargo build ${JOBS:+-j$JOBS} --release -p meo-mail --no-default-features --features meoos --target "$target"
file "$tdir/$target/release/meo-mail" 2>/dev/null || ls -l "$tdir/$target/release/meo-mail"
