//! Custom emoji from the packs of a room: offered by name once read, and sent as the picture
//! that was picked.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftsApi;
use photon_api::drafts::MentionTarget;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::EmojiSuggestions;
use photon_api::emoji::PickedEmoji;
use photon_api::emoji::Suggested;
use photon_api::hidden_emoji::HiddenEmojiApi;
use photon_api::image_packs::ImagePacksApi;
use photon_api::image_packs::PackUse;
use photon_api::image_packs::PackVm;
use photon_api::media::MediaKey;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::Attachment;
use photon_api::timeline::TimelineApi;
use photon_client::RoomKind;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";
const SECRET: &str = "!secret:example.org";
const INNER: &str = "!inner:example.org";
const OUTER: &str = "!outer:example.org";
const FAR: &str = "!far:example.org";

fn pack(pack: &str, name: &str) -> String {
    format!(
        r#"{{"images":{{"{name}":{{"url":"mxc://example.org/{pack}","body":"a {pack}"}}}},"pack":{{"display_name":"{pack}"}}}}"#
    )
}

fn space(id: &str, child: &str) -> photon_client::RoomSummary {
    let mut space = room_summary(id);
    space.kind = RoomKind::Space {
        children: vec![child.to_owned()],
    };
    space
}

/// A room in a space in another space, an encrypted room, and one elsewhere.
fn client() -> FakeClient {
    let mut secret = room_summary(SECRET);
    secret.encrypted = true;
    fake_client()
        .with_room(room_summary(ROOM), Vec::new())
        .with_room(secret, Vec::new())
        .with_room(space(INNER, ROOM), Vec::new())
        .with_room(space(OUTER, INNER), Vec::new())
        .with_room(room_summary(FAR), Vec::new())
}

fn started(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session)
}

fn composer(room: &str) -> DraftId {
    DraftId::Composer(RoomId::new(room))
}

fn write(core: &FakeCore, room: &str, text: &str) {
    let at = core.draft(&composer(room)).text.len();
    let text = text.to_owned();
    core.edit_draft(&composer(room), DraftEdit::Insert { at, text })
        .expect("it is written");
}

/// Read the packs for what is written in `room`. Whether there was anything to read.
fn read(core: &FakeCore, session: &Session<SignedIn>, room: &str) -> bool {
    let text = core.draft(&composer(room)).text;
    let read = core.read_image_packs(session, &composer(room), &text, text.len());
    let any = read.is_some();
    if let Some(read) = read {
        block_on(read);
    }
    any
}

fn offered(core: &FakeCore, room: &str) -> Option<EmojiSuggestions> {
    let text = core.draft(&composer(room)).text;
    core.suggest_emoji(&composer(room), &text, text.len())
}

/// The packs of the custom emoji offered.
fn packs(core: &FakeCore, room: &str) -> Vec<String> {
    let offered = offered(core, room);
    let results = offered.iter().flat_map(|offered| offered.results.iter());
    results
        .filter_map(|one| match &one.shows {
            Suggested::Custom { pack, .. } => Some(pack.to_string()),
            Suggested::Glyph(_) => None,
        })
        .collect()
}

/// Pick the custom emoji of `pack` from the list.
fn choose(core: &FakeCore, room: &str, from: &str) {
    let offered = offered(core, room).expect("a list");
    let index = offered
        .results
        .iter()
        .position(|one| matches!(&one.shows, Suggested::Custom { pack: of, .. } if **of == *from));
    let pick = offered.pick(index.expect("it is offered")).expect("a pick");
    core.pick_custom_emoji(&composer(room), &pick)
        .expect("it goes in");
}

/// The text to send from `room`, and each emoji in it: the words it stands for, and its picture.
fn sent(core: &FakeCore, room: &str) -> (String, Vec<(String, String)>) {
    let draft = core.outgoing(&composer(room)).expect("something");
    let message = draft.message.expect("a message");
    let emoji = message.mentions.iter().map(|mention| {
        let MentionTarget::Emoji(emoji) = &mention.target else {
            panic!("no emoji");
        };
        let words = message.body.get(mention.start..mention.end);
        (
            words.expect("words").to_owned(),
            emoji.picture.as_str().to_owned(),
        )
    });
    let emoji = emoji.collect();
    (message.body, emoji)
}

#[test]
fn the_packs_of_the_room_and_its_spaces_are_offered() {
    let client = client()
        .with_image_pack(ROOM, "", &pack("room", "blob"))
        .with_image_pack(INNER, "", &pack("inner", "blob"))
        .with_image_pack(OUTER, "", &pack("outer", "blob"))
        .with_image_pack(FAR, "", &pack("far", "blob"));
    let (core, session) = started(&client);
    write(&core, ROOM, "a :");
    assert!(read(&core, &session, ROOM));
    write(&core, ROOM, "blob");
    assert_eq!(packs(&core, ROOM), ["room", "inner", "outer"]);
    assert!(!read(&core, &session, ROOM), "it was read just now");
}

