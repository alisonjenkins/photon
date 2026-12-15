#!/usr/bin/env python3
"""The Bevy `elementium-app` in a call, drawing on the machine's GPU (spec 016 T052, SC-007).

Same stack, participants, account, sound safety and sampler as measure-footprint-call.py (this
reuses its functions). The difference is the display: a headless sway on the GPU's render node
instead of Xvfb with lavapipe, so the app's wgpu device is the GPU the VAAPI decoder uses and
remote video can be imported as DMA-BUF instead of copied through the CPU.

    ./test-env/measure-gpu-call.py --bin-dir DIR --out DIR [--secs 600] [--rooms 200]
        [--render-node /dev/dri/renderD128]

Reports, from the app's own log and control socket:
- the GPU import decision (adapter, the renderer's and decoder's PCI ids, any refusal);
- per remote video tile, frames shown, imported on the GPU and copied through the CPU, logged
  when the tile is removed after a `leave`;
- warnings about refused or dropped GPU pictures, counted by message;
- RSS, PSS, threads and CPU over the window (the footprint sampler, every 10 s);
- frame times over the window (the `frames` command: Bevy's frame-time diagnostic).

Sound safety is the call harness's: private HOME / XDG_* / XDG_RUNTIME_DIR, no session bus, no
PULSE_SERVER or PIPEWIRE_REMOTE, the app's ALSA playback to the null device, Chromium muted, and
/proc/<pid>/fd of every process scanned for /dev/snd before and during the window. A hit kills
everything and aborts. The sway process gets no audio variables at all.

The SFU is started with only H.264 video enabled (a compose override), because H.264 is the only
codec the VA-API decoder takes; with VP8 allowed the peers' video would decode in software and
say nothing about the GPU path. The run refuses to start on a stack that is already up, and it
stops after the warm-up when no GPU import decision was logged or the sink refused.

Output: <out>/gpu-call-bevy.csv, <out>/gpu-call-summary.json, <out>/gpu-call-bevy.log.txt.
"""
import argparse
import importlib.util
import json
import os
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent

_spec = importlib.util.spec_from_file_location("measure_call", HERE / "measure-footprint-call.py")
call = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(call)
idle = call.idle
us1 = call.us1
log = us1.log

SWAY = os.environ.get("SWAY", "sway")
WARMUP_S = 60
# After `leave`, how long to wait for the app to log every removed tile.
TILES_GONE_S = 30
ANSI = re.compile(r"\x1b\[[0-9;]*m")
DECIDED = "call video GPU import decided"
REMOVED = "video tile removed"
# The only codec the VA-API path decodes; the SFU is limited to it so every remote track takes it.
H264_ONLY = """\
services:
  livekit:
    environment:
      LIVEKIT_CONFIG: |
        room:
          enabled_codecs:
            - mime: audio/opus
            - mime: audio/red
            - mime: video/h264
"""
DECODER_CHOICE = re.compile(r"H\.264 will be decoded (on the GPU|in software)")
# Warnings worth counting: anything the video path (tiles, lent frames, GPU import) warned about.
GPU_WARNING = re.compile(r"\b(WARN|ERROR)\s+(elementium_app::call|photon_core::call::frames)")


