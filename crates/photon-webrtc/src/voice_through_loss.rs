//! How much of a voice is heard through a network that loses packets and holds them up.
//!
//! A server and Photon's own receiving connection, wired together in memory, with a clock of
//! their own. What the receiver hands over is played by the mixer that plays a real call. Every
//! packet stands for 20 ms of one value instead of being decoded, so that it can be told
//! afterwards what was heard: the packet itself, its copy in the next one, something made up,
//! or nothing. That the decoder can make those is tested in `photon-codec`.
//!
//! `cargo test -p photon-webrtc --lib voice_through_loss -- --nocapture` prints the numbers.

// A few fixed numbers, far from any overflow. The workspace's bans target shipping paths.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::expect_used,
    clippy::panic
)]

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use photon_media::audio_playback::{JitterConfig, TrackBuffer, TrackQueues, mix_tracks_into};
use str0m::format::{Codec, PayloadParams};
use str0m::media::{Direction, MediaKind, Mid};
use str0m::net::{Receive, Transmit};
use str0m::rtp::rtcp::Rtcp;
use str0m::rtp::{RawPacket, RtpWrite};
use str0m::{Candidate, Event, Input, Output, Rtc};

use crate::peer_connection::{
    PcEvent, PeerConnectionInner, create_peer_connection, handle_str0m_event,
};
use crate::voice_arrivals::{Arrival, for_voice};

const MS: Duration = Duration::from_millis(1);
/// How long a packet is on its way, at least.
const ONE_WAY: u64 = 40;
/// How much is spoken, in milliseconds.
const SPOKEN: u64 = 60_000;
/// What sound is worth here, by where it came from.
const ITSELF: f32 = 0.9;
const COPY: f32 = 0.6;
const MADE_UP: f32 = 0.3;
/// The most lost packets a decoder fills in for.
const MOST_FILLED: u8 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Receiver {
    /// As str0m is by itself: 15 packets are held back for a missing one, which is not asked
    /// for again. Nothing is filled in, and 60 ms wait, always.
    Fixed,
    Photon,
}

#[derive(Clone, Copy)]
struct Network {
    name: &'static str,
    /// The share of packets lost, and how many in a row on average.
    loss: f64,
    burst: f64,
    /// A packet is up to this many milliseconds later than another.
    jitter: u64,
    /// Whether the server answers when packets are asked for again.
    resends: bool,
}

const CLEAN: Network = Network {
    name: "clean",
    loss: 0.0,
    burst: 1.0,
    jitter: 0,
    resends: true,
};

const fn losing(name: &'static str, loss: f64) -> Network {
    Network {
        name,
        loss,
        ..CLEAN
    }
}

/// In percent of what was played, but for `waits`.
#[derive(Debug, Default)]
struct Heard {
    silence: f64,
    made_up: f64,
    copies: f64,
    /// The sound waiting to be played on average, in milliseconds.
    waits: f64,
}

/// xorshift: the same losses in every run.
struct Dice(u64);

impl Dice {
    const fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn share(&mut self) -> f64 {
        (self.roll() % 1_000_000) as f64 / 1_000_000.0
    }
}

struct Link {
    network: Network,
    dice: Dice,
    losing: bool,
    /// Datagrams on their way, with when they arrive.
    to_photon: Vec<(Instant, Transmit)>,
    to_server: Vec<(Instant, Transmit)>,
    /// Voice packets as they were sent, for a resend, by their number.
    sent: HashMap<u16, Transmit>,
}

impl Link {
    /// The number of a voice packet, which is readable, or nothing if it is something else.
    fn number(datagram: &Transmit) -> Option<u16> {
        match *datagram.contents {
            [128..=191, kind, high, low, ..] if !(192..=223).contains(&kind) => {
                Some(u16::from_be_bytes([high, low]))
            }
            _ => None,
        }
    }

    fn send_to_photon(&mut self, now: Instant, datagram: Transmit, speaking: bool) {
        let mut late = ONE_WAY;
        if speaking && Self::number(&datagram).is_some() {
            let Network { loss, burst, .. } = self.network;
            let chance = self.dice.share();
            self.losing = if self.losing {
                chance >= 1.0 / burst
            } else {
                chance < loss / burst / (1.0 - loss)
            };
            if self.losing {
                return;
            }
            late += self.dice.roll() % (self.network.jitter + 1);
        }
        self.to_photon.push((now + MS * late as u32, datagram));
    }
}

fn arrived(way: &mut Vec<(Instant, Transmit)>, now: Instant) -> Vec<Transmit> {
    let mut there: Vec<_> = way.extract_if(.., |(at, _)| *at <= now).collect();
    there.sort_by_key(|(at, _)| *at);
    there.into_iter().map(|(_, datagram)| datagram).collect()
}

