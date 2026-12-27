//! The replies in threads, shown among the messages of a room for whoever asks for that.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!plans:example.org";

/// A core that knows [`ROOM`], where "plans?" has the reply "friday" in its thread.
fn core() -> (FakeCore, Session<SignedIn>) {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let mut reply = message_from_other("r", "friday");
    if let ItemBody::Event(event) = &mut reply.body {
        event.thread_root = Some("$root".to_owned());
    }
    let items = vec![message_from_other("root", "plans?"), reply];
    let _ = client.with_room(room_summary(ROOM), items);
    (core, session)
}

fn show(core: &FakeCore, session: &Session<SignedIn>) -> Vec<String> {
    block_on(core.open_room(session, RoomId::new(ROOM))).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    let rows = core.timeline().snapshot().rows.to_vec();
    rows.iter().map(|row| row.body.to_string()).collect()
}

fn choose(core: &FakeCore, shown: bool) {
    core.edit_setting("appearance", "thread-replies", Edit::Toggle(shown))
        .expect("it is taken");
}

#[test]
fn replies_show_among_the_messages_only_when_asked_for() {
    let (core, session) = core();
    assert_eq!(show(&core, &session), ["plans?"]);
    choose(&core, true);
    assert_eq!(show(&core, &session), ["plans?", "friday"]);
    choose(&core, false);
    assert_eq!(show(&core, &session), ["plans?"]);
}

#[test]
fn a_reply_leads_to_its_own_thread() {
    let (core, session) = core();
    choose(&core, true);
    show(&core, &session);
    let root = EventId::new("$root");
    let vm = core.timeline().snapshot();
    let link = vm.rows.last().and_then(|row| row.thread.clone());
    assert_eq!(link.map(|link| link.root), Some(root.clone()));

    // As "Reply in thread" on the reply asks for.
    block_on(core.open_thread(&session, &EventId::new("$r"))).expect("the thread opens");
    assert_eq!(core.thread().snapshot().root, Some(root));
}
