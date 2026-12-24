//! Who may join a room and read it, from and to Matrix's own rules.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::room::JoinRule;
use photon_api::room_access::{JoinChoice, RoomAccess, WhoJoins, WhoReads};

/// Who may join and read `room` now.
pub fn room_access(room: &Room) -> RoomAccess {
    RoomAccess {
        joins: room.join_rule().as_ref().map_or(WhoJoins::Unknown, joins),
        reads: reads(&room.history_visibility_or_default()),
        takes_requests: room
            .clone_info()
            .room_version_rules_or_default()
            .authorization
            .knocking,
    }
}

const fn joins(rule: &JoinRule) -> WhoJoins {
    match rule {
        // `private` was never given a meaning; servers treat it as `invite`.
        JoinRule::Invite | JoinRule::Private => WhoJoins::Chosen(JoinChoice::Invited),
        JoinRule::Knock => WhoJoins::Chosen(JoinChoice::Asking),
        JoinRule::Public => WhoJoins::Chosen(JoinChoice::Anyone),
        JoinRule::Restricted(_) => WhoJoins::SpaceMembers,
        JoinRule::KnockRestricted(_) => WhoJoins::SpaceMembersOrAsking,
        _ => WhoJoins::Unknown,
    }
}

const fn reads(rule: &HistoryVisibility) -> Option<WhoReads> {
    match rule {
        HistoryVisibility::WorldReadable => Some(WhoReads::Anyone),
        HistoryVisibility::Shared => Some(WhoReads::Members),
        HistoryVisibility::Invited => Some(WhoReads::SinceInvited),
        HistoryVisibility::Joined => Some(WhoReads::SinceJoined),
        _ => None,
    }
}

pub const fn join_rule(choice: JoinChoice) -> JoinRule {
    match choice {
        JoinChoice::Invited => JoinRule::Invite,
        JoinChoice::Asking => JoinRule::Knock,
        JoinChoice::Anyone => JoinRule::Public,
    }
}

pub const fn history_rule(who: WhoReads) -> HistoryVisibility {
    match who {
        WhoReads::Anyone => HistoryVisibility::WorldReadable,
        WhoReads::Members => HistoryVisibility::Shared,
        WhoReads::SinceInvited => HistoryVisibility::Invited,
        WhoReads::SinceJoined => HistoryVisibility::Joined,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::room::Restricted;

    use super::*;

    #[test]
    fn every_choice_reads_back_as_itself() {
        for choice in [JoinChoice::Invited, JoinChoice::Asking, JoinChoice::Anyone] {
            assert_eq!(joins(&join_rule(choice)), WhoJoins::Chosen(choice));
        }
        for who in [
            WhoReads::Anyone,
            WhoReads::Members,
            WhoReads::SinceInvited,
            WhoReads::SinceJoined,
        ] {
            assert_eq!(reads(&history_rule(who)), Some(who));
        }
    }

    #[test]
    fn rules_that_name_spaces_and_unknown_ones_are_not_mistaken_for_a_choice() {
        let spaces = Restricted::default;
        assert_eq!(
            joins(&JoinRule::Restricted(spaces())),
            WhoJoins::SpaceMembers
        );
        assert_eq!(
            joins(&JoinRule::KnockRestricted(spaces())),
            WhoJoins::SpaceMembersOrAsking
        );
        assert_eq!(reads(&HistoryVisibility::from("org.example.odd")), None);
    }
}
