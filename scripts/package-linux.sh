#!/usr/bin/env bash
# Pack a built photon-iced into an AppImage: one file that runs on any desktop Linux whose glibc
# is at least the build machine's.
#
# Codec and other plain libraries go in the file. What belongs to the machine (graphics drivers
# and their loaders, the window system, sound, fonts) is used from there, as a copy could not talk
# to the drivers and servers that are installed.
#
# Usage: package-linux.sh <photon-iced binary> <output .AppImage>
# Env:   APPIMAGE_RUNTIME a downloaded AppImage runtime for the same processor (required)
# Needs patchelf and mksquashfs. Not for a binary built under Nix: its libraries are not found
# by name outside the store.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 <binary> <output .AppImage>" >&2; exit 2; }
binary=$1
output=$2
runtime=${APPIMAGE_RUNTIME:?set it to a downloaded AppImage runtime}
root=$(cd "$(dirname "$0")/.." && pwd)

# Libraries the machine provides, by the start of their file name.
# libstdc++ too: the graphics drivers load the machine's, and an older copy would be in their way.
host='ld-linux|libc\.|libm\.|libdl\.|librt\.|libpthread\.|libresolv\.|libgcc_s\.|libstdc'
host+='|libEGL|libGL|libOpenGL|libvulkan|libgbm|libdrm|libva|libwayland-|libX|libxcb|libxkbcommon'
host+='|libasound|libpipewire-|libudev|libsystemd|libdbus-1|libfontconfig|libfreetype|libbsd|libmd\.'

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Photon.AppDir"
install -Dm755 "$binary" "$app/usr/bin/photon-iced"
mkdir -p "$app/usr/lib"

linked=$(ldd "$binary")
if grep 'not found' <<<"$linked"; then
  echo "package-linux: libraries are missing here, so they cannot be packed" >&2
  exit 1
fi
# `ldd` lists the libraries of the libraries too.
while read -r name _ path _; do
  name=${name##*/}
  [[ $path = /* ]] || continue
  if [[ $name =~ ^($host) ]]; then
    continue
  fi
  install -m644 "$path" "$app/usr/lib/$name"
  # shellcheck disable=SC2016 # $ORIGIN is for the dynamic loader
  patchelf --set-rpath '$ORIGIN' "$app/usr/lib/$name"
  echo "packed $name"
done <<<"$linked"
# In the file itself, not LD_LIBRARY_PATH, which every program Photon starts would inherit.
# shellcheck disable=SC2016
patchelf --set-rpath '$ORIGIN/../lib' "$app/usr/bin/photon-iced"

ln -s usr/bin/photon-iced "$app/AppRun"
cat > "$app/com.alisonjenkins.photon.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Photon
Comment=Matrix chat and calls
Exec=photon-iced %u
Icon=photon
Categories=Network;InstantMessaging;Chat;
MimeType=x-scheme-handler/matrix;
Terminal=false
DESKTOP
install -m644 "$root/crates/photon-bevy/assets/branding/photon-logo.png" "$app/photon.png"
ln -s photon.png "$app/.DirIcon"

mksquashfs "$app" "$work/app.squashfs" -root-owned -noappend -comp zstd -b 1M -quiet -no-progress
cat "$runtime" "$work/app.squashfs" > "$output"
chmod 755 "$output"
