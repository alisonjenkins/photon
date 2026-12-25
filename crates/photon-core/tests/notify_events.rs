//! Notifications pushed as `Event::Notify` when the room list changes, with no Bevy and no
//! window: the core decides what notifies and pushes it to the attached frontend.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_client::{Membership, RoomSummary, UnreadCounts};
use photon_api::RoomId;
use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::room_menu::{RoomMenuApi, Snooze};
use photon_api::room_notify::{AlertSound, RoomAlerts, RoomNotifyApi};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_api::settings::{Edit, Row, SettingsApi};
use photon_api::sounds::SoundId;
use photon_api::timeline::{NotificationKind, NotificationVm, TimelineApi};
use photon_core::notifications::{INVITED, MENTIONED, unread_line};
use photon_core::call::indicator::ShareIndicator;
use photon_core::call::state::CallState;
use photon_core::call::status::CallDetail;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};
use photon_core::{FakeCore, FakePort};
use photon_platform::{AudioScope, ShareSource};
use support::{SECRET, SteppingClock, USER, block_on, fake_client, room_summary, signed_in};

const GENERAL: &str = "!general:example.org";
const RELEASES: &str = "!releases:example.org";

fn joined(id: &str, notifications: u64, highlights: u64) -> RoomSummary {
    RoomSummary {
        unread: UnreadCounts {
            messages: notifications,
            notifications,
            highlights,
        },
        ..room_summary(id)
    }
}

fn invited(id: &str) -> RoomSummary {
    RoomSummary {
        membership: Membership::Invited,
        ..room_summary(id)
    }
}

/// A signed-in core with a recorder attached, its port, and its room list open.
struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
}

impl World {
    fn new() -> Self {
        let port = FakePort::new(fake_client());
        let (core, entry) = photon_core::Core::new(port.clone());
        let core = core.with_clock(Arc::new(SteppingClock::default()));
        let session = signed_in(&core, entry, USER, SECRET);
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
        core.attach_events(sink);
        block_on(core.start_room_list(&session)).expect("the room list opens");
        Self {
            core,
            port,
            session,
            recorder,
        }
    }

    /// Sync reports `rooms` as the whole list, and the frontend polls it.
    fn list(&self, rooms: Vec<RoomSummary>) {
        self.port.report_rooms(rooms);
        self.core.poll_room_list(&self.session);
    }

    fn notices(&self) -> Vec<NotificationVm> {
        self.recorder
            .events()
            .into_iter()
            .filter_map(|event| match event {
                Event::Notify(notice) => Some(notice),
                _ => None,
            })
            .collect()
    }

    fn sounds(&self) -> Vec<SoundId> {
        self.recorder
            .events()
            .into_iter()
            .filter_map(|event| match event {
                Event::PlaySound { sound, .. } => Some(sound),
                _ => None,
            })
            .collect()
    }
}

fn notice(room: &str, body: String, kind: NotificationKind) -> NotificationVm {
    NotificationVm {
        room: RoomId::new(room),
        title: room.to_owned(),
        body,
        kind,
    }
}

#[test]
fn rooms_already_unread_at_sign_in_do_not_notify() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 4, 1), invited(RELEASES)]);
    assert_eq!(
        world.notices(),
        Vec::new(),
        "the first list is the baseline"
    );
}

#[test]
fn a_new_message_pushes_a_notice_with_the_room_name_and_count() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 1, 0)]);
    world.list(vec![joined(GENERAL, 3, 0)]);
    assert_eq!(
        world.notices(),
        vec![notice(
            GENERAL,
            unread_line(3),
            NotificationKind::Messages(3)
        )]
    );
}

#[test]
fn a_mention_and_an_invite_say_so() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.list(vec![joined(GENERAL, 1, 1), invited(RELEASES)]);
    assert_eq!(
        world.notices(),
        vec![
            notice(GENERAL, MENTIONED.to_owned(), NotificationKind::Mention),
            notice(RELEASES, INVITED.to_owned(), NotificationKind::Invite),
        ]
    );
}

#[test]
fn the_room_being_read_in_a_focused_window_does_not_notify() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0), joined(RELEASES, 0, 0)]);
    world.core.show_room(Some(GENERAL));
    world.core.focus_changed(true);
    world.list(vec![joined(GENERAL, 2, 0), joined(RELEASES, 0, 0)]);
    assert_eq!(world.notices(), Vec::new(), "the user is reading it");
}

