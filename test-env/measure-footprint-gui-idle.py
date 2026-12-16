#!/usr/bin/env python3
"""Idle footprint of the iced spike next to the Bevy GUI and the headless core (spec 016 T061).

The iced spike runs only over the in-memory back-end until Alison approves a real account,
so it cannot restore the seeded 200-room session that measure-footprint-idle.py uses. This
compares what can be compared without one:

    iced           photon-iced --fake: the iced GUI on the sign-in screen
    bevy           photon-bevy with an empty data root: the Bevy GUI on the sign-in screen
    headless-fake  photon-headless --fake: the core over the same in-memory client, signed
                   in to an account with no rooms, no GUI

Both GUIs draw on a private Xvfb through software lavapipe, as in the idle harness, and iced
is held to its wgpu renderer (ICED_BACKEND=wgpu) so a missing adapter fails the run instead
of falling back to tiny-skia. Each runs alone: 60 s warm-up, then --secs seconds sampled by
scripts/measure-footprint.sh every 10 s. No homeserver is started; nothing signs in anywhere.

    ./test-env/measure-footprint-gui-idle.py --bin-dir DIR --out DIR [--secs 600]

DIR holds photon-iced and photon-headless built with their `fake` feature, and photon-bevy.

Isolation as in measure-footprint-idle.py: HOME and every XDG dir under a temp dir, a dead
DBUS_SESSION_BUS_ADDRESS, a private XDG_RUNTIME_DIR (no PipeWire, so nothing can play sound).

Output: <out>/gui-<name>.csv per run, <out>/gui-<name>.log.txt (the first and last lines each
process logged) and <out>/gui-summary.json.
"""
import argparse
import importlib.util
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("idle", HERE / "measure-footprint-idle.py")
idle = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(idle)
log = idle.log

# What each process must have logged by the end of its warm-up, so a run that silently came
# up in another state (no window, another renderer, signed out) is not measured as idle.
RUNS = (
    ("iced", "photon-iced", ["--fake"], True, "Selected: AdapterInfo"),
    ("bevy", "photon-bevy", [], True, None),
    ("headless-fake", "photon-headless", ["--fake"], False, None),
)


def measure(name, binary, args, display, ready, base_env, work, out, secs, passphrase):
    root = work / name
    root.mkdir(parents=True)
    env = idle.private_env(base_env, root, passphrase)
    env["RUST_LOG"] = "info,iced_wgpu=info"
    xvfb = idle.Xvfb(root) if display else None
    if xvfb:
        env["DISPLAY"] = xvfb.display
        env["ICED_BACKEND"] = "wgpu"
    logf = open(root / f"{name}.log", "wb")
    proc = subprocess.Popen([str(binary), *args], env=env, stdout=logf, stderr=subprocess.STDOUT)
    try:
        started = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        log(event="warmup", name=name, secs=idle.WARMUP_S)
        time.sleep(idle.WARMUP_S)
        if proc.poll() is not None:
            raise RuntimeError(f"{name} exited early with {proc.returncode}; see {root / name}.log")
        text = (root / f"{name}.log").read_text(errors="replace")
        if ready and ready not in text:
            raise RuntimeError(f"{name} never logged {ready!r}; see {root / name}.log")
        csv = out / f"gui-{name}.csv"
        with open(csv, "w") as f:
            res = subprocess.run([str(idle.SAMPLER), str(proc.pid), str(secs)], stdout=f,
                                 env=dict(os.environ, MEASURE_INTERVAL="10"))
        if res.returncode != 0:
            raise RuntimeError(f"sampler failed for {name}: {res.returncode}")
        lines = (root / f"{name}.log").read_text(errors="replace").splitlines()
        # The head says which adapter each GUI drew with; the tail, how the run ended.
        kept = lines if len(lines) <= 300 else [*lines[:100], "[...]", *lines[-200:]]
        (out / f"gui-{name}.log.txt").write_text("\n".join(kept) + "\n")
        children = subprocess.run(["pgrep", "-P", str(proc.pid)], capture_output=True,
                                  text=True).stdout.split()
        return {"started_utc": started, "dev_snd_fds": idle.snd_fds(proc.pid),
                "child_pids": children, **idle.summarise(csv, os.sysconf("SC_CLK_TCK"))}
    finally:
        idle.stop(proc, logf)
        if xvfb:
            xvfb.stop()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--bin-dir", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--secs", type=int, default=600)
    args = ap.parse_args()
    bins = Path(args.bin_dir)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="footprint-gui-idle-"))
    try:
        base = idle.dev_shell_env()
        result = {"measured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                  "secs": args.secs, "clk_tck": os.sysconf("SC_CLK_TCK"), "interval_s": 10,
                  "warmup_s": idle.WARMUP_S, "loadavg_1m_start": round(os.getloadavg()[0], 2)}
        for name, binary, bin_args, display, ready in RUNS:
            log(event="measure", name=name)
            result[name] = measure(name, bins / binary, bin_args, display, ready, base, work,
                                   out, args.secs, secrets.token_urlsafe(24))
        result["loadavg_1m_end"] = round(os.getloadavg()[0], 2)
        (out / "gui-summary.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result, indent=2))
    except BaseException:
        for logfile in work.glob("*/*.log"):
            shutil.copy(logfile, out / f"failed-gui-{logfile.parent.name}-{logfile.name}")
        raise
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
