# Building and testing Mail

## On Linux (amd64)

Needs Rust 1.95 or newer and, for the upstream core, `pkg-config`, `libdbus-1-dev` and `libfontconfig-dev`
(Debian names).

```sh
cargo build -p meo-mail
cargo test --workspace
```

In a container, as used for Mail's own checks (4 cores):

```sh
docker run -d --name meo-mail-build --cpus=4 -e CARGO_BUILD_JOBS=4 \
    -v meo-mail-cargo:/root/.cargo -v meo-mail-target:/target -e CARGO_TARGET_DIR=/target \
    -v "$PWD":/src -w /src debian:forky-slim sleep infinity
```

## For MeoOS

MeoOS runs Mail as a static musl Linux program at a fixed address (ET_EXEC):
`scripts/build-meoos.sh [x86_64|aarch64]` builds `target/<arch>-unknown-linux-musl/release/meo-mail`. It needs
rustup's `<arch>-unknown-linux-musl` target and a C compiler for it (`musl-gcc` from `musl-tools` for x86_64; set
`CC` and `AR` for aarch64). `scripts/package-meoos.sh` puts the program, its icon and `NOTICES` into the inputs of
a MeoOS package; signing the package is MeoOS's step.

## On macOS

Set the SDK first, or the C parts of the core (SQLite) do not find their headers:
`export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk` (or `$(xcrun --sdk macosx --show-sdk-path)`
where Xcode is installed).

## Updating the upstream core

```sh
scripts/update-upstream.sh <tag>     # e.g. v0.1.0-beta.2
cargo test --workspace
```

The script replaces `upstream/` with the core and the crates it patches from that tag, records the tag and commit
in `upstream/VERSION`, and applies Mail's own changes from `patches/*.patch` (see `patches/README.md`). It prints upstream's
`[workspace.dependencies]`; keep the copy in `Cargo.toml` equal to it.

## Updating the MeoOS parts

```sh
scripts/update-meoos.sh <MeoOS repository> <commit for vcard> <commit for the theme tokens>
```

copies `rust/vcard`, `rust/textfold` and the generated `rust/meokit/src/theme_tokens.rs` into `meoos/`, unmodified,
and records both commits in `meoos/VERSION`. Never edit those copies.
