//! Messages hidden for a word in them: in the room on screen, in the next one, in a thread, and
//! at the next start.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::hidden_words::COVER;
use photon_api::hidden_words::COVERED_QUOTE;
use photon_api::hidden_words::HiddenWordsApi;
use photon_api::invite_block::InviteBlockApi;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::thread_window::ThreadWindowApi;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::MemberChange;
use photon_client::Poll;
use photon_client::PollAnswer;
use photon_client::QuotedEvent;
use photon_client::ReplyQuote;
use photon_client::TimelineItem;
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
use support::own_message;
use support::room_summary;

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

/// `item` as an answer to `to`.
fn answering(mut item: TimelineItem, to: &TimelineItem) -> TimelineItem {
    if let (ItemBody::Event(event), ItemBody::Event(to)) = (&mut item.body, &to.body) {
        event.in_reply_to = Some(ReplyQuote {
            event_id: "$spoiler".to_owned(),
            quoted: Some(QuotedEvent {
                sender: to.sender.clone(),
                content: to.content.clone(),
                decryption: to.decryption.clone(),
            }),
        });
    }
    item
}

fn joined(id: &str, name: &str) -> TimelineItem {
    let mut item = message_from_other(id, "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Member {
            user_id: "@ana:example.org".to_owned(),
            name: Some(name.to_owned()),
            change: MemberChange::Joined,
        };
    }
    item
}

/// A core over two rooms, with `ROOM` open, that keeps its settings in `storage`.
fn started(storage: &Arc<dyn SettingsStorage>) -> FakeCore {
    let spoiler = message_from_other("spoiler", "The FINALE was sad");
    let client = fake_client()
        .with_room(
            room_summary(ROOM),
            vec![
                message_from_other("hello", "hello"),
                spoiler.clone(),
                answering(message_from_other("answer", "was it?"), &spoiler),
                own_message("mine", "no finale talk please"),
                joined("came", "Finale"),
            ],
        )
        .with_room(
            room_summary(OTHER),
            vec![message_from_other("again", "what a finale")],
        );
    let settings = SettingsService::new(Arc::clone(storage), Some(PathBuf::from("/data")), || {});
    let core = fake_core(&client).with_settings(settings);
    let session = fresh_signed_in(&core);
    // The page has the row once a GUI has read its other choices.
    block_on(core.read_invite_block(&session));
    show(&core, ROOM);
    core
}

fn show(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(RoomId::new(room).as_str()));
    core.pump();
}

fn hide(core: &FakeCore, words: &str) {
    core.edit_setting("privacy", "hidden-words", Edit::Text(words.to_owned()))
        .expect("it is taken");
}

/// The rows' ids that can be uncovered.
fn covered(core: &FakeCore) -> Vec<String> {
    let timeline = core.timeline().snapshot();
    let rows = timeline.rows.iter().filter(|row| row.acts.uncover);
    rows.map(|row| row.id.to_string()).collect()
}

fn memory() -> Arc<dyn SettingsStorage> {
    Arc::new(MemoryStorage::default())
}

#[test]
fn what_others_write_with_a_chosen_word_is_covered_and_so_are_quotes_of_it() {
    let core = started(&memory());
    let before = core.timeline().snapshot();
    assert!(covered(&core).is_empty());

    hide(&core, "wedding, finale");
    assert_eq!(covered(&core), ["spoiler", "answer"]);
    let now = core.timeline().snapshot();
    let row = |id: &str| now.rows.iter().find(|row| &*row.id == id).expect("it is there");
    assert_eq!(&*row("spoiler").body, COVER);
    assert_eq!(row("answer").quote.as_deref(), Some(COVERED_QUOTE));
    assert_eq!(&*row("answer").body, "was it?");

    hide(&core, "");
    assert_eq!(core.timeline().snapshot().rows, before.rows);
}

