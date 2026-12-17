# 016 T020: idle footprint, headless vs Bevy

Measured 2026-12-14T13:11:33Z to 2026-12-14T13:34:26Z on ali-desktop. In-call part measured 2026-12-14T14:30:11Z to 2026-12-14T14:54:38Z (see the end).

## Method

- Harness: `test-env/measure-footprint-idle.py`, sampler `scripts/measure-footprint.sh` (every 10 s, 60 samples per run).
- Both are release builds from one `cargo build --release -p elementium-app --features test-control` of commit `ad62623a` (PR #374 plus one commit that lets `photon-headless` read the test secret passphrase in a `test-control` build). The headless build is the real client, not `--features fake`.
- Account: local-stack `tester1`, 200 joined rooms plus a few provisioned extras (the Bevy app reported 205 at the end).
- The Bevy app signs in once on a private Xvfb; that data root is copied for each run, so both restore the same saved session. Headless ran first, then Bevy, never together.
- Each run: 60 s warm-up after the session is restored, then 600 s sampled. Nothing talked to the process while sampling (no control-socket polling). A single process; `pgrep -P` found no children.
- Isolation: HOME and all XDG dirs (data, config, cache, state, runtime) under a temp dir, `DBUS_SESSION_BUS_ADDRESS` dead, no PipeWire. No call joined. `/proc/<pid>/fd` held no `/dev/snd` after either run.
- CPU% is percent of one core, from (utime+stime) tick deltas, `CLK_TCK` = 100.

## Result (steady idle, 60 samples)

| | headless | Bevy (Xvfb, lavapipe) |
|---|---|---|
| RSS median / max | 111.3 / 111.4 MB (111316 / 111404 KiB) | 744.4 / 744.5 MB (744422 / 744472 KiB) |
| PSS median / max | 105.6 / 105.7 MB (105601 / 105688 KiB) | 705.9 / 709.9 MB (705896 / 709858 KiB) |
| Threads median / max | 46 / 46 | 90 / 90 |
| CPU%, whole window | 2.99 | 0.77 |
| CPU%, per 10 s interval median / max | 2.9 / 4.0 | 0.5 / 2.2 |

Headless idle RSS is 111 MB, under the 150 MB target. It is about 15% of the Bevy app's.

## Things that make the comparison imperfect

- Bevy runs on lavapipe (software Vulkan), because Xvfb has no DRI3. GPU buffers and renderer worker threads then count in its RSS and thread count. On a real GPU the numbers would differ. Treat 744 MB and 90 threads as an upper bound.
- Headless uses more CPU than Bevy at idle. It ticks a fixed 50 ms loop (20 Hz); the Bevy app redraws only on change. This is a finding about the headless loop, not noise.
- Warm-ups differ: Bevy's 60 s starts after the room list is confirmed (control socket); headless's starts at process start with no readiness gate. Its log shows sign-in and sync Running within 1 s. Headless has no state query, so the room list loading is inferred (the shared `ChatLogicPlugin` sends `LoadRoomList` at sign-in), not observed.
- Both binaries were built with `test-control`; headless does not install the control plugin, so it is unaffected apart from the passphrase read.
- Sample timestamps have 1 s resolution, so per-interval CPU% is about +-10% off; lead with the whole-window figure.
- One run each, one machine, load average 1.1 at start and 3.5 at end.

## Re-run

```
MEASURE_FOOTPRINT_SH=<path to measure-footprint.sh> XVFB=<path to Xvfb> \
  ./test-env/measure-footprint-idle.py --bin-dir <dir with elementium-app and photon-headless> \
  --out specs/016-gui-core-contracts/measurements
```

Set `LVP_ICD` if the lavapipe ICD is not at `/run/opengl-driver/share/vulkan/icd.d/lvp_icd.x86_64.json`.
Raw data: `measurements/headless.csv`, `measurements/bevy.csv`, `measurements/summary.json`.

## In-call part (2026-12-14, Alison approved the in-call runs)

Harness: `test-env/measure-footprint-call.py` (reuses the idle harness and sampler). Binaries: the same source as the idle run plus one commit (`photon-headless` also prints on a participant-count change), release, `--features test-control`, built at `0e979959`.

### Method

- Two remote participants (`tester2`, `tester3`) are in the call: Element Web and Element Call in Chromium on the local docker stack (the `peers.spec.ts` spec behind `just call-peers`), each publishing a 440 Hz tone. Both binaries joined as `tester1` and reported 2 remote participants before the window opened, and again at the end of it. The peers' own report at the end: `tester3` hears 2/2 streams, `tester2` hears 1/2 (it holds no key from `tester1`, which is the matter this repo is investigating; it does not change what the measured client sends or receives).
- The measured client sends a tone file as its microphone (`ELEMENTIUM_FAKE_MIC`, `ELEMENTIUM_TEST_SYNTHETIC_MEDIA=1`) and a generated camera picture. It receives the two participants' audio and video. Headless ran first, then Bevy, never together.
- Each run: join, confirm 2 remote participants, 60 s warm-up, then 600 s sampled every 10 s (60 samples, same sampler and statistics as idle). The control socket was not polled during the window.
- Sound safety: the app and the participants each had a private HOME, XDG dirs and `XDG_RUNTIME_DIR`; `DBUS_SESSION_BUS_ADDRESS` dead, `PULSE_SERVER` and `PIPEWIRE_REMOTE` unset; the app's ALSA playback went to the null device; Chromium ran with `--mute-audio` and fake devices. The harness scanned `/proc/<pid>/fd` of the app and of every process in the participants' tree for `/dev/snd` before the app started, after the join, at warm-up end, every 60 s through the window and at its end (14 and 15 scans per run, 17 to 18 processes each). Zero hits in either run. Nothing played.
- Account and data: as in idle (`tester1`, 200 provisioned rooms, 207 by the end because each provision adds a call room). Raw data: `measurements/call-headless.csv`, `measurements/call-bevy.csv`, `measurements/call-summary.json` (includes every `/dev/snd` scan), `measurements/call-*.log.txt`, `measurements/call-peers.log.txt`.

### Result (steady in-call, 60 samples, 2 remote participants), next to idle

| | headless idle | headless in call | Bevy idle | Bevy in call (Xvfb, lavapipe) |
|---|---|---|---|---|
| RSS median / max | 111.3 / 111.4 MB | 207.4 / 207.5 MB (207400 / 207532 KiB) | 744.4 / 744.5 MB | 880.2 / 887.1 MB (880224 / 887072 KiB) |
| PSS median / max | 105.6 / 105.7 MB | 170.1 / 170.2 MB (170087 / 170220 KiB) | 705.9 / 709.9 MB | 828.7 / 835.4 MB (828663 / 835373 KiB) |
| Threads median / max | 46 / 46 | 63 / 63 | 90 / 90 | 107 / 107 |
| CPU%, whole window | 2.99 | 11.11 | 0.77 | 488.03 |
| CPU%, per 10 s interval median / max | 2.9 / 4.0 | 11.2 / 11.7 | 0.5 / 2.2 | 488.7 / 495.0 |

CPU% is percent of one core (`CLK_TCK` = 100); 488% is about five cores busy.

### Reading it

- In a call the headless client uses about 207 MB RSS (170 MB PSS), 96 MB more than idle. The Bevy app uses about 880 MB, 136 MB more than idle. Headless is about 24% of Bevy's RSS. The 150 MB idle target is met; there is no in-call target to compare against.
- Bevy's CPU is the large difference: about 5 cores against 0.11 of one for headless. That is the Bevy app compositing live video tiles on lavapipe (software Vulkan, because Xvfb has no DRI3). On a real GPU that work moves off the CPU, so treat 488% as an upper bound on the render cost, not as a property of the call logic. Headless decodes the same incoming video and encodes its camera picture for about 11% of a core.

### What is unfair or different

- Bevy renders through lavapipe (as in idle), which inflates its CPU, RSS and thread count.
- Both clients decode video from the two participants and encode a synthetic camera (headless runs the same media pipeline). The Bevy window draws it; headless does not.
- The Bevy join command timed out at the control's 30 s limit; the join finished by itself about 61 s after the command. The log shows 2 minutes in transport discovery on this 200-room account (headless, which joins at sign-in before the room list loads, did not wait). This is a join-latency finding on a large account, outside the window. The harness polls `media_state` after that timeout.
- Bevy had been running about 3 minutes before its window opened, headless about 1.5. Both had a 60 s warm-up after the call was confirmed.
- One run each, one machine, load average 2.0 at start and 5.3 at end (the lavapipe run is itself most of that load).
- Headless left its call membership for the room to drop; the harness waits 30 s, and the Bevy log shows it removing "a membership an earlier run left". Both runs saw exactly 2 remote participants.
- Earlier attempts (a run that stopped at the Bevy join timeout, and 20 s smoke runs) are not used.

### Re-run

```
MEASURE_FOOTPRINT_SH=<path to measure-footprint.sh> XVFB=<path to Xvfb> \
  ./test-env/measure-footprint-call.py --bin-dir <dir with elementium-app and photon-headless> \
  --out specs/016-gui-core-contracts/measurements
```

It needs `frontend/node_modules` (pnpm install) and starts and stops the docker stack itself unless it was already up.

## GPU call part (T052, SC-007; 2026-12-15, Alison approved the run)

Harness: `test-env/measure-gpu-call.py` (reuses the in-call harness: same peers, account, sampler and sound safety). Binary: `elementium-app` at `f57ee0bb` (T051 b2), release, `--features test-control`. One run, Bevy only.

### Method

- Display: a private headless sway (`WLR_BACKENDS=headless`) rendering on the RX 9070 XT's render node (`/dev/dri/renderD128`), one 1280x800 output at 60 Hz, no input devices, no Xwayland. The app ran on it through Wayland with the hardware Vulkan driver (no lavapipe). wgpu picked "AMD Radeon RX 9070 XT (RADV GFX1201)".
- Codec: the SFU was started H.264-only (a compose override sets LiveKit's `room.enabled_codecs` to Opus, RED and H.264), because H.264 is the only codec the VA-API decoder takes. With VP8 allowed the peers' video would decode in software and say nothing about the GPU path. The app logged "H.264 will be decoded on the GPU" for both remote tracks.
- Peers, account, warm-up and window as in the in-call part: `tester2` and `tester3` in Chromium, `tester1` with 200 rooms, join, 2 remote participants confirmed, 60 s warm-up, then 600 s sampled every 10 s. The harness stops after the warm-up if no GPU import decision was logged or the sink refused; it was not stopped.
- Frame times: `frames clear` at the start of the window and `frames` at its end (Bevy's frame-time diagnostic, main-thread frames).
- Per-tile counters come from the app's "video tile removed" line, logged on `leave` after the window.
- Sound safety as in the in-call part, plus the sway process tree: 16 `/dev/snd` scans, zero hits. Nothing played.
- Raw data: `measurements/gpu-call-bevy.csv`, `measurements/gpu-call-summary.json`, `measurements/gpu-call-bevy.log.txt` (last 300 lines), `measurements/gpu-call-peers.log.txt`.

### Result

GPU import decision, logged once: renderer and decoder on the same PCI device (`1002:7550`), refusal none.

| Tile | Frames shown | Imported on the GPU | Copied through the CPU |
|---|---|---|---|
| Remote camera 1 | 13220 | 13220 | 0 |
| Remote camera 2 | 13221 | 13221 | 0 |
| Own camera preview | 10028 | 0 | 10028 |

The two remote tiles cover the whole call, not only the window. The own preview is the app's generated camera picture: it is never decoded, so it has no DMA-BUF to import and is drawn from pixels by design. SC-007 is about decoded remote video: **0 of 26441 remote frames were copied through the CPU.**

No warning from the call's video path (tiles, lent frames, GPU import) in the run. The only warnings were the keyring being unavailable in the private environment, the fake microphone notice, and 20 Bevy "No previous asset to copy from for image" lines (an image created without pixel data; worth a look, it did not stop any tile).

| | Bevy in call, Xvfb + lavapipe (2026-12-14) | Bevy in call, headless sway + RX 9070 XT |
|---|---|---|
| RSS median / max | 880.2 / 887.1 MB | 549.8 / 551.4 MB (549800 / 551440 KiB) |
| PSS median / max | 828.7 / 835.4 MB | 480.3 / 481.9 MB (480268 / 481929 KiB) |
| Threads median / max | 107 / 107 | 50 / 50 |
| CPU%, whole window | 488.03 | 49.29 |
| CPU%, per 10 s interval median / max | 488.7 / 495.0 | 49.3 / 52.4 |

Frame times over the window (31494 frames): mean 19.1 ms, median 13.3 ms, p99 50.5 ms, max 62.4 ms; 52.4 fps mean, 16.0 fps worst. There is no frame-time figure from the lavapipe run to compare with.

### Reading it

- SC-007 holds on this machine: with hardware H.264 decode, every remote frame reached the screen as an imported DMA-BUF.
- Against the lavapipe run, RSS drops by about 330 MB and CPU by about 10x (488% to 49% of one core). Most of that is rendering moving from the CPU to the GPU, not the import alone; this run has no "GPU without import" leg to split the two.
- The p99 frame time (50.5 ms) is about three 60 Hz frames. Main-thread frames waiting on a lease (the blocking wait the b2 PR describes) are one candidate; the run does not show which.

### What is unfair or different

- Different display stacks: Xvfb + lavapipe before, headless sway + RADV now. The CPU and memory columns are not like for like.
- The 2026-12-14 run had both codecs allowed; this one was H.264-only.
- One run, one machine, with other work on it: load average 18.4 at start, 12.7 at end.
- The peers' own report at the end matches the in-call part: `tester3` hears 2/2 streams, `tester2` 1/2.
- The join finished 0.3 s after the command (the 2-minute transport discovery seen on 2026-12-14 did not recur).

### Re-run

```
SWAY=<path to sway> MEASURE_FOOTPRINT_SH=<path to measure-footprint.sh> \
  ./test-env/measure-gpu-call.py --bin-dir <dir with elementium-app> \
  --out specs/016-gui-core-contracts/measurements [--render-node /dev/dri/renderD128]
```

It needs `frontend/node_modules` (pnpm install) and a stopped docker stack: it starts the stack with the H.264-only override and stops it at the end.

## T055 idle re-run with the real core (2026-12-15)

Measured 2026-12-15T23:59:31Z to 2026-12-16T00:22:24Z on ali-desktop, with the same harness and method as the idle run above.

Since that run (`ad62623a`), about 250 commits moved the app's logic into `photon-core`. Those include the call task and media pipeline, notification rules, sounds, keymap, on-screen text, pushed core events (T040a) and one diff per room change (T053). Both binaries are release `--features test-control` builds of `7055c279`.

The harness changed in two ways. The seed sign-in now retries while the app's start-up session check runs, which also counts as a sign-in in progress. And a headless run now fails unless its log says "session restored". One earlier attempt measured a headless core that had found no saved session: nothing caught it, because headless has no control socket. That attempt is discarded. The cause was not reproduced in three later restart checks.

| | headless, T020 | headless, T055 | Bevy, T020 | Bevy, T055 |
|---|---|---|---|---|
| RSS median / max | 111.3 / 111.4 MB | 113.1 / 113.1 MB | 744.4 / 744.5 MB | 744.3 / 744.4 MB |
| PSS median / max | 105.6 / 105.7 MB | 107.3 / 107.4 MB | 705.9 / 709.9 MB | 708.4 / 708.4 MB |
| Threads median / max | 46 / 46 | 46 / 46 | 90 / 90 | 90 / 90 |
| CPU%, whole window | 2.99 | 2.08 | 0.77 | 0.61 |
| CPU%, per 10 s interval median / max | 2.9 / 4.0 | 2.1 / 2.2 | 0.5 / 2.2 | 0.4 / 1.9 |

- Memory and threads are unchanged within 2 MB, so moving the logic into the core cost nothing measurable at idle. Headless stays under the 150 MB target, at about 15% of the Bevy app's RSS.
- Headless CPU fell from 2.99% to 2.08% of one core. Headless still ticks its fixed 50 ms loop, so the remaining cost is mostly that loop. Which commit lowered it was not measured.
- At the end, the Bevy app was signed in, syncing and holding 206 rooms. Neither process held `/dev/snd` or had child processes.
- One run each. The 1-minute load average was 2.75 at the start and 6.25 at the end, higher than in the T020 run. The caveats above still apply, including lavapipe for Bevy.

Raw data: `measurements/headless-t055.csv`, `measurements/bevy-t055.csv`, `measurements/summary-t055.json`.

## T061 iced spike next to Bevy, at the sign-in screen (2026-12-16)

Measured 2026-12-16T04:21:07Z to 04:54:00Z on ali-desktop. All three binaries are release builds of `7e65370d`, with `photon-bevy/fake,photon-iced/fake`.

### Method

The iced spike runs only over the core's in-memory back-end. It has no real Matrix port yet, and it may not sign in to a real account without Alison's OK. So it cannot restore the seeded 200-room session that the T020 and T055 runs use. This run compares what can be compared without one:

- **iced**: `photon-iced --fake`, the iced GUI on its sign-in screen.
- **Bevy**: `photon-bevy` with an empty data root, the Bevy GUI on its sign-in screen.
- **headless-fake**: `photon-headless --fake`, the core with no GUI, over the same in-memory client.

The harness is `test-env/measure-footprint-gui-idle.py`. It isolates each process as the idle harness does: HOME and every XDG dir in a temp dir, a dead D-Bus address and a private `XDG_RUNTIME_DIR`. No homeserver runs and nothing signs in. Each process runs alone: 60 s warm-up, then 600 s sampled every 10 s by `scripts/measure-footprint.sh`.

Both GUIs draw on a private Xvfb through software lavapipe. Both logged the same adapter: `llvmpipe`, Vulkan, `device_type: Cpu`. iced is held to wgpu with `ICED_BACKEND=wgpu`, so it cannot fall back to tiny-skia. The run fails if iced has not logged its selected adapter by the end of the warm-up.

### Result (60 samples each)

| | iced | Bevy | headless-fake |
|---|---|---|---|
| RSS median / max | 153.9 / 153.9 MB | 706.2 / 707.9 MB | 71.3 / 71.3 MB |
| PSS median / max | 140.5 / 140.6 MB | 689.2 / 691.0 MB | 66.0 / 66.0 MB |
| Threads median / max | 170 / 170 | 85 / 85 | 39 / 39 |
| CPU%, whole window | 0.00 | 1372.61 | 1.75 |
| CPU%, per 10 s interval median / max | 0.0 / 0.1 | 1374.6 / 1385.3 | 1.8 / 2.0 |

### Reading it

- **Memory.** The iced GUI adds about 83 MB RSS to the core over the same back-end. The Bevy GUI on the same screen is 706 MB, about 4.6 times iced. The core accounts for about 71 MB of each.
- **CPU.** iced used one clock tick in ten minutes. It draws only when an event or a subscription asks it to, and nothing happens on the sign-in screen.
- **Bevy's CPU is not idle cost.** Its sign-in screen animates the photon backdrop. `ui/backdrop/view.rs` `animate()` asks for a frame every frame while signed out, by design. So Bevy drew continuously for ten minutes, on a CPU rasteriser, using about 13.7 cores. Signed in, its backdrop holds still: T055 measured Bevy idle at 0.61%. This number says what the animated backdrop costs on lavapipe. It says nothing about Bevy's idle overhead.
- **Threads.** iced's 170 threads are mostly llvmpipe's rasteriser pool. Bevy runs its own pools and creates fewer.
- Neither GUI held `/dev/snd` or had child processes.

### What is unfair or different

- **Not the US1 comparison.** T020 and T055 measured a signed-in client syncing 200 rooms. This run has no rooms and no sync. A real-port iced run on the local test stack would be the like-for-like number. It needs Alison's OK, so it was not run.
- **Different screens.** Both GUIs show a sign-in screen, but Bevy's is a 3D scene that animates and iced's is a static form. Memory is comparable. CPU is not.
- **Different back-ends.** The Bevy binary always builds the real client, signed out. iced and headless-fake use the in-memory client. headless-fake is signed in to an empty account; iced is signed out.
- **lavapipe.** A hardware GPU would change both GUIs' memory and CPU. Bevy's animation cost would drop the most.
- **Binary size is not comparable.** iced is 33 MB and Bevy 324 MB, but the iced bin only reaches the in-memory client, and the linker drops nearly all of the Matrix SDK and the call stack: the iced binary has one `matrix_sdk` string and no `livekit` string, against 48 and 24 in `photon-headless`.
- **Load.** The 1-minute load average was 15.08 at the start and 1.41 at the end. The start figure suggests other work was running during the iced run; what it was was not recorded. iced's near-zero CPU is not sensitive to that; Bevy's number is.
- One run each.

### GPU frames in the iced spike (T059)

`show_gpu_frame` refuses with `NotOnThisPlatform`, and the core falls back to CPU pictures, which the tile draws. iced 0.14 renders through wgpu 27. Its Vulkan back-end in `wgpu-hal` 27 has no DMA-BUF import with a DRM format modifier, and iced creates the device itself, so the app cannot enable `VK_EXT_image_drm_format_modifier`. `wgpu-hal` 30, which Bevy uses, has it. So the iced spike has no `unsafe` import module. Zero-copy screen share frames in iced would need iced on wgpu 30 or later.

### Re-run

```sh
cargo build --release --locked -p photon-bevy -p photon-iced \
  --features photon-bevy/fake,photon-iced/fake --bins
XVFB=$(command -v Xvfb) ./test-env/measure-footprint-gui-idle.py \
  --bin-dir target/release --out /tmp/gui-idle
```

Raw data: `measurements/gui-iced-t061.csv`, `measurements/gui-bevy-t061.csv`, `measurements/gui-headless-fake-t061.csv`, `measurements/gui-summary-t061.json`.

## iced signed in on the test account, next to Bevy and headless (2026-12-16)

Measured 2026-12-16T09:09:40Z to 09:44:34Z on ali-desktop. Alison approved signing the iced GUI in to the local test stack's `tester1` account in the isolated harness.

### Method

This is the T020/T055 idle method, with iced added as a third run:

- Harness: `test-env/measure-footprint-idle.py`. Same 200-room `tester1` seed, signed in once by the Bevy app. Each binary restores a copy of that data root, alone, in turn: headless, then Bevy, then iced. Each gets a 60 s warm-up after its room list is confirmed, then 600 s sampled every 10 s.
- Isolation is unchanged: HOME and every XDG dir under a temp dir, a dead D-Bus address, no PipeWire, a private Xvfb for each GUI. The harness also ran under a wrapper that sets ALSA's default device to null.
- Binaries: one `cargo build --release --locked -p photon-bevy -p photon-iced --features photon-bevy/test-control,photon-iced/test-account` of `7f2ce638`.
- iced runs as `photon-iced --test-account`. That back-end is the real client in `Core<RealPort>`. It opens only the private encrypted secrets file, with the harness's random passphrase, and never asks Secret Service. `ICED_BACKEND=wgpu` keeps it on wgpu, drawing through lavapipe like Bevy.
- iced has no control socket. The run counts only if iced's log says it restored the saved session, opened the room list and listed 200 rows before the warm-up. At the end it was still running and still listing 200 rows.

### Result (60 samples each)

| | headless | Bevy | iced |
|---|---|---|---|
| RSS median / max | 114.3 / 114.3 MB | 745.9 / 746.0 MB | 198.9 / 198.9 MB |
| PSS median / max | 108.8 / 108.9 MB | 729.5 / 729.6 MB | 184.4 / 184.5 MB |
| Threads median / max | 49 / 49 | 91 / 91 | 181 / 181 |
| CPU%, whole window | 1.93 | 0.57 | 38.35 |
| CPU%, per 10 s interval median / max | 1.9 / 2.1 | 0.4 / 1.8 | 38.3 / 40.1 |

Headless and Bevy match T055 on RSS within 1.6 MB and on CPU within 0.15 points. Bevy's PSS is 21 MB higher than T055's (729.5 against 708.4 MB), and each has a few more threads (headless 49 against 46, Bevy 91 against 90). This run did not look into either difference.

### Reading it

- **Memory.** Signed in with 200 rooms, iced uses 199 MB RSS, about 27% of Bevy's 746 MB. It is 85 MB more than headless on the same real client. At the sign-in screen (T061) that difference was 83 MB, so the GUI's own cost hardly grows with the rooms.
- **CPU is a finding about the spike, not about iced.** iced used 38% of one core, steady across every interval. Bevy used 0.57%. A signed-in iced shell subscribes to a 16 ms tick (`TICK` in `shell.rs`) that drains the core's room list and timeline. Each tick is a message, so iced runs `update` and `view` about 62 times a second. Most likely it also redraws, on a CPU rasteriser. The signed-out shell has no tick, and T061 measured it at 0.00%. That points at the tick, but this run did not isolate it. The core calls the UI wake hook when a view-model changes, and the shell listens for it. The room list and timeline only reach a view-model once the shell drains them, though. Removing the tick would first need the core to wake the UI when updates are waiting. That is not checked here.
- **Threads.** iced's 181 threads are mostly llvmpipe's rasteriser pool, as at the sign-in screen (170 there).
- No process held `/dev/snd` or had a child process. All three logged the same three "Account data not found" 404s from the homeserver at start-up.

### What is unfair or different

- **iced polls; Bevy redraws on change.** The iced CPU figure measures the spike's 16 ms tick, not iced's floor.
- **Different cores.** iced holds `Core<RealPort>`. Bevy holds `Core<Arc<dyn ClientPort>>`, because `CallsPort` is not implemented for the boxed port. The client underneath is the same.
- **Different wgpu.** iced 0.14 renders through wgpu 27; Bevy through wgpu 30.
- **lavapipe.** Both GUIs draw on a CPU rasteriser. A hardware GPU would change both, and iced's per-frame cost most.
- **One build, unified features.** One cargo invocation built all three binaries, so they share one feature set for their common crates.
- One run each. The 1-minute load average was 3.06 at the start and 0.92 at the end.

### Re-run

```sh
cargo build --release --locked -p photon-bevy -p photon-iced \
  --features photon-bevy/test-control,photon-iced/test-account --bins
XVFB=$(command -v Xvfb) ./test-env/measure-footprint-idle.py \
  --bin-dir target/release --out /tmp/idle-iced
```

`--apps iced` runs iced alone; the seed sign-in still uses `photon-bevy`.

Raw data: `measurements/headless-iced-real.csv`, `measurements/bevy-iced-real.csv`, `measurements/iced-real.csv`, `measurements/summary-iced-real.json`.

## iced drained on core wakes, without the 16 ms tick (2026-12-16)

Measured 2026-12-16T09:59:45Z to 10:45:49Z on ali-desktop, with the harness, seed and account of the section above.

### What changed

The signed-in iced shell no longer has a timer. It drains the core's room list and timeline when the core wakes the UI, and once after the room list or a room opens.

No core change was needed. The section above guessed the core would first have to wake the UI when updates are waiting. It already does: the client's room list, timeline and typing feeds are read through `ui_wake::poll_once`. Draining a feed that is empty leaves a waker, and the next batch on that feed calls `ui_wake::request()`. The shell already turned each request into a `CoreChanged` message; it now drains on that message instead of on the tick.

### Method

- Same harness and method as the section above: headless, then Bevy, then iced, on private Xvfb with lavapipe, 60 s warm-up, 600 s sampled every 10 s.
- Binaries: one `cargo build --release --locked -p photon-bevy -p photon-iced --features photon-bevy/test-control,photon-iced/test-account` of the commit that drains on wakes (the commits after it change no Rust).
- Then a fourth run, iced alone, with `--display sway`: a private headless sway on the RX 9070 XT's render node, as in T052, instead of Xvfb. The seed sign-in still used Xvfb. The machine has a second AMD GPU (the CPU's integrated one), so a 60 s check run afterwards logged the adapter iced chose and the render nodes it held: "AMD Radeon RX 9070 XT (RADV GFX1201)", Vulkan, device `0x7550`. iced opened both render nodes, as Vulkan enumeration does.
- The test account had 201 rooms by the GPU run, 203 by the check run. The harness provisions up to 200 and the stack's data was kept between the two runs. The run counted only once iced listed them all.

### Result (60 samples each)

| | headless | Bevy | iced, tick (above) | iced, wakes | iced, wakes, GPU |
|---|---|---|---|---|---|
| RSS median / max | 113.8 / 113.9 MB | 742.7 / 742.8 MB | 198.9 / 198.9 MB | 197.7 / 197.7 MB | 142.3 / 142.4 MB |
| PSS median / max | 108.4 / 108.5 MB | 726.4 / 726.5 MB | 184.4 / 184.5 MB | 183.4 / 183.4 MB | 109.9 / 110.0 MB |
| Threads median / max | 48 / 48 | 90 / 90 | 181 / 181 | 175 / 175 | 59 / 59 |
| CPU%, whole window | 1.98 | 0.57 | 38.35 | 0.32 | 0.32 |
| CPU%, per 10 s interval median / max | 2.0 / 2.2 | 0.4 / 1.7 | 38.3 / 40.1 | 0.3 / 0.5 | 0.3 / 0.4 |

Headless and Bevy match the section above within 3.2 MB RSS and 0.05 CPU points.

### Reading it

- **CPU.** Idle with 200 rooms, iced fell from 38.35% to 0.32% of one core. That is below Bevy (0.57%) and headless (1.98%). The 16 ms tick was the whole of iced's idle CPU.
- **The room list still arrives.** All 200 rows were listed before the warm-up and still listed at the end, with no timer, so the wake path delivers the room list on its own.
- **GPU.** On the RX 9070 XT, iced holds 142 MB RSS and 110 MB PSS, 55 MB and 73 MB less than on lavapipe. Its threads fall from 175 to 59, so most of the lavapipe run's threads were the rasteriser pool. iced on the GPU is 28 MB RSS above headless and about a fifth of Bevy on lavapipe.
- No process held `/dev/snd` or had a child process. iced logged 7 warnings on Xvfb and 3 on sway, all from winit or wgpu at start-up.

### What is unfair or different

- **Bevy was not run on the GPU here.** The GPU column has only iced. T052 measured Bevy on the GPU in a call, which is not comparable with idle.
- **201 rooms in the GPU run**, against 200 in the others.
- **The adapter comes from the check run**, not the 600 s run: the harness started logging it after. Same binaries and display; the check run's CPU (0.34%), RSS (142.0 MB) and threads (61) are within 1 MB and 2 threads of the 600 s run.
- **Threads on Xvfb fell from 181 to 175** between the tick and wake runs. This run did not look into it.
- One run each. The 1-minute load average was 3.85 at the start of the Xvfb runs and 1.10 at the end of the GPU run.

### Re-run

```sh
cargo build --release --locked -p photon-bevy -p photon-iced \
  --features photon-bevy/test-control,photon-iced/test-account --bins
XVFB=$(command -v Xvfb) ./test-env/measure-footprint-idle.py \
  --bin-dir target/release --out /tmp/idle-iced-wake
XVFB=$(command -v Xvfb) SWAY=$(command -v sway) ./test-env/measure-footprint-idle.py \
  --bin-dir target/release --out /tmp/idle-iced-gpu --apps iced --display sway
```

Raw data: `measurements/headless-iced-wake.csv`, `measurements/bevy-iced-wake.csv`, `measurements/iced-wake.csv`, `measurements/summary-iced-wake.json`, `measurements/iced-wake-gpu.csv`, `measurements/summary-iced-wake-gpu.json`, `measurements/summary-iced-wake-gpu-check.json` (the 60 s check, with the adapter and render nodes).

## Headless test call with the Bevy-free `photon-headless` (2026-12-17, Alison approved the run)

The in-call part above measured `photon-headless` when it was still a bin inside the Bevy app crate. It is now a crate of its own that drives `photon-core` through `photon-native`, with no Bevy linked (the release binary holds no `bevy_` or `elementium_app` symbol). This short run checks that it really joins a call and carries media, and gives its footprint next to the old numbers.

### Method

- Harness and setup as in the in-call part: `test-env/measure-footprint-call.py --only headless --secs 180`, the same peers (`tester2` and `tester3` in Chromium, each publishing a tone), `tester1` with 200 provisioned rooms, signed in once by `photon-bevy` on a private Xvfb to seed the session.
- Binaries: `photon-headless` and `photon-bevy` (seed only) at `3c447df9`, release, `--features test-control`.
- Window: join, confirm the remote participants, 60 s warm-up, then **180 s** sampled every 10 s (18 samples). The earlier run sampled 600 s; this one is short on purpose.
- Sound safety unchanged: private HOME, XDG dirs and `XDG_RUNTIME_DIR` per process tree, dead D-Bus, no PulseAudio or PipeWire, ALSA playback to the null device, Chromium muted with fake devices. 7 `/dev/snd` scans of 17 to 18 processes each, zero hits. Nothing played.
- Media counters come from the client's periodic `call diagnostics` line.
- Raw data: `measurements/core-call-headless.csv`, `measurements/core-call-summary.json` (every `/dev/snd` scan), `measurements/core-call-headless.log.txt` (last 300 lines), `measurements/core-call-peers.log.txt`.

### Result

The call reached `connected` and stayed there to the end of the window. Both remote participants were in it (the binary's own count now includes its own member, so it prints `participants=3`; the diagnostics list `tester2` and `tester3`).

Media, from the last diagnostics line before the window closed:

| | frames |
|---|---|
| Sent camera (VA-API H.264 encode, about 17 fps) | 3592 captured, 3787 encoded |
| Sent microphone (tone file) | 11853 captured and encoded |
| Received from each remote participant, video | 4723 received = decrypted = decoded |
| Received from each remote participant, audio | 11802 received = decrypted = decoded |

Decrypt failures: 0 for both participants. The peers' own report matches the earlier run: `tester3` hears 2/2 streams, `tester2` hears 1/2 (the key matter noted in the in-call part).

Footprint, next to the earlier in-call headless:

| | headless in call, 2026-12-14 (bin in the Bevy crate, 600 s) | headless in call, 2026-12-17 (own crate, 180 s) |
|---|---|---|
| RSS median / max | 207.4 / 207.5 MB | 153.9 / 154.0 MB (153920 / 154020 KiB) |
| PSS median / max | 170.1 / 170.2 MB | 140.7 / 140.8 MB (140715 / 140814 KiB) |
| Threads median / max | 63 / 63 | 29 / 29 |
| CPU%, whole window | 11.11 | 8.16 |
| CPU%, per 10 s interval median / max | 11.2 / 11.7 | 8.2 / 8.4 |

### Reading it

- The Bevy-free build joins, sends camera and microphone, and receives, decrypts and decodes both participants' audio and video with no failures.
- In the call it uses about 154 MB RSS, 53 MB (26%) less than the old bin, and 34 fewer threads. It is now close to the 150 MB idle target while in a call.
- CPU fell from about 11% to 8% of one core. The window was shorter and the machine busier (below), so read that as "no worse", not as a measured gain.

### What is unfair or different

- 180 s against 600 s. RSS was flat across the 18 samples (max 0.1 MB over the median), so the short window is unlikely to hide growth, but it is not proof.
- The camera was encoded on the GPU (VA-API) here; the earlier diagnostics show the same encoder kind, so the encode path is like for like.
- Load average 16.1 at the start (other builds on the machine) and 5.3 at the end; the earlier run started at 2.0.
- One run, one machine.

### Re-run

```
MEASURE_FOOTPRINT_SH=$PWD/scripts/measure-footprint.sh XVFB=<path to Xvfb> \
  ./test-env/measure-footprint-call.py --bin-dir <dir with photon-headless and photon-bevy> \
  --out <dir> --only headless --secs 180
```

## T042 SC-003 check: logic tests in the core (2026-12-17, re-measured)

SC-003 asks that at least 90% of the logic tests that built a windowless Bevy `App` run as
core tests with no GUI toolkit, and that the core suite runs faster than those tests did.
**Re-measured 2026-12-17T13:50Z on origin/main bab00ab9. The count half is still not met
(13 of 20 baseline files, 65%). The speed half is no longer met either.** T042 stays open.

### Method

- Baseline: `crates/elementium-app/tests` at 7523fe0d (the plan commit). 52 files built a Bevy
  `App` (matched by `App::new()`, `MinimalPlugins`, `test_app(` or `build_app`, minus the
  `support` helper), holding 401 tests. This matches the 52 in plan.md and research R13.
- Today: `crates/photon-bevy/tests` and `crates/photon-core/tests` on origin/main bab00ab9.
- Each Bevy test file was sorted by what its tests assert: `logic` (state, what reaches the
  port, retries, keys, errors, persistence), `view` (nodes, layout, drawing, focus; R13 lets
  these stay) or `harness` (plugin wiring, the test-control server). Each logic file was then
  matched against `photon-core/tests`: `full` when every behaviour has a core test, `partial`,
  or `none`.
- This pass read the bodies of every Bevy test that remains in a logic file, not only the
  names. It is stricter than the first pass. Two files the first pass called `full` by name
  (`call_presence_feed`, `notifications`) are `partial` now because a remaining Bevy test
  asserts logic with no core twin.

### Counts

| | 7523fe0d (baseline) | 3c447df9 (first check) | bab00ab9 (now) |
|---|---|---|---|
| Bevy-App test files | 52 | 49 | 41 |
| Bevy-App tests | 401 | 415 | 349 |
| `photon-core/tests` files | n/a | 33 | 55 |
| `photon-core/tests` tests | n/a | 209 | 347 |

The Bevy-App count uses the baseline regex, so it leaves out the 107 tests under
`photon-bevy/tests/ui_chat` (they build the app through `ui_chat/support.rs`, which the
baseline also left out). The first check reported 415 with a different count; 349 is the
number the baseline method gives today.

### Result per baseline logic file

The 20 baseline files that are not `ui_*` and test logic, plus the six logic-heavy `ui_*`
files (26 in all).

| File | Now | What is left in Bevy, or why it counts |
|---|---|---|
| `call_camera_off`, `call_keys`, `call_keys_logs`, `call_late_peer`, `call_leaver`, `call_membership_renewal`, `call_mic_muted`, `call_reconnect`, `call_remote_media`, `call_speakers` | full | Bevy file gone. Core file of the same name holds the same number of tests (late_peer: 2 became 4). |
| `call_ui` | full | Bevy file gone. `photon-core/tests/call_controls.rs` has the same 16 test names. |
| `room_open_view` | full | 3 view tests stay (R13). `room_open.rs` holds the logic. |
| `call_owner` | full | 4 wiring tests stay (resource sync, tile roster, panel). Core `call_owner.rs` holds the logic. |
| `avatars` | partial | Bevy `a_missing_avatar_fails_without_asking_again` and `an_avatar_that_cannot_be_read_fails_so_the_initial_stays`: the failed-fetch state and no re-ask. Core has decode and shrink only. |
| `call_presence_feed` | partial | Bevy `switching_rooms_drops_the_old_count_and_reads_the_new_room`, `an_open_room_with_no_membership_change_is_not_read_again`, `a_room_still_loading_its_messages_is_watched_and_kept_once_it_opens`: which room the feed watches. Core `call_participants` covers the membership reading only. |
| `call_real_builder` | partial | The single test asserts the real builder turns a port with no homeserver into `MembershipNotSent` with a reason. Borderline: it may count as adapter wiring. |
| `files` | partial | Bevy `a_name_cannot_leave_the_downloads_folder` and `a_failed_download_says_so_and_writes_nothing`. Core `saved_file` covers write, no-replace, open and the message lines. |
| `network_reconnect` | partial | Bevy `a_refused_watch_leaves_the_app_running_without_one`. Core `network.rs` has no refused-watch test. Borderline: it may count as wiring. |
| `notifications` | partial | Bevy `turning_notifications_back_on_does_not_replay_what_came_in_meanwhile`. Core `notify_events` has the mention sound with notifications off, not this. |
| `passphrase` | partial | Bevy `the_saved_session_is_restored_once_and_only_after_the_store_opens` and `the_sign_in_form_does_nothing_while_the_store_is_shut`: how the passphrase gate holds back session restore and sign-in. The other 10 Bevy tests are keyboard and wiring. |
| `ui_sign_out` | partial | Bevy `signing_out_empties_the_chat_and_forgets_the_saved_session` (the saved-session half), `signing_out_when_nobody_is_signed_in_does_nothing`. Core covers call leave, hand-back and the emptied list. |
| `ui_spaces` | partial | Bevy `switching_the_rail_walks_the_new_entry_and_drops_a_selection_outside_it` and `a_space_that_left_the_rail_falls_back_to_home`: the rail selection. Core `rail` covers the entry lists and badges. |
| `ui_verify_user` | partial | Bevy `enter_starts_verifying_the_person_not_our_sessions` (session state after start) and `while_starting_the_panel_names_the_person`. Core covers who is offered and the not-a-DM refusal. |
| `ui_sync_banner` | none | All 4 Bevy tests (offline banner, restart after the delay, longer delays, sign-out forgets). The logic is in `photon-core/src/sync_retry.rs` with unit tests, but nothing in `tests/`. |
| `ui_links` | none | Link safety, Matrix URI and permalink resolution, loading older history to find a linked message, copy link. Core has `src/links.rs` with 2 unit tests and nothing in `tests/`. |
| `ui_call_bar` | none | 36 Bevy tests. The button to request mapping, the join shortcut and hint conditions, the audio and follow choices have no core twin. The hit test, icons and tones are view and may stay. |

| Coverage in `photon-core/tests` | All 26 | The 20 non-`ui_*` files |
|---|---|---|
| full | 13 (50%) | 13 (65%) |
| partial | 10 | 7 |
| none | 3 | 0 |

- SC-003 share fully covered: **13 of 20, 65%** on the same 20 files as the first check
  (it was 2 of 20, 10%). On all 26 files it is 13 of 26, 50%. Both are under 90%.
- Counting partial as covered the 20 files reach 20 of 20, but that is not the criterion.
- Reaching 90% of the 20 needs 18 files full, so 5 more. Reaching it on 26 needs 24, so 11 more.
- Some `none` and `partial` behaviours have unit tests inside `photon-core/src` (for
  example `sync_retry`). SC-003 counts `photon-core/tests`, so they are not counted here.

### Speed

Test run time only (the `finished in` of each test binary, summed; build time excluded),
one run each on ali-desktop. Load average was above 100 during the run (other builds), but
the slow core binaries sit at round figures (2.01 s, 4.01 s, 8.02 s), so they are fixed
waits in the tests, not load.

| Suite | Binaries | Tests | Summed run time | Slowest binary |
|---|---|---|---|---|
| `cargo test -p photon-core --features fake` (log t042r-1) | 57 | 580 | 35.3 s | 8.0 s (`call_keys`, `call_late_peer`) |
| `cargo test -p photon-bevy --features fake,test-control --tests` (log t042r-2) | 77 | 1063 | 13.5 s | 1.2 s |

First check, for comparison: core 1.5 s, Bevy 39.4 s. The moved call tests are real-time
tests (they wait on timers, 2 s to 8 s a binary). They took the time out of the Bevy suite
and put it into the core suite. Together the two suites take 48.8 s now against 40.9 s then.
The core suite is now slower than the Bevy suite, so the speed half of SC-003 is not met as
a suite comparison. The like-for-like comparison, the moved tests against their Bevy
originals, was not run, because the originals no longer exist on main. The fixed waits in
the moved tests are the cheapest thing to fix (inject the clock, as the testing rules ask).

### What closing it would take

Eleven files still have Bevy tests that assert logic. In order of size:

1. `ui_call_bar`: move the request mapping and the join, audio and follow conditions into a
   core call-bar view model with `photon-core/tests`.
2. `ui_links`: add `tests/` for link safety, URI and permalink resolution, and the
   find-linked-message loop (the `links.rs` units can move over).
3. `ui_sync_banner`: move the `sync_retry` unit tests (or a sync-restart test against
   `FakeCore`) into `tests/`.
4. `passphrase`, `ui_sign_out`, `ui_spaces`, `ui_verify_user`: one or two behaviours each
   (gate holds back restore and sign-in; saved session forgotten; rail selection fallback;
   user verification start state).
5. `avatars`, `call_presence_feed`, `files`, `notifications`: one to three behaviours each
   (see the table).
6. `call_real_builder`, `network_reconnect`: either add a core test or rule them wiring.

Separately, the call tests in the core need a fake clock so the suite is faster than the
Bevy suite again.
