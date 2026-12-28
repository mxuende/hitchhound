#!/bin/bash
# Builds the Windows program the way a release is built, so that anybody can check that a published file was made from this source.
# In Git Bash on Windows, with rustup and the Microsoft build tools:   crates/win/release.sh FOLDER
# The same source, the same Rust (below) and the same Microsoft linker (printed) give the same file, byte for byte.
set -euo pipefail
rust=1.100.1
out=$(mkdir -p "$1" && cd "$1" && pwd)
cd "$(dirname "$0")/../.."
case "$(uname -m)-${PROCESSOR_ARCHITECTURE:-}-${PROCESSOR_IDENTIFIER:-}" in *ARM*|*arm*|*aarch64*) here=arm64;; *) here=x64;; esac
for kind in ${2:-$here}; do
  case $kind in x64) target=x86_64-pc-windows-msvc;; arm64) target=aarch64-pc-windows-msvc;; *) echo "x64 or arm64, not $kind"; exit 2;; esac
  rustup toolchain install $rust --profile minimal --target $target >/dev/null
  # Folders of this computer must not get into the file: they are in the texts of crash messages.
  home=$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}"); tree=$(cygpath -w "$PWD")
  export CARGO_ENCODED_RUSTFLAGS="-Ctarget-feature=+crt-static"$'\x1f'"--remap-path-prefix=$home=cargo"$'\x1f'"--remap-path-prefix=$tree=hitchhound"$'\x1f'"-Clink-arg=/Brepro"
  cargo +$rust build --release --locked --target $target -p lagcam-win --bin lagcam
  cp "${CARGO_TARGET_DIR:-target}/$target/release/lagcam.exe" "$out/hitchhound-$kind.exe"
  if grep -qaF -e "$(whoami)" -e 'C:\Users' -e "$tree" "$out/hitchhound-$kind.exe"; then echo "a folder of this computer is in the file"; exit 1; fi
done
cargo +$rust -V
ls -d "/c/Program Files"*/"Microsoft Visual Studio"/*/*/VC/Tools/MSVC/* 2>/dev/null || true
cd "$out" && sha256sum hitchhound-*.exe | tee SHA256SUMS.txt
