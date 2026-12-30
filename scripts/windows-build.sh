#!/usr/bin/env bash
# Build Photon for Windows on Linux, for the test machine in scripts/windows-vm.
# CI builds on a real Windows machine; this is the quick local loop.
#
# Usage: nix develop .#windows -c scripts/windows-build.sh <subcommand> [cargo args...]
#   e.g. ... scripts/windows-build.sh build -p photon-decoder --bin photon-decoder
#        ... scripts/windows-build.sh clippy -p photon-native
#        ... scripts/windows-build.sh test --no-run -p photon-iced --features bin
#
# Env: XWIN_CACHE_DIR     where Microsoft's headers and libraries are kept (about 1.1 GB)
#      XWIN_ACCEPT_LICENSE=1  required: it accepts the licence of those files
#      WINDOWS_LIBVPX_DIR where the static libvpx is built once
#                         (default: $XWIN_CACHE_DIR/libvpx)
set -euo pipefail

target=x86_64-pc-windows-msvc

die() { echo "windows-build: $*" >&2; exit 2; }

[ $# -ge 1 ] || die "usage: $0 <build|check|clippy|test> [cargo args...]"
[ "${XWIN_ACCEPT_LICENSE:-}" = 1 ] || die "set XWIN_ACCEPT_LICENSE=1 to accept Microsoft's licence"
[ -n "${LIBVPX_SRC:-}" ] || die "LIBVPX_SRC is unset; run this inside nix develop .#windows"
command -v cargo-xwin >/dev/null || die "cargo-xwin not found; run this inside nix develop .#windows"

export XWIN_CACHE_DIR=${XWIN_CACHE_DIR:-$HOME/.cache/photon-windows-xwin}
xwin=$XWIN_CACHE_DIR/xwin
[ -f "$xwin/DONE" ] || cargo xwin cache xwin >&2

# The name covers the source, so a new libvpx is built beside the old one.
vpx=${WINDOWS_LIBVPX_DIR:-$XWIN_CACHE_DIR/libvpx}/$(basename "$LIBVPX_SRC")

build_libvpx() {
  local work=$vpx.build
  rm -rf -- "$work"
  mkdir -p "$work"
  echo "windows-build: building libvpx, log=$work/build.log" >&2
  (
    cd "$work"
    sdk=$(find "$xwin/sdk/include" -maxdepth 1 -name '10.*' | head -n 1)
    # clang's own intrinsics headers come first: Microsoft's only declare them.
    includes=(-isystem "$(clang -print-resource-dir)/include" -isystem "$xwin/crt/include")
    for part in ucrt um shared; do includes+=(-isystem "${sdk:-$xwin/sdk/include}/$part"); done
    export CC="clang --target=$target -fms-runtime-lib=static ${includes[*]}"
    export CXX="$CC" LD="$CC" AR=llvm-ar STRIP=llvm-strip NM=llvm-nm AS=nasm
    export LDFLAGS="-fuse-ld=lld -L$xwin/crt/lib/x86_64 -L$xwin/sdk/lib/um/x86_64 -L$xwin/sdk/lib/ucrt/x86_64"
    bash "$LIBVPX_SRC/configure" --target=x86_64-win64-gcc --prefix="$work/install" \
      --enable-static --disable-shared --disable-examples --disable-tools --disable-docs \
      --disable-unit-tests --enable-vp8 --enable-vp9 --enable-runtime-cpu-detect &&
      make -j"${CARGO_BUILD_JOBS:-8}" &&
      make install &&
      # The makefile adds this file for Visual Studio only, but this clang's code calls it too.
      nasm -f win64 -I "$work/" -I "$LIBVPX_SRC/" -o float_control_word.o \
        "$LIBVPX_SRC/vpx_ports/float_control_word.asm" &&
      llvm-ar rcs "$work/install/lib/libvpx.a" float_control_word.o
  ) >"$work/build.log" 2>&1 || die "libvpx failed; see $work/build.log"
  mkdir -p "$vpx"
  cp -r "$work/install/include" "$vpx/"
  # rustc looks for the static library "vpx" under this name on this target.
  cp "$work/install/lib/libvpx.a" "$vpx/vpx.lib"
}
[ -f "$vpx/vpx.lib" ] || build_libvpx

export VPX_LIB_DIR=$vpx VPX_INCLUDE_DIR=$vpx/include VPX_VERSION=local VPX_STATIC=1
# Build scripts run on this machine. The clang in this shell cannot link for it; cc can.
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=cc

subcommand=$1
shift
exec cargo xwin "$subcommand" --locked --target "$target" "$@"
