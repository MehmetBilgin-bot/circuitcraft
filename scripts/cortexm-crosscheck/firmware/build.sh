#!/bin/sh
# Builds the firmware and writes the HEX file the mcu-vsm tests run.
#   rustup target add thumbv7m-none-eabi && rustup component add llvm-tools
set -e
cd "$(dirname "$0")"
out=$(mktemp -d)
rustc --edition 2024 -C strip=symbols --target thumbv7m-none-eabi -C opt-level=s -C panic=abort \
    -C link-arg=-Tlink.ld -o "$out/firmware.elf" main.rs
"$(rustc --print sysroot)"/lib/rustlib/*/bin/llvm-objcopy -O ihex "$out/firmware.elf" \
    ../../../crates/mcu-vsm/src/stm32f1/testdata/work.hex
rm -r "$out"
