//! How one person's voice and pictures reach this device in a call (backlog B13).
//!
//! The figures are only read while a GUI shows them: it names the person with
//! [`ConnectionApi::watch_connection`], and draws [`ConnectionVm::lines`].

use photon_text::tr;
use photon_text::decimal;
use std::fmt::Write as _;

use crate::UserId;
use crate::observable::Observable;

/// Shown until there is a first reading.
pub const MEASURING: &str = "Measuring the connection\u{2026}";
/// Shown when readings came and there was nothing from the person in them.
pub const NOTHING: &str = "Nothing arrives from them now.";
/// Shown when tracks arrive but this build cannot say how, as in the browser.
pub const NOT_MEASURED: &str = "This copy of Photon can't measure the connection.";
/// The same as [`NOTHING`] for the user's own connection.
pub const NOTHING_SENT: &str = "You send nothing now.";

/// What a track carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Carries {
    Voice,
    Camera,
    Screen,
    ScreenSound,
}

impl Carries {
    fn label(self) -> &'static str {
        match self {
            Self::Voice => tr!("Voice"),
            Self::Camera => tr!("Camera"),
            Self::Screen => tr!("Screen"),
            Self::ScreenSound => tr!("Screen sound"),
        }
    }

    const fn is_picture(self) -> bool {
        matches!(self, Self::Camera | Self::Screen)
    }
}

/// How one of the person's tracks arrives, over the last few seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackConnection {
    pub carries: Carries,
    pub kbps: u32,
    /// Pictures drawn from it each second; `None` for sound.
    pub fps: Option<u32>,
    /// `None` until a report has arrived, which is not the same as none lost.
    pub lost_percent: Option<f32>,
    pub jitter_ms: Option<f32>,
}

impl TrackConnection {
    /// The track on one line, with what nobody measured left out.
    #[must_use]
    pub fn line(&self) -> String {
        let label = self.carries.label();
        if self.kbps == 0 {
            return tr!("{label}: nothing arrives", label = label);
        }
        // Writing to a string cannot fail.
        let mut line = format!("{label}: {} kb/s", self.kbps);
        if let Some(fps) = self.fps.filter(|_| self.carries.is_picture()) {
            let _ = line.write_str(&tr!(", {fps} fps", fps = fps));
        }
        if let Some(lost) = self.lost_percent {
            let _ = line.write_str(&tr!(", {lost}% lost", lost = decimal(&format!("{lost:.1}"))));
        }
        if let Some(jitter) = self.jitter_ms {
            let _ = line.write_str(&tr!(", {jitter} ms jitter", jitter = format!("{jitter:.0}")));
        }
        line
    }
}

/// The line for a tile whose picture is this large, as it arrives.
#[must_use]
pub fn picture_line((width, height): (u32, u32)) -> String {
    tr!("Picture: {width} × {height}", width = width, height = height)
}

/// How the watched person reaches this device, or how the user reaches the call server.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionVm {
    pub user: UserId,
    /// The person is the user, so the figures are of what they send to the call server.
    pub own: bool,
    /// Tracks travel that the transport has no figures for.
    pub unmeasured: bool,
    /// Sorted by what they carry; at most one of each.
    pub tracks: Vec<TrackConnection>,
    /// The round trip to the call server that sends their tracks.
    pub round_trip_ms: Option<f32>,
}

impl ConnectionVm {
    /// The figures as every GUI words them, one line each.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        if self.tracks.is_empty() {
            let nothing = if self.unmeasured {
                tr(NOT_MEASURED)
            } else if self.own {
                tr(NOTHING_SENT)
            } else {
                tr(NOTHING)
            };
            return vec![nothing.to_owned()];
        }
        self.tracks
            .iter()
            .map(TrackConnection::line)
            .chain(
                self.round_trip_ms
                    .map(|ms| tr!("Call server: {ms} ms there and back", ms = format!("{ms:.0}"))),
            )
            .collect()
    }
}

/// How a person in the call reaches this device.
pub trait ConnectionApi {
    /// The watched person's latest reading. `None` until the first one, and while nobody is
    /// watched or no call runs.
    fn connection(&self) -> &Observable<Option<ConnectionVm>>;

    /// Read `user`'s connection, which may be the user's own, about once a second from now on; `None` stops. Naming the
    /// person already watched changes nothing.
    fn watch_connection(&self, user: Option<&UserId>);
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn track(carries: Carries) -> TrackConnection {
        TrackConnection {
            carries,
            kbps: 32,
            fps: None,
            lost_percent: None,
            jitter_ms: None,
        }
    }

    #[test]
    fn a_line_says_only_what_was_measured() {
        assert_eq!(track(Carries::Voice).line(), "Voice: 32 kb/s");
        let camera = TrackConnection {
            kbps: 1400,
            fps: Some(30),
            lost_percent: Some(0.44),
            jitter_ms: Some(3.2),
            ..track(Carries::Camera)
        };
        assert_eq!(
            camera.line(),
            "Camera: 1400 kb/s, 30 fps, 0.4% lost, 3 ms jitter"
        );
    }

    #[test]
    fn a_picture_says_its_size() {
        assert_eq!(picture_line((1280, 720)), "Picture: 1280 \u{d7} 720");
    }

    #[test]
    fn a_silent_track_says_so_and_nothing_else() {
        let dead = TrackConnection {
            kbps: 0,
            fps: Some(0),
            lost_percent: Some(0.0),
            ..track(Carries::Camera)
        };
        assert_eq!(dead.line(), "Camera: nothing arrives");
    }

    #[test]
    fn the_round_trip_comes_last_and_only_beside_a_track() {
        let mut vm = ConnectionVm {
            user: UserId::new("@a:x.test"),
            own: false,
            unmeasured: false,
            tracks: vec![track(Carries::Voice)],
            round_trip_ms: Some(24.4),
        };
        assert_eq!(
            vm.lines(),
            ["Voice: 32 kb/s", "Call server: 24 ms there and back"]
        );
        vm.tracks.clear();
        assert_eq!(vm.lines(), [NOTHING]);
        vm.own = true;
        assert_eq!(vm.lines(), [NOTHING_SENT]);
        vm.unmeasured = true;
        assert_eq!(vm.lines(), [NOT_MEASURED]);
    }
}
