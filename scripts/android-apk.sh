#!/usr/bin/env bash
# Build Photon's Android app for 64-bit ARM phones and sign it.
#
# Usage: nix develop .#android -c scripts/android-apk.sh [cargo args...]
#   e.g. ... scripts/android-apk.sh --features fake     (made-up chats, no account)
#
# Development builds only, installed beside a released Photon as "Photon dev". There is no
# release build: each system first needs its sandbox for the media decoder (spec 010).
#
# Env, all optional:
#   PHOTON_ANDROID_APK_OUT             the file to write (default: <target dir>/photon-dev.apk)
#   PHOTON_ANDROID_KEYSTORE            the signing key's store; the next two go with it
#   PHOTON_ANDROID_KEYSTORE_PASS_FILE  a file that holds its password
#   PHOTON_ANDROID_KEY_ALIAS           the key's name in it
#   PHOTON_ANDROID_VERSION_CODE        default: minutes since 2026-01-01T00:00:00Z
# Without a key store it signs with Android's shared debug key, ~/.android/debug.keystore.
# PHOTON_ANDROID_DEX=1 adds classes.dex, with com.alisonjenkins.photon.PhotonActivity (a
# NativeActivity that hands onNewIntent to native code). The manifest does not name it yet.
set -euo pipefail

target=aarch64-linux-android
abi=arm64-v8a
package=com.alisonjenkins.photon.dev
label="Photon dev"
min_api=26
# Not 35: from there the system draws the app under its own bars and stops making room for
# the keyboard.
target_api=34

die() { echo "android-apk: $*" >&2; exit 2; }

[ -n "${ANDROID_HOME:-}" ] || die "ANDROID_HOME is unset; run this inside nix develop .#android"
[ -f "${PHOTON_EMOJI_FONT:-}" ] || die "PHOTON_EMOJI_FONT names no file; run this inside nix develop .#android"
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
tools=$ANDROID_HOME/build-tools/35.0.0
platform=$(find -L "$ANDROID_HOME/platforms" -maxdepth 2 -name android.jar | sort -V | tail -n 1)
ndk_bin=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
target_dir=${CARGO_TARGET_DIR:-$root/target}
out=${PHOTON_ANDROID_APK_OUT:-$target_dir/photon-dev.apk}

if [ -n "${PHOTON_ANDROID_KEYSTORE:-}" ]; then
  key_store=$PHOTON_ANDROID_KEYSTORE
  key_alias=${PHOTON_ANDROID_KEY_ALIAS:?names the key in PHOTON_ANDROID_KEYSTORE}
  pass=file:${PHOTON_ANDROID_KEYSTORE_PASS_FILE:?holds the password of PHOTON_ANDROID_KEYSTORE}
else
  key_store=$HOME/.android/debug.keystore
  key_alias=androiddebugkey
  pass=pass:android # Android's own well-known one; the debug key is no secret.
fi
[ -f "$key_store" ] || die "no key store at $key_store"

echo "android-apk: 1/4 building libmain.so" >&2
# Optimised, as what runs on a phone should be, though it is no build to release.
scripts/android-build.sh build --release -p photon-android "$@"
library=$target_dir/$target/release/libmain.so
"$ndk_bin/llvm-nm" -D --defined-only "$library" | grep -qw ANativeActivity_onCreate ||
  die "$library lacks ANativeActivity_onCreate, which the activity calls"
# The system has its own libraries; the C++ one travels in the APK.
# The media decoder is a program of its own (spec 010). It travels as a library, the one kind
# of file the installer unpacks where the app may run it.
# It looks for the C++ library beside itself. LD_LIBRARY_PATH does not reach it on an emulator.
# shellcheck disable=SC2016 # $ORIGIN is for Android's linker
scripts/android-build.sh rustc --release -p photon-decoder --bin photon-decoder -- -C 'link-arg=-Wl,-rpath,$ORIGIN'
decoder=$target_dir/$target/release/photon-decoder
sysroot=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/$target
cxx_library=libc++_shared.so
needed=$("$ndk_bin/llvm-readelf" -d "$library" "$decoder" | sed -n 's/.*(NEEDED).*\[\(.*\)\].*/\1/p')
for name in $needed; do
  [ "$name" = "$cxx_library" ] || [ -e "$sysroot/$min_api/$name" ] ||
    die "libmain.so or the decoder needs $name, which Android does not offer apps"
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/apk/lib/$abi"
"$ndk_bin/llvm-strip" --strip-unneeded -o "$work/apk/lib/$abi/libmain.so" "$library"
"$ndk_bin/llvm-strip" --strip-unneeded -o "$work/apk/lib/$abi/libphoton_decoder.so" "$decoder"
"$ndk_bin/llvm-strip" --strip-unneeded -o "$work/apk/lib/$abi/$cxx_library" "$sysroot/$cxx_library"
mkdir -p "$work/apk/assets"
cp "$PHOTON_EMOJI_FONT" "$work/apk/assets/NotoColorEmoji.ttf"
cp -r crates/photon-android/android/res/. "$work/res/"
cat >"$work/res/values/strings.xml" <<XML
<resources><string name="app_name">$label</string></resources>
XML

# Counted by the clock, so each build installs over the last.
version_code=${PHOTON_ANDROID_VERSION_CODE:-$((($(date -u +%s) - 1767225600) / 60))}
version=$(cargo metadata --no-deps --format-version 1 --offline |
  sed -n 's/.*"name":"photon-android","version":"\([^"]*\)".*/\1/p')
[ -n "$version" ] || die "cargo metadata names no version of photon-android"

echo "android-apk: 2/4 packing version $version ($version_code)" >&2
"$tools/aapt2" compile --dir "$work/res" -o "$work/res.zip"
"$tools/aapt2" link -o "$work/unaligned.apk" -I "$platform" \
  --manifest crates/photon-android/android/AndroidManifest.xml \
  --rename-manifest-package "$package" --debug-mode \
  --min-sdk-version "$min_api" --target-sdk-version "$target_api" \
  --version-code "$version_code" --version-name "$version" "$work/res.zip"
# Stored, not deflated: they are unpacked at install, and quicker so.
(cd "$work/apk" && zip -q -0 -r "$work/unaligned.apk" lib assets)

echo "android-apk: writing classes.dex" >&2
# The project's linker wrapper needs clang and mold, which this shell lacks.
service=$(CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=cc cargo run -q -p photon-classgen -- "$work/classes")
mkdir -p "$work/dex"
"$tools/d8" --release --min-api "$min_api" --lib "$platform" --output "$work/dex" "$service"
(cd "$work/dex" && zip -q "$work/unaligned.apk" classes.dex)

echo "android-apk: 3/4 aligning to 16 KiB pages" >&2
"$tools/zipalign" -P 16 -f 4 "$work/unaligned.apk" "$work/aligned.apk"
"$tools/zipalign" -c -P 16 4 "$work/aligned.apk" || die "the APK is not aligned"

echo "android-apk: 4/4 signing with $key_store" >&2
mkdir -p "$(dirname "$out")"
"$tools/apksigner" sign --ks "$key_store" --ks-pass "$pass" --ks-key-alias "$key_alias" \
  --out "$out" "$work/aligned.apk"
"$tools/apksigner" verify --print-certs "$out" | head -n 2
"$tools/aapt2" dump badging "$out" | grep -E '^(package|minSdk|launchable|native)' || true
ls -l "$out"