#[test]
fn an_invite_being_previewed_in_a_focused_window_does_not_notify_again() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.core.show_room(Some(RELEASES));
    world.core.focus_changed(true);
    world.list(vec![joined(GENERAL, 0, 0), invited(RELEASES)]);
    assert_eq!(
        world.notices(),
        Vec::new(),
        "the user is looking at the invite"
    );
}

#[test]
fn the_open_room_notifies_once_the_window_loses_focus() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.core.show_room(Some(GENERAL));
    world.core.focus_changed(false);
    world.list(vec![joined(GENERAL, 1, 0)]);
    assert_eq!(
        world.notices(),
        vec![notice(
            GENERAL,
            unread_line(1),
            NotificationKind::Messages(1)
        )]
    );
}

#[test]
fn a_list_that_did_not_change_pushes_nothing() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.list(vec![joined(GENERAL, 2, 0)]);
    world.core.poll_room_list(&world.session);
    assert_eq!(world.notices().len(), 1, "one change, one notice");
}

#[test]
fn signing_out_resets_the_baseline_for_the_next_account() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0)]);
    let World {
        core,
        port,
        session,
        recorder,
    } = world;
    block_on(core.sign_out(session));
    let session = support::fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the room list opens again");
    let world = World {
        core,
        port,
        session,
        recorder,
    };
    world.list(vec![joined(GENERAL, 5, 0)]);
    assert_eq!(
        world.notices(),
        Vec::new(),
        "the next account's first list is its baseline"
    );
}

#[test]
fn mentions_arriving_together_push_one_mention_sound() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0), joined(RELEASES, 0, 0)]);
    world.list(vec![joined(GENERAL, 1, 1), joined(RELEASES, 2, 1)]);
    assert_eq!(
        world.sounds(),
        vec![SoundId::Mention],
        "a burst of mentions is one sound"
    );
    world.list(vec![joined(GENERAL, 2, 2), joined(RELEASES, 2, 1)]);
    assert_eq!(
        world.sounds(),
        vec![SoundId::Mention, SoundId::Mention],
        "a later mention is a sound of its own"
    );
}

#[test]
fn a_plain_message_or_a_mention_being_read_pushes_no_sound() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0), joined(RELEASES, 0, 0)]);
    world.list(vec![joined(GENERAL, 0, 0), joined(RELEASES, 3, 0)]);
    world.core.show_room(Some(GENERAL));
    world.core.focus_changed(true);
    world.list(vec![joined(GENERAL, 1, 1), joined(RELEASES, 3, 0)]);
    assert_eq!(world.sounds(), Vec::new());
}

#[test]
fn with_desktop_notifications_off_no_notice_is_pushed_but_the_mention_sound_is() {
    let world = World::new();
    world
        .core
        .edit_setting("notifications", "desktop", Edit::Toggle(false))
        .expect("the notifications page takes the edit");
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.list(vec![joined(GENERAL, 1, 1)]);
    assert_eq!(world.notices(), Vec::new());
    assert_eq!(
        world.sounds(),
        vec![SoundId::Mention],
        "the mention sound follows the sound settings only"
    );
}

/// The call as it stands with this device in it, sharing a screen or not.
fn in_call(sharing: bool) -> CallDetail {
    let mut detail = CallDetail::default();
    detail.call.room_id = Some(GENERAL.to_owned());
    detail.call.state = CallState::Connected;
    detail.controls.screen_live = sharing;
    detail.controls.screen_indicator = sharing.then(|| {
        ShareIndicator::for_share(
            ShareSource::Monitor {
                id: "1".to_owned(),
                name: "DP-1".to_owned(),
            },
            AudioScope::NoAudio,
        )
    });
    detail
}

/// How many notices one more message makes, out of a call, in one, and sharing in one.
fn told_with(silence: Option<usize>) -> [usize; 3] {
    [CallDetail::default(), in_call(false), in_call(true)].map(|detail| {
        let world = World::new();
        if let Some(index) = silence {
            world
                .core
                .edit_setting("notifications", "silence", Edit::Choose(index))
                .expect("the notifications page takes the edit");
        }
        world.core.calls().publish_detail(detail);
        world.list(vec![joined(GENERAL, 0, 0)]);
        world.list(vec![joined(GENERAL, 1, 0)]);
        world.notices().len()
    })
}

#[test]
fn a_call_holds_notices_back_as_the_user_chose() {
    assert_eq!(told_with(None), [1, 1, 0], "while sharing, unless chosen");
    assert_eq!(told_with(Some(0)), [1, 1, 1], "never");
    assert_eq!(told_with(Some(2)), [1, 0, 0], "in any call");
}

