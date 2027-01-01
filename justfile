# Photon task runner

# List justfile targets
list:
    @just --list

# Run the app with the fast-compile `dev` feature (dynamic linking, R12)
dev:
    cargo run -p photon-bevy --features dev

# As dev, streaming traces, logs and call metrics to a local OTLP collector (docs/observability.md).
# Override the endpoint with `just run-otlp http://host:4318`.
run-otlp endpoint="http://127.0.0.1:4318":
    OTEL_EXPORTER_OTLP_ENDPOINT={{endpoint}} cargo run -p photon-bevy --features dev

# As run-otlp, but edits to system bodies are patched into the running app instead of
# restarting it (Bevy hotpatching via `dx serve --hot-patch`). Start-up code, new systems,
# plugins, components and resources, struct layouts and dependency changes still need a
# restart: press `r` in the dx window. The first build is a full one (~15 min at -j2).
dev-hot endpoint="http://127.0.0.1:4318" jobs="2":
    CARGO_BUILD_JOBS={{jobs}} CARGO_MANIFEST_DIR={{justfile_directory()}}/crates/photon-bevy \
        OTEL_EXPORTER_OTLP_ENDPOINT={{endpoint}} \
        dx serve --hot-patch --platform linux -p photon-bevy --bin photon-bevy --features hot

# Runs the desktop client (photon-iced) and keeps it on main: each PR the merge queue lands is
# built while the app runs, which then restarts into it, waiting until any call has ended.
# Prints one `event=update` line per change. See scripts/dev-hot-follow.sh.
dev-hot-follow endpoint="http://127.0.0.1:4318" jobs="2":
    FOLLOW_OTLP_ENDPOINT={{endpoint}} FOLLOW_JOBS={{jobs}} scripts/dev-hot-follow.sh

# Put other people in a call and leave them there, so Photon can join them.
#
# Supplies the other side of a call for trying the app by hand. Run this in one terminal and
# `just dev` in another, sign in to the local homeserver (test-env/README.md) as tester1
# (test-password-1) and join the call. Ctrl-C to stop.
call-peers:
    cd frontend && PHOTON_HOLD_PEERS=1 pnpm exec playwright test \
        tests/matrixrtc/peers.spec.ts --reporter=list --timeout=0 --workers=1

# The new desktop application (Bevy) in a call with Element Call, on the local stack.
#
# Builds `photon-bevy` with its test control, starts it on a virtual display (Xvfb, no
# window on this desktop) and signs it in, joins it to a room with Element Call participants
# in Chromium, and checks audio and video both ways and the key on a join and a leave.
#
# NOTHING ON THIS MACHINE IS OPENED: the application's camera is a generated picture and its
# microphone a tone file (PHOTON_TEST_SYNTHETIC_MEDIA, honoured only by a `test-control`
# build), it gets a private runtime directory so it cannot reach PipeWire, and the spec fails
# if the process holds any /dev/video* or /dev/snd/* file.
test-native-call:
    cargo build -p photon-bevy --features test-control
    cd frontend && PHOTON_NATIVE_CALL=1 PHOTON_SKIP_PUBLISHER_BUILD=1 pnpm exec playwright test \
        tests/matrixrtc/native-app-call.spec.ts --reporter=list --workers=1 --retries=0

# Two Photon clients in one call from two homeservers, each with its own media server.
#
# Starts the second homeserver beside the usual test stack, runs two `photon-headless` in a
# call across them and checks sound and picture both ways, then stops one media server and
# checks that only its people drop out. Opens no camera, microphone or speaker. The stack is
# left running; `just test-env-down` stops both homeservers.
test-call-homeservers:
    cd test-env && ./configure-synapse.sh && ./configure-synapse.sh far
    cd test-env && docker compose -f docker-compose.yml -f docker-compose.far.yml up -d --wait
    cargo test -p photon-headless --features test-control --test call_across_homeservers -- --ignored

# What the app does with rooms and messages on the test homeserver, with several people and
# devices (crates/photon-core/tests/*_on_homeserver.rs). It is left running, as above.
test-homeserver:
    cd test-env && ./configure-synapse.sh
    cd test-env && docker compose up -d --wait synapse rtc-transports
    cargo test -p photon-core --features fake --test rooms_on_homeserver \
        --test messages_on_homeserver --test more_messages_on_homeserver \
        --test emoji_on_homeserver \
        --test offline_on_homeserver --test verification_on_homeserver -- --ignored

