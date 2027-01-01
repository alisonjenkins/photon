//! What came of each call, and the table of it.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::picture::Sight;
use crate::scenario::Scenario;
use crate::voice::Hearing;

/// How one direction went. `up` is what the weak client sends, as the other hears and sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Way {
    pub voice: Hearing,
    pub camera: Sight,
    /// How long a packet waited behind others, for all but one in twenty.
    pub waited_ms: u32,
    pub kbps: u32,
    /// Packets that did not arrive, in percent.
    pub lost_percent: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// Both clients heard each other.
    pub connected: bool,
    /// From starting both to hearing each other.
    pub joined_ms: Option<u64>,
    pub up: Way,
    pub down: Way,
    /// From the link dying to the weak client starting to reconnect.
    pub noticed_ms: Option<u64>,
    /// From the link dying to its call saying so to the person in it.
    pub shown_ms: Option<u64>,
    /// From the link returning to both hearing each other again.
    pub voice_back_ms: Option<u64>,
    /// How often the weak client built its media connection anew.
    pub rebuilds: usize,
    /// The weak client's call, by the time since the measurement began.
    pub states: Vec<(i64, String)>,
}

/// The table of `results`.
pub fn table(results: &[(Scenario, Outcome)]) -> String {
    const HEAD: [&str; 9] = [
        "scenario",
        "silence",
        "longest gap",
        "voice delay",
        "camera",
        "freeze",
        "waiting",
        "rebuilt",
        "targets",
    ];
    let mut rows = vec![HEAD.map(str::to_owned).to_vec()];
    for (scenario, outcome) in results {
        let Outcome { up, down, .. } = outcome;
        let targets: Vec<String> = scenario
            .targets
            .iter()
            .map(|target| {
                let met = if target.met(outcome) { "met" } else { "MISSED" };
                format!("{met}: {}", target.text())
            })
            .collect();
        let mut row = vec![scenario.name.clone()];
        if outcome.connected {
            let delay = |ms: Option<u64>| ms.map_or_else(|| "?".to_owned(), |ms| ms.to_string());
            row.extend([
                format!(
                    "{:.1} / {:.1} %",
                    up.voice.silent_percent, down.voice.silent_percent
                ),
                format!(
                    "{} / {} ms",
                    up.voice.longest_silence_ms, down.voice.longest_silence_ms
                ),
                format!(
                    "{} / {} ms",
                    delay(up.voice.delay_ms),
                    delay(down.voice.delay_ms)
                ),
                format!(
                    "{:.0} / {:.0} fps",
                    up.camera.pictures_per_second, down.camera.pictures_per_second
                ),
                format!(
                    "{} / {} ms",
                    up.camera.longest_freeze_ms, down.camera.longest_freeze_ms
                ),
                format!("{} / {} ms", up.waited_ms, down.waited_ms),
                outcome.rebuilds.to_string(),
            ]);
        } else {
            row.push("no voice".to_owned());
            row.resize(HEAD.len() - 1, "-".to_owned());
        }
        row.push(targets.join(", "));
        rows.push(row);
    }
    let widths: Vec<usize> = (0..HEAD.len())
        .map(|column| rows.iter().map(|row| row[column].len()).max().unwrap_or(0))
        .collect();
    let mut text = String::new();
    for row in &rows {
        let line: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:width$}"))
            .collect();
        let _ = writeln!(text, "{}", line.join("  ").trim_end());
    }
    for (scenario, outcome) in results
        .iter()
        .filter(|(scenario, _)| scenario.outage.is_some())
    {
        let after = |ms: Option<u64>, never: &str| {
            ms.map_or_else(
                || never.to_owned(),
                |ms| format!("after {:.1} s", ms as f64 / 1000.0),
            )
        };
        let _ = writeln!(
            text,
            "{}: reconnecting began {} and was shown {}; once it could work again, the voice was back {}",
            scenario.name,
            after(outcome.noticed_ms, "never"),
            after(outcome.shown_ms, "never"),
            after(outcome.voice_back_ms, "not at all"),
        );
    }
    text.push_str("Pairs are what the weak client sends / what it receives.\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::all;

    fn of(name: &str) -> Scenario {
        all()
            .into_iter()
            .find(|scenario| scenario.name == name)
            .expect("a scenario")
    }

    #[test]
    fn a_target_is_judged_by_the_worse_way() {
        let mut outcome = Outcome {
            connected: true,
            ..Outcome::default()
        };
        outcome.up.voice.silent_percent = 0.1;
        outcome.down.voice.silent_percent = 13.0;
        let text = table(&[(of("loss-5"), outcome.clone())]);
        assert!(text.contains("MISSED: silence under 2%"), "{text}");
        outcome.down.voice.silent_percent = 1.0;
        let text = table(&[(of("loss-5"), outcome)]);
        assert!(text.contains("met: silence under 2%"), "{text}");
    }

    #[test]
    fn a_call_without_voice_meets_nothing() {
        for scenario in all() {
            let nothing = Outcome::default();
            assert!(
                scenario.targets.iter().all(|target| !target.met(&nothing)),
                "{}",
                scenario.name
            );
        }
        let text = table(&[(of("no-udp"), Outcome::default())]);
        assert!(text.contains("no voice"), "{text}");
    }

    #[test]
    fn an_outage_is_told_in_words() {
        let outcome = Outcome {
            connected: true,
            noticed_ms: Some(53_000),
            ..Outcome::default()
        };
        let text = table(&[(of("drop-60"), outcome)]);
        assert!(
            text.contains("began after 53.0 s and was shown never"),
            "{text}"
        );
        assert!(text.contains("back not at all"), "{text}");
    }
}
