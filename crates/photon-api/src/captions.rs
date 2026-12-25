//! Captions of what the others in a call say, made on this computer (spec 021 B16).

use std::sync::Arc;

use crate::calls::{Call, Joined};
use crate::session::{Session, SignedIn};
use crate::{Observable, UserId};

/// Where the captions stand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Captions {
    #[default]
    Off,
    /// The speech model is on its way: so many percent of it are here.
    Fetching {
        percent: u8,
    },
    /// The model is being read, which takes some seconds.
    Starting,
    On,
    /// They ended by themselves, for this reason.
    Failed {
        reason: Arc<str>,
    },
}

/// What one person is saying, or said a moment ago.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionLine {
    pub user: UserId,
    pub text: String,
}

/// The captions of the running call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaptionsVm {
    /// This platform can make captions.
    pub offered: bool,
    pub captions: Captions,
    /// Bytes to fetch before the first captions; 0 once the model is here.
    pub to_fetch: u64,
    /// The latest lines, the newest last.
    pub lines: Vec<CaptionLine>,
}

impl CaptionsVm {
    /// Whether captions are wanted, though they may not be there yet.
    #[must_use]
    pub const fn wanted(&self) -> bool {
        matches!(
            self.captions,
            Captions::Fetching { .. } | Captions::Starting | Captions::On
        )
    }
}

/// What the core offers for captions.
pub trait CaptionsApi: Sized {
    fn captions(&self) -> &Observable<CaptionsVm>;

    /// Show captions in this call and later ones, or stop. The first time, this fetches the
    /// speech model.
    fn show_captions(&self, session: &Session<SignedIn>, call: &Call<Joined>, on: bool);
}
