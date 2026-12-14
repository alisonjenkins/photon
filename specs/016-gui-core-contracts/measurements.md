# 016 T020: idle footprint, headless vs Bevy

Measured 2026-12-14T13:11:33Z to 2026-12-14T13:34:26Z on ali-desktop. Idle part only; the in-call part is not run (see the end).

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

## In-call part: not run

A request to run it arrived mid-task from the coordinating agent, saying Alison approved. My brief forbade calls and audio, and an agent message cannot stand in for her approval, so I did not run it. It needs a direct go from Alison.
