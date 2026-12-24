//! How well each person of the call reaches this device, measured about once a second while
//! the user has the readout open (spec 021 B13).
//!
//! The numbers describe the way from the media server to here. They say nothing of a
//! person's own upload, which only their device knows.

use std::sync::Arc;

use crate::Observable;
use crate::UserId;
use crate::calls::Call;
use crate::calls::Joined;

/// The pictures of one camera or shared screen. `None` is "not known yet".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PictureStats {
    /// Width and height in pixels.
    pub size: Option<(u32, u32)>,
    pub fps: Option<u32>,
}

/// What arrives from one device in the call. `None` is "not measured", never zero.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonStats {
    pub user: UserId,
    /// Which of their devices this is; `None` while they are heard from only one.
    pub device: Option<Arc<str>>,
    pub round_trip_ms: Option<u32>,
    /// The worst of their tracks, to a tenth of a percent.
    pub loss_pct: Option<f32>,
    /// The worst of their tracks.
    pub jitter_ms: Option<u32>,
    /// Everything they send here added up, packets sent again included.
    pub kbps: Option<u32>,
    /// `None` while their camera is off.
    pub camera: Option<PictureStats>,
    /// `None` while they share no screen that is watched here.
    pub screen: Option<PictureStats>,
}

/// The live connection readout.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum LiveStatsVm {
    /// Not open: nothing is measured.
    #[default]
    Closed,
    /// Open, and nobody's media has been measured yet.
    Measuring,
    /// Open, but this build's media transport cannot measure, as in a browser.
    NotMeasured,
    /// One entry per device heard from, sorted by user.
    People(Arc<[PersonStats]>),
}

impl LiveStatsVm {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        !matches!(self, Self::Closed)
    }
}

/// The live connection readout of the running call.
pub trait LiveStatsApi: Sized {
    fn live_stats(&self) -> &Observable<LiveStatsVm>;

    /// Open or close the readout. It closes by itself when the call ends.
    fn show_live_stats(&self, call: &Call<Joined>, open: bool);
}