#[test]
fn a_pack_that_is_used_everywhere_comes_first_while_its_room_is_joined() {
    let client = client()
        .with_image_pack(ROOM, "", &pack("room", "blob"))
        .with_image_pack(FAR, "on", &pack("far", "blob"))
        .with_image_pack(FAR, "off", &pack("off", "blob"))
        .with_image_pack("!left:example.org", "", &pack("left", "blob"))
        .with_used_pack(FAR, "on")
        .with_used_pack("!left:example.org", "");
    let (core, session) = started(&client);
    write(&core, ROOM, ":blob");
    assert!(read(&core, &session, ROOM));
    assert_eq!(packs(&core, ROOM), ["far", "room"]);
}

#[test]
fn nothing_is_read_until_a_name_starts() {
    let (core, session) = started(&client());
    for text in ["hello ", "at 10:", "30 `:"] {
        write(&core, ROOM, text);
        assert!(!read(&core, &session, ROOM), "{text}");
    }
}

#[test]
fn only_a_pick_puts_a_picture_in() {
    let client = client().with_image_pack(ROOM, "", &pack("room", "blob"));
    let (core, session) = started(&client);
    write(&core, ROOM, ":blob: and :blo");
    assert!(read(&core, &session, ROOM));
    let (body, emoji) = sent(&core, ROOM);
    assert_eq!((&*body, emoji.len()), (":blob: and :blo", 0));

    core.clear_draft(&composer(ROOM));
    write(&core, ROOM, "x:blob: no, :blo");
    choose(&core, ROOM, "room");
    let (body, _) = sent(&core, ROOM);
    assert_eq!(body, "x:blob: no, :blob:");
}

#[test]
fn two_pictures_of_one_name_stay_apart() {
    let client = client()
        .with_image_pack(ROOM, "", &pack("room", "blob"))
        .with_image_pack(INNER, "", &pack("inner", "blob"));
    let (core, session) = started(&client);
    write(&core, ROOM, ":blob");
    assert!(read(&core, &session, ROOM));
    choose(&core, ROOM, "room");
    for of in ["inner", "room"] {
        write(&core, ROOM, ":blob");
        choose(&core, ROOM, of);
    }
    let (body, emoji) = sent(&core, ROOM);
    assert_eq!(body, ":blob: :blob~2: :blob:");
    let picture = |of: &str| format!("mxc://example.org/{of}");
    let named = |name: &str, of: &str| (name.to_owned(), picture(of));
    let expected = [
        named(":blob:", "room"),
        named(":blob~2:", "inner"),
        named(":blob:", "room"),
    ];
    assert_eq!(emoji, expected);
}

#[test]
fn an_encrypted_room_says_that_the_pictures_are_not() {
    let client = client().with_image_pack(SECRET, "", &pack("room", "blob"));
    let (core, session) = started(&client);
    write(&core, SECRET, ":rocket");
    assert!(read(&core, &session, SECRET));
    assert!(!offered(&core, SECRET).expect("a list").unencrypted);
    core.clear_draft(&composer(SECRET));
    write(&core, SECRET, ":blob");
    assert!(offered(&core, SECRET).expect("a list").unencrypted);
}

#[test]
fn a_hidden_one_is_not_offered() {
    let client = client().with_image_pack(ROOM, "", &pack("room", "blob"));
    let (core, session) = started(&client);
    write(&core, ROOM, ":blob");
    assert!(read(&core, &session, ROOM));
    core.hide_emoji(&MediaKey::new("mxc://example.org/room"));
    assert!(packs(&core, ROOM).is_empty());
}

#[test]
fn a_pack_used_everywhere_is_offered_in_another_room_at_once() {
    let client = client().with_image_pack(ROOM, "pets", &pack("cat", "blob"));
    let (core, session) = started(&client);
    let read = |room: &str| {
        let read = core.read_packs(&session, &composer(room));
        read.map(block_on).is_some()
    };
    let packs = |room: &str| core.packs(&composer(room), PackUse::Emoji, "").packs;
    assert!(read(FAR) && read(ROOM));
    assert!(packs(FAR).is_empty());
    let cat = packs(ROOM).first().expect("one").clone();
    assert!(!cat.everywhere);

    block_on(core.use_pack(&session, &cat.id, true)).expect("it is kept");
    assert!(read(FAR), "it is read anew");
    let there = packs(FAR);
    assert!(matches!(&*there, [only] if only.everywhere && only.id == cat.id));

    block_on(core.use_pack(&session, &cat.id, false)).expect("it is kept");
    assert!(read(FAR));
    assert!(packs(FAR).is_empty());
}