fn hand_over(rtc: &mut Rtc, datagrams: &[Transmit], now: Instant) {
    for datagram in datagrams {
        let receive = Receive::try_from(datagram).expect("a datagram can be received");
        rtc.handle_input(Input::Receive(now, receive))
            .expect("a datagram is taken");
    }
    rtc.handle_input(Input::Timeout(now))
        .expect("the clock is taken");
}

struct Call {
    server: Rtc,
    photon: PeerConnectionInner,
    mid: Mid,
    link: Link,
    now: Instant,
    speaking: bool,
}

impl Call {
    fn connect(network: Network, receiver: Receiver) -> Self {
        let mut photon = create_peer_connection("subscriber".to_owned());
        let now = Instant::now();
        if receiver == Receiver::Fixed {
            photon.rtc = Rtc::builder().build(now);
        }
        let config = Rtc::builder()
            .set_rtp_mode(true)
            .enable_raw_packets(true);
        // As LiveKit offers Opus: lost packets may be asked for, and there is no RTX.
        let mut server = for_voice(config).build(now);
        let a = Candidate::host((Ipv4Addr::new(10, 0, 0, 1), 1000).into(), "udp").expect("a");
        let b = Candidate::host((Ipv4Addr::new(10, 0, 0, 2), 2000).into(), "udp").expect("b");
        server.add_local_candidate(a);
        photon.rtc.add_local_candidate(b);
        let mut change = server.sdp_api();
        let mid = change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
        let (offer, pending) = change.apply().expect("there is something to offer");
        let answer = photon.rtc.sdp_api().accept_offer(offer);
        let answer = answer.expect("Photon takes the offer");
        let accepted = server.sdp_api().accept_answer(pending, answer);
        accepted.expect("the server takes the answer");

        let link = Link {
            network,
            dice: Dice(0x9e37_79b9_7f4a_7c15),
            losing: false,
            to_photon: Vec::new(),
            to_server: Vec::new(),
            sent: HashMap::new(),
        };
        let mut call = Self {
            server,
            photon,
            mid,
            link,
            now,
            speaking: false,
        };
        for _ in 0..10_000 {
            if call.server.is_connected() && call.photon.rtc.is_connected() {
                return call;
            }
            drop(call.pass(MS));
        }
        panic!("never connected");
    }

    /// Let `time` pass. Returns the voice packets that Photon handed over.
    fn pass(&mut self, time: Duration) -> Vec<Arrival> {
        self.now += time;
        let now = self.now;
        hand_over(&mut self.server, &arrived(&mut self.link.to_server, now), now);
        loop {
            match self.server.poll_output().expect("the server works") {
                Output::Timeout(_) => break,
                Output::Transmit(datagram) => {
                    if let Some(number) = Link::number(&datagram) {
                        self.link.sent.insert(number, copy_of(&datagram));
                    }
                    self.link.send_to_photon(now, datagram, self.speaking);
                }
                Output::Event(Event::RawPacket(packet)) => {
                    if let RawPacket::RtcpRx(Rtcp::Nack(nack)) = *packet
                        && self.link.network.resends
                    {
                        for asked in nack.reports.iter() {
                            let others = (0..16).filter(|bit| asked.blp & (1 << bit) != 0);
                            let others = others.map(|bit| asked.pid.wrapping_add(bit + 1));
                            for number in std::iter::once(asked.pid).chain(others) {
                                if let Some(sent) = self.link.sent.get(&number).map(copy_of) {
                                    self.link.send_to_photon(now, sent, self.speaking);
                                }
                            }
                        }
                    }
                }
                Output::Event(_) => {}
            }
        }
        hand_over(
            &mut self.photon.rtc,
            &arrived(&mut self.link.to_photon, now),
            now,
        );
        let mut heard = Vec::new();
        loop {
            match self.photon.rtc.poll_output().expect("Photon works") {
                Output::Timeout(_) => return heard,
                Output::Transmit(datagram) => {
                    self.link.to_server.push((now + MS * ONE_WAY as u32, datagram));
                }
                Output::Event(event) => {
                    if let Some(PcEvent::AudioData { arrival, .. }) =
                        handle_str0m_event(&mut self.photon, event)
                    {
                        heard.push(arrival);
                    }
                }
            }
        }
    }
}

fn copy_of(datagram: &Transmit) -> Transmit {
    Transmit {
        proto: datagram.proto,
        source: datagram.source,
        destination: datagram.destination,
        contents: datagram.contents.to_vec().into(),
    }
}

