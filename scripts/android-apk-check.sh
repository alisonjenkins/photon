#!/usr/bin/env bash
# Check a built Photon phone APK: package, label and SDK levels, the permissions
# the manifest asks for, an arm64 libmain.so exporting ANativeActivity_onCreate,
# 16 KiB page alignment, and a signature that verifies.
#
#   scripts/android-apk-check.sh path/to/photon-dev.apk
#
# The expected package, label and SDK levels are the ones scripts/android-apk.sh
# sets. Each check prints `ok` or `FAIL` with the value it found; the exit status
# is the number of failures (0 = good). Usage errors exit 64.
#
# Run it inside `nix develop .#android`; it re-enters that shell when ANDROID_HOME
# or ANDROID_NDK_HOME is unset.

set -uo pipefail

apk=${1:-}
if [ -z "$apk" ] || [ ! -f "$apk" ]; then
  echo "android-apk-check: usage: android-apk-check.sh <apk>" >&2
  exit 64
fi
apk=$(cd "$(dirname "$apk")" && pwd)/$(basename "$apk")
root=$(cd "$(dirname "$0")/.." && pwd)

if [ -z "${ANDROID_HOME:-}" ] || [ -z "${ANDROID_NDK_HOME:-}" ]; then
  if [ -n "${PHOTON_APK_CHECK_IN_SHELL:-}" ]; then
    echo "android-apk-check: ANDROID_HOME or ANDROID_NDK_HOME is unset in nix develop .#android" >&2
    exit 64
  fi
  cd "$root" && exec env PHOTON_APK_CHECK_IN_SHELL=1 nix develop .#android -c "$0" "$apk"
fi

tools=$ANDROID_HOME/build-tools/35.0.0
aapt2=$tools/aapt2
zipalign=$tools/zipalign
apksigner=$tools/apksigner
ndk_bin=$(find "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" -mindepth 2 -maxdepth 2 -type d -name bin 2>/dev/null | sort | head -n 1)
readelf=$ndk_bin/llvm-readelf
for tool in "$aapt2" "$zipalign" "$apksigner" "$readelf"; do
  if [ ! -x "$tool" ]; then
    echo "android-apk-check: tool not found at '$tool'" >&2
    exit 64
  fi
done

want_package=com.alisonjenkins.photon.dev
want_label="Photon dev"
want_min_sdk=26
want_target_sdk=34
min_load_align=16384

failures=0
pass() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; failures=$((failures + 1)); }
check() {
  if [ "$2" = "$3" ]; then pass "$1: $2"; else fail "$1: got '$2', want '$3'"; fi
}

badging=$("$aapt2" dump badging "$apk" 2>&1) || {
  echo "android-apk-check: aapt2 could not read $apk: $badging" >&2
  exit 64
}
manifest=$("$aapt2" dump xmltree --file AndroidManifest.xml "$apk" 2>&1) || {
  echo "android-apk-check: aapt2 could not dump the manifest: $manifest" >&2
  exit 64
}

package=$(printf '%s\n' "$badging" | sed -n "s/^package: name='\([^']*\)'.*/\1/p" | head -n 1)
check "package" "$package" "$want_package"
label=$(printf '%s\n' "$badging" | sed -n "s/^application-label:'\(.*\)'$/\1/p" | head -n 1)
check "label" "$label" "$want_label"
min_sdk=$(printf '%s\n' "$badging" | sed -n "s/^minSdkVersion:'\(.*\)'$/\1/p" | head -n 1)
check "minSdk" "$min_sdk" "$want_min_sdk"
target_sdk=$(printf '%s\n' "$badging" | sed -n "s/^targetSdkVersion:'\(.*\)'$/\1/p" | head -n 1)
check "targetSdk" "$target_sdk" "$want_target_sdk"

# The permissions the source manifest lists, against the ones the APK's manifest carries.
source_manifest=$root/crates/photon-android/android/AndroidManifest.xml
want_perms=$(sed -n 's/.*<uses-permission android:name="\([^"]*\)".*/\1/p' "$source_manifest" | sort -u)
if [ -z "$want_perms" ]; then
  fail "no uses-permission in $source_manifest"
