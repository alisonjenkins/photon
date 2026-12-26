//! Drafts that survive a restart, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftsApi;
use photon_api::drafts::MentionTarget;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::EmojiPick;
use photon_api::emoji::PickedEmoji;
use photon_api::media::MediaKey;
use photon_api::kept_drafts::KeptDraftsApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

fn client() -> FakeClient {
    fake_client()
        .with_room(
            support::room_summary(ROOM),
            vec![message_from_other("a", "lunch?")],
        )
        .with_room(support::room_summary(OTHER), Vec::new())
}

/// One launch of the app: signed in, with the drafts of the last one back.
fn launch(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(client);
    block_on(core.read_kept_drafts(&session));
    (core, session)
}

fn composer(room: &str) -> DraftId {
    DraftId::Composer(RoomId::new(room))
}

fn thread() -> DraftId {
    DraftId::Thread {
        room: RoomId::new(OTHER),
        root: EventId::new("$root"),
    }
}

fn write(core: &FakeCore, id: &DraftId, text: &str) {
    let edit = DraftEdit::Insert {
        at: 0,
        text: text.to_owned(),
    };
    core.edit_draft(id, edit).expect("the text goes in");
}

fn keep(core: &FakeCore, session: &Session<SignedIn>) -> bool {
    core.keep_drafts(session).map(block_on).is_some()
}

fn drafted(core: &FakeCore, room: &str) -> bool {
    core.drafted_rooms().snapshot().contains(&RoomId::new(room))
}

