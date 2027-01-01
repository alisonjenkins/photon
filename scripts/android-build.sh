#!/usr/bin/env bash
# Run cargo for 64-bit ARM Android phones, with the NDK's clang as the C
# compiler and a static libvpx.
#
# Usage: nix develop .#android -c scripts/android-build.sh <subcommand> [cargo args...]
#   e.g. ... scripts/android-build.sh check -p photon-iced --features fake
#
# Env: ANDROID_LIBVPX_DIR  where the static libvpx is built once
#                          (default: ~/.cache/photon-android-libvpx)
set -euo pipefail

target=aarch64-linux-android
# Android 8.0, the oldest version the app installs on.
min_api=26

die() { echo "android-build: $*" >&2; exit 2; }

[ $# -ge 1 ] || die "usage: $0 <build|check|clippy> [cargo args...]"
[ -n "${ANDROID_NDK_HOME:-}" ] || die "ANDROID_NDK_HOME is unset; run this inside nix develop .#android"
[ -n "${LIBVPX_SRC:-}" ] || die "LIBVPX_SRC is unset; run this inside nix develop .#android"

ndk_llvm=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64
ndk_cc=$ndk_llvm/bin/$target$min_api-clang
[ -x "$ndk_cc" ] || die "no compiler at $ndk_cc"

# The name covers the source and the API level, so a change is built beside the old one.
vpx=${ANDROID_LIBVPX_DIR:-$HOME/.cache/photon-android-libvpx}/$(basename "$LIBVPX_SRC")-api$min_api

build_libvpx() {
  local work=$vpx.build
  rm -rf -- "$work"
  mkdir -p "$work" "$vpx"
  echo "android-build: building libvpx, log=$work/build.log" >&2
  (
    cd "$work"
    export CC="$ndk_cc" CXX="$ndk_cc++" LD="$ndk_cc" AS="$ndk_cc"
    export AR="$ndk_llvm/bin/llvm-ar" STRIP="$ndk_llvm/bin/llvm-strip" NM="$ndk_llvm/bin/llvm-nm"
    bash "$LIBVPX_SRC/configure" --target=arm64-android-gcc --prefix="$work/install" \
      --enable-static --disable-shared --enable-pic --disable-examples --disable-tools \
      --disable-docs --disable-unit-tests --enable-vp8 --enable-vp9 \
      --enable-runtime-cpu-detect &&
      make -j"${CARGO_BUILD_JOBS:-8}" &&
      make install
  ) >"$work/build.log" 2>&1 || die "libvpx failed; see $work/build.log"
  cp -r "$work/install/include" "$vpx/"
  cp "$work/install/lib/libvpx.a" "$vpx/libvpx.a"
}
[ -f "$vpx/libvpx.a" ] || build_libvpx

export VPX_LIB_DIR=$vpx VPX_INCLUDE_DIR=$vpx/include VPX_VERSION=local VPX_STATIC=1

export CC_aarch64_linux_android=$ndk_cc
export CXX_aarch64_linux_android=$ndk_cc++
export AR_aarch64_linux_android=$ndk_llvm/bin/llvm-ar
export RANLIB_aarch64_linux_android=$ndk_llvm/bin/llvm-ranlib
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$ndk_cc
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--target=$target$min_api --sysroot=$ndk_llvm/sysroot"
export ANDROID_PLATFORM=android-$min_api
# netwatcher compiles its Java class against this, and would look for the oldest platform's.
ANDROID_JAR=$(find -L "$ANDROID_HOME/platforms" -maxdepth 2 -name android.jar | sort -V | tail -n 1)
[ -n "$ANDROID_JAR" ] || die "no android.jar under $ANDROID_HOME/platforms"
export ANDROID_JAR
# Build scripts run on this machine, and the project's wrapper needs mold, which this shell lacks.
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=cc

subcommand=$1
shift
exec cargo "$subcommand" --locked --target "$target" "$@"