fn listen(network: Network, receiver: Receiver) -> Heard {
    let mut call = Call::connect(network, receiver);
    let mid = call.mid;
    call.speaking = true;
    let opus = call.server.codec_config();
    let opus = opus.iter().find(|payload| payload.spec().codec == Codec::Opus);
    let pt = opus.map(PayloadParams::pt).expect("Opus is on");

    let config = JitterConfig::for_stream(48_000, 1);
    let mut tracks = TrackQueues::new();
    let mut played = [0.0; 480];
    let (mut heard, mut started, mut times) = (Heard::default(), false, 0.0);
    for ms in 0..SPOKEN {
        if ms % 20 == 0 {
            let number = ms / 20;
            let (time, now) = (number as u32 * 960, call.now);
            call.server
                .direct_api()
                .stream_tx_by_mid(mid, None)
                .expect("the voice is sent")
                .write_rtp(RtpWrite::new(pt, number.into(), time, now, vec![0x78; 100]));
        }
        for arrival in call.pass(MS) {
            started = true;
            let track = tracks.entry("a".to_owned()).or_default();
            if receiver == Receiver::Fixed {
                let second = Some(Duration::from_secs(1));
                call.photon.rtc.set_reordering_timeout(mid, second);
            } else {
                track.set_depth(arrival.depth, &config);
                let filled = arrival.lost.min(MOST_FILLED);
                let made_up = usize::from(filled.saturating_sub(1)) * 960;
                let copy = usize::from(filled.min(1)) * 960;
                track.push(std::iter::repeat_n(MADE_UP, made_up), &config);
                track.push(std::iter::repeat_n(COPY, copy), &config);
            }
            track.push(std::iter::repeat_n(ITSELF, 960), &config);
        }
        if started && ms % 10 == 0 {
            let waits = tracks.values().map(TrackBuffer::len).sum::<usize>();
            heard.waits += waits as f64 / 48.0;
            mix_tracks_into(&mut played, &mut tracks, &config);
            times += 1.0;
            let percent = 100.0 / played.len() as f64;
            for &sample in &played {
                if sample == 0.0 {
                    heard.silence += percent;
                } else if sample < 0.45 {
                    heard.made_up += percent;
                } else if sample < 0.75 {
                    heard.copies += percent;
                }
            }
        }
    }
    let Heard {
        silence,
        made_up,
        copies,
        waits,
    } = heard;
    let heard = Heard {
        silence: silence / times,
        made_up: made_up / times,
        copies: copies / times,
        waits: waits / times,
    };
    let who = match receiver {
        Receiver::Fixed => "fixed",
        Receiver::Photon => "photon",
    };
    println!(
        "{:28} {who:7} silence {:5.2}%  made up {:5.2}%  copies {:5.2}%  waits {:3.0} ms",
        network.name, heard.silence, heard.made_up, heard.copies, heard.waits
    );
    heard
}

const LOSING_ONE_IN_20: Network = losing("5% lost", 0.05);

const ALL: [Network; 9] = [
    CLEAN,
    losing("1% lost", 0.01),
    losing("3% lost", 0.03),
    LOSING_ONE_IN_20,
    losing("10% lost", 0.10),
    Network {
        burst: 3.0,
        ..losing("5% lost, 3 in a row", 0.05)
    },
    Network {
        jitter: 100,
        ..losing("jitter 100 ms", 0.0)
    },
    Network {
        jitter: 100,
        ..losing("3% lost, jitter 100 ms", 0.03)
    },
    Network {
        resends: false,
        ..losing("5% lost, no resends", 0.05)
    },
];

#[test]
fn a_bad_network_is_hardly_heard() {
    for network in ALL {
        let heard = listen(network, Receiver::Photon);
        assert!(heard.silence < 0.7, "{}: {heard:?}", network.name);
        assert!(heard.made_up < 0.5, "{}: {heard:?}", network.name);
        assert!(heard.waits < 250.0, "{}: {heard:?}", network.name);
    }
}

#[test]
fn nothing_waits_longer_on_a_good_network() {
    for network in [CLEAN, losing("1% lost", 0.01)] {
        let heard = listen(network, Receiver::Photon);
        assert!(heard.waits < 75.0, "{}: {heard:?}", network.name);
    }
}

/// Without any of this much more is lost than the network loses, or the test above would pass
/// whatever Photon does.
#[test]
fn a_fixed_wait_loses_more_than_the_network() {
    let heard = listen(LOSING_ONE_IN_20, Receiver::Fixed);
    assert!(heard.silence > 6.0, "{heard:?}");
}
