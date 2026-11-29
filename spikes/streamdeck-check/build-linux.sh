#!/usr/bin/env bash
# Builds the check for x86_64 Linux (Debian 13) in a container and leaves the
# binary in target/linux/streamdeck-check.
#
# elgato-streamdeck depends on hidapi with its default backend, hidraw. On the
# test machine /dev/hidraw* is readable by root only and the existing udev rule
# opens the USB device instead, so the build switches hidapi to its libusb
# backend by patching the dependency inside the container.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p target/linux
docker run --rm --platform linux/amd64 \
    -v "$PWD":/src:ro -v "$PWD/target/linux":/out \
    -v streamdeck-check-cargo:/usr/local/cargo/registry \
    rust:1-trixie bash -euo pipefail -c '
        apt-get update -qq && apt-get install -y -qq libusb-1.0-0-dev pkg-config >/dev/null
        cp -r /src /build && cd /build && rm -rf target
        cargo fetch --quiet
        crate=$(ls -d /usr/local/cargo/registry/src/*/elgato-streamdeck-0.14.0)
        cp -r "$crate" /patched
        sed -i "s/^\[dependencies.hidapi\]$/[dependencies.hidapi]\ndefault-features = false\nfeatures = [\"linux-static-libusb\"]/" /patched/Cargo.toml
        cargo build --release --config "patch.crates-io.elgato-streamdeck.path=\"/patched\""
        cp target/release/streamdeck-check /out/
        cp Cargo.lock /out/Cargo.lock
    '
