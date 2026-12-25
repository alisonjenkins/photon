//! What people draw on the screens shared in the call (spec 021 B38).
//!
//! A mark goes straight to each device in the call ([`photon_matrixrtc::share_mark`]) once the
//! line is finished, and shows for [`SHOWN_FOR`] on every device that has the share on screen.

use std::sync::Arc;
use std::time::Duration;

use photon_api::UserId;
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::share::ShareMarkVm;
use photon_api::share_zoom::Point;
use photon_matrixrtc::share_mark::{ACROSS, MOST_POINTS, ShareMark};
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage};
use photon_platform::call_media::{ParticipantId, TrackKind};

use super::frames::target;
use super::status::CallDetail;
use super::tiles::TileTrack;

/// How long a mark shows. Decided: long enough to be found and talked about.
pub const SHOWN_FOR: Duration = Duration::from_secs(6);
/// The most marks of one person shown at a time, so that nobody can cover a share.
const EACH: usize = 12;
/// The most marks shown at a time.
const ALL: usize = 48;

/// A mark that shows now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownMark {
    /// The user id of who drew it.
    pub by: String,
    pub mark: ShareMark,
}

/// The marks that show now, the oldest first.
#[derive(Debug, Default)]
pub struct ShareMarks(Vec<(Duration, ShownMark)>);

impl ShareMarks {
    /// This user, `by`, drew `mark` at `now`.
    pub fn drew(&mut self, by: &str, mark: ShareMark, now: Duration) -> bool {
        let of_theirs = self.0.iter().filter(|(_, shown)| shown.by == by).count();
        if of_theirs >= EACH || self.0.len() >= ALL {
            tracing::debug!(of_theirs, "dropped a mark on a share: too many at once");
            return false;
        }
        let until = now.saturating_add(SHOWN_FOR);
        let by = by.to_owned();
        self.0.push((until, ShownMark { by, mark }));
        true
    }

    /// Takes in a mark another device sent, at `now`; `true` when it shows. Dropped are those
    /// of anybody not in the call.
    pub fn heard(
        &mut self,
        event: &ReceivedToDevice,
        in_call: &[ParticipantId],
        now: Duration,
    ) -> bool {
        let known = in_call.iter().any(|participant| {
            participant.user_id == event.user_id && participant.device_id == event.device_id
        });
        let mark = ShareMark::read(&event.content);
        match mark.filter(|_| known) {
            Some(mark) => self.drew(&event.user_id, mark, now),
            None => {
                tracing::warn!(known, "dropped a mark on a share");
                false
            }
        }
    }

    /// Drops the marks that have shown for long enough at `now`; whether there were any.
    pub fn fade(&mut self, now: Duration) -> bool {
        let before = self.0.len();
        self.0.retain(|(until, _)| *until > now);
        self.0.len() != before
    }

    /// The marks to show, the oldest first.
    #[must_use]
    pub fn shown(&self) -> Vec<ShownMark> {
        self.0.iter().map(|(_, shown)| shown.clone()).collect()
    }
}

/// What the user drew on the screen shown at `on`; `None` when no screen of the call shows
/// there.
#[must_use]
pub fn drawn(detail: &CallDetail, on: &FrameTarget, line: &[Point]) -> Option<ShareMark> {
    let on = if own_screen(detail) == Some(on) {
        detail.members.own.clone()?
    } else {
        let sharing = detail.remote.is_sharing(on.user.as_str());
        (sharing && on.track == VideoTrack::Screen).then(|| ParticipantId {
            user_id: on.user.as_str().to_owned(),
            device_id: on.device.as_str().to_owned(),
        })?
    };
    mark(on, line)
}

/// The marks of `detail` as a GUI shows them.
#[must_use]
pub fn vms(detail: &CallDetail) -> Arc<[ShareMarkVm]> {
    let own = detail.members.own.as_ref();
    let shown = detail.share_marks.iter().filter_map(|ShownMark { by, mark }| {
        let on = ParticipantId {
            user_id: mark.user_id.clone(),
            device_id: mark.device_id.clone(),
        };
        let on = if own == Some(&on) {
            own_screen(detail)?.clone()
        } else {
            target(&on, VideoTrack::Screen)
        };
        let share = |place: u16| f32::from(place) / f32::from(ACROSS);
        let points = mark.line.iter().map(|(x, y)| Point::new(share(*x), share(*y)));
        Some(ShareMarkVm {
            by: UserId::new(by.as_str()),
            on,
            line: points.collect(),
        })
    });
    shown.collect()
}

/// Where this device's own share is previewed.
fn own_screen(detail: &CallDetail) -> Option<&FrameTarget> {
    let own = |tile: &&TileTrack| tile.participant.is_none() && tile.kind == TrackKind::Screen;
    detail.tiles.iter().find(own).map(|tile| &tile.target)
}