#[test]
fn a_word_counts_wherever_the_message_shows_it() {
    let formatted = |id: &str, html: &str| {
        let mut item = message_from_other(id, "nothing of note");
        if let ItemBody::Event(event) = &mut item.body {
            event.formatted = Some(html.to_owned());
        }
        item
    };
    let poll = |id: &str, question: &str, answer: &str| {
        let mut item = message_from_other(id, "");
        if let ItemBody::Event(event) = &mut item.body {
            event.content = ItemContent::Poll(Poll {
                question: question.to_owned(),
                answers: vec![PollAnswer {
                    id: "a".to_owned(),
                    text: answer.to_owned(),
                    votes: 0,
                    mine: false,
                    others: Vec::new(),
                }],
                max_choices: 1,
                disclosed: true,
                voters: 0,
                ended: false,
            });
        }
        item
    };
    let items = vec![
        formatted("bold", "the fin<b>ale</b> was sad"),
        formatted("quote", "<blockquote><p>that <i>finale</i></p></blockquote>"),
        formatted("list", "<ul><li>one</li><li><b>finale</b></li></ul>"),
        formatted("code", "<pre><code>finale()</code></pre>"),
        formatted("reason", "<span data-mx-spoiler=\"finale\">it</span>"),
        formatted("other", "the <b>finales</b>"),
        poll("asks", "Watch the finale?", "Yes"),
        poll("answers", "Watch what?", "The finale"),
        poll("lunch", "Lunch?", "Yes"),
    ];
    let client = fake_client().with_room(room_summary(ROOM), items);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.read_invite_block(&session));
    show(&core, ROOM);
    hide(&core, "finale");

    let hidden = ["bold", "quote", "list", "code", "reason", "asks", "answers"];
    assert_eq!(covered(&core), hidden);
}

#[test]
fn one_message_is_shown_with_the_quotes_of_it_and_stays_so() {
    let core = started(&memory());
    hide(&core, "finale");

    core.uncover(&EventId::new("$spoiler"));
    assert!(covered(&core).is_empty());

    show(&core, OTHER);
    assert_eq!(covered(&core), ["again"], "the others stay covered");
    show(&core, ROOM);
    assert!(covered(&core).is_empty());
}

#[test]
fn a_thread_covers_the_same_messages() {
    let mut root = message_from_other("root", "the ending");
    let mut reply = message_from_other("reply", "that finale!");
    if let (ItemBody::Event(root), ItemBody::Event(reply)) = (&mut root.body, &mut reply.body) {
        root.thread_replies = 1;
        reply.thread_root = Some("$root".to_owned());
    }
    let client = fake_client().with_room(room_summary(ROOM), vec![root, reply]);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.read_invite_block(&session));
    show(&core, ROOM);
    hide(&core, "finale");
    block_on(core.open_thread(&session, &EventId::new("$root"))).expect("the thread opens");
    core.pump();

    let bodies = || {
        let thread = core.thread().snapshot();
        let bodies = thread.rows.iter().map(|row| row.body.to_string());
        bodies.collect::<Vec<_>>()
    };
    assert_eq!(bodies(), ["the ending", COVER]);

    // In a window of its own too, and in the next thread opened here.
    assert!(core.keep_thread());
    let kept = || {
        let thread = core.kept_thread().snapshot();
        thread.rows.last().map(|row| row.body.to_string())
    };
    assert_eq!(kept().as_deref(), Some(COVER));
    block_on(core.open_thread(&session, &EventId::new("$root"))).expect("the thread opens");
    core.pump();
    assert_eq!(bodies(), ["the ending", COVER]);
    core.uncover(&EventId::new("$reply"));
    assert_eq!(bodies(), ["the ending", "that finale!"]);
    assert_eq!(kept().as_deref(), Some("that finale!"));
}

#[test]
fn the_words_hold_at_the_next_start() {
    let storage = memory();
    hide(&started(&storage), "finale");
    assert_eq!(covered(&started(&storage)), ["spoiler", "answer"]);
}
