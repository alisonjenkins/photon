//! Custom emoji and stickers that show their name: one hidden everywhere, and all in encrypted
//! rooms.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::RoomId;
use photon_api::hidden_emoji::HiddenEmojiApi;
use photon_api::invite_block::InviteBlockApi;
use photon_api::media::MediaKey;
use photon_api::settings::Control;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::TimelineApi;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::TimelineItem;
use photon_client::Trust;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use photon_core::settings::MemoryStorage;
use photon_core::settings::SettingsService;
use photon_core::settings::SettingsStorage;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!room:example.org";
const SECRET: &str = "!secret:example.org";
const CAT: &str = "mxc://example.org/cat";
const DOG: &str = "mxc://example.org/dog";

fn with(id: &str, html: &str) -> TimelineItem {
    let mut item = message_from_other(id, "plain");
    if let ItemBody::Event(event) = &mut item.body {
        event.formatted = Some(html.to_owned());
    }
    item
}

fn sticker(id: &str, address: &str) -> TimelineItem {
    let mut item = message_from_other(id, "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Sticker {
            body: "wave".to_owned(),
            media: Media::plain(address),
            moves: false,
        };
    }
    item
}

fn encrypted(mut item: TimelineItem) -> TimelineItem {
    if let ItemBody::Event(event) = &mut item.body {
        event.decryption = Decryption::Decrypted {
            trust: Trust::Trusted,
        };
    }
    item
}

fn emoji(address: &str, name: &str) -> String {
    format!("<img data-mx-emoticon src=\"{address}\" alt=\"{name}\" title=\"{name}\">")
}

/// A core over a room and an encrypted one, that keeps its settings in `storage`.
fn started(storage: &Arc<dyn SettingsStorage>) -> FakeCore {
    let (cat, dog) = (emoji(CAT, ":cat:"), emoji(DOG, ":dog:"));
    let everywhere = format!(
        "<h1>{cat}</h1><p>{cat}{dog}</p><blockquote>{cat}</blockquote><ul><li>{cat}</li></ul>\
         <table><tr><td>{cat}</td></tr></table>"
    );
    let client = fake_client()
        .with_room(
            room_summary(ROOM),
            vec![
                with("all", &everywhere),
                sticker("cat", CAT),
                sticker("dog", DOG),
            ],
        )
        .with_room(
            room_summary(SECRET),
            vec![encrypted(with("hush", &format!("<p>{cat}{dog}</p>")))],
        );
    let settings = SettingsService::new(Arc::clone(storage), Some(PathBuf::from("/data")), || {});
    let core = fake_core(&client).with_settings(settings);
    let session = fresh_signed_in(&core);
    // The page has the row once a GUI has read its other choices.
    block_on(core.read_invite_block(&session));
    core
}

fn show(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(RoomId::new(room).as_str()));
    core.pump();
}

/// The addresses of the pictures on show, in order.
fn pictures(core: &FakeCore) -> Vec<String> {
    let mut found = Vec::new();
    for row in core.timeline().snapshot().rows.iter() {
        if let Some(body) = &row.formatted {
            body.for_each_run(&mut |run| {
                found.extend(run.emoticon.as_ref().map(|emoji| emoji.picture.to_string()));
            });
        }
        if let Some(photon_api::timeline::Attachment::Sticker { key, .. }) = &row.attachment {
            found.push(key.to_string());
        }
    }
    found
}

/// How many the privacy page says are hidden, and whether it offers to show them.
fn said(core: &FakeCore) -> (Control, bool) {
    let settings = core.settings().snapshot();
    let page = settings.pages.iter().find(|page| page.info.id == "privacy");
    let mut rows = page.expect("the page is there").rows.iter();
    let row = rows
        .find(|row| row.id == "hidden-emoji")
        .expect("the row is there");
    (row.control.clone(), !row.actions.is_empty())
}

fn memory() -> Arc<dyn SettingsStorage> {
    Arc::new(MemoryStorage::default())
}

#[test]
fn one_hidden_shows_its_name_everywhere_until_all_are_shown_again() {
    let storage = memory();
    let core = started(&storage);
    show(&core, ROOM);
    let before = core.timeline().snapshot();
    assert_eq!(pictures(&core), [CAT, CAT, DOG, CAT, CAT, CAT, CAT, DOG]);
    assert_eq!(said(&core), (Control::Value("0".to_owned()), false));

    core.hide_emoji(&MediaKey::new(CAT));
    assert_eq!(pictures(&core), [DOG, DOG]);
    assert_eq!(said(&core), (Control::Value("1".to_owned()), true));
    let now = core.timeline().snapshot();
    let mut words = String::new();
    let body = now.rows.first().and_then(|row| row.formatted.as_ref());
    body.expect("it is formatted")
        .for_each_run(&mut |run| words.push_str(&run.text));
    assert_eq!(words, ":cat::cat::dog::cat::cat::cat:");
    show(&core, SECRET);
    assert_eq!(pictures(&core), [DOG]);

    let next = started(&storage);
    show(&next, ROOM);
    assert_eq!(pictures(&next), [DOG, DOG], "it is kept for the next start");
    next.edit_setting("privacy", "hidden-emoji", Edit::Action("show-emoji"))
        .expect("it is taken");
    assert_eq!(next.timeline().snapshot().rows, before.rows);
    assert_eq!(said(&next), (Control::Value("0".to_owned()), false));
}

#[test]
fn emoji_in_encrypted_rooms_show_their_names_when_asked_to() {
    let storage = memory();
    let core = started(&storage);
    show(&core, SECRET);
    assert_eq!(pictures(&core), [CAT, DOG]);

    core.edit_setting("privacy", "emoji_encrypted", Edit::Toggle(false))
        .expect("it is taken");
    assert!(pictures(&core).is_empty());
    show(&core, ROOM);
    assert_eq!(pictures(&core).len(), 8, "other rooms keep them");

    let next = started(&storage);
    show(&next, SECRET);
    assert!(pictures(&next).is_empty(), "it is kept for the next start");
}