# How long a call of `people` takes on the test homeserver until everybody can hear those who
# talk, what one of them leaving costs, and how soon somebody who unmutes is heard. Prints the
# times. Everybody talks when `talk` is no less than `people`.
test-big-call people="50" talk="10":
    cd test-env && ./configure-synapse.sh
    cd test-env && docker compose up -d --wait synapse rtc-transports
    PHOTON_TEST_CALL_SIZE={{people}} PHOTON_TEST_CALL_SENDERS={{talk}} cargo test -p photon-core --features fake \
        --test big_call_on_homeserver -- --ignored --nocapture

# Calls between two clients on a simulated weak network: what they heard and saw of each other.
# `just test-weak-network --list` names the networks; see crates/photon-weak-network/README.md.
test-weak-network *args:
    ./scripts/weak-network.sh {{args}}

# SC-005 against the new app: set PHOTON_KEYFRAME_WATCH_MS=600000 for the full ten minutes.
test-native-keyframe-rate:
    cargo build -p photon-bevy --features test-control
    cd frontend && PHOTON_NATIVE_CALL=1 PHOTON_SKIP_PUBLISHER_BUILD=1 PHOTON_SKIP_ROOM_CLEANUP=1 pnpm exec playwright test \
        tests/matrixrtc/native-app-keyframe-rate.spec.ts --reporter=list --workers=1 --retries=0

# Leave and forget every room the test participants are in.
#
# Each provision creates a room and each call test creates another, so they pile up. The
# Playwright suite does this for itself before each run; this is for clearing up by hand.
test-env-clean:
    cd test-env && ./cleanup-rooms.sh

# Stop the local MatrixRTC stack.
test-env-down:
    cd test-env && docker compose -f docker-compose.yml -f docker-compose.far.yml down

# Browser tests. Bring the stack up and tear it down around the run themselves.
test-browser:
    cd frontend && pnpm exec playwright test

# Unit tests for the harness's pure helpers. No homeserver, no browser, sub-second.
test-frontend:
    cd frontend && pnpm exec vitest run

# Build the release app (statically linked; `dev` must never ship)
build:
    cargo build --release -p photon-bevy

# Run all tests
test:
    cargo test --workspace

# Run tests for a specific crate
test-crate crate:
    cargo test -p {{crate}}

# Check all code compiles, and that a release build of the app stays statically linked
check: check-release-static check-no-platform-cfg check-crate-boundaries check-view-traits test-scripts
    cargo check --workspace

# Tests for the helper scripts in scripts/ (no cargo, a few seconds)
test-scripts:
    ./scripts/tests/cc-mold-test.sh
    ./scripts/tests/build-slot-test.sh
    ./scripts/tests/measure-call-load-test.sh
    ./scripts/tests/measure-footprint-test.sh
    ./scripts/tests/dev-hot-follow-test.sh

# Fail if the release app links the Bevy dylib (the `dev` feature must never ship)
check-release-static:
    ./scripts/check-release-static.sh

# Fail if a platform cfg appears in photon-bevy outside platform.rs (constitution VI)
check-no-platform-cfg:
    ./scripts/check-no-platform-cfg.sh

# Fail if bevy leaks out of photon-bevy, photon-bevy depends on matrix-sdk, or the
# photon-api/photon-core split (spec 016) is crossed, or a GUI file names the core or client port
# outside its wiring files and scripts/core-imports.allow (spec 017) (constitution VI)
check-crate-boundaries:
    ./scripts/check-crate-boundaries.sh
    ./scripts/tests/check-crate-boundaries-test.sh

# Fail if a *View trait or FrameSink in photon-api has a default method body (spec 016 R5)
check-view-traits:
    ./scripts/check-view-traits.sh

# Print each GUI's declined views and actions with their reasons: the live parity matrix
# (spec 017, T006). Parts cannot be declined (check-view-traits), so none are listed.
parity:
    cargo test --quiet -p photon-iced --test parity -- --nocapture
    cargo test --quiet -p photon-bevy --test parity -- --nocapture

# Prove a contract change breaks every GUI at compile time (spec 016 SC-004): edits photon-api
# in place, checks each GUI fails with the expected error, puts the files back
prove-view-contract *cases:
    ./scripts/prove-view-contract.sh {{cases}}

# Run a build command in a shared build slot (RAM, disk and slot-count gated), logging to <log>.
# Each slot leases a pooled target dir, ~/.cache/photon-targets/slot-<n> (3 slots by default,
# each emptied when over 25G), so worktrees share build output instead of each keeping a
# target/. Run every cargo build and test from a worktree through this.
build-slot log +cmd:
    ./scripts/build-slot.sh {{log}} {{cmd}}

