# Calls on a weak network

`just test-weak-network` has two Photon clients call each other on this computer, one of them
over a simulated weak network, and reports how well each heard and saw the other.

```sh
just test-weak-network                      # every scenario, 4 to 5 minutes on 4 processors
just test-weak-network --list               # what the scenarios are
just test-weak-network loss-5 drop-5        # only these
just test-weak-network loss-5 --seconds 10  # a quick look
just test-weak-network --check              # fail if a target is missed
just test-weak-network custom --loss 3 --burst 2 --delay 60 --jitter 30 --up 800 --drop 4
```

It needs Linux with `/dev/net/tun`, `ip` and `unshare`. It uses `$LIVEKIT_SERVER`, or
`livekit-server` on the path, or downloads a pinned LiveKit release to `target/` once. It needs
no root, no microphone, no camera and no homeserver.

## What is real

The clients are the app's own: the call loop, the encoders and decoders with their sandbox,
encryption, LiveKit's signalling, WebRTC over real sockets, the jitter buffers and the mixer. So
a change to any of them shows in the numbers. Made up are only

- the Matrix side: who is in the call, and how call keys travel, are in memory. Asking for the
  way into the media server still makes two requests over the weak link;
- the microphone, the camera and the loudspeaker. The voice never pauses, so every silence was
  made by the call. Both tell the time they were recorded, which gives the delays.

The weak client has a network namespace of its own. Its packets go through `src/link.rs`, which
loses, delays, queues or drops them. That works on any kernel, also one without `netem`.

## Reading the table

Pairs are what the weak client sends / what it receives.

| Column | What it says |
|---|---|
| silence | Share of the time nothing was heard |
| longest gap | The longest silence |
| voice delay | From microphone to loudspeaker, in the middle. The sound server's own buffer is not in it |
| camera, freeze | Pictures per second, and the longest wait for one |
| waiting | How long a packet queued at the slow link, for 19 of 20 |
| rebuilt | How often the weak client built its media connection anew. 0 is the same session |
| targets | What the plan for weak networks asks, and whether it was met |

Below it, for calls that lost their connection: when the weak client began to reconnect, when it
told the person so, and how long after the link returned both voices were back for good.

`target/weak-network/<scenario>/` keeps `outcome.json` with all the numbers, `photon.log` with
the log of both clients (`RUST_LOG` applies) and the media server's log.

Losses are drawn from a fixed seed, but timing differs from run to run. At 5% loss the silence
differed by about 2 points between runs of 30 s, and by up to 5 in runs of 15 s, so use a longer
`--seconds` to compare small differences. Encoding takes most of a processor for each call: use `--jobs 1` when
comparing delays or frame rates, and nothing heavy beside it.

## Adding a scenario

Add it to `all()` in `src/scenario.rs`: the link while joining, what happens when, and the
targets.
