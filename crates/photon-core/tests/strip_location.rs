//! Photos and videos go without the place they were made, unless the user says otherwise.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::RoomId;
use photon_api::edit_room::EditRoomApi;
use photon_api::edit_room::RoomEdit;
use photon_api::edit_room::RoomEditFailure;
use photon_api::profiles::ProfileEdit;
use photon_api::profiles::ProfileSaveFailure;
use photon_api::profiles::ProfilesApi;
use photon_api::room_info::RoomInfoApi;
use photon_api::rooms::RoomsApi;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::FileToSend;
use photon_api::timeline::SendFileFailed;
use photon_api::timeline::TimelineApi;
use photon_client::RoomPowers;
use photon_client::fake::FakeClient;
use photon_core::client_port::RoomsPort;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::room_summary;

const ROOM: &str = "!room:example.org";
const START: &[u8] = b"\x89PNG\r\n\x1a\n";
/// A PNG text chunk that names a place.
const PLACE: &[u8] = b"\0\0\0\x0atEXtGPS\x0051.5N\x20\0\0\0\0";
const END: &[u8] = b"\0\0\0\0IEND\xaeB`\x82";

fn client() -> FakeClient {
    let mut room = room_summary(ROOM);
    room.powers = RoomPowers {
        edit_room: true,
        ..RoomPowers::default()
    };
    fake_client().with_room(room, Vec::new())
}

/// Send `parts` as a photo with the setting `on`, or as it comes when `None`.
fn send(client: &FakeClient, on: Option<bool>, parts: &[&[u8]]) -> Result<(), SendFileFailed> {
    let core = fake_core(client);
    let session = fresh_signed_in(&core);
    if let Some(on) = on {
        core.edit_setting("privacy", "strip_photo_details", Edit::Toggle(on))
            .expect("the page takes it");
    }
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    block_on(core.send_file(
        &session,
        FileToSend {
            in_reply_to: None,
            // Its name does not say what it is.
            filename: "holiday".to_owned(),
            bytes: parts.concat(),
            caption: None,
            thread_root: None,
        },
    ))
}

#[test]
fn a_photo_goes_without_its_place_unless_told_otherwise() {
    let stripped = client();
    assert_eq!(send(&stripped, None, &[START, PLACE, END]), Ok(()));
    assert_eq!(stripped.uploads(), [[START, END].concat()]);

    let as_it_was = client();
    assert_eq!(send(&as_it_was, Some(false), &[START, PLACE, END]), Ok(()));
    assert_eq!(as_it_was.uploads(), [[START, PLACE, END].concat()]);
}

#[test]
fn a_photo_whose_place_cannot_be_found_is_held_back() {
    let client = client();
    let sent = send(&client, None, &[START, PLACE]);
    assert_eq!(sent, Err(SendFileFailed::DetailsNotRemoved));
    assert!(client.uploads().is_empty());
}

#[test]
fn a_room_picture_goes_without_its_place_or_not_at_all() {
    let client = client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.open_room_info(&session, RoomId::new(ROOM));
    assert!(block_on(read.expect("the panel opens")));

    let whole = RoomEdit::Picture([START, PLACE, END].concat());
    assert!(block_on(
        core.edit_room(&session, vec![whole]).expect("it is saved")
    ));
    assert_eq!(client.uploads(), [[START, END].concat()]);

    let cut = RoomEdit::Picture([START, PLACE].concat());
    let edits = vec![RoomEdit::Name("Other".to_owned()), cut];
    assert!(!block_on(core.edit_room(&session, edits).expect("it ends")));
    let panel = core.room_info().snapshot();
    let panel = panel.as_ref().as_ref().expect("the panel is open");
    assert_eq!(panel.save_failure, Some(RoomEditFailure::DetailsNotRemoved));
    assert_eq!(client.uploads().len(), 1, "a picture was sent");
}

#[test]
fn an_own_picture_goes_without_its_place_or_not_at_all() {
    let client = client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let save = |parts: &[&[u8]]| {
        block_on(core.save_profile(&session, ProfileEdit::Picture(parts.concat())))
    };

    assert_eq!(save(&[START, PLACE, END]), Ok(()));
    assert_eq!(client.uploads(), [[START, END].concat()]);
    assert_eq!(
        save(&[START, PLACE]),
        Err(ProfileSaveFailure::DetailsNotRemoved)
    );
    assert_eq!(client.uploads().len(), 1, "a picture was sent");

    core.edit_setting("privacy", "strip_photo_details", Edit::Toggle(false))
        .expect("the page takes it");
    assert_eq!(save(&[START, PLACE, END]), Ok(()));
    assert_eq!(client.uploads().last(), Some(&[START, PLACE, END].concat()));
}