# Remove worktrees already merged into the current branch, with their target/ (--dry-run, --keep-worktree).
# The pooled slot dirs are not touched; it reports their size.
clean-merged *args:
    ./scripts/clean-merged-worktrees.sh {{args}}

# What the PR check runs (.github/workflows/ci.yml). Clippy builds every crate, so it also
# covers `cargo check`. Not yet included: fmt-check (the tree is not rustfmt-clean),
# check-no-platform-cfg (27 platform cfgs in photon-bevy sit outside platform.rs), tests
# outside the two GUIs and photon-api, and the release build in check-release-static.
ci: check-crate-boundaries check-view-traits lint smoke iced-tests contracts

# Every photon-bevy test over the client fake, app_assembly (start the app once, headless)
# included. No D-Bus, so the keyring is never reached; ALSA's default is a null sink, so no
# test can make a sound.
smoke: (gui-tests "bevy")

# Every photon-iced test over the client fake, as quiet as `smoke`. No window opens.
iced-tests: (gui-tests "iced")

[private]
gui-tests gui:
    #!/usr/bin/env bash
    set -euo pipefail
    asound=$(mktemp)
    runtime=$(mktemp -d)
    trap 'rm -rf "$asound" "$runtime"' EXIT
    echo 'pcm.!default { type null }' > "$asound"
    env -u PULSE_SERVER -u PIPEWIRE_REMOTE -u WAYLAND_DISPLAY -u DISPLAY \
        DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent ALSA_CONFIG_PATH="$asound" \
        XDG_RUNTIME_DIR="$runtime" \
        cargo test -p photon-{{gui}} --features fake

# photon-api's tests on their own, so `implementor` stays off and the compile-fail cases run
# (a workspace build skips them). Refresh the snapshots with TRYBUILD=overwrite.
contracts:
    cargo test -p photon-api

# Run clippy lints over every target, tests included; most UI tests need the client fake
lint:
    cargo clippy --workspace --all-targets --features photon-bevy/fake -- -D warnings

# The keyring tests that talk to a real Secret Service, in a throwaway D-Bus session with a fresh,
# unlocked gnome-keyring, so your own keyring is never touched. Needs gnome-keyring and dbus.
keyring-live:
    dbus-run-session -- sh -c 'export HOME="$(mktemp -d)"; printf "test" | gnome-keyring-daemon --unlock --components=secrets >/dev/null && cargo test -p photon-keyring --test secret_service_live -- --ignored'

# Dependency checks from deny.toml: RustSec advisories, licences, banned crates (C libraries we
# have chosen to keep out) and allowed sources. CI runs this on every PR.
deny:
    cargo deny --locked check

# Clippy on both GUIs for wasm32: photon-bevy without the `dev` feature (not a default), and
# photon-iced with its `web` feature: the library, whose sign-in, room list and timeline must build
# for the browser too (spec 016 T060), and the photon-iced-web bin (spec 017 T075); any warning fails.
# future_not_send and arc_with_non_send_sync are allowed here, not in the source: matrix-sdk's types
# are !Send on wasm32 where everything runs on the one browser thread, and the platform cfg rule
# (constitution VI) keeps target cfgs out of the source outside platform.rs.
# One cargo run per GUI, as each ships as its own wasm binary: built together, Cargo unifies
# their shared wgpu 30's features, and Bevy's `fragile-send-sync-non-atomic-wasm` makes wgpu
# ask iced's compositor for a Send + Sync window, which iced does not promise on wasm32.
web-check:
    cargo clippy -p photon-bevy --target wasm32-unknown-unknown -- -D warnings -A clippy::future_not_send -A clippy::arc_with_non_send_sync
    cargo clippy -p photon-iced --features web --target wasm32-unknown-unknown -- -D warnings -A clippy::future_not_send -A clippy::arc_with_non_send_sync

# What wasm-opt may use: the wasm features rustc emits by default, which every browser has had for
# years. Never `--all-features`: from Binaryen 132 on it writes the import list in a form that
# Chrome and Edge refuse to load.
wasm_features := "--enable-bulk-memory --enable-bulk-memory-opt --enable-call-indirect-overlong --enable-multivalue --enable-mutable-globals --enable-nontrapping-float-to-int --enable-reference-types --enable-sign-ext"

