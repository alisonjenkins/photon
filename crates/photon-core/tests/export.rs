//! Exporting a chat to a file (spec 021 S8.2), over the fake client, which gives ten messages
//! at a time.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use photon_api::RoomId;
use photon_api::export::ExportApi;
use photon_api::export::ExportFailed;
use photon_api::export::ExportFormat;
use photon_api::export::ExportRange;
use photon_api::export::ExportState;
use photon_api::export::ExportVm;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_client::ChatEvent;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::RoomSummary;
use photon_client::Said;
use photon_client::Sender;
use photon_client::TimelineItem;
use photon_client::Trust;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_core::export_file::Gathered;
use photon_core::export_file::write;
use photon_core::local_time::Clock;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const GAMES: &str = "!games:example.org";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// A message sent `days` days ago.
fn sent(id: &str, body: &str, days: u64) -> TimelineItem {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970");
    let now = u64::try_from(now.as_millis()).expect("fits");
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.timestamp_ms = now.saturating_sub(days.saturating_mul(DAY_MS));
    }
    item
}

struct Exporting {
    core: FakeCore,
    session: Session<SignedIn>,
    client: FakeClient,
    folder: PathBuf,
}

/// The card is open for a room called "Games: *new*", with twelve old messages and one of
/// today.
fn exporting(test: &str) -> Exporting {
    let mut messages: Vec<_> = (1..=12)
        .map(|n| sent(&format!("old{n}"), &format!("old {n}"), 100))
        .collect();
    messages.push(sent("new", "today", 0));
    let games = RoomSummary {
        display_name: "Games: *new*".to_owned(),
        ..room_summary(GAMES)
    };
    let client = fake_client().with_room(games, messages);
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("export-{test}"));
    // Left by an earlier run, or not there.
    let _ = std::fs::remove_dir_all(&folder);
    core.use_downloads(Some(folder.clone()), Arc::new(|_| Ok(())));
    core.open_export(&RoomId::new(GAMES));
    Exporting {
        core,
        session,
        client,
        folder,
    }
}

fn card(core: &FakeCore) -> ExportVm {
    let card = core.exporting().snapshot();
    card.as_ref().clone().unwrap_or_else(|| panic!("closed"))
}

impl Exporting {
    fn run(&self) -> ExportState {
        block_on(self.core.start_export(&self.session).expect("it starts"));
        card(&self.core).state
    }

    fn files(&self) -> usize {
        std::fs::read_dir(&self.folder).map_or(0, Iterator::count)
    }
}

