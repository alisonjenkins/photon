#!/usr/bin/env bash
# Add the libraries winit and wgpu open with dlopen (Wayland, xkbcommon, the Vulkan
# loader, libEGL, X11) to a binary's RUNPATH, so it starts outside `nix develop`.
# The linker records only the libraries a binary links; dlopen searches LD_LIBRARY_PATH,
# then the RUNPATH, and NixOS has none of these on its default search path.
#
# Usage: add-runtime-rpath.sh <binary>   (run inside `nix develop`, which sets
#        PHOTON_RUNTIME_RPATH)
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <binary>" >&2; exit 2; }
bin=$1
: "${PHOTON_RUNTIME_RPATH:?run inside nix develop, which sets it}"

patchelf --add-rpath "$PHOTON_RUNTIME_RPATH" "$bin"
