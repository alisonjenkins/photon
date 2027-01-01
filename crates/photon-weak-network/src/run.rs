//! One call, from laying the link to what came of it.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::client::{Diary, Identity, Post, start};
use crate::link::Tally;
use crate::picture::{Shown, sight};
use crate::report::{Outcome, Way};
use crate::scenario::{Event, Scenario};
use crate::sfu::Sfu;
use crate::voice::{Speaker, Tape, share_of};
use crate::wire::{Clock, WEAK, lay};

const STRONG_VOICE: Speaker = Speaker { pitch: 140.0 };
const WEAK_VOICE: Speaker = Speaker { pitch: 210.0 };

/// How long the clients get to hear and see each other.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long they talk before anything is measured.
const SETTLES: Duration = Duration::from_secs(4);
/// Sound that goes on for this long is a voice that is back.
const BACK: Duration = Duration::from_millis(500);
/// How long what was said last may take to be heard.
const TAIL: Duration = Duration::from_millis(300);

/// What was played, by the client that played it and then by track.
type Tapes = Arc<Mutex<HashMap<String, Tape>>>;

fn listen(clock: Clock) -> io::Result<Tapes> {
    let tapes = Tapes::default();
    let filled = Arc::clone(&tapes);
    let listening =
        photon_media::audio_playback::install_listened_shared_sink(move |track, at, stereo| {
            let (left_and_right, _) = stereo.as_chunks::<2>();
            filled
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(track.to_owned())
                .or_default()
                .add(clock.at(at), left_and_right.iter().map(|[left, _]| *left));
        });
    if listening {
        return Ok(tapes);
    }
    Err(io::Error::other("the sound output was already open"))
}

/// What was heard of each of the two speakers, on however many tracks.
struct Heard {
    strong: Tape,
    weak: Tape,
}

impl Heard {
    /// Both clients play into one output, which knows tracks and not people. Who is on a track is
    /// told by the voice.
    fn sort(tapes: &Tapes, until: Duration) -> Self {
        let tapes = tapes.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let (mut strong, mut weak) = (Tape::default(), Tape::default());
        for tape in tapes.into_values() {
            let Some(first) = tape.heard_again(Duration::ZERO, until, BACK) else {
                continue;
            };
            let to = (first + Duration::from_secs(3)).min(until);
            let unlike = |speaker| {
                let hearing = tape.hearing(speaker, first, to);
                hearing.unclear_percent
            };
            if unlike(STRONG_VOICE) < unlike(WEAK_VOICE) {
                strong.join(tape);
            } else {
                weak.join(tape);
            }
        }
        Self { strong, weak }
    }
}

const fn millis(time: Duration) -> u64 {
    time.as_millis() as u64
}

fn way(
    tape: &Tape,
    speaker: Speaker,
    shown: &[Shown],
    tally: &Tally,
    (from, to): (Duration, Duration),
) -> Way {
    let mut waits = tally.queued_ms.clone();
    waits.sort_unstable();
    let gone = tally.lost + tally.overflowed;
    Way {
        voice: tape.hearing(speaker, from, to),
        camera: sight(shown, from, to),
        waited_ms: share_of(&waits, 0.95).unwrap_or(0),
        kbps: (tally.bytes as f64 * 8.0 / 1000.0 / (to - from).as_secs_f64()) as u32,
        lost_percent: gone as f64 / tally.packets.max(1) as f64 * 100.0,
    }
}

/// Tries `scenario`, writing what the media server says to `dir`.
pub fn run(scenario: &Scenario, livekit: &str, dir: &Path) -> io::Result<Outcome> {
    let clock = Clock::start();
    let tapes = listen(clock)?;
    let (wire, weak_side) = lay(clock, scenario.joining.0, scenario.joining.1)?;
    let runtime = tokio::runtime::Runtime::new()?;
    let sfu = Sfu::start(livekit, dir, &runtime)?;
    let post = Post::default();
    let strong = Identity::new("strong", "weak", STRONG_VOICE);
    let weak = Identity::new("weak", "strong", WEAK_VOICE);
    let started = clock.now();
    let strong = start(&strong, clock, &post)?;
    let weak = weak_side.run(move || start(&weak, clock, &post))??;

    let heard_both = |now: Duration| {
        let heard = Heard::sort(&tapes, now);
        let first = |tape: &Tape| tape.heard_again(Duration::ZERO, now, BACK);
        Some(first(&heard.strong)?.max(first(&heard.weak)?))
    };
    let mut joined = None;
    while joined.is_none() && clock.now() < started + PATIENCE {
        std::thread::sleep(Duration::from_millis(500));
        joined = heard_both(clock.now());
    }
    let Some(joined) = joined else {
        tracing::warn!("the clients never heard each other");
        return Ok(Outcome {
            states: states(&weak.diary, started),
            ..Outcome::default()
        });
    };
    std::thread::sleep(SETTLES);

    let began = clock.now();
    drop(wire.take_tallies());
    for (at, event) in &scenario.events {
        clock.sleep_until(began + *at);
        tracing::info!(?event, "now");
        match event {
            Event::Link { up, down } => wire.set(*up, *down),
            Event::CutSignalling => {
                let address = WEAK.parse().map_err(io::Error::other)?;
                sfu.slam(address);
            }
            Event::Move(gap) => weak_side.move_network(*gap)?,
        }
    }
    let ended = began + scenario.lasts;
    clock.sleep_until(ended);
    let (sent, received) = wire.take_tallies();
    std::thread::sleep(TAIL);

    let heard = Heard::sort(&tapes, ended);
    let span = (began, ended);
    let outage = scenario
        .outage
        .map(|(lost, returned)| (began + lost, began + returned));
    let shown = outage.and_then(|(lost, _)| {
        weak.diary
            .states()
            .into_iter()
            .find(|(at, state)| *at >= lost && state == "Reconnecting")
            .map(|(at, _)| at - lost)
    });
    let tried = outage.and_then(|(lost, _)| {
        let asks = weak.diary.asks();
        asks.into_iter().find(|at| *at >= lost).map(|at| at - lost)
    });
    let back = outage.and_then(|(lost, returned)| {
        let back = |tape: &Tape| tape.back_after(lost, ended, BACK);
        Some(
            back(&heard.strong)?
                .max(back(&heard.weak)?)
                .saturating_sub(returned),
        )
    });
    Ok(Outcome {
        connected: true,
        joined_ms: Some(millis(joined - started)),
        up: way(
            &heard.weak,
            WEAK_VOICE,
            &strong.diary.pictures(),
            &sent,
            span,
        ),
        down: way(
            &heard.strong,
            STRONG_VOICE,
            &weak.diary.pictures(),
            &received,
            span,
        ),
        noticed_ms: shown.into_iter().chain(tried).min().map(millis),
        shown_ms: shown.map(millis),
        voice_back_ms: back.map(millis),
        rebuilds: weak
            .diary
            .connects()
            .iter()
            .filter(|at| **at >= began)
            .count(),
        states: states(&weak.diary, began),
    })
}

fn states(diary: &Diary, began: Duration) -> Vec<(i64, String)> {
    diary
        .states()
        .into_iter()
        .map(|(at, state)| (at.as_millis() as i64 - began.as_millis() as i64, state))
        .collect()
}