#[test]
fn notices_come_again_once_the_share_ends() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.core.calls().publish_detail(in_call(true));
    world.list(vec![joined(GENERAL, 1, 1)]);
    assert_eq!(world.notices(), Vec::new());
    assert_eq!(world.sounds(), vec![SoundId::Mention], "sounds have their own settings");

    world.core.calls().publish_detail(in_call(false));
    world.list(vec![joined(GENERAL, 1, 1)]);
    assert_eq!(world.notices(), Vec::new(), "the one held back is not replayed");
    world.list(vec![joined(GENERAL, 2, 1)]);
    assert_eq!(world.notices().len(), 1);
}

#[test]
fn turning_notifications_back_on_does_not_replay_what_came_in_meanwhile() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0), joined(RELEASES, 3, 0)]);
    let set_desktop = |on| {
        world
            .core
            .edit_setting("notifications", "desktop", Edit::Toggle(on))
            .expect("the notifications page takes the edit");
    };
    set_desktop(false);
    world.list(vec![joined(GENERAL, 2, 0), joined(RELEASES, 3, 0)]);
    set_desktop(true);
    world.list(vec![joined(GENERAL, 2, 0), joined(RELEASES, 3, 0)]);
    assert_eq!(
        world.notices(),
        Vec::new(),
        "the unread kept while off replayed"
    );

    world.list(vec![joined(GENERAL, 3, 0), joined(RELEASES, 3, 0)]);
    assert_eq!(
        world.notices(),
        vec![notice(
            GENERAL,
            unread_line(3),
            NotificationKind::Messages(3)
        )],
        "a message after turning them on still notifies"
    );
}

/// 2023-11-14 22:13 UTC.
const LATE: u64 = 1_700_000_000_000;

#[test]
fn quiet_hours_hold_notices_and_mention_sounds_in_the_chosen_zone() {
    let world = World::new();
    world.core.set_wall_clock(|| LATE);
    let edit = |page, row, edit| {
        world
            .core
            .edit_setting(page, row, edit)
            .expect("the page takes the edit");
    };
    // UTC, so that the machine's own zone does not matter.
    edit("time", "zone", Edit::Choose(1));
    edit("notifications", "quiet-hours", Edit::Toggle(true));
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.list(vec![joined(GENERAL, 1, 1)]);
    assert_eq!(world.notices(), Vec::new(), "from 22:00 to 07:00");
    assert_eq!(world.sounds(), Vec::new());

    // The same moment is 03:43 there, still at rest until 03:30 is chosen as the end.
    edit("time", "zone", Edit::Choose(2));
    edit("time", "zone-name", Edit::Text("Asia/Kolkata".to_owned()));
    world.list(vec![joined(GENERAL, 2, 2)]);
    assert_eq!(world.notices(), Vec::new());
    edit("notifications", "quiet-until", Edit::Text("3:30 am".to_owned()));
    world.list(vec![joined(GENERAL, 3, 3)]);
    assert_eq!(world.notices().len(), 1);
    assert_eq!(world.sounds(), vec![SoundId::Mention]);
}

/// The row that snoozes everything, as the settings show it.
fn snooze_row(world: &World) -> Row {
    let vm = world.core.settings().snapshot();
    let page = vm.pages.iter().find(|page| page.info.id == "notifications");
    let first = page.and_then(|page| page.rows.first());
    first.expect("the page has rows").clone()
}

#[test]
fn a_snooze_holds_everything_until_its_time_or_until_it_is_ended() {
    let world = World::new();
    world.core.set_wall_clock(|| LATE);
    let edit = |page, row, edit| {
        world
            .core
            .edit_setting(page, row, edit)
            .expect("the page takes the edit");
    };
    edit("time", "zone", Edit::Choose(1));
    edit("notifications", "snooze", Edit::Action("snooze-hour"));
    assert_eq!(snooze_row(&world).label, "Snoozed until 23:13");
    world.list(vec![joined(GENERAL, 0, 0)]);
    world.list(vec![joined(GENERAL, 1, 1)]);
    assert_eq!(world.notices(), Vec::new());
    assert_eq!(world.sounds(), Vec::new());

    world.core.set_wall_clock(|| LATE + 60 * 60_000);
    assert_eq!(snooze_row(&world).label, "Snooze notifications");
    world.list(vec![joined(GENERAL, 2, 2)]);
    assert_eq!(world.notices().len(), 1, "the hour is over");
    assert_eq!(world.sounds(), vec![SoundId::Mention]);

    edit("notifications", "snooze", Edit::Action("snooze-tomorrow"));
    assert_eq!(snooze_row(&world).label, "Snoozed until 08:00");
    edit("notifications", "snooze", Edit::Action("snooze-end"));
    world.list(vec![joined(GENERAL, 3, 2)]);
    assert_eq!(world.notices().len(), 2, "it was ended");
}

