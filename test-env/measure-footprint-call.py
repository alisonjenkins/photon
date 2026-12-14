#!/usr/bin/env python3
"""In-call footprint of `photon-headless` against the Bevy `elementium-app` (spec 016 T020, call part).

Same account, session restore, sampler and statistics as measure-footprint-idle.py (this reuses
its functions), but each binary sits in a MatrixRTC call for --secs seconds with two local
Element Call participants (tester2, tester3: Chromium on the local stack, tone as their mic,
started by `just call-peers`'s spec). The measured binary publishes a tone file as its mic.

    ./test-env/measure-footprint-call.py --bin-dir DIR --out DIR [--secs 600] [--rooms 200]

Sound safety. Nothing may reach the machine's sound hardware:
- the app and the Chromium participants each run with a private HOME / XDG_* / XDG_RUNTIME_DIR
  under a temp dir, and DBUS_SESSION_BUS_ADDRESS, PULSE_SERVER and PIPEWIRE_REMOTE unset;
- the app's mic is a WAV (ELEMENTIUM_FAKE_MIC, synthetic media on) and its ALSA playback goes
  to the null device (ALSA_CONFIG_PATH, as in frontend/tests/matrixrtc/fake-audio.ts);
- Chromium runs with --mute-audio and fake devices (frontend/playwright.config.ts);
- before sampling and every SND_CHECK_S seconds, /proc/<pid>/fd of the app and of every process
  in the participants' tree is scanned for /dev/snd. A hit kills everything and aborts.

Output: <out>/call-<name>.csv per run and <out>/call-summary.json. No password or token is
printed or written (the room id is a local test id).
"""
import argparse
import importlib.util
import json
import os
import re
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent

_spec = importlib.util.spec_from_file_location("measure_idle", HERE / "measure-footprint-idle.py")
idle = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(idle)
us1 = idle.us1
log = us1.log

SND_CHECK_S = 60
WARMUP_S = 60
FIXTURE = ROOT / "target" / "test-env-fixture.json"
TONE = HERE / "tone-440.wav"


class SoundBreach(RuntimeError):
    pass


