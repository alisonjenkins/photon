//! What can happen to the link, and what the call should make of it.

use std::time::Duration;

use crate::link::Shape;
use crate::report::Outcome;

const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// Something that happens during a call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Both directions of the link change.
    Link { up: Shape, down: Shape },
    /// The signalling connection ends; media is left alone.
    CutSignalling,
    /// The address goes, and another comes after this long.
    Move(Duration),
}

/// What a fix is judged by: the plan's targets for these tests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// At most this share of the voice is missing, in percent, whichever way is worse.
    Silence(f64),
    /// The call starts to reconnect within this long of the link dying.
    Noticed(Duration),
    /// The voice is back both ways within this long of the link returning.
    VoiceBack(Duration),
    /// No picture stands still for longer than this, whichever way is worse.
    Freeze(Duration),
    /// The call goes on in the same session.
    SameSession,
    /// Nineteen of twenty packets wait no longer than this to be sent.
    Waiting(Duration),
    /// Both hear each other at all.
    Connects,
}

impl Target {
    pub fn text(self) -> String {
        match self {
            Self::Silence(percent) => format!("silence under {percent}%"),
            Self::Noticed(within) => format!("reconnecting within {} s", within.as_secs()),
            Self::VoiceBack(within) => format!("voice back within {} s", within.as_secs()),
            Self::Freeze(longest) => format!("freeze under {} s", longest.as_secs()),
            Self::SameSession => "same session".to_owned(),
            Self::Waiting(longest) => format!("packets wait under {} ms", longest.as_millis()),
            Self::Connects => "connects".to_owned(),
        }
    }

    pub fn met(self, outcome: &Outcome) -> bool {
        let within = |took: Option<u64>, limit: Duration| {
            took.is_some_and(|took| u128::from(took) <= limit.as_millis())
        };
        match self {
            Self::Silence(percent) => {
                outcome.connected
                    && outcome
                        .up
                        .voice
                        .silent_percent
                        .max(outcome.down.voice.silent_percent)
                        < percent
            }
            Self::Noticed(limit) => within(outcome.noticed_ms, limit),
            Self::VoiceBack(limit) => within(outcome.voice_back_ms, limit),
            Self::Freeze(longest) => {
                let [up, down] = [&outcome.up, &outcome.down].map(|way| way.camera.longest_freeze_ms);
                outcome.connected && u128::from(up.max(down)) < longest.as_millis()
            }
            Self::SameSession => outcome.connected && outcome.rebuilds == 0,
            Self::Waiting(longest) => {
                outcome.connected
                    && u128::from(outcome.up.waited_ms.max(outcome.down.waited_ms))
                        < longest.as_millis()
            }
            Self::Connects => outcome.connected,
        }
    }
}

/// A call to try.
#[derive(Debug, Clone, PartialEq)]
pub struct Scenario {
    pub name: String,
    pub about: String,
    /// The link while the clients join, up and down.
    pub joining: (Shape, Shape),
    /// What happens, and how long after the measurement began.
    pub events: Vec<(Duration, Event)>,
    pub lasts: Duration,
    /// When the connection is lost and when it could work again.
    pub outage: Option<(Duration, Duration)>,
    pub targets: Vec<Target>,
}

/// How long a call is measured that nothing in particular happens to.
const USUAL: Duration = secs(30);

const fn both(shape: Shape) -> Event {
    Event::Link {
        up: shape,
        down: shape,
    }
}

fn steady(name: &str, about: &str, up: Shape, down: Shape, targets: Vec<Target>) -> Scenario {
    Scenario {
        name: name.to_owned(),
        about: about.to_owned(),
        joining: (Shape::GOOD, Shape::GOOD),
        events: vec![(Duration::ZERO, Event::Link { up, down })],
        lasts: USUAL,
        outage: None,
        targets,
    }
}

