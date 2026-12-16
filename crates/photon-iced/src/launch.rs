//! The spike bin's command line.
//!
//! The spike runs only on the core's in-memory back-end until Alison approves it on a real
//! account, so `--fake` is required rather than defaulted: a launch that omits it fails and
//! says why instead of quietly reaching a homeserver.

use std::time::Duration;

/// How to start the spike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Close the window after this long, for timing runs; `None` keeps it open until closed.
    pub exit_after: Option<Duration>,
}

/// Why the command line was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    #[error(
        "photon-iced runs only on the in-memory back-end for now: pass --fake (no real account \
         or keyring is touched)"
    )]
    NotFake,
    #[error("--exit-after takes whole seconds, got {0:?}")]
    BadExitAfter(String),
    #[error("--exit-after needs a number of seconds")]
    MissingExitAfter,
    #[error("unknown argument {0:?}; photon-iced takes --fake and --exit-after <seconds>")]
    Unknown(String),
}

impl Launch {
    /// Read the arguments after the program name.
    ///
    /// # Errors
    ///
    /// When `--fake` is missing, an argument is unknown, or `--exit-after` has no whole number
    /// of seconds.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, LaunchError> {
        let mut fake = false;
        let mut exit_after = None;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--fake" => fake = true,
                "--exit-after" => {
                    let seconds = args.next().ok_or(LaunchError::MissingExitAfter)?;
                    let seconds = seconds
                        .parse()
                        .map_err(|_| LaunchError::BadExitAfter(seconds))?;
                    exit_after = Some(Duration::from_secs(seconds));
                }
                _ => return Err(LaunchError::Unknown(arg)),
            }
        }
        if !fake {
            return Err(LaunchError::NotFake);
        }
        Ok(Self { exit_after })
    }
}
