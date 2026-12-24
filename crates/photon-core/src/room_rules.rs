//! What a room's roles may do, worked out from its power levels.

use std::sync::Arc;

use photon_api::moderation::RoomRole;
use photon_api::room_rules::{Needs, RoomAction, RoomRule};
use photon_client::RoomLevels;

use crate::moderation::level_of;

/// Each action's rule. With `may_change`, the account may change the room's levels.
pub fn rules(levels: &RoomLevels, may_change: bool) -> Arc<[RoomRule]> {
    levels
        .needed
        .iter()
        .map(|&(action, level)| RoomRule {
            action,
            needs: needs(level, levels.everyone),
            choices: if may_change {
                choices(action, level, levels)
            } else {
                Arc::default()
            },
        })
        .collect()
}

/// The role that `level` is, in a room that gives `everyone` that level.
fn needs(level: i64, everyone: i64) -> Needs {
    // Below what everyone has is still everyone.
    if level <= everyone {
        return Needs::Role(RoomRole::Member);
    }
    [RoomRole::Moderator, RoomRole::Admin]
        .into_iter()
        .find(|role| level_of(*role, everyone) == level)
        .map_or(Needs::Level(level), Needs::Role)
}

/// The roles an action that needs `level` can be given to. Nobody changes a level above their
/// own, nor raises one above it, and two roles of one level are one. Roles are not for everyone
/// to change: nobody could then take power from anyone.
fn choices(action: RoomAction, level: i64, levels: &RoomLevels) -> Arc<[RoomRole]> {
    if level > levels.own {
        return Arc::default();
    }
    RoomRole::ALL
        .into_iter()
        .filter(|role| {
            let given = level_of(*role, levels.everyone);
            let fits = if *role == RoomRole::Member {
                action != RoomAction::ChangeRoles
            } else {
                given > levels.everyone
            };
            fits && given <= levels.own
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use RoomRole::{Admin, Member, Moderator};

    use super::*;

    fn rule(own: i64, everyone: i64, level: i64) -> RoomRule {
        let levels = RoomLevels {
            own,
            everyone,
            needed: Vec::new(),
        };
        RoomRule {
            action: RoomAction::Ban,
            needs: needs(level, everyone),
            choices: choices(RoomAction::Ban, level, &levels),
        }
    }

    #[test]
    fn a_level_is_named_by_its_role() {
        for (everyone, level, needs) in [
            (0, 100, Needs::Role(Admin)),
            (0, 50, Needs::Role(Moderator)),
            (0, 0, Needs::Role(Member)),
            (0, -1, Needs::Role(Member)),
            (50, 50, Needs::Role(Member)),
            (0, 75, Needs::Level(75)),
        ] {
            assert_eq!(rule(100, everyone, level).needs, needs, "level {level}");
        }
    }

    #[test]
    fn nobody_is_offered_more_power_than_they_have() {
        assert_eq!(&*rule(100, 0, 50).choices, [Admin, Moderator, Member]);
        assert_eq!(&*rule(i64::MAX, 0, 100).choices, [Admin, Moderator, Member]);
        assert_eq!(&*rule(50, 0, 50).choices, [Moderator, Member]);
        assert_eq!(&*rule(50, 0, 100).choices, []);
        assert_eq!(&*rule(100, 50, 50).choices, [Admin, Member]);
    }

    #[test]
    fn changing_roles_is_never_given_to_everyone() {
        let levels = RoomLevels {
            own: 100,
            everyone: 0,
            needed: vec![(RoomAction::ChangeRoles, 100)],
        };
        for rule in rules(&levels, true).iter() {
            assert_eq!(&*rule.choices, [Admin, Moderator]);
        }
    }

    #[test]
    fn nothing_is_offered_without_the_power_to_change_levels() {
        let levels = RoomLevels {
            own: 50,
            everyone: 0,
            needed: vec![(RoomAction::Ban, 50)],
        };
        assert!(rules(&levels, false).iter().all(|rule| rule.choices.is_empty()));
    }
}
