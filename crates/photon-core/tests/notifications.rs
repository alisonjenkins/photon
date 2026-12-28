//! Which room list changes notify, with no Bevy and no window: the core's watch over the
//! summaries the port reports.
#![allow(clippy::indexing_slicing)]

use photon_client::{Membership, RoomKind, RoomSummary, UnreadCounts};
use photon_api::RoomId;
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_core::notifications::{INVITED, MENTIONED, NotificationWatch, ONE_MESSAGE, unread_line};

const GENERAL: &str = "!general:example.org";
const RELEASES: &str = "!releases:example.org";

fn joined(id: &str, notifications: u64, highlights: u64) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: "General".to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications,
            highlights,
        },
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

fn invited(id: &str) -> RoomSummary {
    RoomSummary {
        membership: Membership::Invited,
        ..joined(id, 0, 0)
    }
}

/// A watch whose baseline is `rooms`.
fn primed(rooms: &[RoomSummary]) -> NotificationWatch {
    let mut watch = NotificationWatch::default();
    assert!(
        watch.observe(rooms, None).is_empty(),
        "priming never notifies"
    );
    watch
}

fn bodies(notices: &[NotificationVm]) -> Vec<&str> {
    notices.iter().map(|notice| notice.body.as_str()).collect()
}

#[test]
fn the_first_list_only_sets_the_baseline() {
    let mut watch = NotificationWatch::default();
    assert!(!watch.is_primed());
    assert!(watch.observe(&[joined(GENERAL, 4, 1)], None).is_empty());
    assert!(watch.is_primed());
}

#[test]
fn a_rising_count_notifies_and_a_steady_or_falling_one_does_not() {
    let mut watch = primed(&[joined(GENERAL, 1, 0)]);
    let notices = watch.observe(&[joined(GENERAL, 3, 0)], None);
    assert_eq!(
        notices,
        [NotificationVm {
            room: RoomId::new(GENERAL),
            title: "General".to_owned(),
            body: unread_line(3),
            kind: NotificationKind::Messages(3),
        }]
    );
    assert!(watch.observe(&[joined(GENERAL, 3, 0)], None).is_empty());
    assert!(watch.observe(&[joined(GENERAL, 0, 0)], None).is_empty());
}

#[test]
fn a_room_new_to_the_list_counts_from_zero() {
    let mut watch = primed(&[]);
    assert_eq!(
        bodies(&watch.observe(&[joined(RELEASES, 1, 0)], None)),
        [ONE_MESSAGE]
    );
}

#[test]
fn a_room_gone_from_the_list_counts_from_zero_when_it_is_back() {
    let mut watch = primed(&[joined(GENERAL, 2, 0)]);
    let swapped = watch.observe(&[joined(RELEASES, 0, 0)], None);
    assert!(swapped.is_empty());
    let back = watch.observe(&[joined(RELEASES, 0, 0), joined(GENERAL, 2, 0)], None);
    assert_eq!(bodies(&back), [unread_line(2)]);
}

#[test]
fn a_mention_wins_over_the_count() {
    let mut watch = primed(&[joined(GENERAL, 1, 0)]);
    let notices = watch.observe(&[joined(GENERAL, 2, 1)], None);
    assert_eq!(bodies(&notices), [MENTIONED]);
    assert_eq!(notices[0].kind, NotificationKind::Mention);
}

#[test]
fn an_invite_notifies_once_and_spaces_never() {
    let mut watch = primed(&[]);
    let notices = watch.observe(&[invited(GENERAL)], None);
    assert_eq!(bodies(&notices), [INVITED]);
    assert_eq!(notices[0].kind, NotificationKind::Invite);
    assert!(watch.observe(&[invited(GENERAL)], None).is_empty());

    let space = RoomSummary {
        kind: RoomKind::Space {
            children: Vec::new(),
        },
        ..joined(RELEASES, 5, 1)
    };
    assert!(watch.observe(&[invited(GENERAL), space], None).is_empty());
}

#[test]
fn joining_an_invite_with_messages_waiting_notifies() {
    let mut watch = primed(&[invited(GENERAL)]);
    assert_eq!(
        bodies(&watch.observe(&[joined(GENERAL, 2, 0)], None)),
        [unread_line(2)]
    );
}

#[test]
fn a_room_left_never_notifies() {
    let mut watch = primed(&[joined(GENERAL, 0, 0)]);
    let left = RoomSummary {
        membership: Membership::Left,
        ..joined(GENERAL, 3, 1)
    };
    assert!(watch.observe(&[left], None).is_empty());
}

#[test]
fn the_room_being_read_does_not_notify_but_its_count_still_moves_the_baseline() {
    let mut watch = primed(&[joined(GENERAL, 0, 0)]);
    assert!(
        watch
            .observe(&[joined(GENERAL, 1, 0)], Some(GENERAL))
            .is_empty()
    );
    assert_eq!(
        bodies(&watch.observe(&[joined(GENERAL, 2, 0)], None)),
        [unread_line(2)],
        "only what came in after the user looked away notifies"
    );
}

#[test]
fn reset_forgets_the_baseline() {
    let mut watch = primed(&[joined(GENERAL, 0, 0)]);
    watch.reset();
    assert!(!watch.is_primed());
    assert!(watch.observe(&[joined(GENERAL, 5, 1)], None).is_empty());
}

#[test]
fn unread_line_says_how_many() {
    assert_eq!(unread_line(1), ONE_MESSAGE);
    assert_eq!(unread_line(7), "7 unread messages");
}
