#!/usr/bin/env python3
"""Idle footprint of `photon-headless` against the Bevy `elementium-app` (spec 016 T020, idle part).

Both release binaries are signed in to the same local-stack account (200 joined rooms by
default), with the session restored from a copy of one seeded data root, sync running, and
nobody touching them. Each runs one after the other for --secs seconds, sampled with
scripts/measure-footprint.sh (RSS, PSS, threads, CPU ticks every MEASURE_INTERVAL s).

    ./test-env/measure-footprint-idle.py --bin-dir DIR --out DIR [--secs 600] [--rooms 200]

DIR holds elementium-app and photon-headless, both built with `--features test-control`
(the headless binary reads the test secret passphrase only in such a build).

Isolation, as in measure-us1.py: HOME and every XDG dir (data, config, cache, state, runtime)
sit under a temp dir, DBUS_SESSION_BUS_ADDRESS points at a dead path, so the user's data and
Secret Service are never touched. A private XDG_RUNTIME_DIR means no PipeWire: nothing can
play sound. The Bevy app gets a private Xvfb; the headless one gets no display. No call is
joined. During each window /proc/<pid>/fd is checked for /dev/snd and the sampler is the
only thing talking to the process; the control socket is not polled while sampling.

Output: <out>/<name>.csv per run and <out>/summary.json (median and max per column, CPU%).
No password or token is printed or written.
"""
import argparse
import importlib.util
import json
import os
import secrets
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SAMPLER = Path(os.environ.get("MEASURE_FOOTPRINT_SH", ROOT / "scripts" / "measure-footprint.sh"))
XVFB = os.environ.get("XVFB", "Xvfb")
WARMUP_S = 60

_spec = importlib.util.spec_from_file_location("measure_us1", HERE / "measure-us1.py")
us1 = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(us1)
log = us1.log


def dev_shell_env():
    """The nix dev shell's environment, so the binaries find their libraries and Vulkan ICD."""
    out = subprocess.run(
        ["nix", "develop", "--command", "env", "-0"], cwd=ROOT, check=True, capture_output=True
    ).stdout
    env = {}
    for item in out.split(b"\0"):
        key, sep, value = item.decode(errors="replace").partition("=")
        if sep:
            env[key] = value
    return env


def private_env(base, root, passphrase):
    """A copy of `base` whose every user-data location is under `root`."""
    env = dict(base)
    for var in ("WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS",
                "XDG_SESSION_ID", "PIPEWIRE_RUNTIME_DIR", "PULSE_SERVER", "PULSE_RUNTIME_PATH"):
        env.pop(var, None)
    dirs = {name: root / name for name in ("home", "data", "config", "cache", "state", "run")}
    for d in dirs.values():
        d.mkdir(parents=True, exist_ok=True)
    dirs["run"].chmod(0o700)
    env.update(
        HOME=str(dirs["home"]),
        XDG_DATA_HOME=str(dirs["data"]),
        XDG_CONFIG_HOME=str(dirs["config"]),
        XDG_CACHE_HOME=str(dirs["cache"]),
        XDG_STATE_HOME=str(dirs["state"]),
        XDG_RUNTIME_DIR=str(dirs["run"]),
        DBUS_SESSION_BUS_ADDRESS=f"unix:path={root}/no-bus",
        ELEMENTIUM_TEST_SECRET_PASSPHRASE=passphrase,
        XDG_SESSION_TYPE="x11",
        # Xvfb has no DRI3, so a hardware Vulkan driver cannot present to it: software lavapipe.
        VK_ICD_FILENAMES=os.environ.get("LVP_ICD", "/run/opengl-driver/share/vulkan/icd.d/lvp_icd.x86_64.json"),
    )
    return env


