#!/usr/bin/env bash
# Builds and runs photon-weak-network: calls between two Photon clients, one of them on a
# simulated weak network. Takes its arguments; see crates/photon-weak-network/README.md.
#
# Needs a LiveKit server. Uses $LIVEKIT_SERVER, then `livekit-server` on the path, and otherwise
# downloads the release named here to target/ once and checks it against its checksum.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

VERSION=1.14.1
SHA256=29343c0fec9fd0ef87e68fd339eb7aae4b8c9c22217db7b5695bb0290f91eb54

if [[ "$(uname -s)" != Linux ]]; then
    echo "weak-network: this runs on Linux only" >&2
    exit 1
fi
for tool in ip unshare; do
    if ! command -v "$tool" >/dev/null; then
        echo "weak-network: needs \`$tool\` (packages iproute2 and util-linux)" >&2
        exit 1
    fi
done

download() {
    local dir="target/livekit-$VERSION"
    if [[ ! -x "$dir/livekit-server" ]]; then
        if [[ "$(uname -m)" != x86_64 ]]; then
            echo "weak-network: install livekit-server, or name it in LIVEKIT_SERVER" >&2
            return 1
        fi
        mkdir -p "$dir"
        echo "weak-network: downloading livekit-server $VERSION" >&2
        curl --fail --location --silent --show-error --output "$dir/download.tar.gz" \
            "https://github.com/livekit/livekit/releases/download/v$VERSION/livekit_${VERSION}_linux_amd64.tar.gz"
        echo "$SHA256  $dir/download.tar.gz" | sha256sum --check --quiet >&2
        tar --extract --gzip --file "$dir/download.tar.gz" --directory "$dir" livekit-server
        rm "$dir/download.tar.gz"
    fi
    echo "$PWD/$dir/livekit-server"
}

if [[ -z "${LIVEKIT_SERVER:-}" ]]; then
    LIVEKIT_SERVER="$(command -v livekit-server || download)"
fi
export LIVEKIT_SERVER

cargo build --quiet --package photon-weak-network
exec "${CARGO_TARGET_DIR:-target}/debug/photon-weak-network" "$@"