#[test]
fn a_snoozed_room_is_quiet_and_the_others_are_not() {
    let world = World::new();
    world.core.set_wall_clock(|| LATE);
    world.list(vec![joined(GENERAL, 0, 0), joined(RELEASES, 0, 0)]);
    let general = RoomId::new(GENERAL);
    let snoozed = || {
        world.core.open_room_menu(&general);
        let menu = world.core.room_menu().snapshot().as_ref().clone();
        menu.expect("the menu is open").snoozed
    };
    assert_eq!(snoozed(), None);
    world.core.snooze_room(Some(Snooze::EightHours));
    assert!(world.core.room_menu().snapshot().is_none(), "it closes");
    assert!(snoozed().is_some());

    world.list(vec![joined(GENERAL, 1, 1), joined(RELEASES, 0, 0)]);
    assert_eq!(world.notices(), Vec::new());
    assert_eq!(world.sounds(), Vec::new());
    world.list(vec![joined(GENERAL, 2, 2), joined(RELEASES, 1, 0)]);
    let rooms: Vec<RoomId> = world.notices().into_iter().map(|it| it.room).collect();
    assert_eq!(rooms, [RoomId::new(RELEASES)]);

    snoozed();
    world.core.snooze_room(None);
    world.list(vec![joined(GENERAL, 3, 3), joined(RELEASES, 1, 0)]);
    assert_eq!(world.notices().len(), 2, "it was ended");
    assert_eq!(world.sounds(), vec![SoundId::Mention]);
}

#[test]
fn signing_out_forgets_which_rooms_were_snoozed() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let kept = || {
        let path = std::path::Path::new("/data/settings-snooze.json");
        let bytes = storage.read(path).expect("memory").unwrap_or_default();
        String::from_utf8(bytes).expect("text")
    };
    let port = FakePort::new(fake_client());
    let (core, entry) = photon_core::Core::new(port.clone());
    let core = core.with_settings(SettingsService::new(
        Arc::clone(&storage),
        Some("/data".into()),
        || (),
    ));
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.start_room_list(&session)).expect("the room list opens");
    port.report_rooms(vec![joined(GENERAL, 0, 0)]);
    core.poll_room_list(&session);
    core.open_room_menu(&RoomId::new(GENERAL));
    core.snooze_room(Some(Snooze::Hour));
    assert!(kept().contains(GENERAL));
    let _ = block_on(core.sign_out(session));
    assert!(!kept().contains(GENERAL));
}

#[test]
fn a_room_pops_up_and_sounds_as_chosen_for_it() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0), joined(RELEASES, 0, 0)]);
    let set = |room, pop_ups, sound| {
        let alerts = RoomAlerts { pop_ups, sound };
        world.core.set_room_alerts(&RoomId::new(room), alerts);
    };
    set(GENERAL, false, AlertSound::All);
    set(RELEASES, true, AlertSound::Never);

    world.list(vec![joined(GENERAL, 1, 0), joined(RELEASES, 0, 0)]);
    assert_eq!(world.notices(), Vec::new(), "it does not pop up");
    assert_eq!(world.sounds(), vec![SoundId::Mention], "a plain message sounds");

    world.list(vec![joined(GENERAL, 1, 0), joined(RELEASES, 1, 1)]);
    assert_eq!(world.notices().len(), 1, "the other room pops up");
    assert_eq!(world.sounds().len(), 1, "without a sound, even for a mention");

    set(GENERAL, true, AlertSound::Mentions);
    world.list(vec![joined(GENERAL, 2, 0), joined(RELEASES, 1, 1)]);
    assert_eq!(world.notices().len(), 2);
    assert_eq!(world.sounds().len(), 1, "back to the usual");
}

#[test]
fn an_invite_pops_up_whatever_was_chosen_for_its_room() {
    let world = World::new();
    world.list(vec![joined(GENERAL, 0, 0)]);
    let alerts = RoomAlerts {
        pop_ups: false,
        sound: AlertSound::Never,
    };
    world.core.set_room_alerts(&RoomId::new(RELEASES), alerts);
    world.list(vec![joined(GENERAL, 0, 0), invited(RELEASES)]);
    assert_eq!(world.notices().len(), 1);
}
