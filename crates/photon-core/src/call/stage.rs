//! Who is heard in a call with a stage (spec 021 B24).
//!
//! Every Photon plays the speakers alone, so somebody who talks without having been let is
//! heard by none of them, whatever their own client does. A Photon that only listens also
//! sends nothing itself.

use std::collections::BTreeSet;

use super::controls::CallControlRequest;
use super::controls::ControlsStatus;

/// Who is heard: everybody, or on a stage these people; and of them, those of the own group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Speakers {
    stage: Option<BTreeSet<String>>,
    within: Within,
}

/// The people of the own breakout room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Within {
    These(BTreeSet<String>),
    /// The main room, which has everybody whom no group has.
    AllBut(BTreeSet<String>),
}

impl Default for Within {
    fn default() -> Self {
        Self::AllBut(BTreeSet::new())
    }
}

impl Within {
    /// Whether `user_id` is there.
    #[must_use]
    pub fn holds(&self, user_id: &str) -> bool {
        match self {
            Self::These(people) => people.contains(user_id),
            Self::AllBut(people) => !people.contains(user_id),
        }
    }
}

impl Speakers {
    /// Nobody but `people` is heard.
    #[must_use]
    pub const fn only(people: BTreeSet<String>) -> Self {
        Self {
            stage: Some(people),
            within: Within::AllBut(BTreeSet::new()),
        }
    }

    /// These, and of them only those `within` a group.
    #[must_use]
    pub fn of(self, within: Within) -> Self {
        Self { within, ..self }
    }

    /// Whether `user_id` is heard.
    #[must_use]
    pub fn hears(&self, user_id: &str) -> bool {
        let speaks = self
            .stage
            .as_ref()
            .is_none_or(|people| people.contains(user_id));
        speaks && self.within.holds(user_id)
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
    let shares = controls.screen_live || controls.screen_picking || controls.stream_waiting;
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
    fn a_group_hears_only_the_speakers_among_its_own() {
        let people = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let group = Within::These(people(&["@amy:x", "@bob:x"]));
        let heard = Speakers::only(people(&["@amy:x", "@cat:x"])).of(group);
        assert!(heard.hears("@amy:x"));
        assert!(!heard.hears("@bob:x") && !heard.hears("@cat:x"));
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