#[test]
fn what_was_written_comes_back_with_its_reply_and_its_room_is_marked() {
    let client = client();
    let (core, session) = launch(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    write(&core, &composer(ROOM), "yes please");
    let answered = core
        .reply_to(&composer(ROOM), &EventId::new("$a"))
        .expect("the message is shown");
    write(&core, &thread(), "in the thread");
    assert!(keep(&core, &session));

    let (core, _session) = launch(&client);
    assert_eq!(&*core.draft(&composer(ROOM)).text, "yes please");
    assert_eq!(core.reply(&composer(ROOM)), Some(answered));
    assert_eq!(&*core.draft(&thread()).text, "in the thread");
    assert!(drafted(&core, ROOM) && drafted(&core, OTHER));
}

#[test]
fn a_room_picked_into_a_draft_is_still_a_link_after_a_restart() {
    let client = client();
    let (core, session) = launch(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    write(&core, &composer(ROOM), "#");
    drop(core.mention_caret(&session, &composer(ROOM), 1));
    let other = MentionTarget::OtherRoom(RoomId::new(OTHER));
    core.pick_mention(&composer(ROOM), &other)
        .expect("the room is offered");
    let sent = core.outgoing_mentions(&composer(ROOM));
    assert_eq!(sent.len(), 1);
    assert!(keep(&core, &session));

    let (core, _session) = launch(&client);
    assert_eq!(core.outgoing_mentions(&composer(ROOM)), sent);
}

#[test]
fn a_group_picked_into_a_draft_still_means_its_people_after_a_restart() {
    let amy = "@amy:example.org".to_owned();
    let member = photon_client::RoomMember {
        user_id: amy.clone(),
        display_name: None,
        avatar: None,
        power_level: 0,
    };
    let raiders = photon_client::Group {
        name: "Raiders".to_owned(),
        members: vec![amy.clone()],
    };
    let client = client()
        .with_members(ROOM, vec![member])
        .with_groups(ROOM, vec![raiders]);
    let (core, session) = launch(&client);
    write(&core, &composer(ROOM), "@rai");
    let read = core.mention_caret(&session, &composer(ROOM), 4);
    block_on(read.expect("the members are read"));
    let group = MentionTarget::Group([UserId::new(amy)].into());
    core.pick_mention(&composer(ROOM), &group)
        .expect("the group is offered");
    assert!(keep(&core, &session));

    let (core, _session) = launch(&client);
    let sent = core.outgoing_mentions(&composer(ROOM));
    assert_eq!(sent.first().map(|mention| &mention.target), Some(&group));
}

#[test]
fn a_custom_emoji_picked_into_a_draft_is_still_that_picture_after_a_restart() {
    let client = client();
    let (core, session) = launch(&client);
    let emoji = PickedEmoji {
        picture: MediaKey::new("mxc://example.org/cat"),
        name: "cat".into(),
        says: "a cat".into(),
    };
    let pick = EmojiPick {
        start: 0,
        end: 0,
        text: ":cat: ".to_owned(),
        custom: Some(emoji.clone()),
    };
    core.pick_custom_emoji(&composer(ROOM), &pick)
        .expect("it goes in");
    assert!(keep(&core, &session));

    let (core, _session) = launch(&client);
    let sent = core.outgoing_mentions(&composer(ROOM));
    let target = sent.first().map(|mention| &mention.target);
    assert_eq!(target, Some(&MentionTarget::Emoji(emoji)));
}

#[test]
fn drafts_are_written_only_when_they_changed() {
    let (core, session) = launch(&client());
    assert!(!keep(&core, &session), "there is nothing to keep");
    write(&core, &composer(ROOM), "hello");
    assert!(keep(&core, &session));
    assert!(!keep(&core, &session), "nothing changed");
    core.clear_draft(&composer(ROOM));
    assert!(!drafted(&core, ROOM));
    assert!(keep(&core, &session), "a sent draft must go");
}

#[test]
fn a_blank_draft_and_a_form_are_not_kept() {
    let (core, session) = launch(&client());
    write(&core, &composer(ROOM), "  \n");
    write(&core, &DraftId::CreateRoomName, "Plans");
    assert!(!keep(&core, &session));
    assert!(!drafted(&core, ROOM));
}

#[test]
fn nothing_is_written_before_the_last_drafts_are_back() {
    let client = client();
    let (core, session) = launch(&client);
    write(&core, &composer(OTHER), "from before");
    assert!(keep(&core, &session));

    let (core, session) = signed_in_core(&client);
    write(&core, &composer(ROOM), "typed at once");
    assert!(!keep(&core, &session), "the old drafts would be lost");
    write(&core, &composer(OTHER), "newer");
    block_on(core.read_kept_drafts(&session));
    assert_eq!(&*core.draft(&composer(OTHER)).text, "newer");
    assert_eq!(&*core.draft(&composer(ROOM)).text, "typed at once");
    assert!(keep(&core, &session));
}

#[test]
fn a_write_that_failed_is_made_again() {
    let client = client();
    let (core, session) = launch(&client);
    write(&core, &composer(ROOM), "hello");
    client.fail_next(Operation::KeepDrafts, "the disk is full");
    assert!(keep(&core, &session));
    assert_eq!(client.kept_drafts(), Ok(None));
    assert!(keep(&core, &session), "it was not tried again");
    assert!(client.kept_drafts().expect("signed in").is_some());
}

#[test]
fn a_write_overtaken_by_a_newer_one_does_not_undo_it() {
    let client = client();
    let (core, session) = launch(&client);
    write(&core, &composer(ROOM), "old");
    let older = core.keep_drafts(&session).expect("it needs keeping");
    write(&core, &composer(OTHER), "new");
    let newer = core.keep_drafts(&session).expect("it changed");
    block_on(newer);
    block_on(older);
    assert!(
        client
            .kept_drafts()
            .expect("signed in")
            .is_some_and(|kept| kept.contains("new"))
    );
}

#[test]
fn signing_out_forgets_the_drafts() {
    let client = client();
    let (core, session) = launch(&client);
    write(&core, &composer(ROOM), "for my eyes");
    let late = core.keep_drafts(&session).expect("it needs keeping");
    drop(block_on(core.sign_out(session)));
    block_on(late);

    assert_eq!(&*core.draft(&composer(ROOM)).text, "");
    assert!(!drafted(&core, ROOM));
    let (next, _session) = launch(&client);
    assert_eq!(&*next.draft(&composer(ROOM)).text, "");
}

#[test]
fn unreadable_drafts_are_left_behind() {
    let client = client();
    let (_core, _session) = launch(&client);
    client
        .keep_drafts(Some("not what we write".to_owned()))
        .expect("kept");
    let (core, session) = launch(&client);
    assert!(!drafted(&core, ROOM));
    assert!(keep(&core, &session), "they are replaced");
}
