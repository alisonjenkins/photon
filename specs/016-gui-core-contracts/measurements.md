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