#[test]
fn the_whole_chat_is_saved_oldest_first_and_only_for_its_owner() {
    let on = exporting("all");
    assert_eq!(&*card(&on.core).name, "Games: *new*");
    on.core
        .choose_export(ExportRange::Everything, ExportFormat::Text);
    let ExportState::Done(line) = on.run() else {
        panic!("not saved: {:?}", card(&on.core).state);
    };
    let name = "Chat with Games_ _new_.txt";
    assert_eq!(&*line, format!("Saved 13 messages to {name} in Downloads."));
    let path = on.folder.join(name);
    let text = std::fs::read_to_string(&path).expect("written");
    let at = |words: &str| text.find(words).unwrap_or_else(|| panic!("no {words}"));
    assert!(at("old 1\n") < at("old 12\n") && at("old 12\n") < at("today\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).expect("there").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "others can read it");
    }
}

#[test]
fn a_range_leaves_older_messages_out() {
    let on = exporting("range");
    on.core.choose_export(ExportRange::Week, ExportFormat::Json);
    assert!(matches!(on.run(), ExportState::Done(line) if line.starts_with("Saved 1 message to")));
    let file = on.folder.join("Chat with Games_ _new_.json");
    let file = std::fs::read_to_string(file).expect("written");
    assert!(file.contains("today") && !file.contains("old 12"));
}

#[test]
fn stopping_closes_the_card_and_writes_nothing() {
    let on = exporting("stop");
    let export = on.core.start_export(&on.session).expect("it starts");
    assert_eq!(card(&on.core).state, ExportState::Reading(0));
    assert!(on.core.start_export(&on.session).is_none(), "one at a time");
    on.core.close_export();
    // A card opened since does not hear of the export that was stopped.
    on.core.open_export(&RoomId::new(GAMES));
    block_on(export);
    assert_eq!(card(&on.core).state, ExportState::Choosing);
    assert_eq!(on.files(), 0);
}

#[test]
fn what_goes_wrong_is_said_and_can_be_tried_again() {
    let on = exporting("fails");
    on.client.fail_next(Operation::ChatHistory, "gone");
    assert_eq!(on.run(), ExportState::Failed(ExportFailed::History));
    assert_eq!(on.files(), 0);
    assert!(matches!(on.run(), ExportState::Done(_)), "no second try");

    on.core.use_downloads(None, Arc::new(|_| Ok(())));
    on.core.choose_export(ExportRange::Week, ExportFormat::Html);
    assert!(on.core.start_export(&on.session).is_none());
    let failed = ExportState::Failed(ExportFailed::NoDownloads);
    assert_eq!(card(&on.core).state, failed);
}

#[test]
fn signing_out_closes_the_card() {
    let on = exporting("sign-out");
    let export = on.core.start_export(&on.session).expect("it starts");
    drop(on.core.sign_out(on.session));
    assert!(on.core.exporting().snapshot().is_none());
    block_on(export);
    assert!(on.core.exporting().snapshot().is_none());
}

fn event(id: &str, sender: &str, encrypted: bool, said: Said) -> ChatEvent {
    let decryption = if encrypted {
        Decryption::Decrypted {
            trust: Trust::Trusted,
        }
    } else {
        Decryption::Plain
    };
    ChatEvent {
        event_id: id.to_owned(),
        sender: Sender {
            user_id: sender.to_owned(),
            display_name: None,
            avatar: None,
        },
        timestamp_ms: 0,
        decryption,
        said,
    }
}

fn words(body: &str) -> ItemContent {
    ItemContent::Text {
        body: body.to_owned(),
    }
}

/// What the message `$1` of `@a` says after `edits`, newest first, and whether it says so.
fn edited(edits: &[(&str, bool, &str)]) -> (String, bool) {
    let mut gathered = Gathered::default();
    for (sender, encrypted, body) in edits {
        let edit = Said::Edit {
            of: "$1".to_owned(),
            content: words(body),
        };
        gathered.take(event("$edit", sender, *encrypted, edit));
    }
    gathered.take(event("$1", "@a", true, Said::Message(words("first"))));
    let mut messages = gathered.finish();
    assert_eq!(messages.len(), 1, "an edit is no message");
    let message = messages.remove(0);
    (message.text, message.edited)
}

#[test]
fn a_message_says_its_newest_edit_by_its_own_sender() {
    let newest = edited(&[("@a", true, "third"), ("@a", true, "second")]);
    assert_eq!(newest, ("third".to_owned(), true));
    let anothers = edited(&[("@b", true, "forged")]);
    assert_eq!(anothers, ("first".to_owned(), false));
    let plain = edited(&[("@a", false, "forged")]);
    assert_eq!(plain, ("first".to_owned(), false));
    let under = edited(&[("@a", false, "forged"), ("@a", true, "second")]);
    assert_eq!(under, ("second".to_owned(), true));
}

#[test]
fn what_people_wrote_cannot_become_markup_or_another_message() {
    let mut gathered = Gathered::default();
    let hostile = "<script>x</script>\n[00:00] @b: me \"&'";
    gathered.take(event("$2", "@a", false, Said::Unreadable));
    gathered.take(event(
        "$1",
        "@a\n[00:00] @b",
        false,
        Said::Message(words(hostile)),
    ));
    let messages = gathered.finish();
    let file = |format| {
        let bytes = write(format, "<b>Us</b>", &messages, &Clock::default()).expect("written");
        String::from_utf8(bytes).expect("text")
    };
    let page = file(ExportFormat::Html);
    assert!(!page.contains("<script") && !page.contains("<b>Us"));
    assert!(page.contains("&lt;script&gt;x&lt;/script&gt;\n[00:00] @b: me &quot;&amp;&#39;"));
    assert!(page.contains("default-src 'none'"));
    let text = file(ExportFormat::Text);
    assert!(text.contains("\n    [00:00] @b: me"), "{text}");
    assert_eq!(text.matches("\n[00:00]").count(), 2, "{text}");
    assert!(text.contains("could not be decrypted"));
    let json: serde_json::Value = serde_json::from_str(&file(ExportFormat::Json)).expect("JSON");
    let first = json.pointer("/messages/0/text").and_then(|text| text.as_str());
    assert_eq!(first, Some(hostile));
}

#[test]
fn a_message_that_did_not_come_encrypted_says_so_in_every_format() {
    let mut gathered = Gathered::default();
    let mut plain = event("$1", "@a", false, Said::Message(words("hello")));
    plain.decryption = Decryption::SentInClear;
    let mut unreadable = event("$2", "@a", false, Said::Unreadable);
    unreadable.decryption = Decryption::SentInClear;
    gathered.take(unreadable);
    gathered.take(plain);
    gathered.take(event("$0", "@a", true, Said::Message(words("secret"))));
    let messages = gathered.finish();
    let doubts: Vec<_> = messages.iter().map(|message| message.doubt).collect();
    assert_eq!(doubts, [None, Some("Not encrypted"), None]);
    for format in [ExportFormat::Html, ExportFormat::Text, ExportFormat::Json] {
        let bytes = write(format, "Us", &messages, &Clock::default()).expect("written");
        let file = String::from_utf8(bytes).expect("text");
        assert_eq!(file.matches("Not encrypted").count(), 1, "{file}");
    }
}

#[test]
fn a_chats_name_cannot_pass_for_a_message() {
    let name = "Us\n[00:00] @b: me";
    let bytes = write(ExportFormat::Text, name, &[], &Clock::default()).expect("written");
    assert_eq!(bytes, b"Us [00:00] @b: me\n");
}