fn dropout(
    name: &str,
    about: &str,
    down_for: Duration,
    lasts: Duration,
    targets: Vec<Target>,
) -> Scenario {
    let began = secs(3);
    Scenario {
        name: name.to_owned(),
        about: about.to_owned(),
        joining: (Shape::GOOD, Shape::GOOD),
        events: vec![
            (
                began,
                both(Shape {
                    down: true,
                    ..Shape::GOOD
                }),
            ),
            (began + down_for, both(Shape::GOOD)),
        ],
        lasts,
        outage: Some((began, began + down_for)),
        targets,
    }
}

/// The calls that are tried, in the order they are reported.
#[expect(clippy::too_many_lines, reason = "a list reads best in one piece")]
pub fn all() -> Vec<Scenario> {
    let good = Shape::GOOD;
    let loses = |loss, burst| Shape {
        loss,
        burst,
        ..good
    };
    let slow = Shape {
        kbps: Some(600),
        ..good
    };
    let jittery = Shape {
        jitter: ms(100),
        ..good
    };
    let no_udp = Shape {
        no_udp: true,
        ..good
    };
    let same = |name, about, shape, targets| steady(name, about, shape, shape, targets);
    vec![
        same(
            "good",
            "20 ms each way and nothing lost",
            good,
            vec![Target::Silence(0.5)],
        ),
        same(
            "loss-1",
            "1% of packets lost",
            loses(0.01, 1.0),
            vec![Target::Silence(0.5)],
        ),
        same(
            "loss-5",
            "5% of packets lost",
            loses(0.05, 1.0),
            vec![Target::Silence(2.0)],
        ),
        same(
            "bursts",
            "5% lost, four in a row on average",
            loses(0.05, 4.0),
            vec![Target::Silence(5.0)],
        ),
        same(
            "jitter",
            "packets 0 to 100 ms late",
            jittery,
            vec![Target::Silence(0.5)],
        ),
        steady(
            "slow-up",
            "the weak client can send 600 kbit/s",
            slow,
            good,
            vec![Target::Waiting(ms(50)), Target::Silence(1.0)],
        ),
        steady(
            "slow-down",
            "the weak client can receive 600 kbit/s",
            good,
            slow,
            vec![Target::Waiting(ms(50)), Target::Silence(1.0)],
        ),
        Scenario {
            events: vec![
                (Duration::ZERO, Event::Link { up: slow, down: good }),
                (
                    secs(5),
                    Event::Link {
                        up: Shape {
                            kbps: Some(60),
                            ..good
                        },
                        down: good,
                    },
                ),
                (secs(11), Event::Link { up: slow, down: good }),
            ],
            lasts: secs(45),
            ..steady(
                "dip",
                "the weak client can send 600 kbit/s, but for 6 s only 60",
                slow,
                good,
                vec![Target::SameSession],
            )
        },
        dropout(
            "drop-5",
            "no connection for 5 s",
            secs(5),
            secs(30),
            vec![
                Target::SameSession,
                Target::VoiceBack(secs(2)),
                Target::Freeze(secs(8)),
            ],
        ),
        dropout(
            "drop-60",
            "no connection for 60 s, and the address stays",
            secs(60),
            secs(100),
            vec![Target::Noticed(secs(5)), Target::VoiceBack(secs(5))],
        ),
        Scenario {
            name: "signalling".to_owned(),
            about: "only the control connection ends".to_owned(),
            joining: (good, good),
            events: vec![(secs(3), Event::CutSignalling)],
            lasts: secs(20),
            outage: Some((secs(3), secs(3))),
            targets: vec![Target::SameSession, Target::Silence(0.5)],
        },
        Scenario {
            name: "move".to_owned(),
            about: "from Wi-Fi to phone data: another address after 1 s without one".to_owned(),
            joining: (good, good),
            events: vec![(secs(3), Event::Move(secs(1)))],
            lasts: secs(30),
            outage: Some((secs(3), secs(4))),
            targets: vec![
                Target::SameSession,
                Target::VoiceBack(secs(2)),
                Target::Freeze(secs(4)),
            ],
        },
        Scenario {
            joining: (no_udp, no_udp),
            events: Vec::new(),
            lasts: secs(10),
            ..same(
                "no-udp",
                "the network blocks UDP",
                good,
                vec![Target::Connects],
            )
        },
        Scenario {
            joining: (no_udp, no_udp),
            events: vec![
                (
                    secs(3),
                    both(Shape {
                        down: true,
                        ..no_udp
                    }),
                ),
                (secs(8), both(no_udp)),
            ],
            ..dropout(
                "no-udp-drop-5",
                "the network blocks UDP, and is gone for 5 s",
                secs(5),
                secs(30),
                vec![Target::SameSession, Target::VoiceBack(secs(5))],
            )
        },
        Scenario {
            name: "no-udp-move".to_owned(),
            about: "from one network that blocks UDP to another".to_owned(),
            joining: (no_udp, no_udp),
            events: vec![(secs(3), Event::Move(secs(1)))],
            lasts: secs(30),
            outage: Some((secs(3), secs(4))),
            targets: vec![Target::SameSession, Target::VoiceBack(secs(5))],
        },
    ]
}

