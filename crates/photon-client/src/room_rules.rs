//! The power level each thing done in a room needs, and changing it.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::{MessageLikeEventType, StateEventType, TimelineEventType};
use matrix_sdk::ruma::{Int, UserId};
use photon_api::room_rules::RoomAction;

use crate::moderation::number;

/// The power levels of a room's actions, beside this account's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomLevels {
    /// This account's; [`i64::MAX`] for a room creator, who outranks every level.
    pub own: i64,
    /// The level of someone nobody gave one.
    pub everyone: i64,
    /// What each action needs, in the order of [`RoomAction::ALL`].
    pub needed: Vec<(RoomAction, i64)>,
}

/// What `levels` ask for each action, beside what `me` has.
pub fn room_levels(levels: &RoomPowerLevels, me: &UserId) -> RoomLevels {
    RoomLevels {
        own: number(levels.for_user(me)),
        everyone: i64::from(levels.users_default),
        needed: RoomAction::ALL
            .into_iter()
            .map(|action| (action, i64::from(needed(levels, action))))
            .collect(),
    }
}

/// The state that `action` changes, when it is changing state.
const fn states(action: RoomAction) -> &'static [StateEventType] {
    match action {
        RoomAction::JoinCalls => &[StateEventType::CallMember],
        RoomAction::Pin => &[StateEventType::RoomPinnedEvents],
        RoomAction::ChangeAbout => &[
            StateEventType::RoomName,
            StateEventType::RoomTopic,
            StateEventType::RoomAvatar,
        ],
        RoomAction::ChangeAccess => &[
            StateEventType::RoomJoinRules,
            StateEventType::RoomHistoryVisibility,
        ],
        RoomAction::ChangeRoles => &[StateEventType::RoomPowerLevels],
        RoomAction::SendMessages
        | RoomAction::MentionEveryone
        | RoomAction::Invite
        | RoomAction::RemoveMessages
        | RoomAction::RemovePeople
        | RoomAction::Ban => &[],
    }
}

/// The messages people send, which a room may ask more for than for other events.
const MESSAGES: [MessageLikeEventType; 2] = [
    MessageLikeEventType::RoomMessage,
    MessageLikeEventType::RoomEncrypted,
];

/// The level `action` needs: all of it, where it is more than one event.
fn needed(levels: &RoomPowerLevels, action: RoomAction) -> Int {
    match action {
        RoomAction::SendMessages => MESSAGES
            .into_iter()
            .map(|kind| levels.for_message(kind))
            .fold(levels.events_default, Int::max),
        RoomAction::MentionEveryone => levels.notifications.room,
        RoomAction::Invite => levels.invite,
        RoomAction::RemoveMessages => levels.redact,
        RoomAction::RemovePeople => levels.kick,
        RoomAction::Ban => levels.ban,
        RoomAction::JoinCalls
        | RoomAction::Pin
        | RoomAction::ChangeAbout
        | RoomAction::ChangeAccess
        | RoomAction::ChangeRoles => states(action)
            .iter()
            .map(|kind| levels.for_state(kind.clone()))
            .fold(Int::MIN, Int::max),
    }
}

/// Make `action` need `level`.
pub fn set_needed(levels: &mut RoomPowerLevels, action: RoomAction, level: Int) {
    match action {
        RoomAction::SendMessages => {
            levels.events_default = level;
            // Their own entries would win over the default.
            for kind in MESSAGES {
                levels.events.remove(&TimelineEventType::from(kind));
            }
        }
        RoomAction::MentionEveryone => levels.notifications.room = level,
        RoomAction::Invite => levels.invite = level,
        RoomAction::RemoveMessages => levels.redact = level,
        RoomAction::RemovePeople => levels.kick = level,
        RoomAction::Ban => levels.ban = level,
        RoomAction::JoinCalls
        | RoomAction::Pin
        | RoomAction::ChangeAbout
        | RoomAction::ChangeAccess
        | RoomAction::ChangeRoles => {
            for kind in states(action) {
                levels
                    .events
                    .insert(TimelineEventType::from(kind.clone()), level);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsSource;
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, user_id};

    use super::*;

    fn levels() -> RoomPowerLevels {
        let creator = user_id!("@me:example.org").to_owned();
        RoomPowerLevels::new(
            RoomPowerLevelsSource::None,
            &AuthorizationRules::V11,
            [creator],
        )
    }

    #[test]
    fn a_new_rooms_levels_are_read_beside_the_accounts_own() {
        let read = room_levels(&levels(), user_id!("@me:example.org"));
        assert_eq!((read.own, read.everyone), (100, 0));
        let needed = |action| {
            read.needed
                .iter()
                .find(|(listed, _)| *listed == action)
                .map(|(_, level)| *level)
        };
        assert_eq!(needed(RoomAction::SendMessages), Some(0));
        assert_eq!(needed(RoomAction::Ban), Some(50));
        assert_eq!(needed(RoomAction::ChangeAbout), Some(50));
    }

    #[test]
    fn each_action_is_set_alone_and_reads_back() {
        for action in RoomAction::ALL {
            let mut changed = levels();
            set_needed(&mut changed, action, int!(70));
            for other in RoomAction::ALL {
                let expected = if other == action {
                    int!(70)
                } else {
                    needed(&levels(), other)
                };
                assert_eq!(needed(&changed, other), expected, "{action:?} on {other:?}");
            }
        }
    }

    #[test]
    fn an_action_of_several_events_needs_the_most_any_of_them_does() {
        let mut levels = levels();
        levels.events.insert(TimelineEventType::RoomTopic, int!(80));
        levels
            .events
            .insert(TimelineEventType::RoomEncrypted, int!(20));
        assert_eq!(needed(&levels, RoomAction::ChangeAbout), int!(80));
        assert_eq!(needed(&levels, RoomAction::SendMessages), int!(20));
        set_needed(&mut levels, RoomAction::SendMessages, int!(0));
        assert_eq!(needed(&levels, RoomAction::SendMessages), int!(0));
    }
}
