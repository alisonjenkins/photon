{
  description = "Photon — a 3D Matrix client in Rust with native calls and screen sharing";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # crane: CI builds the workspace's compiled dependencies once, as a store path
    # (`cargoArtifacts`) that every check reuses, the way pharos does.
    crane.url = "github:ipetkov/crane";
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay, crane }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs { inherit system overlays; };

        # Named, so that a flake update cannot bring in a new clippy's lints. The Windows, BSD
        # and release workflows name the same version; move all four together.
        stableRust = pkgs.rust-bin.stable."1.101.0";
        rustToolchain = stableRust.default.override {
          extensions = [ "rust-src" "rust-analyzer" "clippy" ];
          # The browser build of crates/photon-bevy (R1 criterion 3).
          targets = [ "wasm32-unknown-unknown" ];
        };

        # Nightly toolchain for the opt-in fast-compile shell (R12). Cranelift builds the
        # workspace crates; dependencies stay on LLVM. Never used by CI or the default shell.
        nightlyToolchain = pkgs.rust-bin.nightly.latest.default.override {
          extensions = [ "rust-src" "rust-analyzer" "clippy" "rustc-codegen-cranelift-preview" ];
        };

        # Builds the Windows app from Linux, for the tests in scripts/windows-vm. Nothing from the
        # default shell belongs here: a Linux library on the search path would be linked in.
        windowsToolchain = stableRust.minimal.override {
          extensions = [ "clippy" ];
          targets = [ "x86_64-pc-windows-msvc" ];
        };

        # Builds the Android app from Linux. As for Windows, nothing from the default shell here.
        androidToolchain = stableRust.minimal.override {
          extensions = [ "clippy" ];
          targets = [ "aarch64-linux-android" ];
        };

        # Native libraries needed at build time
        nativeBuildInputsFor = toolchain: with pkgs; [
          toolchain
          # opus 0.4 builds its bundled libopus with cmake.
          cmake
          pkg-config
          nodejs_22
          pnpm
          # Browser-driving tests: a real Chromium is the only way to exercise the
          # libwebrtc receive path (NetEq concealment, livekit's E2EE worker) that the
          # native Rust client cannot stand in for.
          playwright-driver.browsers
          just
          llvmPackages.clang
          llvmPackages.libclang
          mold
          lld
          binaryen
        ];
        nativeBuildInputs = nativeBuildInputsFor rustToolchain;

        # Libraries needed for linking
        buildInputs = with pkgs; [
          dbus
          openssl
          # System font discovery (named fonts, CJK fallback): yeslogic-fontconfig-sys.
          fontconfig

          # Audio
          alsa-lib
          pipewire

          # Video
          libv4l
          libvpx
          libopus
          libjpeg

          # Hardware video encoding. VAAPI is the Linux interface to whatever the GPU
          # offers -- H.264, HEVC and AV1 on current AMD and Intel parts, none of which
          # includes VP8. `libva-utils` provides `vainfo`, which is how a human checks what
          # the machine can do without running the application.
          libva
          libva-utils

          # A reference decoder, for checking what our own encoder produces. Asserting the
          # NAL types in a bitstream proves it is shaped like H.264; only a decoder that
          # reconstructs the picture proves it *is* H.264. Not linked against -- it is used
          # by tests as a command.
          ffmpeg

          # Screen capture
          # photon-screen's X11 capture links it.
          # photon-screen links it; gtk3 used to bring it in.
          libxcb
          libxrandr
          libxinerama
          libxcursor
          libxi
          # xcap's Wayland backend (libwayshot-xcap) links EGL through khronos-egl,
          # whose build script asks pkg-config for egl.pc.
          libGL
          # libwayshot-xcap also links libgbm for its DMA-BUF capture path.
          libgbm

          # Bevy (crates/photon-bevy): gamepad input (udev), the window system
          # (Wayland, xkbcommon), and the Vulkan loader wgpu opens at run time.
          udev
          wayland
          libxkbcommon
          vulkan-loader
        ];

        # Libraries needed on LD_LIBRARY_PATH at runtime during dev
        runtimeLibs = with pkgs; [
          dbus
          openssl
          alsa-lib
          pipewire
          libvpx
          libopus
          libjpeg
          # Run-time libraries for crates/photon-bevy and the codec it links in its
          # examples. winit and wgpu open several of these with dlopen.
          wayland
          libxkbcommon
          vulkan-loader
          # Opened at run time by the headset spike (R1 criterion 4). Not in buildInputs: that
          # would push NIX_CFLAGS_COMPILE past 128 KiB together with its build-platform copy,
          # and the clang wrapper then fails with "Argument list too long".
          openxr-loader
          udev
          libva
          # libstdc++ for openh264, which the codec crate builds from C++.
          stdenv.cc.cc.lib
          # System font discovery (named fonts, CJK fallback).
          fontconfig
          libx11
          # photon-screen's X11 capture links it, and the linker may add no Nix rpath for it.
          libxcb
          libxcursor
          libxi
          libxrandr
        ];

        # Monado is the OpenXR runtime the headset spike runs against without hardware (R1
        # criterion 4, R8). Only its bin and share are exposed: putting the whole package in
        # the shell adds its include and lib paths to NIX_CFLAGS_COMPILE and NIX_LDFLAGS, and
        # the environment then overflows the argument limit when clang runs mktemp.
        monadoRuntime = pkgs.runCommand "monado-runtime" { } ''
          mkdir -p $out
          ln -s ${pkgs.monado}/bin $out/bin
          ln -s ${pkgs.monado}/share $out/share
        '';

        # wasm-bindgen-cli must equal the `wasm-bindgen` crate in Cargo.lock, and the locked
        # nixpkgs carries an older one. Built here rather than bumping nixpkgs; never
        # `cargo install`. When Cargo.lock moves, change `version` and refresh both hashes.
        wasmBindgenCli = pkgs.rustPlatform.buildRustPackage rec {
          pname = "wasm-bindgen-cli";
          version = "0.2.130";
          src = pkgs.fetchCrate {
            inherit pname version;
            hash = "sha256-9Og1O/6/VC3sc5hBjoIWBErmLW2UHGMsTQO+6+m/dng=";
          };
          cargoHash = "sha256-j81sUf1m5yXU4FJfGj7GV+hdqVCV8mRmNb0QIsMCjqw=";
          nativeBuildInputs = [ pkgs.pkg-config ];
          buildInputs = [ pkgs.openssl ];
          # The crate's tests need a browser and the network.
          doCheck = false;
        };

        # The browser build has no system fonts, and Bevy's default font draws accents and CJK
        # as boxes (R1 criterion 1), so `just web-build` ships these two, taken from nixpkgs and
        # cut down to what chat needs. Never downloaded, never committed.
        # Decided overnight, review: Noto Sans for Latin (Noto Sans CJK carries only part of
        # Latin Extended-A), Noto Sans CJK JP for kana and Han (face 0 of the TTC, so Han draws
        # in the Japanese forms), one weight each. The unicode list is the knob if size matters
        # more. The iced build has Latin inside the module and also takes the Hangul face and the
        # scripts and symbols at the end, which the Bevy build leaves out.
        webFonts = pkgs.runCommand "photon-web-fonts"
          { nativeBuildInputs = [ pkgs.python3Packages.fonttools ]; }
          ''
            mkdir -p $out
            pyftsubset ${pkgs.noto-fonts}/share/fonts/noto/NotoSans.ttf \
              --unicodes='U+0020-007E,U+00A0-024F,U+0300-036F,U+0370-03FF,U+0400-04FF,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2190-21FF' \
              --layout-features='kern,liga,locl,ccmp,mark,mkmk' --output-file=latin-var.ttf
            fonttools varLib.instancer latin-var.ttf wght=400 wdth=100 -o $out/NotoSans-Regular.subset.ttf
            # The Korean face (1), only for Hangul: precomposed syllables and jamo. Made beside the
            # rest, as each CJK face takes minutes.
            hangul() {
              pyftsubset ${pkgs.noto-fonts-cjk-sans}/share/fonts/opentype/noto-cjk/NotoSansCJK-VF.otf.ttc \
                --font-number=1 \
                --unicodes='U+1100-11FF,U+3130-318F,U+A960-A97F,U+AC00-D7FF' \
                --layout-features='*' --output-file=hangul-var.otf
              fonttools varLib.instancer hangul-var.otf wght=400 -o $out/NotoSansCJKkr-Regular.subset.otf
            }
            hangul & hangul=$!
            pyftsubset ${pkgs.noto-fonts-cjk-sans}/share/fonts/opentype/noto-cjk/NotoSansCJK-VF.otf.ttc \
              --font-number=0 \
              --unicodes='U+3000-30FF,U+31F0-31FF,U+4E00-9FFF,U+FF00-FFEF' \
              --layout-features='kern,liga,locl,ccmp,mark,mkmk' --output-file=cjk-var.otf
            fonttools varLib.instancer cjk-var.otf wght=400 -o $out/NotoSansCJKjp-Regular.subset.otf
            # Colour emoji, whole: CBDT bitmaps Bevy draws in colour, ~10 MB. Not subset, so every
            # emoji the picker offers draws; the app loads it after the text fonts.
            cp ${pkgs.noto-fonts-color-emoji}/share/fonts/noto/NotoColorEmoji.ttf $out/
            for script in Arabic Devanagari Hebrew Thai; do
              fonttools varLib.instancer ${pkgs.noto-fonts}/share/fonts/noto/NotoSans$script.ttf \
                wght=400 wdth=100 -o $out/NotoSans$script-Regular.ttf
            done
            cp ${pkgs.noto-fonts}/share/fonts/noto/NotoSansSymbols2-Regular.otf $out/
            # Operators and arrows: Photon's own ⋯ among them.
            pyftsubset ${pkgs.noto-fonts}/share/fonts/noto/NotoSansMath-Regular.otf \
              --unicodes='U+2190-22FF,U+27C0-27FF,U+2900-2AFF' \
              --output-file=$out/NotoSansMath-Regular.subset.otf
            wait "$hangul"
          '';

        mkDevShell = { toolchain, extraPackages ? [ ], extraHook ? "" }: pkgs.mkShell {
          nativeBuildInputs = nativeBuildInputsFor toolchain;
          inherit buildInputs;
          # Dev-only tools, kept out of the package build's inputs. cargo-mutants checks
          # that the tests can fail (constitution III): `just mutants-diff`.
          packages = [
            pkgs.cargo-mutants
            # Advisories, licences, banned crates and allowed sources: `just deny` (deny.toml).
            pkgs.cargo-deny
            # Runs the app with live code patching: `just dev-hot`. Its version must match the
            # `subsecond` crate in Cargo.lock, or patches are refused.
            pkgs.dioxus-cli
            monadoRuntime
            wasmBindgenCli
            # Headless browser and driver for `wasm-bindgen-test-runner`; tests only.
            pkgs.chromedriver
            pkgs.chromium
          ] ++ extraPackages;

          shellHook = ''
            # `cargo test --target wasm32-unknown-unknown` runs tests in a headless browser.
            export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="wasm-bindgen-test-runner"
            # Pin the browser: chromedriver refuses a system Chrome of another version.
            export WASM_BINDGEN_TEST_WEBDRIVER_JSON="${pkgs.writeText "webdriver.json" (builtins.toJSON {
              "goog:chromeOptions" = {
                binary = "${pkgs.chromium}/bin/chromium";
                args = [ "--no-sandbox" ];
              };
            })}"
            export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath runtimeLibs}:$LD_LIBRARY_PATH"
            # The same libraries, plus libEGL for wgpu's GL fallback, for a binary that has
            # to start outside this shell: scripts/add-runtime-rpath.sh writes them into its
            # RUNPATH, since winit and wgpu open them with dlopen.
            export PHOTON_RUNTIME_RPATH="${pkgs.lib.makeLibraryPath (runtimeLibs ++ [ pkgs.libGL ])}"
            # A binary built with `--features dev` links Bevy as a dylib, and that dylib
            # needs the toolchain's own std dylib. `cargo run` sets this up; a binary
            # started directly does not.
            export LD_LIBRARY_PATH="$(rustc --print target-libdir):$LD_LIBRARY_PATH"
            export LIBCLANG_PATH="${pkgs.llvmPackages.libclang.lib}/lib"
            # Use the nix-provided browsers; playwright must not download its own.
            export PLAYWRIGHT_BROWSERS_PATH="${pkgs.playwright-driver.browsers}"
            export PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1
            # The fonts `just web-build` ships with the browser build.
            export PHOTON_WEB_FONTS="${webFonts}"
          '' + extraHook;
        };

        # CI checks, built in the Nix store. `just ci` stays the local entry point; these run
        # the same commands. The compiled dependencies are one derivation keyed only on
        # Cargo.toml/Cargo.lock, so a CI run rebuilds just the workspace crates, and the home
        # runner's host store keeps them between runs (`ciWarmRoots`).
        craneLib = (crane.mkLib pkgs).overrideToolchain rustToolchain;
        ciArgs = {
          pname = "photon-ci";
          version = "0.1.0";
          # A git flake's `./.` holds only tracked files: no target/.
          src = ./.;
          strictDeps = true;
          inherit nativeBuildInputs buildInputs;
          # Same profile and features as `just lint` and `just smoke`.
          CARGO_PROFILE = "dev";
          # No debuginfo in CI: clippy and the smoke test never read it, and it is most of
          # the size of a dev target dir. Smaller artifacts mean less to store and unpack.
          CARGO_PROFILE_DEV_DEBUG = "0";
          # Keep the compiled dependencies as a plain directory and have each check
          # symlink its rlibs from the store, instead of unpacking a full zstd copy of the
          # target dir into every build. Several checks across up to 4 runners unpacking
          # at once filled the builder's disk ("No space left on device", 2026-11-29).
          installCargoArtifactsMode = "use-symlink";
          cargoExtraArgs = "--locked --features photon-bevy/fake";
          # .cargo/config.toml names scripts/cc-mold.sh as the linker, and crane's dummy
          # source for the dependency build leaves scripts/ out, so point cargo at the
          # same driver from the store.
          CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER = "${pkgs.writeShellScript "cc-mold" ''
            exec ${pkgs.llvmPackages.clang}/bin/clang "$@" -fuse-ld=mold
          ''}";
          LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
        };
        # crane's dummy source replaces every crate's code with an empty stub, the vendored
        # crates under vendor/ too, but those are dependencies that other dependencies call
        # into (bevy_internal needs bevy_winit's `WinitPlugin`). Put their real source back.
        dummySrcWithVendor = lib: lib.mkDummySrc {
          src = ./.;
          extraDummyScript = ''
            rm -rf $out/vendor
            cp -r --no-preserve=mode ${./vendor} $out/vendor
          '';
        };
        ciDeps = craneLib.buildDepsOnly (ciArgs // { dummySrc = dummySrcWithVendor craneLib; });
        ciClippy = craneLib.cargoClippy (ciArgs // {
          cargoArtifacts = ciDeps;
          cargoClippyExtraArgs = "--workspace --all-targets -- -D warnings";
          # The check's pass/fail is all CI needs; storing its target dir is waste.
          doInstallCargoArtifacts = false;
        });
        # Compiled dependencies for the checks that pick their own packages (smoke,
        # contracts, view-contract). Cargo unifies features over the packages a command
        # names, so `-p photon-bevy --features fake` needs other builds of shared crates
        # than ciDeps' whole-workspace ones, and each CI run recompiled them: ~9 min in
        # smoke and ~14 min in view-contract's positive control (2026-12-21). These are
        # the same commands those checks run, on the dummy source, so the dependency
        # builds are cached here and pinned in ciWarmRoots.
        ciPackageDeps = (craneLib.buildDepsOnly (ciArgs // {
          pname = "photon-ci-packages";
          dummySrc = dummySrcWithVendor craneLib;
          buildPhaseCargoCommand = ''
            cargoWithProfile test --no-run --locked -p photon-bevy --features fake
            cargoWithProfile test --no-run --locked -p photon-api
            cargoWithProfile test --no-run --locked -p photon-iced --features fake
            cargoWithProfile check --locked -p photon-bevy --features fake --lib
            cargoWithProfile check --locked -p photon-iced --features fake --lib
          '';
          doCheck = false;
        })).overrideAttrs (_: {
          # Start from ciDeps so crates both builds share compile once (buildDepsOnly
          # forces cargoArtifacts to null, hence the override): 319 s instead of 464 s
          # on ali-desktop. Clearing it before install skips crane's dedup, which would
          # symlink files back into ciDeps; the checks' rsync then fails to chmod them.
          cargoArtifacts = ciDeps;
          preInstall = "cargoArtifacts=";
        });
        # One GUI's tests over the client fake. Sound cannot reach a device: the sandbox has
        # no sound server, D-Bus points nowhere and ALSA's default is a null sink.
        ciGuiTests = gui: craneLib.cargoTest (ciArgs // {
          pname = "photon-ci-${gui}";
          cargoArtifacts = ciPackageDeps;
          cargoExtraArgs = "--locked";
          cargoTestExtraArgs = "-p photon-${gui} --features fake";
          DBUS_SESSION_BUS_ADDRESS = "unix:path=/nonexistent";
          ALSA_CONFIG_PATH = "${pkgs.writeText "asound-null.conf" "pcm.!default { type null }\n"}";
          # The telemetry exporter's HTTP client is not built without root certificates, though
          # the tests reach no server. The sandbox has none of its own.
          SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
          # Someone's local time comes from the system's zones, which the sandbox lacks too.
          TZDIR = "${pkgs.tzdata}/share/zoneinfo";
          doInstallCargoArtifacts = false;
        });
        # `just smoke`: every photon-bevy test, app_assembly (start the app once, headless)
        # included.
        ciSmoke = ciGuiTests "bevy";
        # `just iced-tests`: every photon-iced test. No window opens and no GPU is needed.
        ciIced = ciGuiTests "iced";
        # `just contracts`: photon-api on its own, so `implementor` stays off and the
        # compile-fail cases (tests/ui) build as a GUI crate would. A workspace build turns
        # `implementor` on through photon-core and that test skips itself, which let its
        # snapshots go stale unnoticed.
        ciContracts = craneLib.cargoTest (ciArgs // {
          cargoArtifacts = ciPackageDeps;
          cargoExtraArgs = "--locked";
          cargoTestExtraArgs = "-p photon-api";
          doInstallCargoArtifacts = false;
        });
        # `just prove-view-contract`: a contract change must break every GUI at compile time
        # (SC-004). The script edits photon-api in its own copy of the source and checks again.
        # Two halves built at once: one after the other the cases took 3.5 of `full ci`'s
        # 5 minutes (2026-12-22).
        ciViewContractPart = part: craneLib.mkCargoDerivation (ciArgs // {
          cargoArtifacts = ciPackageDeps;
          pnameSuffix = "-view-contract-${toString part}";
          buildPhaseCargoCommand = "bash scripts/prove-view-contract.sh --part ${toString part}/2";
          doInstallCargoArtifacts = false;
          installPhaseCommand = "mkdir -p $out";
        });
        ciViewContract = pkgs.linkFarm "photon-ci-view-contract"
          (map (part: { name = toString part; path = ciViewContractPart part; }) [ 1 2 ]);

        # `just web-check` as a crane check: the browser build (cfg wasm32) clippy, on the
        # home runner's warm store instead of the hosted `light` job. With this in `full ci`
        # the merge train no longer waits ~23 minutes for `light`, and main pushes get the
        # wasm check too. Its compiled dependencies are their own derivation (another
        # target), pinned with the native ones in `ciWarmRoots`.
        ciWebArgs = ciArgs // {
          pname = "photon-ci-web";
          CARGO_BUILD_TARGET = "wasm32-unknown-unknown";
          cargoExtraArgs = "--locked";
          # Nothing to test for the browser target here; the deps build only compiles.
          doCheck = false;
        };
        # Two cargo runs, as `just web-check` does, never one with both packages: one run
        # unifies their features, and photon-bevy's wgpu features make wgpu demand
        # `Sync` window handles on wasm, which iced_wgpu's do not give (E0277). Each run
        # keeps its own fingerprints in the one target dir, so both share the deps.
        webPackages = [ "-p photon-bevy" "-p photon-iced --features web" ];
        webCargo = cmd: tail: pkgs.lib.concatMapStringsSep "\n" (pkg: "cargoWithProfile ${cmd} --locked ${pkg} ${tail}") webPackages;
        ciWebDeps = craneLib.buildDepsOnly (ciWebArgs // {
          dummySrc = dummySrcWithVendor craneLib;
          buildPhaseCargoCommand = webCargo "check" "";
        });
        # mkCargoDerivation, not cargoClippy: cargoClippy sets its own one-run command.
        ciWebClippy = craneLib.mkCargoDerivation (ciWebArgs // {
          cargoArtifacts = ciWebDeps;
          pnameSuffix = "-clippy";
          installPhaseCommand = "mkdir -p $out";
          buildPhaseCargoCommand = webCargo "clippy" "-- -D warnings -A clippy::future_not_send -A clippy::arc_with_non_send_sync";
          doInstallCargoArtifacts = false;
        });

      in {
        devShells.default = mkDevShell { toolchain = rustToolchain; };

        checks = {
          clippy = ciClippy;
          smoke = ciSmoke;
          iced = ciIced;
          contracts = ciContracts;
          view-contract = ciViewContract;
          web-clippy = ciWebClippy;
        };

        # Pinned by CI under the host's gcroots so its auto-GC keeps the compiled
        # dependencies and the dev shell between ephemeral runners.
        packages.ciWarmRoots = pkgs.linkFarm "photon-ci-warm-roots" [
          { name = "deps"; path = ciDeps; }
          { name = "web-deps"; path = ciWebDeps; }
          { name = "package-deps"; path = ciPackageDeps; }
          { name = "devshell"; path = self.devShells.${system}.default.inputDerivation; }
        ];

        # Opt-in fast-compile shell (R12): `nix develop .#nightly`. The cargo wrapper adds
        # .cargo/nightly.toml (Cranelift for workspace crates, -Zshare-generics, -Zthreads)
        # to every cargo call, so nothing outside this shell sees those settings.
        devShells.nightly = mkDevShell {
          toolchain = nightlyToolchain;
          extraPackages = [
            (pkgs.writeShellScriptBin "cargo" ''
              exec ${nightlyToolchain}/bin/cargo --config "''${PHOTON_ROOT:?}/.cargo/nightly.toml" "$@"
            '')
          ];
          extraHook = ''
            export PHOTON_ROOT="$PWD"
          '';
        };

        # `nix develop .#windows`, then scripts/windows-build.sh or scripts/windows-test.sh.
        devShells.windows = pkgs.mkShellNoCC {
          packages = with pkgs; [
            windowsToolchain
            stdenv.cc # build scripts run on this machine
            cargo-xwin
            llvmPackages.clang-unwrapped
            llvmPackages.lld
            llvmPackages.llvm
            cmake
            ninja
            nasm
            perl
            pkg-config
            jq
            mtools
            passt # the call test's fenced-in network
          ];
          LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
          LIBVPX_SRC = pkgs.libvpx.src;
        };

        # `nix develop .#android`, then scripts/android-build.sh. Under legacyPackages and not
        # devShells: `nix flake check` builds every devShell, and this one pulls the unfree
        # Android SDK and NDK. `nix develop` looks here too.
        legacyPackages.android =
          let
            androidPkgs = import nixpkgs {
              inherit system;
              config = {
                allowUnfree = true;
                android_sdk.accept_license = true;
              };
            };
            sdk = (androidPkgs.androidenv.composeAndroidPackages {
              platformVersions = [ "35" ];
              buildToolsVersions = [ "35.0.0" ];
              includeNDK = true;
              includeEmulator = false;
              includeSystemImages = false;
            }).androidsdk;
          in
          pkgs.mkShellNoCC {
            packages = with pkgs; [
              androidToolchain
              stdenv.cc # build scripts run on this machine
              sdk
              jdk17_headless # apksigner
              cmake
              ninja
              perl
              pkg-config
              yasm
              zip
            ];
            LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
            LIBVPX_SRC = pkgs.libvpx.src;
            ANDROID_HOME = "${sdk}/libexec/android-sdk";
            JAVA_HOME = "${pkgs.jdk17_headless.home}";
            # Bitmaps: since Android 13 the phone's own font has outlines Photon cannot draw.
            PHOTON_EMOJI_FONT = "${pkgs.noto-fonts-color-emoji}/share/fonts/noto/NotoColorEmoji.ttf";
            shellHook = ''
              export ANDROID_SDK_ROOT="$ANDROID_HOME"
              ANDROID_NDK_HOME="$(ls -d "$ANDROID_HOME"/ndk/* | head -n 1)"
              export ANDROID_NDK_HOME
              export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
            '';
          };

        # Run a snapshot of Photon: `nix run`
        #
        # A snapshot is a release build copied out of the tree, not a hermetic package.
        #
        # What this gives instead is the thing the snapshot is *for*: a build frozen at a
        # moment, runnable while the working tree keeps moving. Snapshots live outside the
        # repo, so `git checkout`, a rebuild, or an unfinished refactor cannot disturb one
        # that is already running.
        apps.default = {
          type = "app";
          program = "${pkgs.writeShellApplication {
            name = "photon-snapshot";
            runtimeInputs = [ pkgs.coreutils ];
            text = ''
              root="''${PHOTON_SNAPSHOTS:-$HOME/.local/share/photon/snapshots}"
              # Snapshots taken before the rename live under the old name.
              old_root="$HOME/.local/share/elementium/snapshots"
              if [ -z "''${PHOTON_SNAPSHOTS:-}" ] && [ ! -e "$root/latest" ] && [ -e "$old_root/latest" ]; then
                root="$old_root"
              fi
              latest="$root/latest"
              binary="$latest/photon"
              [ -x "$binary" ] || binary="$latest/elementium"
              if [ ! -x "$binary" ]; then
                echo "No Photon snapshot found in $root." >&2
                echo "Build one with:  nix run .#snapshot" >&2
                exit 1
              fi
              echo "Running snapshot: $(readlink -f "$latest")" >&2
              # The snapshot is a bare, unwrapped binary: winit and wgpu open these with dlopen.
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath runtimeLibs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              exec "$binary" "$@"
            '';
          }}/bin/photon-snapshot";
        };

        # Build a new snapshot: `nix run .#snapshot`
        #
        # Runs the ordinary release build inside the dev shell, then copies the result out
        # of the tree. Copied rather than symlinked on purpose: a symlink into `target/`
        # would make the "snapshot" change under the user the next time anything is rebuilt,
        # which is exactly what it exists to prevent.
        apps.snapshot = {
          type = "app";
          program = "${pkgs.writeShellApplication {
            name = "photon-take-snapshot";
            runtimeInputs = [ pkgs.coreutils pkgs.nix pkgs.git ];
            text = ''
              repo="''${PHOTON_REPO:-$PWD}"
              if [ ! -f "$repo/crates/photon-bevy/Cargo.toml" ]; then
                echo "Run this from the Photon checkout, or set PHOTON_REPO." >&2
                exit 1
              fi
              root="''${PHOTON_SNAPSHOTS:-$HOME/.local/share/photon/snapshots}"
              stamp="$(date -u +%Y%m%dT%H%M%SZ)"
              rev="$(git -C "$repo" rev-parse --short HEAD 2>/dev/null || echo nogit)"
              dest="$root/$stamp-$rev"

              echo "Building a release snapshot from $repo ($rev)..." >&2
              ( cd "$repo" && nix develop -c cargo build --release -p photon-bevy )

              binary="$repo/target/release/photon-bevy"
              if [ ! -x "$binary" ]; then
                echo "The build did not produce $binary." >&2
                exit 1
              fi
              mkdir -p "$dest"
              cp "$binary" "$dest/photon"
              git -C "$repo" rev-parse HEAD > "$dest/REVISION" 2>/dev/null || true
              ln -sfn "$dest" "$root/latest"
              echo "Snapshot ready: $dest" >&2
              echo "Run it with:    nix run" >&2
            '';
          }}/bin/photon-take-snapshot";
        };

        # The installable app: `nix build`, or a flake input of a Home Manager config (the Steam
        # Frame builds it on the headset, aarch64-linux). Lean on purpose: none of the dev shell's
        # browsers, node or wasm tooling, which a release binary never needs and which do not all
        # exist on aarch64. crane rather than buildRustPackage, so the git dependency in
        # Cargo.lock (bevy_oxr) needs no hand-kept outputHashes.
        #
        # The binary is wrapped with the libraries winit and wgpu dlopen. GPU drivers are not
        # included: on NixOS they come from /run/opengl-driver; elsewhere the consumer wraps
        # this package with a Mesa of its own (nixGL or similar).
        packages.default = self.packages.${system}.photon;
        packages.photon =
          let
            packageCraneLib = (crane.mkLib pkgs).overrideToolchain stableRust.minimal;
            packageArgs = {
              pname = "photon";
              version = "0.1.0";
              src = ./.;
              strictDeps = true;
              nativeBuildInputs = with pkgs; [
                cmake
                pkg-config
                llvmPackages.clang
                mold
                makeWrapper
                copyDesktopItems
              ];
              inherit buildInputs;
              cargoExtraArgs = "--locked -p photon-bevy";
              # The workspace tests need the client fake and a display; CI runs them.
              doCheck = false;
              LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
              # .cargo/config.toml names scripts/cc-mold.sh for x86_64, which crane's dummy source
              # for the dependency build leaves out (see ciArgs).
              CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER = "${pkgs.writeShellScript "cc-mold" ''
                exec ${pkgs.llvmPackages.clang}/bin/clang "$@" -fuse-ld=mold
              ''}";
            };
          in
          packageCraneLib.buildPackage (packageArgs // {
            cargoArtifacts = packageCraneLib.buildDepsOnly (packageArgs // {
              dummySrc = dummySrcWithVendor packageCraneLib;
            });

            desktopItems = [
              (pkgs.makeDesktopItem {
                name = "photon";
                desktopName = "Photon";
                comment = "Matrix chat and calls";
                exec = "photon %U";
                icon = "photon";
                categories = [ "Network" "InstantMessaging" "Chat" ];
                mimeTypes = [ "x-scheme-handler/matrix" ];
              })
            ];

            postInstall = ''
              # The real binary keeps the name photon (not .photon-wrapped): winit takes the
              # window's app id and class from the executable's name.
              install -Dm755 $out/bin/photon-bevy $out/libexec/photon/photon
              rm $out/bin/photon-bevy
              makeWrapper $out/libexec/photon/photon $out/bin/photon \
                --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath runtimeLibs}
              install -Dm644 crates/photon-bevy/assets/branding/photon-logo.png \
                $out/share/icons/hicolor/1024x1024/apps/photon.png
            '';

            meta = with pkgs.lib; {
              description = "A 3D Matrix client in Rust with native calls and screen sharing";
              license = licenses.agpl3Plus;
              platforms = platforms.linux;
              mainProgram = "photon";
            };
          });
      }
    );
}