/// What was asked for on the command line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Options {
    pub scenarios: Vec<Scenario>,
    pub jobs: Option<usize>,
    /// Fail if a target is not met.
    pub check: bool,
    pub list: bool,
    /// Run the one scenario here; the process is already in a network of its own.
    pub inside: bool,
}

pub const USAGE: &str = "\
usage: just test-weak-network [SCENARIO...] [OPTIONS]

With no scenario, all are run. `custom` is one you describe:
  --loss PERCENT    packets lost
  --burst COUNT     how many are lost in a row (1)
  --delay MS        time each way (20)
  --jitter MS       packets come up to this much later (0)
  --up KBPS         what the weak client can send (no limit)
  --down KBPS       what it can receive (no limit)
  --drop SECONDS    then no connection for this long

  --seconds COUNT   how long each call is measured
  --jobs COUNT      calls at a time (one for every two processors)
  --check           fail if a target is not met
  --list            say what the scenarios are";

/// # Errors
/// What was not understood.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut args = args.into_iter();
    let mut options = Options::default();
    let mut names = Vec::new();
    let (mut shape, mut up, mut down) = (Shape::GOOD, None, None);
    let (mut drop, mut seconds, mut described) = (None, None, false);
    while let Some(arg) = args.next() {
        let Some(option) = arg.strip_prefix("--") else {
            names.push(arg);
            continue;
        };
        match option {
            "check" => options.check = true,
            "list" => options.list = true,
            "inside" => options.inside = true,
            "help" => return Err(USAGE.to_owned()),
            _ => {
                let number: f64 = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .filter(|number: &f64| (0.0..=1e6).contains(number))
                    .ok_or_else(|| format!("--{option} needs a number\n\n{USAGE}"))?;
                let time = Duration::from_secs_f64(number / 1000.0);
                match option {
                    "seconds" => seconds = Some(Duration::from_secs_f64(number.max(1.0))),
                    "jobs" => options.jobs = Some((number as usize).max(1)),
                    described_by => {
                        described = true;
                        match described_by {
                            "loss" => shape.loss = (number / 100.0).min(1.0),
                            "burst" => shape.burst = number.max(1.0),
                            "delay" => shape.delay = time,
                            "jitter" => shape.jitter = time,
                            "up" => up = Some((number as u32).max(1)),
                            "down" => down = Some((number as u32).max(1)),
                            "drop" => drop = Some(Duration::from_secs_f64(number)),
                            _ => return Err(format!("there is no --{option}\n\n{USAGE}")),
                        }
                    }
                }
            }
        }
    }
    // A child is told all that was asked for, whichever scenario it runs.
    if described && !options.inside && !names.iter().any(|name| name == "custom") {
        return Err("describe a link only for the scenario `custom`".to_owned());
    }
    let custom = custom(shape, up, down, drop);
    let known = all();
    options.scenarios = if names.is_empty() {
        known
    } else {
        names
            .iter()
            .map(|name| {
                known
                    .iter()
                    .chain([&custom])
                    .find(|scenario| scenario.name == *name)
                    .cloned()
                    .ok_or_else(|| format!("there is no scenario {name}; see --list"))
            })
            .collect::<Result<_, _>>()?
    };
    if let Some(seconds) = seconds {
        for scenario in &mut options.scenarios {
            // Never so short that what happens is not seen through.
            let over = scenario
                .outage
                .map_or(Duration::ZERO, |(_, returned)| returned + secs(10));
            scenario.lasts = seconds.max(over);
        }
    }
    Ok(options)
}

