//! Who may join a room and read it, from and to Matrix's own rules.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::retention::RoomRetentionEventContent;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::room::AllowRule;
use matrix_sdk::ruma::room::JoinRule;
use matrix_sdk::ruma::room::Restricted;
use photon_api::keeping::KeepFor;
use photon_api::keeping::Keeping;
use photon_api::room_access::{JoinChoice, RoomAccess, WhoJoins, WhoReads};

/// Who may join and read `room` now, and for how long. The homeserver's limits are those it was
/// last asked for.
pub fn room_access(room: &Room) -> RoomAccess {
    let rules = room.clone_info().room_version_rules_or_default().authorization;
    RoomAccess {
        joins: room.join_rule().as_ref().map_or(WhoJoins::Unknown, joins),
        reads: reads(&room.history_visibility_or_default()),
        takes_requests: rules.knocking,
        takes_spaces: rules.restricted_join_rule,
        keeps: keeps(room),
    }
}

fn keeps(room: &Room) -> Option<Keeping> {
    let known = room.client().subscribe_to_retention_configuration().get()?;
    let real = room.effective_retention_with_server_config(known.data());
    Some(Keeping {
        asked: room.retention().and_then(|asked| asked.max_lifetime()),
        real: real.and_then(|real| real.max_lifetime()),
    })
}

/// The room's rule that keeps messages for `keep`.
pub fn keeping_rule(keep: KeepFor) -> RoomRetentionEventContent {
    keep.age()
        .and_then(|age| RoomRetentionEventContent::new().at_most(age))
        .unwrap_or_default()
}

/// The rooms, spaces as a rule, whose members may join `room` now.
pub fn let_in(room: &Room) -> Vec<String> {
    room.join_rule()
        .as_ref()
        .map(allowed)
        .unwrap_or_default()
        .iter()
        .filter_map(|rule| match rule {
            AllowRule::RoomMembership(member) => Some(member.room_id.to_string()),
            _ => None,
        })
        .collect()
}

fn allowed(rule: &JoinRule) -> &[AllowRule] {
    match rule {
        JoinRule::Restricted(rule) | JoinRule::KnockRestricted(rule) => &rule.allow,
        _ => &[],
    }
}

/// `now` changed to let in the members of `spaces`. People who may ask to join still may, where
/// `both` says the room's version has a rule for that; conditions this client does not know
/// stay.
pub fn joins_from(now: Option<&JoinRule>, spaces: Vec<OwnedRoomId>, both: bool) -> JoinRule {
    let mut allow: Vec<AllowRule> = now
        .map(allowed)
        .unwrap_or_default()
        .iter()
        .filter(|rule| !matches!(rule, AllowRule::RoomMembership(_)))
        .cloned()
        .collect();
    allow.extend(spaces.into_iter().map(AllowRule::room_membership));
    let asking = matches!(now, Some(JoinRule::Knock | JoinRule::KnockRestricted(_)));
    match (allow.is_empty(), asking) {
        (true, true) => JoinRule::Knock,
        (true, false) => JoinRule::Invite,
        (false, true) if both => JoinRule::KnockRestricted(Restricted::new(allow)),
        (false, _) => JoinRule::Restricted(Restricted::new(allow)),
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
#[allow(clippy::expect_used, reason = "a test that panics is a failing test")]
mod tests {
    use matrix_sdk::ruma::owned_room_id;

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
    fn letting_spaces_in_keeps_who_may_ask_and_what_is_not_understood() {
        let club = || vec![owned_room_id!("!club:example.org")];
        let odd: JoinRule = serde_json::from_value(serde_json::json!({
            "join_rule": "knock_restricted",
            "allow": [
                { "type": "org.example.odd" },
                { "type": "m.room_membership", "room_id": "!old:example.org" },
            ],
        }))
        .expect("a join rule");
        let after = joins_from(Some(&odd), club(), true);
        let rules: Vec<&str> = allowed(&after).iter().map(AllowRule::rule_type).collect();
        assert_eq!(rules, ["org.example.odd", "m.room_membership"]);
        assert_eq!(joins(&after), WhoJoins::SpaceMembersOrAsking);

        let choice = |now, spaces, both| joins(&joins_from(Some(&now), spaces, both));
        assert_eq!(choice(JoinRule::Public, club(), true), WhoJoins::SpaceMembers);
        assert_eq!(choice(JoinRule::Knock, club(), false), WhoJoins::SpaceMembers);
        assert_eq!(
            choice(after_club(&JoinRule::Knock), Vec::new(), true),
            WhoJoins::Chosen(JoinChoice::Asking)
        );
        assert_eq!(
            choice(after_club(&JoinRule::Invite), Vec::new(), true),
            WhoJoins::Chosen(JoinChoice::Invited)
        );
    }

    fn after_club(rule: &JoinRule) -> JoinRule {
        joins_from(Some(rule), vec![owned_room_id!("!club:example.org")], true)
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