class Xvfb:
    def __init__(self, root):
        r, w = os.pipe()
        self.proc = subprocess.Popen(
            [XVFB, "-displayfd", str(w), "-screen", "0", "1280x800x24", "-nolisten", "tcp"],
            pass_fds=(w,), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        os.close(w)
        with os.fdopen(r) as f:
            self.display = ":" + f.readline().strip()

    def stop(self):
        self.proc.terminate()
        self.proc.wait(10)


def start(binary, env, root, tag, control=None):
    """Launch one binary; `control` is (port, token) for the Bevy app."""
    env = dict(env)
    if control:
        env["ELEMENTIUM_TEST_CONTROL_ADDR"] = f"127.0.0.1:{control[0]}"
        env["ELEMENTIUM_TEST_CONTROL_TOKEN"] = control[1]
    logf = open(root / f"{tag}.log", "wb")
    proc = subprocess.Popen([str(binary)], env=env, stdout=logf, stderr=subprocess.STDOUT)
    return proc, logf


def stop(proc, logf):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(15)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
    logf.close()


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def connect(proc, port, token, timeout=60):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError("app exited before listening")
        try:
            sock = socket.create_connection(("127.0.0.1", port), timeout=1)
            sock.settimeout(180)
            return sock, sock.makefile("rb")
        except OSError:
            time.sleep(0.05)
    raise RuntimeError("control socket never came up")


def command(sock, reader, token, cmd, **fields):
    sock.sendall((json.dumps({"token": token, "cmd": cmd, **fields}) + "\n").encode())
    reply = json.loads(reader.readline())
    if not reply.get("ok"):
        raise RuntimeError(f"{cmd} failed: {reply.get('error')}")
    return reply


def sign_in(sock, reader, token, limit=60, **fields):
    """Sign in, retrying while the app still checks for a saved session at start-up: that
    check counts as a sign-in in progress, and the control socket is up before it starts."""
    deadline = time.monotonic() + limit
    while True:
        try:
            return command(sock, reader, token, "sign_in", **fields)
        except RuntimeError as e:
            if "already in progress" not in str(e) or time.monotonic() > deadline:
                raise
            time.sleep(0.2)


def wait_rooms(sock, reader, token, want, limit=120):
    deadline = time.monotonic() + limit
    while time.monotonic() < deadline:
        t = time.monotonic()
        st = command(sock, reader, token, "state")
        log(event="state", took_s=round(time.monotonic() - t, 2), sync=st["sync"], rooms=len(st["rooms"]))
        if st["sync"] == "ready" and len(st["rooms"]) >= want:
            return len(st["rooms"])
        time.sleep(0.5)
    raise RuntimeError("room list never reached the wanted size")


def snd_fds(pid):
    found = []
    for fd in Path(f"/proc/{pid}/fd").iterdir():
        try:
            if "/dev/snd" in os.readlink(fd):
                found.append(str(fd))
        except OSError:
            pass
    return found


def read_csv(path):
    rows = [line.split(",") for line in path.read_text().splitlines()[1:] if line]
    return rows


def summarise(path, clk_tck):
    rows = read_csv(path)
    col = lambda i: [int(r[i]) for r in rows]
    ticks = [a + b for a, b in zip(col(4), col(5))]
    times = [time.mktime(time.strptime(r[0], "%Y-%m-%dT%H:%M:%SZ")) for r in rows]
    # CPU% of one core over each sampling interval, from tick deltas.
    cpu = [100.0 * (ticks[i] - ticks[i - 1]) / clk_tck / (times[i] - times[i - 1])
           for i in range(1, len(rows)) if times[i] > times[i - 1]]
    whole = 100.0 * (ticks[-1] - ticks[0]) / clk_tck / (times[-1] - times[0])
    out = {"samples": len(rows), "first_utc": rows[0][0], "last_utc": rows[-1][0],
           "cpu_pct_whole_window": round(whole, 2)}
    for name, i in (("rss_kb", 1), ("pss_kb", 2), ("threads", 3)):
        v = col(i)
        out[name] = {"median": statistics.median(v), "max": max(v)}
    out["cpu_pct_interval"] = {"median": round(statistics.median(cpu), 2), "max": round(max(cpu), 2)}
    return out


def measure(name, binary, base_env, seed, work, out, secs, passphrase, rooms, bevy):
    root = work / name
    shutil.rmtree(root, ignore_errors=True)
    shutil.copytree(seed, root, symlinks=True)
    env = private_env(base_env, root, passphrase)
    xvfb = Xvfb(root) if bevy else None
    control = (free_port(), secrets.token_urlsafe(24)) if bevy else None
    if xvfb:
        env["DISPLAY"] = xvfb.display
    proc, logf = start(binary, env, root, name, control)
    sock = reader = None
    try:
        started = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        if bevy:
            sock, reader = connect(proc, *control)
            got = wait_rooms(sock, reader, control[1], rooms)
            log(event="restored", name=name, rooms=got)
        log(event="warmup", name=name, secs=WARMUP_S)
        time.sleep(WARMUP_S)
        if proc.poll() is not None:
            raise RuntimeError(f"{name} exited early with {proc.returncode}")
        if not bevy and "session restored" not in (root / f"{name}.log").read_text(errors="replace"):
            # Without a control socket the log is the only sign that the headless core
            # restored the seeded session; a signed-out core would measure as idle too.
            raise RuntimeError(f"{name} did not restore the seeded session; see {root / name}.log")
        csv =out / f"{name}.csv"
        with open(csv, "w") as f:
            res = subprocess.run([str(SAMPLER), str(proc.pid), str(secs)], stdout=f,
                                 env=dict(os.environ, MEASURE_INTERVAL="10"))
        if res.returncode != 0:
            raise RuntimeError(f"sampler failed for {name}: {res.returncode}")
        lines = [l for l in (root / f"{name}.log").read_text(errors="replace").splitlines()
                 if "No previous asset" not in l and "Room is unknown" not in l]
        (out / f"{name}.log.txt").write_text("\n".join(lines[-300:]) + "\n")
        snd = snd_fds(proc.pid)
        children = subprocess.run(["pgrep", "-P", str(proc.pid)], capture_output=True, text=True).stdout.split()
        end = {}
        if bevy:  # sync still running and the session still signed in at the end
            st = command(sock, reader, control[1], "state")
            end = {"auth": st.get("auth"), "sync": st["sync"], "rooms": len(st["rooms"])}
        return {"started_utc": started, "dev_snd_fds": snd, "child_pids": children,
                "end_state": end, **summarise(csv, os.sysconf("SC_CLK_TCK"))}
    finally:
        stop(proc, logf)
        if xvfb:
            xvfb.stop()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--bin-dir", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--secs", type=int, default=600)
    ap.add_argument("--rooms", type=int, default=200)
    ap.add_argument("--keep-stack", action="store_true")
    args = ap.parse_args()
    bins = Path(args.bin_dir)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    passphrase = secrets.token_urlsafe(24)

    already_up = subprocess.run(["docker", "compose", "ps", "-q"], cwd=HERE, check=True,
                                capture_output=True, text=True).stdout.strip() != ""
    work = Path(tempfile.mkdtemp(prefix="footprint-idle-"))
    try:
        subprocess.run([str(HERE / "configure-synapse.sh")], cwd=HERE, check=True,
                       stdout=subprocess.DEVNULL)
        subprocess.run(["docker", "compose", "up", "-d"], cwd=HERE, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        us1.wait_for_homeserver()
        us1.provision(args.rooms)
        base = dev_shell_env()

        # Seed: sign in once with the Bevy app on a private Xvfb, then keep the data root.
        seed = work / "seed"
        env = private_env(base, seed, passphrase)
        xvfb = Xvfb(seed)
        env["DISPLAY"] = xvfb.display
        control = (free_port(), secrets.token_urlsafe(24))
        proc, logf = start(bins / "elementium-app", env, seed, "seed", control)
        try:
            sock, reader = connect(proc, *control)
            sign_in(sock, reader, control[1], homeserver=us1.HS,
                    user="tester1", password="test-password-1")
            wait_rooms(sock, reader, control[1], args.rooms)
        finally:
            stop(proc, logf)
            xvfb.stop()
        if not (seed / "config" / "Elementium" / "secrets.enc").exists():
            raise SystemExit("session secrets did not land in the private encrypted file")

        result = {"measured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                  "rooms": args.rooms, "secs": args.secs, "clk_tck": os.sysconf("SC_CLK_TCK"),
                  "interval_s": 10, "warmup_s": WARMUP_S,
                  "loadavg_1m_start": round(os.getloadavg()[0], 2)}
        for name, binary, bevy in (("headless", bins / "photon-headless", False),
                                   ("bevy", bins / "elementium-app", True)):
            log(event="measure", name=name)
            result[name] = measure(name, binary, base, seed, work, out, args.secs,
                                   passphrase, args.rooms, bevy)
        result["loadavg_1m_end"] = round(os.getloadavg()[0], 2)
        (out / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result, indent=2))
    except BaseException:
        for logfile in work.glob("*/*.log"):  # keep what the apps said, for the failure
            shutil.copy(logfile, out / f"failed-{logfile.parent.name}-{logfile.name}")
        raise
    finally:
        shutil.rmtree(work, ignore_errors=True)
        if not already_up and not args.keep_stack:
            subprocess.run(["docker", "compose", "down"], cwd=HERE,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    sys.exit(main())