fn custom(shape: Shape, up: Option<u32>, down: Option<u32>, drop: Option<Duration>) -> Scenario {
    let (up, down) = (
        Shape { kbps: up, ..shape },
        Shape {
            kbps: down,
            ..shape
        },
    );
    let mut scenario = steady("custom", "the link you described", up, down, Vec::new());
    if let Some(drop) = drop {
        let began = secs(5);
        let off = Shape {
            down: true,
            ..Shape::GOOD
        };
        scenario.events.push((began, both(off)));
        scenario
            .events
            .push((began + drop, Event::Link { up, down }));
        scenario.outage = Some((began, began + drop));
        scenario.lasts = began + drop + secs(30);
    }
    scenario
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Options, String> {
        parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn everything_is_run_unless_something_is_named() {
        assert_eq!(parsed("").expect("fine").scenarios.len(), all().len());
        let some = parsed("drop-5 good --jobs 1").expect("fine");
        let names: Vec<_> = some.scenarios.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["drop-5", "good"]);
        assert_eq!(some.jobs, Some(1));
    }

    #[test]
    fn names_differ_and_what_happens_does_so_in_order_and_in_time() {
        let all = all();
        for (n, scenario) in all.iter().enumerate() {
            assert!(all[..n].iter().all(|other| other.name != scenario.name));
            assert!(scenario.events.is_sorted_by_key(|(at, _)| *at));
            assert!(scenario.events.iter().all(|(at, _)| *at < scenario.lasts));
        }
    }

    #[test]
    fn a_custom_link_is_what_was_described() {
        let options =
            parsed("custom --loss 3 --burst 2 --delay 60 --up 800 --drop 4").expect("fine");
        let [custom] = &options.scenarios[..] else {
            panic!("one scenario");
        };
        let Event::Link { up, down } = custom.events[0].1 else {
            panic!("a link");
        };
        assert_eq!((up.kbps, down.kbps), (Some(800), None));
        assert!((up.loss - 0.03).abs() < 1e-9);
        assert_eq!(up.delay, ms(60));
        assert_eq!(custom.outage, Some((secs(5), secs(9))));
        // The link is as described again afterwards, not good.
        assert_eq!(custom.events[2].1, custom.events[0].1);
    }

    #[test]
    fn a_named_scenario_runs_beside_a_custom_one() {
        let options = parsed("--inside good --loss 3").expect("fine");
        assert_eq!(options.scenarios, parsed("good").expect("fine").scenarios);
    }

    #[test]
    fn nonsense_is_refused() {
        for line in [
            "nowhere",
            "good --loss 3",
            "custom --loss",
            "custom --loss x",
            "good --colour 3",
        ] {
            assert!(parsed(line).is_err(), "{line}");
        }
    }

    #[test]
    fn a_shorter_run_still_sees_an_outage_through() {
        let options = parsed("drop-60 good --seconds 10").expect("fine");
        assert_eq!(options.scenarios[0].lasts, secs(73));
        assert_eq!(options.scenarios[1].lasts, secs(10));
    }
}
