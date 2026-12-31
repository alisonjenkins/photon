#!/usr/bin/env bash
# Linker driver for cargo. Naming mold here instead of in rustflags keeps it
# when RUSTFLAGS/CARGO_ENCODED_RUSTFLAGS replace the config rustflags
# (cargo-mutants with cap_lints does this).
# It comes after "$@" because rustc passes -fuse-ld=lld itself on x86_64 Linux,
# and clang uses the last one it is given.
exec clang "$@" -fuse-ld=mold