# Fail unless `file` loads in V8, the engine of Chrome and Edge: a module it refuses is a page
# that does not start. Node has an older V8 than the browsers, so it is the stricter one.
web-loads file:
    node -e 'WebAssembly.compile(require("fs").readFileSync(process.argv[1])).catch((why) => { console.error(String(why)); process.exit(1); })' '{{file}}'

# Build the browser app into target/web/, ready for any static file server (T152).
#
# Tool (T013, R1): plain cargo, wasm-bindgen-cli and wasm-opt. No Trunk or Bevy CLI, so no tool
# downloads its own binaries. wasm-bindgen-cli comes from flake.nix and must equal the
# `wasm-bindgen` crate in Cargo.lock.
#
# The output is index.html, photon-bevy.js, photon-bevy_bg.wasm and assets/fonts/, which
# the app fetches by relative URL. Serve it with `python3 -m http.server -d target/web`; the
# server needs to send .wasm as application/wasm. `features` adds photon-bevy features.
web-build features="":
    #!/usr/bin/env bash
    set -euo pipefail
    : "${PHOTON_WEB_FONTS:?run inside the nix dev shell: it provides the subset fonts}"
    features=()
    if [ -n "{{features}}" ]; then features=(--features "{{features}}"); fi
    cargo build --profile web -p photon-bevy --target wasm32-unknown-unknown --bin photon-bevy "${features[@]}"
    rm -rf target/web
    mkdir -p target/web/assets/fonts
    wasm-bindgen --target web --no-typescript --out-dir target/web --out-name photon-bevy \
        target/wasm32-unknown-unknown/web/photon-bevy.wasm
    # Decided overnight, review: -Os as in the T013 spike.
    wasm-opt -Os {{wasm_features}} target/web/photon-bevy_bg.wasm -o target/web/photon-bevy_bg.wasm
    just web-loads target/web/photon-bevy_bg.wasm
    cp web/index.html web/sso-callback.html target/web/
    cp "$PHOTON_WEB_FONTS"/* target/web/assets/fonts/
    chmod -R u+w target/web
    du -h target/web/photon-bevy_bg.wasm target/web/assets/fonts/*

# The iced browser build into target/web-iced/ (spec 017, T075), which the hosted copy deploys.
# The same host page as `web-build`'s, loading photon-iced-web.js instead; iced ships
# Inter inside the module, and the fonts beside the page draw the rest (emoji, CJK, Arabic,
# symbols). Serve it as `web-build`'s output.
web-build-iced:
    #!/usr/bin/env bash
    set -euo pipefail
    : "${PHOTON_WEB_FONTS:?run inside the nix dev shell: it provides the fonts}"
    cargo build --profile web -p photon-iced --features web --target wasm32-unknown-unknown --bin photon-iced-web
    rm -rf target/web-iced
    mkdir -p target/web-iced/assets/fonts
    wasm-bindgen --target web --no-typescript --out-dir target/web-iced --out-name photon-iced-web \
        target/wasm32-unknown-unknown/web/photon-iced-web.wasm
    wasm-opt -Os {{wasm_features}} target/web-iced/photon-iced-web_bg.wasm -o target/web-iced/photon-iced-web_bg.wasm
    just web-loads target/web-iced/photon-iced-web_bg.wasm
    sed -e 's|\./photon-bevy\.js|./photon-iced-web.js|' \
        -e 's|webGl2WillDo = false|webGl2WillDo = true|' web/index.html > target/web-iced/index.html
    grep -q 'photon-iced-web.js' target/web-iced/index.html
    grep -q 'webGl2WillDo = true' target/web-iced/index.html
    cp web/sso-callback.html target/web-iced/
    # Every font but Noto Sans, which Inter stands in for here.
    cp "$PHOTON_WEB_FONTS"/* target/web-iced/assets/fonts/
    rm -f target/web-iced/assets/fonts/NotoSans-Regular.subset.ttf
    chmod -R u+w target/web-iced
    du -h target/web-iced/photon-iced-web_bg.wasm target/web-iced/assets/fonts/*

# The browser app with test control (T153): open it with `?test_control_token=<token>` and the
# page gets `window.__photonTestControl(line)`; `&test_secret_passphrase=<p>` skips the vault
# prompt. Never serve this build to anyone: the token is the only lock on the page's account.
web-build-test:
    just web-build test-control

# T153: the browser build chats with Element Web (US1) and calls Element Call (US2), in Chromium.
test-web-client:
    just web-build-test
    cd frontend && PHOTON_WEB_CLIENT=1 PHOTON_SKIP_PUBLISHER_BUILD=1 pnpm exec playwright test \
        tests/web/web-client.spec.ts --reporter=list --workers=1 --retries=0

# Format code
fmt:
    cargo fmt --all

# Format check
fmt-check:
    cargo fmt --all -- --check

# A missed mutant needs a better test, or an entry in .cargo/mutants.toml with a
# comment giving the reason (constitution III). Run it before a change lands and at each
# story checkpoint. It mutates lines changed since the last mutation-clean commit
# (.cargo/mutants-clean), or else since the branch's merge base with main, plus whole
# source files whose tests changed. The unmutated baseline run is skipped: the branch's
# tests already pass in CI, and a mutant's tests take seconds, so a fixed 60 s timeout
# only stops a mutant that hangs.
# Mutation-test what this branch changed, or what changed since a given base
mutants-diff base="":
    scripts/mutants-changed.sh {{base}} -- --baseline skip --timeout 60

# Run after a mutants-diff run with no missed mutants, then commit .cargo/mutants-clean.
# Record HEAD as the last mutation-clean commit
mutants-mark-clean:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -n "$(git status --porcelain -- '*.rs')" ]]; then
        echo "uncommitted Rust changes: commit them first, so the marker names the tested code" >&2
        exit 1
    fi
    git rev-parse HEAD > .cargo/mutants-clean
    echo "marked $(cat .cargo/mutants-clean) mutation-clean"

# Full run: only for a crate never mutation-tested before, or to set a baseline.
# photon-bevy's UI and bridge tests need its fake port, so its run turns those features on.
# Mutation-test a whole crate, or the workspace when none is given
mutants crate="":
    cargo mutants {{ if crate == "" { "--workspace" } else { "-p " + crate } }} {{ if crate == "photon-bevy" { "--features fake,test-control" } else { "" } }}

# Install frontend dependencies
frontend-install:
    cd frontend && pnpm install

# Clean build artifacts
clean:
    cargo clean
    rm -rf frontend/node_modules

# Enter nix dev shell
shell:
    nix develop

# Turn the raw audio dumps into WAV files you can play.
#
# `PHOTON_AUDIO_DUMP=1` (or `touch /tmp/PHOTON_AUDIO_DUMP`, which needs no restart)
# makes the capture path write headerless f32 at three points: `capture-raw` is what the
# microphone produced, `capture-encoder-in` is the frame handed to Opus after gain and
# resampling, and `capture-loopback` is our own encoder's output decoded back -- which is
# the closest thing to what the far end actually hears.
#
# Listen to those three in order and the question "is the bad audio ours or theirs" answers
# itself, which no amount of reading counters has managed.
audio-dumps:
    #!/usr/bin/env bash
    set -euo pipefail
    shopt -s nullglob
    found=0
    for f in /tmp/photon_audio_dump_*.f32le; do
        found=1
        # The rate and channel count are in the name precisely so this can be automatic.
        base="$(basename "$f" .f32le)"
        rate="$(sed -n 's/.*_\([0-9]\+\)hz_.*/\1/p' <<<"$base")"
        ch="$(sed -n 's/.*_\([0-9]\+\)ch$/\1/p' <<<"$base")"
        if [ -z "$rate" ] || [ -z "$ch" ]; then
            echo "skipping $f: no rate/channels in the name (dump predates this format)" >&2
            continue
        fi
        ffmpeg -loglevel error -y -f f32le -ar "$rate" -ac "$ch" -i "$f" "/tmp/$base.wav"
        echo "$(du -h "/tmp/$base.wav" | cut -f1)	/tmp/$base.wav"
    done
    if [ "$found" = 0 ]; then
        echo "No dumps in /tmp. Set PHOTON_AUDIO_DUMP=1 or touch /tmp/PHOTON_AUDIO_DUMP, then make a call." >&2
    fi

# What the iced window costs in a made-up call, per thread (default: 2 and 6 cameras)
measure-call-load *cameras:
    ./scripts/measure-call-load.sh {{cameras}}

# Sample a running process's RSS, PSS, threads and CPU ticks as CSV every 10 s (spec 016 R11)
measure-footprint pid secs:
    ./scripts/measure-footprint.sh {{pid}} {{secs}}

# What the graphics driver asks of the system while it decodes H.264; uses the card (spec 010)
vaapi-syscall-trace *folder:
    ./scripts/vaapi-syscall-trace.sh {{folder}}