/// `line` as a mark on the share of `on`; `None` for no points. A line of many points keeps
/// [`MOST_POINTS`] of them, spread evenly.
fn mark(on: ParticipantId, line: &[Point]) -> Option<ShareMark> {
    let last = line.len().checked_sub(1)?;
    let steps = last.min(MOST_POINTS.saturating_sub(1));
    let line = (0..=steps)
        .filter_map(|step| line.get(step.saturating_mul(last).checked_div(steps).unwrap_or(0)))
        .map(|at| (place(at.x), place(at.y)))
        .collect();
    Some(ShareMark {
        user_id: on.user_id,
        device_id: on.device_id,
        line,
    })
}

/// Where `at`, 0 to 1 across the picture, is of [`ACROSS`].
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the range first"
)]
fn place(at: f32) -> u16 {
    (at.clamp(0.0, 1.0) * f32::from(ACROSS)).round() as u16
}

/// The messages that show `mark` on each device `in_call`.
pub(super) fn messages(
    room_id: &str,
    mark: &ShareMark,
    in_call: &[ParticipantId],
) -> Vec<ToDeviceMessage> {
    in_call
        .iter()
        .map(|participant| ToDeviceMessage {
            event_type: ShareMark::event_type(),
            user_id: participant.user_id.clone(),
            device_id: participant.device_id.clone(),
            content: mark.content(room_id),
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, reason = "small numbers")]
mod tests {
    use super::*;

    const NOW: Duration = Duration::from_secs(100);

    fn device(name: &str) -> ParticipantId {
        ParticipantId {
            user_id: format!("@{name}:x"),
            device_id: "PC".to_owned(),
        }
    }

    fn drawn() -> ShareMark {
        ShareMark {
            user_id: "@bob:x".to_owned(),
            device_id: "PC".to_owned(),
            line: vec![(1, 2)],
        }
    }

    fn from(name: &str) -> ReceivedToDevice {
        ReceivedToDevice {
            event_type: ShareMark::event_type(),
            user_id: format!("@{name}:x"),
            device_id: "PC".to_owned(),
            content: drawn().content("!call:x"),
        }
    }

    #[test]
    fn a_mark_shows_for_a_while_and_only_from_somebody_in_the_call() {
        let mut marks = ShareMarks::default();
        assert!(!marks.heard(&from("eve"), &[device("amy")], NOW));
        assert!(marks.heard(&from("amy"), &[device("amy")], NOW));
        let shown = marks.shown();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown.first().map(|mark| mark.by.as_str()), Some("@amy:x"));

        assert!(!marks.fade(NOW + SHOWN_FOR / 2));
        assert!(marks.fade(NOW + SHOWN_FOR));
        assert!(marks.shown().is_empty());
        assert!(!marks.fade(NOW + SHOWN_FOR), "nothing is left to fade");
    }

    #[test]
    fn one_person_cannot_cover_a_share_nor_can_all_of_them() {
        let mut marks = ShareMarks::default();
        let many = |marks: &mut ShareMarks, by: &str| {
            (0..100)
                .filter(|_| marks.drew(by, drawn(), NOW))
                .count()
        };
        assert_eq!(many(&mut marks, "@amy:x"), EACH);
        assert_eq!(many(&mut marks, "@bob:x"), EACH, "the others still can");
        for more in 0..10 {
            many(&mut marks, &format!("@{more}:x"));
        }
        assert_eq!(marks.shown().len(), ALL);
    }

    #[test]
    fn a_long_line_keeps_its_ends_and_fits_in_a_message() {
        let points: Vec<Point> = (0..=1_000_u16)
            .map(|step| Point::new(f32::from(step) / 1_000.0, 0.5))
            .collect();
        let line = mark(device("bob"), &points).map(|mark| mark.line);
        let line = line.unwrap_or_default();
        assert_eq!(line.len(), MOST_POINTS);
        assert_eq!(line.first(), Some(&(0, 5_000)));
        assert_eq!(line.last(), Some(&(ACROSS, 5_000)));
        assert!(line.is_sorted(), "in the order it was drawn");
    }

    #[test]
    fn a_click_is_a_mark_of_one_point_kept_on_the_picture() {
        let line = |points: &[Point]| mark(device("bob"), points).map(|mark| mark.line);
        assert_eq!(line(&[Point::new(0.25, 0.75)]), Some(vec![(2_500, 7_500)]));
        assert_eq!(line(&[Point::new(-1.0, 7.0)]), Some(vec![(0, ACROSS)]));
        assert_eq!(line(&[]), None);
    }
}