def proc_table():
    """pid -> (ppid, pgid, sid) for every readable process."""
    table = {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        try:
            stat = Path(f"/proc/{entry}/stat").read_text()
        except OSError:
            continue
        # comm may contain spaces and parentheses: split after the last ')'.
        rest = stat[stat.rindex(")") + 2:].split()
        table[int(entry)] = (int(rest[1]), int(rest[2]), int(rest[3]))
    return table


def tree(root_pid, sid=None):
    """root_pid, all its descendants, and (when sid is given) every process in that session."""
    table = proc_table()
    found = {root_pid}
    grew = True
    while grew:
        grew = False
        for pid, (ppid, _pgid, psid) in table.items():
            if pid not in found and (ppid in found or (sid is not None and psid == sid)):
                found.add(pid)
                grew = True
    return sorted(p for p in found if p in table)


class SoundGuard:
    """Scans a set of process trees for /dev/snd; any hit kills `killers` and raises."""

    def __init__(self, roots, killers):
        self.roots = roots          # list of callables returning pids to scan
        self.killers = killers      # list of callables that stop things
        self.checks = []

    def scan(self, label):
        scanned, hits = 0, []
        for roots in self.roots:
            for pid in roots():
                scanned += 1
                try:
                    found = idle.snd_fds(pid)
                except (FileNotFoundError, ProcessLookupError):  # exited since the listing
                    continue
                hits.extend(f"{pid}:{fd}" for fd in found)
        self.checks.append({"at_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                            "label": label, "processes": scanned, "hits": hits})
        if hits:
            for kill in self.killers:
                kill()
            raise SoundBreach(f"/dev/snd open at {label}: {hits}")


def kill_group(proc):
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.wait()


def alsa_null_conf(base_env, path):
    """An ALSA config whose default PCM plays to the null device, as fake-audio.ts does."""
    conf = None
    for d in base_env.get("LD_LIBRARY_PATH", "").split(":"):
        if "alsa-lib" in d:
            cand = Path(d).parent / "share/alsa/alsa.conf"
            if cand.exists():
                conf = cand
                break
    if conf is None:
        raise SystemExit("cannot locate alsa.conf; refusing to run without a silent playback PCM")
    path.write_text(f'<{conf}>\npcm.!default {{\n    type asym\n    playback.pcm "null"\n'
                    '    capture.pcm "null"\n}\n')


def scrub(env):
    for var in ("PULSE_SERVER", "PIPEWIRE_REMOTE", "PULSE_RUNTIME_PATH", "PIPEWIRE_RUNTIME_DIR"):
        env.pop(var, None)
    return env


def start_peers(base, work, log_path):
    """The call-peers spec, under a private environment and its own session."""
    root = work / "peers"
    env = scrub(idle.private_env(base, root, "unused"))
    env.pop("ELEMENTIUM_TEST_SECRET_PASSPHRASE", None)
    env.pop("VK_ICD_FILENAMES", None)
    env.update(ELEMENTIUM_HOLD_PEERS="1", ELEMENTIUM_SKIP_PUBLISHER_BUILD="1",
               ELEMENTIUM_SKIP_ROOM_CLEANUP="1")
    logf = open(log_path, "wb")
    proc = subprocess.Popen(
        ["pnpm", "exec", "playwright", "test", "tests/matrixrtc/peers.spec.ts",
         "--reporter=list", "--timeout=0", "--workers=1"],
        cwd=ROOT / "frontend", env=env, stdout=logf, stderr=subprocess.STDOUT,
        start_new_session=True)
    return proc, logf


def wait_peers(proc, log_path, limit=240):
    deadline = time.monotonic() + limit
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"peers exited early with {proc.returncode}: see {log_path}")
        if "the other side is in the call" in log_path.read_text(errors="replace"):
            return json.loads(FIXTURE.read_text())["room_id"]
        time.sleep(1)
    raise RuntimeError("peers never joined the call")


def peers_hear(log_path):
    """Last 'hears a/b streams' line per participant, for the report (no ids beyond tester names)."""
    last = {}
    for line in log_path.read_text(errors="replace").splitlines():
        m = re.match(r"\s*(@tester\d+):\S+ hears (\d+)/(\d+) streams", line)
        if m:
            last[m.group(1)] = f"{m.group(2)}/{m.group(3)}"
    return last


def call_env(env, wav, alsa_conf):
    env.update(ELEMENTIUM_TEST_SYNTHETIC_MEDIA="1", ELEMENTIUM_FAKE_MIC=str(wav),
               ALSA_CONFIG_PATH=str(alsa_conf))
    return scrub(env)


def wait_participants_headless(proc, stdout_path, want, limit=180):
    deadline = time.monotonic() + limit
    pat = re.compile(r"call connected participants=(\d+)")
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError("headless exited before the call connected")
        counts = [int(m.group(1)) for m in pat.finditer(stdout_path.read_text(errors="replace"))]
        if counts and counts[-1] >= want:
            return counts[-1]
        time.sleep(1)
    raise RuntimeError("headless call never reached the wanted participant count")


def last_headless_count(stdout_path):
    pat = re.compile(r"call (\w+) participants=(\d+)")
    found = pat.findall(stdout_path.read_text(errors="replace"))
    return {"state": found[-1][0], "participants": int(found[-1][1])} if found else {}


def wait_participants_bevy(sock, reader, token, want, limit=180):
    deadline = time.monotonic() + limit
    snap = {}
    while time.monotonic() < deadline:
        snap = idle.command(sock, reader, token, "media_state")
        if snap.get("joined") and snap.get("participants", 0) >= want:
            return snap
        time.sleep(1)
    raise RuntimeError(f"bevy call never reached {want} participants; last {snap}")


def sample_with_guard(pid, secs, csv, guard, label):
    """Run the sampler, scanning for /dev/snd every SND_CHECK_S seconds meanwhile."""
    with open(csv, "w") as f:
        sampler = subprocess.Popen([str(idle.SAMPLER), str(pid), str(secs)], stdout=f,
                                   env=dict(os.environ, MEASURE_INTERVAL="10"))
        try:
            n = 0
            while sampler.poll() is None:
                time.sleep(1)
                n += 1
                if n % SND_CHECK_S == 0:
                    guard.scan(f"{label} t+{n}s")
        except BaseException:
            sampler.kill()
            raise
    if sampler.returncode != 0:
        raise RuntimeError(f"sampler failed for {label}: {sampler.returncode}")
    guard.scan(f"{label} end")


def measure_call(name, binary, base, seed, work, out, secs, passphrase, room, peers, peers_log,
                 wav, alsa_conf):
    root = work / name
    shutil.rmtree(root, ignore_errors=True)
    shutil.copytree(seed, root, symlinks=True)
    bevy = name == "bevy"
    env = call_env(idle.private_env(base, root, passphrase), wav, alsa_conf)
    xvfb = idle.Xvfb(root) if bevy else None
    control = (idle.free_port(), secrets.token_urlsafe(24)) if bevy else None
    if xvfb:
        env["DISPLAY"] = xvfb.display
    app_pid = []
    stdout_path = root / f"{name}.log"
    guard = SoundGuard(
        roots=[lambda: tree(peers.pid, sid=peers.pid), lambda: app_pid[:]],
        killers=[lambda: kill_group(peers), lambda: app_pid and os.kill(app_pid[0], signal.SIGKILL)])
    guard.scan(f"{name} before start")  # the participants alone
    if bevy:
        proc, logf = idle.start(binary, env, root, name, control)
    else:
        logf = open(stdout_path, "wb")
        proc = subprocess.Popen([str(binary), "--join", room], env=env, stdout=logf,
                                stderr=subprocess.STDOUT)
    app_pid.append(proc.pid)
    sock = reader = None
    join_s = None
    try:
        started = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        if bevy:
            sock, reader = idle.connect(proc, *control)
            idle.wait_rooms(sock, reader, control[1], 1)
            guard.scan(f"{name} signed in")
            t_join = time.monotonic()
            try:
                idle.command(sock, reader, control[1], "join", room_id=room)
            except RuntimeError as error:
                # The control gives a join 30 s; on a 200-room account the app took ~2 min to
                # finish transport discovery. The join carries on, so wait for it by polling.
                if "did not finish in time" not in str(error):
                    raise
                log(event="join_command_timed_out", name=name)
            snap = wait_participants_bevy(sock, reader, control[1], 2, limit=300)
            join_s = round(time.monotonic() - t_join, 1)
            joined_count = snap["participants"]
        else:
            joined_count = wait_participants_headless(proc, stdout_path, 2)
        guard.scan(f"{name} joined")
        log(event="joined", name=name, participants=joined_count, peers_hear=peers_hear(peers_log))
        log(event="warmup", name=name, secs=WARMUP_S)
        for _ in range(WARMUP_S // 10):
            time.sleep(10)
            if proc.poll() is not None:
                raise RuntimeError(f"{name} exited early with {proc.returncode}")
        guard.scan(f"{name} warm-up end")
        csv = out / f"call-{name}.csv"
        sample_with_guard(proc.pid, secs, csv, guard, name)
        if proc.poll() is not None:
            raise RuntimeError(f"{name} exited during the window with {proc.returncode}")
        if bevy:
            snap = idle.command(sock, reader, control[1], "media_state")
            end = {"joined": snap.get("joined"), "call": snap.get("call"),
                   "participants": snap.get("participants"),
                   "microphone": snap.get("microphone")}
        else:
            end = last_headless_count(stdout_path)
        lines = [l for l in stdout_path.read_text(errors="replace").splitlines()
                 if "No previous asset" not in l and "Room is unknown" not in l]
        (out / f"call-{name}.log.txt").write_text("\n".join(lines[-300:]) + "\n")
        children = subprocess.run(["pgrep", "-P", str(proc.pid)], capture_output=True,
                                  text=True).stdout.split()
        return {"started_utc": started, "participants_at_join": joined_count, "join_command_to_ready_s": join_s,
                "end_state": end, "peers_hear_at_end": peers_hear(peers_log),
                "child_pids": children, "snd_checks": guard.checks,
                "snd_hits": [h for c in guard.checks for h in c["hits"]],
                **idle.summarise(csv, os.sysconf("SC_CLK_TCK"))}
    finally:
        idle.stop(proc, logf)
        if xvfb:
            xvfb.stop()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--bin-dir", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--secs", type=int, default=600)
    ap.add_argument("--rooms", type=int, default=200)
    ap.add_argument("--only", choices=("headless", "bevy"), help="one run only (smoke checks)")
    ap.add_argument("--keep-stack", action="store_true")
    args = ap.parse_args()
    bins = Path(args.bin_dir)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    passphrase = secrets.token_urlsafe(24)

    df = shutil.disk_usage("/home")
    if df.free < 40 * 2**30:
        raise SystemExit(f"/home has {df.free >> 30} GiB free, under the 40 GiB floor")

    already_up = subprocess.run(["docker", "compose", "ps", "-q"], cwd=HERE, check=True,
                                capture_output=True, text=True).stdout.strip() != ""
    work = Path(tempfile.mkdtemp(prefix="footprint-call-"))
    peers = None
    try:
        subprocess.run([str(HERE / "configure-synapse.sh")], cwd=HERE, check=True,
                       stdout=subprocess.DEVNULL)
        subprocess.run(["docker", "compose", "up", "-d"], cwd=HERE, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        us1.wait_for_homeserver()
        us1.provision(args.rooms)
        base = idle.dev_shell_env()
        alsa_conf = work / "silent-playback.conf"
        alsa_null_conf(base, alsa_conf)

        peers_log = out / "call-peers.log.txt"
        peers, peers_logf = start_peers(base, work, peers_log)
        room = wait_peers(peers, peers_log)
        log(event="peers_in_call", peers_hear=peers_hear(peers_log))
        SoundGuard([lambda: tree(peers.pid, sid=peers.pid)], [lambda: kill_group(peers)]).scan(
            "participants only")

        # Seed: sign in once with the Bevy app on a private Xvfb (no call, no media).
        seed = work / "seed"
        env = idle.private_env(base, seed, passphrase)
        xvfb = idle.Xvfb(seed)
        env["DISPLAY"] = xvfb.display
        control = (idle.free_port(), secrets.token_urlsafe(24))
        proc, logf = idle.start(bins / "elementium-app", env, seed, "seed", control)
        try:
            sock, reader = idle.connect(proc, *control)
            idle.command(sock, reader, control[1], "sign_in", homeserver=us1.HS,
                         user="tester1", password="test-password-1")
            idle.wait_rooms(sock, reader, control[1], args.rooms)
        finally:
            idle.stop(proc, logf)
            xvfb.stop()
        if not (seed / "config" / "Elementium" / "secrets.enc").exists():
            raise SystemExit("session secrets did not land in the private encrypted file")

        result = {"measured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                  "rooms": args.rooms, "secs": args.secs, "clk_tck": os.sysconf("SC_CLK_TCK"),
                  "interval_s": 10, "warmup_s": WARMUP_S, "peers_expected": 2,
                  "loadavg_1m_start": round(os.getloadavg()[0], 2)}
        for name, binary in (("headless", bins / "photon-headless"),
                             ("bevy", bins / "elementium-app")):
            if args.only and args.only != name:
                continue
            log(event="measure", name=name)
            result[name] = measure_call(name, binary, base, seed, work, out, args.secs,
                                        passphrase, room, peers, peers_log, TONE, alsa_conf)
            (out / f"call-{name}.json").write_text(json.dumps(result[name], indent=2) + "\n")
            time.sleep(30)  # let the SFU and the room drop the previous run's membership
        result["loadavg_1m_end"] = round(os.getloadavg()[0], 2)
        (out / "call-summary.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result, indent=2))
    except BaseException:
        for logfile in work.glob("*/*.log"):
            shutil.copy(logfile, out / f"failed-call-{logfile.parent.name}-{logfile.name}")
        raise
    finally:
        if peers is not None:
            kill_group(peers)
        shutil.rmtree(work, ignore_errors=True)
        if not already_up and not args.keep_stack:
            subprocess.run(["docker", "compose", "down"], cwd=HERE,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    sys.exit(main())
