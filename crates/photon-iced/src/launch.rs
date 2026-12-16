//! The spike bin's command line.
//!
//! The spike runs on the core's in-memory back-end, or on a test account that the isolated
//! measuring harness signs in on the local test homeserver. Neither is the default: a launch
//! that names no back-end fails and says why instead of quietly reaching a homeserver.

use std::time::Duration;

/// Which back-end the core runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The in-memory homeserver (`--fake`).
    InMemory,
    /// The saved session of a test account, restored from the encrypted secrets file
    /// (`--test-account`). Only the measuring harness, with its private home, runs it.
    TestAccount,
}

/// How to start the spike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The back-end the core runs on.
    pub backend: Backend,
    /// Close the window after this long, for timing runs; `None` keeps it open until closed.
    pub exit_after: Option<Duration>,
}

/// Why the command line was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    #[error(
        "photon-iced needs a back-end: pass --fake for the in-memory one, or --test-account \
         inside the measuring harness (no real account or keyring is touched)"
    )]
    NoBackend,
    #[error("pass one back-end: --fake and --test-account were both given")]
    BothBackends,
    #[error("--exit-after takes whole seconds, got {0:?}")]
    BadExitAfter(String),
    #[error("--exit-after needs a number of seconds")]
    MissingExitAfter,
    #[error(
        "unknown argument {0:?}; photon-iced takes --fake or --test-account, and --exit-after <seconds>"
    )]
    Unknown(String),
}

impl Launch {
    /// Read the arguments after the program name.
    ///
    /// # Errors
    ///
    /// When no back-end or both are named, an argument is unknown, or `--exit-after` has no whole number
    /// of seconds.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, LaunchError> {
        let mut fake = false;
        let mut test_account = false;
        let mut exit_after = None;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--fake" => fake = true,
                "--test-account" => test_account = true,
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
        let backend = match (fake, test_account) {
            (true, false) => Backend::InMemory,
            (false, true) => Backend::TestAccount,
            (true, true) => return Err(LaunchError::BothBackends),
            (false, false) => return Err(LaunchError::NoBackend),
        };
        Ok(Self {
            backend,
            exit_after,
        })
    }
}
