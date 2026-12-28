#!/bin/bash
# Builds the Windows program the way a release is built, so that anybody can check that a published file was made from this source.
# In Git Bash on Windows:   crates/win/release.sh FOLDER [x64|arm64]
# Needed: rustup, and Visual Studio 2022 or later (or its build tools) with the parts named here. The same source and the same
# versions give the same file, byte for byte; another linker or another Windows SDK gives a different one.
set -euo pipefail
rust=1.100.1 tools=14.44 sdk=10.0.26100.0
out=$(mkdir -p "$1" && cd "$1" && pwd)
kind=${2:-x64}
case $kind in x64) target=x86_64-pc-windows-msvc;; arm64) target=aarch64-pc-windows-msvc;; *) echo "x64 or arm64, not $kind"; exit 2;; esac
cd "$(dirname "$0")/../.."

# The surroundings that Microsoft's own command window for these versions would have.
vs=$("/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe" -latest -products '*' -property installationPath | tr -d '\r')
ask=$(mktemp --suffix=.cmd); trap 'rm -f "$ask"' EXIT
printf '@call "%s\\VC\\Auxiliary\\Build\\vcvarsall.bat" %s %s -vcvars_ver=%s 1>&2 || exit /b 1\r\n@set\r\n' "$vs" $kind $sdk $tools >"$ask"
while IFS='=' read -r name value; do
  case ${name^^} in
    PATH) PATH=$(cygpath -up "$value");;
    LIB|VCINSTALLDIR|VSCMD_ARG_TGT_ARCH|VCTOOLSVERSION|WINDOWSSDKVERSION) export "$name=$value";;
  esac
done < <(cmd //c "$(cygpath -w "$ask")" | tr -d '\r')
[ -n "${VCToolsVersion:-}" ] || { echo "Microsoft's tools $tools with the Windows SDK $sdk are not installed"; exit 1; }

rustup toolchain install $rust --profile minimal --target $target >/dev/null
# Folders of this computer must not get into the file: they are in the texts of crash messages.
home=$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}"); tree=$(cygpath -w "$PWD")
export CARGO_ENCODED_RUSTFLAGS="-Ctarget-feature=+crt-static"$'\x1f'"--remap-path-prefix=$home=cargo"$'\x1f'"--remap-path-prefix=$tree=hitchhound"$'\x1f'"-Clink-arg=/Brepro"
cargo +$rust build --release --locked --target $target -p lagcam-win --bin lagcam
cp "${CARGO_TARGET_DIR:-target}/$target/release/lagcam.exe" "$out/hitchhound-$kind.exe"
if grep -qaF -e 'C:\Users' -e "$home" -e "$tree" "$out/hitchhound-$kind.exe"; then echo "a folder of this computer is in the file"; exit 1; fi
needs=$(dumpbin.exe //nologo //dependents "$(cygpath -w "$out/hitchhound-$kind.exe")" | tr -d '\r' | grep -ioE '[a-z0-9_-]+\.(dll|drv)' | tr 'A-Z' 'a-z' | grep -v '^hitchhound' | sort -u | tr '\n' ' ')
echo "libraries it needs: $needs"
case "$needs" in *vcruntime*|*msvcp*|*ucrtbase*|*api-ms-win-crt*|'') echo "needs a runtime that a fresh Windows may not have"; exit 1;; esac
echo "$(cargo +$rust -V), linker $(link.exe //? 2>&1 | grep -om1 'Version [0-9.]*'), tools $VCToolsVersion, Windows SDK ${WindowsSDKVersion:-?}"
cd "$out" && sha256sum hitchhound-*.exe | tee SHA256SUMS.txt
