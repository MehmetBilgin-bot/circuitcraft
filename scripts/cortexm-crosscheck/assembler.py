#!/usr/bin/env python3
"""Assembles crates/mcu-vsm/src/cortex_m/testdata/syntax.s with LLVM (through
rustc) and writes the bytes to syntax.hex, which the mcu-vsm tests compare with
our own assembler.

  rustup target add thumbv7m-none-eabi && rustup component add llvm-tools
"""
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parents[2]
data = root / "crates/mcu-vsm/src/cortex_m/testdata"
sysroot = subprocess.run(
    ["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True
).stdout.strip()
tools = next(pathlib.Path(sysroot).glob("lib/rustlib/*/bin/llvm-objcopy")).parent

with tempfile.TemporaryDirectory() as tmp:
    tmp = pathlib.Path(tmp)
    (tmp / "a.rs").write_text(
        '#![no_std]\n#![crate_type="lib"]\n'
        f'core::arch::global_asm!(include_str!("{data / "syntax.s"}"), options(raw));\n'
    )

    def run(*args):
        if subprocess.run([str(a) for a in args]).returncode:
            sys.exit(1)

    run("rustc", "--target", "thumbv7m-none-eabi", "--emit", "obj", "-o", tmp / "a.o", tmp / "a.rs")
    run(tools / "rust-lld", "-flavor", "gnu", "-Ttext=0x08000000", "-e", "0", "-o", tmp / "a.elf", tmp / "a.o")
    run(tools / "llvm-objcopy", "-O", "ihex", "--only-section=.text", tmp / "a.elf", data / "syntax.hex")
data.joinpath("syntax.hex").chmod(0o644)
