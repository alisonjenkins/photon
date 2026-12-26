//! Packs of custom emoji on a real homeserver: read from a room, its space and wherever the
//! account uses one, and sent to somebody else.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-homeserver`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

mod homeserver;

use homeserver::Person;
use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftsApi;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::Suggested;
use photon_api::image_packs::ImagePacksApi;
use photon_api::image_packs::PackUse;
use photon_api::pack_editor::PackEdit;
use photon_api::pack_editor::PackEditorApi;
use photon_api::pack_editor::PackFile;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomPrivacy;
use photon_api::timeline::Attachment;
use photon_api::timeline::TimelineApi;

fn pack(name: &str) -> String {
    format!(
        r#"{{"images":{{"blob_{name}":{{"url":"mxc://example.org/{name}","body":"a {name}"}}}},"pack":{{"display_name":"{name}"}}}}"#
    )
}

/// Where the pack `kind` of `room` is.
fn place(room: &RoomId, kind: &str, key: &str) -> String {
    format!("rooms/{room}/state/{kind}/{key}")
}

impl Person {
    /// The packs that `:blob` offers in `room`, once it was read.
    async fn packs(&self, room: &RoomId) -> Vec<String> {
        let id = DraftId::Composer(room.clone());
        let read = self.core.read_image_packs(&self.session, &id, ":blob", 5);
        read.expect("it was not read yet").await;
        let offered = self.core.suggest_emoji(&id, ":blob", 5);
        let offered = offered.iter().flat_map(|offered| offered.results.iter());
        offered
            .filter_map(|one| match &one.shows {
                Suggested::Custom { pack, .. } => Some(pack.to_string()),
                Suggested::Glyph(_) => None,
            })
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn packs_come_from_the_room_its_space_and_where_they_are_used() {
    let ana = Person::new("ana").await;
    let space = ana.make_space("Home", RoomPrivacy::Private, &[]).await;
    let room = ana.make("Chat", RoomPrivacy::Private, &[]).await;
    let far = ana.make("Far", RoomPrivacy::Private, &[]).await;
    ana.put_in(&space, &room).await;
    ana.sees_room("the room in its space", &space, |row| {
        matches!(&row.kind, RoomKind::Space { children } if children.contains(&room))
    })
    .await;
    ana.puts(&place(&room, "im.ponies.room_emotes", ""), &pack("replaced"));
    ana.puts(&place(&room, "m.room.image_pack", ""), &pack("here"));
    ana.puts(&place(&room, "im.ponies.room_emotes", "b"), &pack("old"));
    ana.puts(&place(&space, "im.ponies.room_emotes", "a"), &pack("space"));
    ana.puts(&place(&far, "m.room.image_pack", "on"), &pack("used"));
    ana.puts(&place(&far, "m.room.image_pack", "off"), &pack("unused"));
    // Changed since by an app that knows the old name only.
    ana.puts(&place(&room, "m.room.image_pack", "c"), &pack("before"));
    ana.puts(&place(&room, "im.ponies.room_emotes", "c"), &pack("after"));
    let used = format!(r#"{{"rooms":{{"{far}":{{"on":{{}}}}}}}}"#);
    let account = format!("user/{}/account_data/m.image_pack.rooms", ana.user);
    ana.puts(&account, &used);
    let mut packs = ana.packs(&room).await;
    packs.sort();
    assert_eq!(packs, ["after", "here", "old", "space", "used"]);
    // What was asked for did not end the room list.
    let new = ana.make("New", RoomPrivacy::Private, &[]).await;
    ana.joined(&new).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_pack_is_used_everywhere_and_no_more() {
    let ana = Person::new("ana").await;
    let room = ana.make("Chat", RoomPrivacy::Private, &[]).await;
    let far = ana.make("Far", RoomPrivacy::Private, &[]).await;
    ana.puts(&place(&far, "m.room.image_pack", "cats"), &pack("cat"));
    assert_eq!(ana.packs(&far).await, ["cat"]);
    let packs = ana.core.packs(&DraftId::Composer(far), PackUse::Emoji, "");
    let id = &packs.packs.first().expect("the pack").id;
    for (on, expected) in [(true, vec!["cat"]), (false, vec![])] {
        let kept = ana.core.use_pack(&ana.session, id, on);
        kept.await.expect("it is kept");
        assert_eq!(ana.packs(&room).await, expected);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_picked_emoji_reaches_the_other_as_its_picture() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.puts(&place(&room, "m.room.image_pack", ""), &pack("cat"));
    ana.opens(&room).await;
    bo.opens(&room).await;
    assert_eq!(ana.packs(&room).await, ["cat"]);
    let id = DraftId::Composer(room.clone());
    let text = ":blob".to_owned();
    let written = ana.core.edit_draft(&id, DraftEdit::Insert { at: 0, text });
    written.expect("it is written");
    let offered = ana.core.suggest_emoji(&id, ":blob", 5).expect("a list");
    let picked = offered.pick(0).expect("the first");
    ana.core
        .pick_custom_emoji(&id, &picked)
        .expect("it goes in");
    let message = ana.core.outgoing(&id).and_then(|draft| draft.message);
    let sent = ana.core.send(&ana.session, message.expect("a message"));
    sent.await.expect("it is sent");
    let address = bo
        .sees("the emoji", |me| {
            let timeline = me.core.timeline().snapshot();
            timeline.rows.iter().find_map(|row| {
                let mut found = None;
                row.formatted.as_ref()?.for_each_run(&mut |run| {
                    if let Some(emoji) = &run.emoticon {
                        found = Some(emoji.picture.as_str().to_owned());
                    }
                });
                found
            })
        })
        .await;
    assert_eq!(address, "mxc://example.org/cat");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_sticker_reaches_the_other() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.puts(&place(&room, "m.room.image_pack", ""), &pack("cat"));
    ana.opens(&room).await;
    bo.opens(&room).await;
    let id = DraftId::Composer(room.clone());
    let read = ana.core.read_packs(&ana.session, &id);
    read.expect("it was not read yet").await;
    let packs = ana.core.packs(&id, PackUse::Sticker, "").packs;
    let sticker = packs.first().and_then(|pack| pack.pictures.first());
    let sent = ana.core.send_sticker(&ana.session, &id, sticker.expect("a sticker"));
    sent.await.expect("it is sent");
    let shown = bo
        .sees("the sticker", |me| {
            let timeline = me.core.timeline().snapshot();
            timeline.rows.iter().find_map(|row| match &row.attachment {
                Some(Attachment::Sticker { name, key, .. }) => Some(format!("{name} {key}")),
                _ => None,
            })
        })
        .await;
    assert_eq!(shown, "a cat mxc://example.org/cat");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_pack_made_in_photon_is_used_by_the_other_and_goes_again() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    // One under the old name, as other apps make them.
    ana.puts(&place(&room, "im.ponies.room_emotes", "old"), &pack("old"));
    ana.core.open_room_packs(&ana.session, &room).await;
    ana.core.new_pack();
    ana.core.change_pack(PackEdit::Name("Dots".to_owned()));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(8, 8)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a png");
    let file = PackFile {
        name: "blob_dot.png".to_owned(),
        bytes: bytes.into_inner(),
    };
    let added = ana.core.add_to_pack(&ana.session, vec![file]);
    added.expect("a pack is open").await;
    ana.core.save_pack(&ana.session).expect("it changed").await;
    let vm = ana.core.room_packs().snapshot();
    let vm = vm.as_ref().as_ref().expect("the packs are open");
    assert_eq!(vm.failure, None);
    let mut packs = bo.packs(&room).await;
    packs.sort();
    assert_eq!(packs, ["Dots", "old"]);

    let dots = vm.packs.iter().find(|pack| &*pack.name == "Dots");
    let key = &dots.expect("the new pack").key;
    // Apps that know the old name only find it too.
    let old_name = place(&room, "im.ponies.room_emotes", key);
    assert!(ana.kept_at(&old_name).contains("Dots"));
    let gone = ana.core.delete_pack(&ana.session, key);
    gone.expect("it can go").await;
    assert!(!ana.kept_at(&old_name).contains("Dots"));
    let vm = ana.core.room_packs().snapshot();
    let names = vm.as_ref().as_ref().map(|vm| vm.packs.len());
    assert_eq!(names, Some(1));

    bo.core.open_room_packs(&bo.session, &room).await;
    let vm = bo.core.room_packs().snapshot();
    let may = vm.as_ref().as_ref().map(|vm| vm.may_change);
    assert_eq!(may, Some(false), "Bo has no power in the room");
}
