//! Who is heard in a call with a stage (spec 021 B24).
//!
//! Every Photon plays the speakers alone, so somebody who talks without having been let is
//! heard by none of them, whatever their own client does. A Photon that only listens also
//! sends nothing itself.

use std::collections::BTreeSet;

use super::controls::CallControlRequest;
use super::controls::ControlsStatus;

/// Who is heard: everybody, or on a stage these people.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Speakers(Option<BTreeSet<String>>);

impl Speakers {
    /// Nobody but `people` is heard.
    #[must_use]
    pub const fn only(people: BTreeSet<String>) -> Self {
        Self(Some(people))
    }

    /// Whether `user_id` is heard.
    #[must_use]
    pub fn hears(&self, user_id: &str) -> bool {
        self.0
            .as_ref()
            .is_none_or(|people| people.contains(user_id))
    }
}

/// Whether `request` would send something of somebody who only listens.
#[must_use]
pub const fn sends_something(request: &CallControlRequest) -> bool {
    matches!(
        request,
        CallControlRequest::SetMuted(false)
            | CallControlRequest::SetCameraOn(true)
            | CallControlRequest::StartScreenShare
            | CallControlRequest::StartStreamShare
            | CallControlRequest::StartCameraShare(_)
            | CallControlRequest::StartSoundShare(_)
    )
}

/// What stops all that `controls` send.
pub(super) fn stops(controls: &ControlsStatus) -> Vec<CallControlRequest> {
    let shares = controls.screen_live || controls.stream_waiting;
    [
        (controls.microphone_live, CallControlRequest::SetMuted(true)),
        (controls.camera_live, CallControlRequest::SetCameraOn(false)),
        (shares, CallControlRequest::StopScreenShare),
    ]
    .into_iter()
    .filter_map(|(live, stop)| live.then_some(stop))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_is_heard_until_there_is_a_stage() {
        assert!(Speakers::default().hears("@amy:x"));
        let stage = Speakers::only(BTreeSet::from(["@amy:x".to_owned()]));
        assert!(stage.hears("@amy:x"));
        assert!(!stage.hears("@bob:x"));
    }

    #[test]
    fn what_stops_is_not_held_back() {
        assert!(sends_something(&CallControlRequest::StartScreenShare));
        assert!(sends_something(&CallControlRequest::SetMuted(false)));
        assert!(stops(&ControlsStatus::default()).is_empty());
        let stops = stops(&ControlsStatus {
            microphone_live: true,
            stream_waiting: true,
            ..ControlsStatus::default()
        });
        assert_eq!(
            stops,
            [
                CallControlRequest::SetMuted(true),
                CallControlRequest::StopScreenShare
            ]
        );
        assert!(!stops.iter().any(sends_something));
        assert!(!sends_something(&CallControlRequest::Leave));
    }
}
