//! Commands typed in the composer, over the fake client (spec 021 M15).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::commands::Command;
use photon_api::commands::CommandRead;
use photon_api::commands::CommandsApi;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftsApi;
use photon_api::rooms::RoomsApi;
use photon_api::timeline::TimelineApi;
use photon_client::MessageStyle;
use photon_client::RoomPowers;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::room_summary;

const ROOM: &str = "!room:example.org";

/// A room holding `text` in its composer, which this account moderates or not.
fn written(text: &str, moderate: bool) -> (FakeCore, DraftId) {
    let mut room = room_summary(ROOM);
    room.powers = RoomPowers {
        moderate,
        ..RoomPowers::default()
    };
    let core = fake_core(&fake_client().with_room(room, Vec::new()));
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let id = DraftId::Composer(RoomId::new(ROOM));
    let edit = DraftEdit::Insert {
        at: 0,
        text: text.to_owned(),
    };
    core.edit_draft(&id, edit).expect("the text goes in");
    if core.read_command(&id).is_none() {
        block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
        core.show_room(Some(ROOM));
        core.pump();
        let sent = core.outgoing(&id).and_then(|draft| draft.message);
        block_on(core.send(&session, sent.expect("a message"))).expect("it is sent");
    }
    (core, id)
}

#[test]
fn me_reaches_the_client_as_something_the_sender_does() {
    let (core, _) = written("/me waves", false);
    let sent = core.port().sent_messages();
    let sent = sent.first().expect("one message");
    assert_eq!(sent.body, "waves");
    assert_eq!(sent.style, MessageStyle::Action);
}

#[test]
fn an_unknown_command_is_asked_about_and_can_still_go_as_it_is() {
    let (core, id) = written("/dance now", false);
    assert_eq!(
        core.read_command(&id),
        Some(CommandRead::Unknown("/dance".to_owned()))
    );
    let message = core.outgoing(&id).and_then(|draft| draft.message);
    assert_eq!(message.expect("a message").body, "/dance now");
}

#[test]
fn only_a_moderator_is_offered_and_allowed_a_ban() {
    let offered = |core: &FakeCore, id: &DraftId| {
        core.suggest_commands(id, 3).map(|list| list.results)
    };
    let (core, id) = written("/ba", true);
    assert_eq!(offered(&core, &id), Some(vec![Command::Ban]));
    let (core, id) = written("/ban @bob:example.org", false);
    assert_eq!(offered(&core, &id), None);
    assert_eq!(
        core.read_command(&id),
        Some(CommandRead::NotAllowed(Command::Ban))
    );
}
