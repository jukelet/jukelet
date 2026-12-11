#!/usr/bin/env bash
# Builds the node (`jukeletd`) and the command line (`jukelet`) for Linux on 64-bit ARM (a Raspberry Pi 4 or 5) or
# x86_64, in a container of Debian 12 (docs/install.md).
#
#   packaging/linux/build.sh [aarch64|x86_64]      (aarch64 if none is named)
#
# The programs are left in target/packaging/linux-<architecture>/. Built against Debian 12's C library, they run on
# Debian 12 and 13 and on the Raspberry Pi OS of either. The container is of the architecture of this machine, and
# the other architecture is built with Debian's cross compiler, so nothing is emulated. The Rust toolchain is the
# one rust-toolchain.toml names. When webui/dist holds a build of the WebUI (`npm ci && npm run build` in webui/),
# its pages are compiled into the node. Needs Docker, or a program that takes the same `run`, named in DOCKER.
set -euo pipefail

target_arch=${1:-aarch64}
case "$target_arch" in
    aarch64) debian_target=arm64 ;;
    x86_64) debian_target=amd64 ;;
    *)
        echo "usage: $0 [aarch64|x86_64]" >&2
        exit 2
        ;;
esac

repository=$(cd "$(dirname "$0")/../.." && pwd)
channel=$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$repository/rust-toolchain.toml")
if [ -z "$channel" ]; then
    echo "rust-toolchain.toml names no channel" >&2
    exit 1
fi
out="$repository/target/packaging/linux-$target_arch"
mkdir -p "$out"
docker=${DOCKER:-docker}
embed=0
if [ -f "$repository/webui/dist/index.html" ]; then
    embed=1
fi

# The toolchain, the registry and the build are kept in volumes between runs, so that a second build only compiles
# what changed.
"$docker" run --rm \
    --volume "$repository:/src:ro" \
    --volume "$out:/out" \
    --volume jukelet-packaging-rustup:/rustup \
    --volume jukelet-packaging-cargo:/cargo \
    --volume "jukelet-packaging-target-$target_arch:/target" \
    --env RUSTUP_HOME=/rustup \
    --env CARGO_HOME=/cargo \
    --env RUSTUP_TOOLCHAIN="$channel" \
    --env TARGET_ARCH="$target_arch" \
    --env DEBIAN_TARGET="$debian_target" \
    --env JUKELET_EMBED_PAGES="$embed" \
    --env OWNER="$(id -u):$(id -g)" \
    debian:bookworm-slim \
    bash -euo pipefail -c '
        export DEBIAN_FRONTEND=noninteractive
        # The compiler of this machine builds the build scripts; ring and SQLite are compiled from C.
        packages="ca-certificates curl gcc libc6-dev pkg-config"
        if [ "$(dpkg --print-architecture)" = "$DEBIAN_TARGET" ]; then
            packages="$packages libasound2-dev"
        else
            # cpal, under the output of this machine, links against ALSA: its headers and library of the target.
            dpkg --add-architecture "$DEBIAN_TARGET"
            packages="$packages crossbuild-essential-$DEBIAN_TARGET libasound2-dev:$DEBIAN_TARGET"
            gnu=$TARGET_ARCH-linux-gnu
            upper=$(echo "$TARGET_ARCH" | tr a-z A-Z)
            export "CARGO_TARGET_${upper}_UNKNOWN_LINUX_GNU_LINKER=$gnu-gcc"
            export "CC_${TARGET_ARCH}_unknown_linux_gnu=$gnu-gcc"
            export "AR_${TARGET_ARCH}_unknown_linux_gnu=$gnu-ar"
            export PKG_CONFIG_ALLOW_CROSS=1
            export PKG_CONFIG_LIBDIR=/usr/lib/$gnu/pkgconfig:/usr/share/pkgconfig
        fi
        apt-get update -qq
        apt-get install --yes --no-install-recommends -qq $packages >/dev/null
        if [ ! -x /cargo/bin/rustup ]; then
            curl --proto =https --tlsv1.2 --silent --show-error --fail https://sh.rustup.rs \
                | sh -s -- -y --quiet --no-modify-path --profile minimal --default-toolchain none
        fi
        export PATH=/cargo/bin:$PATH
        rustup toolchain install --profile minimal "$RUSTUP_TOOLCHAIN" >/dev/null
        rustup target add "$TARGET_ARCH-unknown-linux-gnu" >/dev/null
        cd /src
        cargo build --locked --release --target "$TARGET_ARCH-unknown-linux-gnu" --target-dir /target \
            --package jukeletd --package jukelet
        for program in jukeletd jukelet; do
            install -m 0755 "/target/$TARGET_ARCH-unknown-linux-gnu/release/$program" /out/
        done
        chown "$OWNER" /out /out/jukeletd /out/jukelet || true
    '
echo "Built in $out:"
ls -l "$out"