class HeadlessSway:
    """A sway with only the headless backend, rendering on `render_node`; no input, no Xwayland."""

    def __init__(self, root, render_node):
        run = root / "sway-run"
        run.mkdir(parents=True, exist_ok=True)
        run.chmod(0o700)
        conf = root / "sway.conf"
        conf.write_text("xwayland disable\noutput HEADLESS-1 mode 1280x800@60Hz\n")
        env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(root),
            "XDG_RUNTIME_DIR": str(run),
            "WLR_BACKENDS": "headless",
            "WLR_HEADLESS_OUTPUTS": "1",
            "WLR_LIBINPUT_NO_DEVICES": "1",
            "WLR_RENDER_DRM_DEVICE": render_node,
        }
        self.logf = open(root / "sway.log", "wb")
        self.run = run
        self.proc = subprocess.Popen([SWAY, "-c", str(conf)], env=env, stdout=self.logf,
                                     stderr=subprocess.STDOUT, start_new_session=True)
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError(f"sway exited with {self.proc.returncode}: see {root}/sway.log")
            sockets = [p for p in run.glob("wayland-*") if not p.name.endswith(".lock")]
            if sockets:
                self.socket = str(sockets[0])
                return
            time.sleep(0.1)
        self.stop()
        raise RuntimeError("sway never made a Wayland socket")

    def outputs(self):
        """name -> current mode, as sway reports it."""
        ipc = next(self.run.glob("sway-ipc.*.sock"))
        out = subprocess.run([str(Path(shutil.which(SWAY) or SWAY).with_name("swaymsg")), "-s", str(ipc), "-t", "get_outputs", "-r"], check=True,
                             capture_output=True, text=True).stdout
        return {o["name"]: o["current_mode"] for o in json.loads(out)}

    def stop(self):
        call.kill_group(self.proc)
        self.logf.close()


def wayland_env(env, sway):
    """Point a private environment at the headless sway and the hardware Vulkan driver."""
    env.pop("VK_ICD_FILENAMES", None)
    env.update(XDG_SESSION_TYPE="wayland", WAYLAND_DISPLAY=sway.socket)
    return env


def log_lines(path):
    return [ANSI.sub("", l) for l in path.read_text(errors="replace").splitlines()]


def fields(line):
    """key=value pairs of one tracing line (values without spaces or quoted)."""
    return {k: v.strip('"') for k, v in re.findall(r'(\w+)=("[^"]*"|\S+)', line)}


def decisions(lines):
    keep = ("adapter", "backend", "renderer", "decoder", "refusal")
    out = []
    for line in lines:
        if DECIDED in line:
            # Display and Debug values hold spaces, so split on the known field order instead.
            m = re.search(r"adapter=(.*?) backend=(\S+) renderer=(.*?) decoder=(.*?) refusal=(.*)$",
                          line)
            out.append(dict(zip(keep, m.groups())) if m else {"unparsed": line[-200:]})
    return out


def removed_tiles(lines):
    out = []
    for line in lines:
        if REMOVED in line:
            f = fields(line)
            tile = {k: int(f[k]) for k in
                    ("frames_shown", "frames_imported_gpu", "frames_cpu_copied") if k in f}
            # A remote track id is "<member>/<kind>"; the app's own camera preview has no member.
            # Only the kind is kept: the member is an account id.
            m = re.search(r'track_id=TrackId\("([^"]*)"\)', line)
            track = m.group(1) if m else ""
            tile.update(remote="/" in track, kind=track.rsplit("/", 1)[-1])
            out.append(tile)
    return out


def decoder_choices(lines):
    return dict(Counter(m.group(1) for l in lines if (m := DECODER_CHOICE.search(l))))


def gpu_path_problem(lines):
    """Why the GPU path is not being exercised, or None when it is."""
    found = decisions(lines)
    if not found:
        return "no GPU import decision logged (no lent frame reached a tile)"
    refused = [d for d in found if d.get("refusal") != "None"]
    if refused:
        return f"GPU import refused: {refused}"
    return None


def gpu_warnings(lines):
    counts = Counter()
    for line in lines:
        if GPU_WARNING.search(line):
            # Count by message: drop the timestamp, level and target, keep the text before fields.
            text = re.sub(r"^\S+\s+(WARN|ERROR)\s+\S+:\s*", "", line)
            counts[re.split(r"\s\w+=", text, maxsplit=1)[0][:120]] += 1
    return dict(counts)


def wait_tiles_gone(path, limit=TILES_GONE_S):
    """Wait until removed tiles stop appearing in the log (at least 5 s quiet), up to `limit`."""
    deadline = time.monotonic() + limit
    seen, quiet_since = -1, time.monotonic()
    while time.monotonic() < deadline:
        n = len(removed_tiles(log_lines(path)))
        if n != seen:
            seen, quiet_since = n, time.monotonic()
        elif n > 0 and time.monotonic() - quiet_since >= 5:
            break
        time.sleep(1)


