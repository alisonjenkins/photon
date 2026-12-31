//! The command line: the same flags the Bevy `photon-headless` took.

use std::num::ParseIntError;
use std::time::Duration;

pub const USAGE: &str = "usage: photon-headless [--fake] [--join <room-id>] [--watch-shares] [--exit-after <duration>]\n\
  --fake                 run over the in-memory client (needs a build with the `fake` feature)\n\
  --join <room-id>       join that room's call once signed in\n\
  --watch-shares         receive every screen shared in the call (default: none)\n\
  --exit-after <dur>     exit 0 after this long, e.g. 2s, 500ms, 10m (default: run until killed)";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub fake: bool,
    pub join: Option<String>,
    pub watch_shares: bool,
    pub exit_after: Option<Duration>,
}

/// Why the command line was refused.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    #[error("bad duration {text:?}")]
    BadDuration {
        text: String,
        #[source]
        source: ParseIntError,
    },
    #[error("duration {0:?} is too long")]
    DurationTooLong(String),
    #[error("{0} needs a value")]
    MissingValue(&'static str),
    #[error("unknown argument {0:?}")]
    Unknown(String),
}

/// Parse `2s`, `500ms`, `10m` or a bare number of seconds.
fn parse_duration(text: &str) -> Result<Duration, CliError> {
    const UNITS: [(&str, u64); 3] = [("ms", 1), ("s", 1_000), ("m", 60_000)];
    let (digits, unit_ms) = UNITS
        .iter()
        .find_map(|(suffix, ms)| text.strip_suffix(suffix).map(|n| (n, *ms)))
        .unwrap_or((text, 1_000));
    let amount: u64 = digits.parse().map_err(|source| CliError::BadDuration {
        text: text.to_owned(),
        source,
    })?;
    amount
        .checked_mul(unit_ms)
        .map(Duration::from_millis)
        .ok_or_else(|| CliError::DurationTooLong(text.to_owned()))
}

/// Read the arguments after the program name.
///
/// # Errors
/// [`CliError`] for an unknown flag, a flag without its value, or a bad duration.
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Options, CliError> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fake" => options.fake = true,
            "--join" => {
                options.join = Some(args.next().ok_or(CliError::MissingValue("--join"))?);
            }
            "--watch-shares" => options.watch_shares = true,
            "--exit-after" => {
                let value = args.next().ok_or(CliError::MissingValue("--exit-after"))?;
                options.exit_after = Some(parse_duration(&value)?);
            }
            _ => return Err(CliError::Unknown(arg)),
        }
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn durations_take_units() {
        assert_eq!(parse_duration("2s"), Ok(Duration::from_secs(2)));
        assert_eq!(parse_duration("500ms"), Ok(Duration::from_millis(500)));
        assert_eq!(parse_duration("10m"), Ok(Duration::from_mins(10)));
        assert_eq!(parse_duration("3"), Ok(Duration::from_secs(3)));
        assert!(parse_duration("soon").is_err());
    }

    #[test]
    fn flags_parse_and_unknown_ones_are_named() {
        let parsed = parse_args(args(&[
            "--fake",
            "--join",
            "!r:x",
            "--watch-shares",
            "--exit-after",
            "1s",
        ]));
        assert_eq!(
            parsed,
            Ok(Options {
                fake: true,
                join: Some("!r:x".to_owned()),
                watch_shares: true,
                exit_after: Some(Duration::from_secs(1)),
            })
        );
        assert!(parse_args(args(&["--bogus"])).is_err_and(|e| e.to_string().contains("--bogus")));
        assert_eq!(
            parse_args(args(&["--join"])),
            Err(CliError::MissingValue("--join"))
        );
    }
}
