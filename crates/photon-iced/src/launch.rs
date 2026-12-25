//! The bin's command line.
//!
//! A bare launch opens the user's real account, as the Bevy client does (spec 017, T029).
//! `--fake` runs the core's in-memory back-end instead, and `--test-account` the test account
//! that the isolated measuring harness signs in on the local test homeserver. A link to a room, a person or a
//! message opens there, which is how the desktop starts Photon for one.

use std::time::Duration;

#[cfg(feature = "bin")]
use photon_core::outside_keys::CallKey;

/// Which back-end the core runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The user's account: the saved session from the system keyring, or a sign-in.
    Real,
    /// The in-memory homeserver (`--fake`).
    InMemory,
    /// The saved session of a test account, restored from the encrypted secrets file
    /// (`--test-account`). Only the measuring harness, with its private home, runs it.
    TestAccount,
}

/// How to start the bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The back-end the core runs on.
    pub backend: Backend,
    /// Close the window after this long, for timing runs; `None` keeps it open until closed.
    pub exit_after: Option<Duration>,
    /// The Matrix link to open once the user is signed in.
    pub link: Option<String>,
}

/// Why the command line was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    #[error("pass one back-end: --fake and --test-account were both given")]
    BothBackends,
    #[error("--exit-after takes whole seconds, got {0:?}")]
    BadExitAfter(String),
    #[error("--exit-after needs a number of seconds")]
    MissingExitAfter,
    #[error(
        "unknown argument {0:?}; photon-iced takes --fake or --test-account (none opens your \
         account), --exit-after <seconds>, and a Matrix link to a room, message or person, or \
         only --toggle-mute, --toggle-deafen or --save-clip to press that key in the Photon that is running"
    )]
    Unknown(String),
}

/// The call key this run is to press in the Photon that is running, when that is all it was
/// asked to do.
#[cfg(feature = "bin")]
#[must_use]
pub fn call_key(args: &[String]) -> Option<CallKey> {
    match args {
        [only] if only == "--toggle-mute" => Some(CallKey::Mute),
        [only] if only == "--toggle-deafen" => Some(CallKey::Deafen),
        [only] if only == "--save-clip" => Some(CallKey::SaveClip),
        _ => None,
    }
}

impl Launch {
    /// Read the arguments after the program name.
    ///
    /// # Errors
    ///
    /// When both back-end flags are named, an argument is unknown, or `--exit-after` has no whole number
    /// of seconds.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, LaunchError> {
        let mut fake = false;
        let mut test_account = false;
        let mut exit_after = None;
        let mut link = None;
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
                _ if is_matrix_link(&arg) => link = Some(arg),
                _ => return Err(LaunchError::Unknown(arg)),
            }
        }
        let backend = match (fake, test_account) {
            (true, false) => Backend::InMemory,
            (false, true) => Backend::TestAccount,
            (true, true) => return Err(LaunchError::BothBackends),
            (false, false) => Backend::Real,
        };
        Ok(Self {
            backend,
            exit_after,
            link,
        })
    }
}

/// Whether `arg` is a link for Photon. The shell says so when it is one that cannot be opened.
fn is_matrix_link(arg: &str) -> bool {
    let starts = |prefix: &str| {
        arg.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    starts("matrix:") || starts("https://matrix.to/")
}
