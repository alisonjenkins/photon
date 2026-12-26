//! Telling the user whose media is missing because their homeserver's media server is (spec 021,
//! T023).
//!
//! Someone on a media server the call cannot join has no tile and no sound, which without a word
//! looks like they never came. The call task asks its media for these on each tick, and the
//! call's view model carries them as `CallVm::missing_servers`.

use std::sync::Arc;

use photon_api::UserId;
use photon_api::calls::MissingServerVm;
use photon_platform::call_media::{MissingSfu, MissingSfuReason};
use photon_text::tr;

/// How many people a notice names before it counts the rest.
const NAMED: usize = 3;

/// `missing` as the view model shows it.
#[must_use]
pub fn vms(missing: &[MissingSfu]) -> Arc<[MissingServerVm]> {
    missing
        .iter()
        .map(|sfu| {
            // Someone in the call from two devices is one person to the user.
            let mut people: Vec<UserId> = sfu
                .participants
                .iter()
                .map(|participant| UserId::new(participant.user_id.as_str()))
                .collect();
            people.dedup();
            MissingServerVm {
                server: sfu.server_name.as_str().into(),
                notice: notice(sfu, &people).into(),
                people: people.into(),
            }
        })
        .collect()
}

fn notice(sfu: &MissingSfu, people: &[UserId]) -> String {
    let (server, who) = (&sfu.server_name, listed(people));
    match sfu.reason {
        MissingSfuReason::Unreachable => tr!(
            "Cannot reach the media server of {server}, so you cannot see or hear {who}. Trying again.", server = server, who = who
        ),
        MissingSfuReason::Insecure => tr!(
            "The media server of {server} has no secure address, so you cannot see or hear {who}.", server = server, who = who
        ),
        MissingSfuReason::TooMany => tr!(
            "This call uses more media servers than Photon can join, so you cannot see or hear {who}.", who = who
        ),
    }
}

/// The first few of `people` by user id, and how many more there are.
fn listed(people: &[UserId]) -> String {
    let named: Vec<&str> = people.iter().take(NAMED).map(UserId::as_str).collect();
    match (people.len().saturating_sub(named.len()), named.split_last()) {
        (0, Some((last, []))) => (*last).to_owned(),
        (0, Some((last, first))) => tr!("{names} or {last}", names = first.join(", "), last = last),
        (more, _) => tr!("{names} or {more} more", names = named.join(", "), more = more),
    }
}

#[cfg(test)]
mod tests {
    use photon_platform::call_media::ParticipantId;

    use super::*;

    fn missing(reason: MissingSfuReason, users: &[(&str, &str)]) -> MissingSfu {
        MissingSfu {
            server_name: "far.test".to_owned(),
            reason,
            participants: users
                .iter()
                .map(|(user_id, device_id)| ParticipantId {
                    user_id: (*user_id).to_owned(),
                    device_id: (*device_id).to_owned(),
                })
                .collect(),
        }
    }

    fn only(sfu: MissingSfu) -> Option<MissingServerVm> {
        vms(&[sfu]).first().cloned()
    }

    #[test]
    fn a_notice_names_the_server_and_each_person_once() {
        let vm = only(missing(
            MissingSfuReason::Unreachable,
            &[
                ("@a:far.test", "ONE"),
                ("@a:far.test", "TWO"),
                ("@b:far.test", "ONE"),
            ],
        ));
        assert_eq!(
            vm,
            Some(MissingServerVm {
                server: "far.test".into(),
                people: [UserId::new("@a:far.test"), UserId::new("@b:far.test")].into(),
                notice: "Cannot reach the media server of far.test, so you cannot see or hear \
                         @a:far.test or @b:far.test. Trying again."
                    .into(),
            })
        );
    }

    #[test]
    fn a_long_list_is_cut_short() {
        let people =
            |ids: &[&str]| listed(&ids.iter().map(|id| UserId::new(*id)).collect::<Vec<_>>());
        assert_eq!(people(&["@a:x"]), "@a:x");
        assert_eq!(people(&["@a:x", "@b:x", "@c:x"]), "@a:x, @b:x or @c:x");
        assert_eq!(
            people(&["@a:x", "@b:x", "@c:x", "@d:x", "@e:x"]),
            "@a:x, @b:x, @c:x or 2 more"
        );
    }

    #[test]
    fn a_server_that_is_never_dialled_is_not_said_to_be_tried_again() {
        for (reason, why) in [
            (MissingSfuReason::Insecure, "no secure address"),
            (MissingSfuReason::TooMany, "more media servers"),
        ] {
            let notice = only(missing(reason, &[("@a:far.test", "ONE")])).map(|vm| vm.notice);
            assert!(notice.is_some_and(|text| text.contains(why) && !text.contains("again")));
        }
    }
}