#[test]
fn a_list_that_is_not_kept_changes_nothing() {
    let client = client().with_image_pack(ROOM, "", &pack("cat", "blob"));
    let (core, session) = started(&client);
    let read = || core.read_packs(&session, &composer(ROOM)).map(block_on);
    assert!(read().is_some());
    let packs = core.packs(&composer(ROOM), PackUse::Emoji, "").packs;
    client.fail_next(Operation::ImagePacks, "offline");
    let id = &packs.first().expect("one").id;
    assert!(block_on(core.use_pack(&session, id, true)).is_err());
    assert!(read().is_none(), "nothing is to be read anew");
}

#[test]
fn a_hidden_pack_is_offered_nowhere_until_all_are_shown_again() {
    let client = client()
        .with_image_pack(ROOM, "", &pack("cat", "blob"))
        .with_image_pack(ROOM, "b", &pack("dog", "blob"));
    let (core, session) = started(&client);
    write(&core, ROOM, ":blob");
    assert!(read(&core, &session, ROOM));
    let first = core.packs(&composer(ROOM), PackUse::Emoji, "").packs;
    core.hide_pack(&first.first().expect("two").id);
    assert_eq!(packs(&core, ROOM), ["dog"]);
    assert_eq!(listed(&core, PackUse::Sticker, "").len(), 1);
}

/// The names of what the packs have for `kind` in `room`, pack by pack.
fn listed(core: &FakeCore, kind: PackUse, query: &str) -> Vec<(String, Vec<String>)> {
    let listed = core.packs(&composer(ROOM), kind, query);
    let names = |pack: &PackVm| pack.pictures.iter().map(|one| one.name.to_string()).collect();
    let packs = listed.packs.iter();
    packs.map(|pack| (pack.name.to_string(), names(pack))).collect()
}

#[test]
fn a_pack_has_emoji_and_stickers_apart() {
    let mixed = r#"{"images":{
        "both":{"url":"mxc://example.org/both"},
        "wave":{"url":"mxc://example.org/wave","body":"a big hello","usage":["sticker"]},
        "tiny":{"url":"mxc://example.org/tiny","usage":["emoticon"]}
    },"pack":{"display_name":"Pets"}}"#;
    let client = client().with_image_pack(ROOM, "", mixed);
    let (core, session) = started(&client);
    block_on(core.read_packs(&session, &composer(ROOM)).expect("nothing is read yet"));
    let of = |names: &[&str]| {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        vec![("Pets".to_owned(), names)]
    };
    assert_eq!(listed(&core, PackUse::Emoji, ""), of(&["both", "tiny"]));
    assert_eq!(listed(&core, PackUse::Sticker, ""), of(&["both", "wave"]));
    // By its words too, and a pack with nothing that matches is left out.
    assert_eq!(listed(&core, PackUse::Sticker, "Hello"), of(&["wave"]));
    assert_eq!(listed(&core, PackUse::Emoji, "hello"), []);
    core.hide_emoji(&MediaKey::new("mxc://example.org/wave"));
    assert_eq!(listed(&core, PackUse::Sticker, ""), of(&["both"]));
}

#[test]
fn a_sticker_answers_what_the_draft_answers_and_leaves_its_text() {
    let mut client = client().with_image_pack(ROOM, "", &pack("wave", "hello"));
    client = client.with_room(room_summary(ROOM), vec![message_from_other("a", "lunch?")]);
    let (core, session) = started(&client);
    let id = composer(ROOM);
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    write(&core, ROOM, "in a minute");
    core.reply_to(&id, &EventId::new("$a")).expect("it is shown");
    block_on(core.read_packs(&session, &id).expect("nothing is read yet"));
    let packs = core.packs(&id, PackUse::Sticker, "").packs;
    let sticker = packs.first().and_then(|pack| pack.pictures.first());
    let sticker = sticker.expect("a sticker").clone();
    block_on(core.send_sticker(&session, &id, &sticker)).expect("it is sent");
    core.pump();

    let shown = core.timeline().snapshot();
    let row = shown.rows.last().expect("a message");
    let answered = row.quoted.as_ref().map(EventId::as_str);
    assert_eq!(answered, Some("$a"), "{row:?}");
    assert!(
        matches!(&row.attachment, Some(Attachment::Sticker { key, .. }) if **key == *"mxc://example.org/wave"),
        "{row:?}"
    );
    assert_eq!(core.reply(&id), None);
    assert_eq!(&*core.draft(&id).text, "in a minute");

    let unknown = PickedEmoji {
        picture: MediaKey::new("mxc://example.org/other"),
        ..sticker
    };
    assert!(block_on(core.send_sticker(&session, &id, &unknown)).is_err());
}