else
  have_perms=$(printf '%s\n' "$manifest" | awk '
    /E: uses-permission \(/ { want = 1; next }
    want && match($0, /android:name\(0x[0-9a-f]+\)="[^"]*"/) {
      s = substr($0, RSTART, RLENGTH); sub(/.*="/, "", s); sub(/"$/, "", s); print s; want = 0
    }' | sort -u)
  missing=$(comm -23 <(printf '%s\n' "$want_perms") <(printf '%s\n' "$have_perms"))
  extra=$(comm -13 <(printf '%s\n' "$want_perms") <(printf '%s\n' "$have_perms"))
  if [ -z "$missing$extra" ]; then
    pass "permissions match the manifest ($(printf '%s\n' "$want_perms" | grep -c .))"
  else
    while IFS= read -r p; do [ -n "$p" ] && fail "permission missing from the APK: $p"; done <<< "$missing"
    while IFS= read -r p; do [ -n "$p" ] && fail "permission not in the manifest: $p"; done <<< "$extra"
  fi
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# The library the activity loads. NativeActivity calls ANativeActivity_onCreate itself.
if unzip -q -o "$apk" 'lib/arm64-v8a/libmain.so' -d "$tmp" 2>/dev/null &&
  [ -f "$tmp/lib/arm64-v8a/libmain.so" ]; then
  pass "APK has lib/arm64-v8a/libmain.so"
  exports=$("$ndk_bin/llvm-nm" -D --defined-only "$tmp/lib/arm64-v8a/libmain.so" 2>&1)
  if printf '%s\n' "$exports" | awk '$NF == "ANativeActivity_onCreate" { found = 1 } END { exit !found }'; then
    pass "libmain.so exports ANativeActivity_onCreate"
  else
    fail "libmain.so does not export ANativeActivity_onCreate"
  fi
else
  fail "APK lacks lib/arm64-v8a/libmain.so"
fi

# 16 KiB pages: every native library is stored uncompressed and aligned, and every
# PT_LOAD segment of every arm64 library is at least 16 KiB aligned.
stored_check=$(unzip -v "$apk" 'lib/*' 2>/dev/null)
compressed=$(printf '%s\n' "$stored_check" | awk '$NF ~ /\.so$/ && $2 != "Stored" { print $NF }')
if [ -z "$(printf '%s\n' "$stored_check" | awk '$NF ~ /\.so$/' | head -n 1)" ]; then
  fail "APK has no lib/*.so entries"
elif [ -z "$compressed" ]; then
  pass "every lib/*.so is stored, not deflated"
else
  while IFS= read -r name; do [ -n "$name" ] && fail "$name is compressed; the system maps it only when stored"; done <<< "$compressed"
fi

if "$zipalign" -c -P 16 4 "$apk" >/dev/null 2>&1; then
  pass "zipalign -P 16 4 accepts the APK"
else
  fail "zipalign -c -P 16 4 rejects the APK"
fi

if unzip -q -o "$apk" 'lib/arm64-v8a/*' -d "$tmp" 2>/dev/null; then
  for so in "$tmp"/lib/arm64-v8a/*.so; do
    name=$(basename "$so")
    aligns=$("$readelf" -lW "$so" 2>&1 | awk '$1 == "LOAD" { print $NF }')
    if [ -z "$aligns" ]; then
      fail "$name has no LOAD segments"
      continue
    fi
    low=""
    while IFS= read -r a; do
      [ "$((a))" -ge "$min_load_align" ] || low="$a"
    done <<< "$aligns"
    if [ -z "$low" ]; then
      pass "$name LOAD segments aligned to 16 KiB"
    else
      fail "$name has a LOAD segment aligned to $low, want at least 0x4000"
    fi
  done
else
  fail "APK has no lib/arm64-v8a directory to read"
fi

# The signature must verify; the exit status, not the text, decides.
if sig=$("$apksigner" verify --print-certs "$apk" 2>&1); then
  pass "signature verifies ($(printf '%s\n' "$sig" | sed -n 's/^Signer #1 certificate DN: //p' | head -n 1))"
else
  fail "signature does not verify: $sig"
fi

exit "$failures"
