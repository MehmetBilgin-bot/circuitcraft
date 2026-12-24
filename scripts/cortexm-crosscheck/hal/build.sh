#!/bin/sh
# Builds the firmware and runs it in our STM32F103C8.
#   rustup target add thumbv7m-none-eabi && rustup component add llvm-tools
set -e
cd "$(dirname "$0")"
target=${CARGO_TARGET_DIR:-$PWD/../target}/hal
CARGO_TARGET_DIR=$target cargo build --release
"$(rustc --print sysroot)"/lib/rustlib/*/bin/llvm-objcopy -O ihex \
    "$target/thumbv7m-none-eabi/release/hal-firmware" "$target/hal.hex"
cd ..
cargo run --release --bin hal -- "$target/hal.hex"