def measure(binary, base, seed, work, out, secs, passphrase, room, peers, peers_log, wav,
            alsa_conf, render_node):
    root = work / "bevy"
    shutil.rmtree(root, ignore_errors=True)
    shutil.copytree(seed, root, symlinks=True)
    sway = HeadlessSway(root, render_node)
    env = wayland_env(call.call_env(idle.private_env(base, root, passphrase), wav, alsa_conf), sway)
    control = (idle.free_port(), secrets.token_urlsafe(24))
    app_pid = []
    stdout_path = root / "bevy.log"
    guard = call.SoundGuard(
        roots=[lambda: call.tree(peers.pid, sid=peers.pid), lambda: app_pid[:],
               lambda: call.tree(sway.proc.pid)],
        killers=[lambda: call.kill_group(peers), lambda: app_pid and os.kill(app_pid[0], 9),
                 sway.stop])
    guard.scan("before start")
    proc, logf = idle.start(binary, env, root, "bevy", control)
    app_pid.append(proc.pid)
    try:
        started = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        sock, reader = idle.connect(proc, *control)
        idle.wait_rooms(sock, reader, control[1], 1)
        guard.scan("signed in")
        t_join = time.monotonic()
        try:
            idle.command(sock, reader, control[1], "join", room_id=room)
        except RuntimeError as error:
            if "did not finish in time" not in str(error):
                raise
            log(event="join_command_timed_out")
        snap = call.wait_participants_bevy(sock, reader, control[1], 2, limit=300)
        join_s = round(time.monotonic() - t_join, 1)
        guard.scan("joined")
        log(event="joined", participants=snap["participants"],
            decisions=decisions(log_lines(stdout_path)), peers_hear=call.peers_hear(peers_log))
        for _ in range(WARMUP_S // 10):
            time.sleep(10)
            if proc.poll() is not None:
                raise RuntimeError(f"app exited early with {proc.returncode}")
        guard.scan("warm-up end")
        problem = gpu_path_problem(log_lines(stdout_path))
        if problem:
            raise RuntimeError(f"GPU path not exercised after warm-up: {problem}; "
                               f"decoders {decoder_choices(log_lines(stdout_path))}")
        display = sway.outputs()
        idle.command(sock, reader, control[1], "frames", clear=True)
        csv = out / "gpu-call-bevy.csv"
        call.sample_with_guard(proc.pid, secs, csv, guard, "bevy")
        if proc.poll() is not None:
            raise RuntimeError(f"app exited during the window with {proc.returncode}")
        frames = idle.command(sock, reader, control[1], "frames", clear=False)
        snap = idle.command(sock, reader, control[1], "media_state")
        end = {k: snap.get(k) for k in ("joined", "call", "participants", "microphone")}
        idle.command(sock, reader, control[1], "leave")
        wait_tiles_gone(stdout_path)
        guard.scan("left")
        lines = log_lines(stdout_path)
        tiles = removed_tiles(lines)
        if not tiles:
            raise RuntimeError("no video tile removal logged after leave: no per-tile counters")
        kept = [l for l in lines if "No previous asset" not in l and "Room is unknown" not in l]
        (out / "gpu-call-bevy.log.txt").write_text("\n".join(kept[-300:]) + "\n")
        return {"started_utc": started, "join_command_to_ready_s": join_s, "end_state": end,
                "peers_hear_at_end": call.peers_hear(peers_log),
                "display": display, "decoder_choices": decoder_choices(lines),
                "gpu_decisions": decisions(lines), "tiles_removed": tiles,
                "remote_frames_imported_gpu":
                    sum(t.get("frames_imported_gpu", 0) for t in tiles if t["remote"]),
                "remote_frames_cpu_copied":
                    sum(t.get("frames_cpu_copied", 0) for t in tiles if t["remote"]),
                "gpu_warnings": gpu_warnings(lines),
                "frame_times": {k: v for k, v in frames.items() if k not in ("ok", "token")},
                "snd_checks": guard.checks,
                "snd_hits": [h for c in guard.checks for h in c["hits"]],
                **idle.summarise(csv, os.sysconf("SC_CLK_TCK"))}
    finally:
        idle.stop(proc, logf)
        sway.stop()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--bin-dir", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--secs", type=int, default=600)
    ap.add_argument("--rooms", type=int, default=200)
    ap.add_argument("--render-node", default="/dev/dri/renderD128")
    ap.add_argument("--keep-stack", action="store_true")
    args = ap.parse_args()
    bins = Path(args.bin_dir)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    passphrase = secrets.token_urlsafe(24)
    if shutil.which(SWAY) is None:
        raise SystemExit(f"{SWAY} not found; set SWAY to a sway binary")

    df = shutil.disk_usage("/home")
    if df.free < 40 * 2**30:
        raise SystemExit(f"/home has {df.free >> 30} GiB free, under the 40 GiB floor")

    already_up = subprocess.run(["docker", "compose", "ps", "-q"], cwd=HERE, check=True,
                                capture_output=True, text=True).stdout.strip() != ""
    if already_up:
        raise SystemExit("the test stack is already up: stop it so the SFU starts H.264-only")
    work = Path(tempfile.mkdtemp(prefix="gpu-call-"))
    override = work / "h264-only.yml"
    override.write_text(H264_ONLY)
    compose = ["docker", "compose", "-f", str(HERE / "docker-compose.yml"), "-f", str(override)]
    peers = None
    try:
        subprocess.run([str(HERE / "configure-synapse.sh")], cwd=HERE, check=True,
                       stdout=subprocess.DEVNULL)
        subprocess.run([*compose, "up", "-d"], cwd=HERE, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        us1.wait_for_homeserver()
        us1.provision(args.rooms)
        base = idle.dev_shell_env()
        alsa_conf = work / "silent-playback.conf"
        call.alsa_null_conf(base, alsa_conf)

        peers_log = out / "gpu-call-peers.log.txt"
        peers, _peers_logf = call.start_peers(base, work, peers_log)
        room = call.wait_peers(peers, peers_log)
        log(event="peers_in_call", peers_hear=call.peers_hear(peers_log))
        call.SoundGuard([lambda: call.tree(peers.pid, sid=peers.pid)],
                        [lambda: call.kill_group(peers)]).scan("participants only")

        # Seed: sign in once (no call, no media) on its own headless sway.
        seed = work / "seed"
        sway = HeadlessSway(seed, args.render_node)
        env = wayland_env(idle.private_env(base, seed, passphrase), sway)
        control = (idle.free_port(), secrets.token_urlsafe(24))
        proc, logf = idle.start(bins / "elementium-app", env, seed, "seed", control)
        try:
            sock, reader = idle.connect(proc, *control)
            idle.command(sock, reader, control[1], "sign_in", homeserver=us1.HS,
                         user="tester1", password="test-password-1")
            idle.wait_rooms(sock, reader, control[1], args.rooms)
        finally:
            idle.stop(proc, logf)
            sway.stop()
        if not (seed / "config" / "Elementium" / "secrets.enc").exists():
            raise SystemExit("session secrets did not land in the private encrypted file")
        shutil.rmtree(seed / "sway-run", ignore_errors=True)

        result = {"measured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                  "rooms": args.rooms, "secs": args.secs, "clk_tck": os.sysconf("SC_CLK_TCK"),
                  "interval_s": 10, "warmup_s": WARMUP_S, "peers_expected": 2,
                  "render_node": args.render_node,
                  "loadavg_1m_start": round(os.getloadavg()[0], 2)}
        result["bevy"] = measure(bins / "elementium-app", base, seed, work, out, args.secs,
                                 passphrase, room, peers, peers_log, call.TONE, alsa_conf,
                                 args.render_node)
        result["loadavg_1m_end"] = round(os.getloadavg()[0], 2)
        (out / "gpu-call-summary.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result, indent=2))
    except BaseException:
        for logfile in work.glob("*/*.log"):
            shutil.copy(logfile, out / f"failed-gpu-call-{logfile.parent.name}-{logfile.name}")
        raise
    finally:
        if peers is not None:
            call.kill_group(peers)
        if not args.keep_stack:
            subprocess.run([*compose, "down"], cwd=HERE,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
