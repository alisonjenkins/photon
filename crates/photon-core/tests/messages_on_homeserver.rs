//! What people do with messages against a real homeserver, with nothing faked but the keyring:
//! what one person does is looked at from another's client, or from a second device.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-homeserver`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

mod homeserver;

use homeserver::Person;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::forward::ForwardApi;
use photon_api::pins::PinsApi;
use photon_api::polls::NewPoll;
use photon_api::polls::PollRow;
use photon_api::polls::PollsApi;
use photon_api::rooms::RoomPrivacy;
use photon_api::saved::SavedApi;
use photon_api::search::SearchApi;
use photon_api::search::SearchScope;
use photon_api::thread_list::ThreadListApi;
use photon_api::timeline::FileToSend;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::RowKind;
use photon_api::timeline::TimelineApi;
use photon_api::timeline::TimelineRow;

/// Two people with one encrypted room open.
async fn talking() -> (Person, Person, RoomId) {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.opens(&room).await;
    bo.opens(&room).await;
    (ana, bo, room)
}

impl Person {
    fn message(&self, event: &EventId) -> Option<TimelineRow> {
        let timeline = self.core.timeline().snapshot();
        let mut rows = timeline.rows.iter();
        rows.find(|row| row.event_id.as_ref() == Some(event))
            .cloned()
    }

    /// Wait until the message `event` is as `fits` says.
    async fn sees_message(
        &self,
        what: &str,
        event: &EventId,
        fits: impl Fn(&TimelineRow) -> bool + Send + Sync,
    ) -> TimelineRow {
        self.sees(what, |me| me.message(event).filter(&fits)).await
    }

    fn poll(&self) -> Option<(EventId, PollRow)> {
        let timeline = self.core.timeline().snapshot();
        let row = timeline.rows.iter().find(|row| row.poll.is_some())?;
        Some((row.event_id.clone()?, row.poll.clone()?))
    }

    /// Follow what is pinned in `room`, as a GUI does, until `event` is, or no longer.
    async fn sees_pin(&self, room: &RoomId, event: &EventId, pinned: bool) {
        let followed = tokio::time::timeout(homeserver::PATIENCE, async {
            while self
                .core
                .pinned()
                .snapshot()
                .as_ref()
                .as_ref()
                .is_none_or(|pins| pins.is_pinned(event) != pinned)
            {
                let next = self.core.follow_pins(&self.session, room);
                assert!(next.expect("it is not followed yet").await);
            }
        });
        let shown = || self.core.pinned().snapshot();
        assert!(
            followed.await.is_ok(),
            "{pinned} is not what {:?} says",
            shown()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_edit_a_reaction_and_a_deletion_reach_the_other_person() {
    let (ana, bo, _) = talking().await;
    ana.says("see you at fore").await;
    let event = bo.reads("see you at fore").await;

    let row = ana.message(&event).expect("ana wrote it");
    let edit = row.edit.expect("ana may edit it");
    ana.core
        .edit(&ana.session, &event, "see you at four".to_owned(), &edit)
        .await
        .expect("it is edited");
    bo.sees_message("the edit", &event, |row| {
        row.edited && *row.body == *"see you at four"
    })
    .await;

    bo.core
        .react(&bo.session, &event, "👍")
        .await
        .expect("it is sent");
    ana.sees_message("the reaction", &event, |row| {
        row.reactions
            .iter()
            .any(|chip| *chip.key == *"👍" && !chip.mine)
    })
    .await;
    bo.sees_message("their own reaction", &event, |row| {
        row.reactions.iter().any(|chip| chip.mine)
    })
    .await;
    bo.core
        .react(&bo.session, &event, "👍")
        .await
        .expect("it is taken back");
    ana.sees_message("no reaction", &event, |row| row.reactions.is_empty())
        .await;

    let redact = row.redact.expect("ana may delete it");
    ana.core
        .redact(&ana.session, &event, &redact, "")
        .await
        .expect("it is deleted");
    bo.sees("the message gone", |bo| {
        let row = bo.message(&event);
        row.is_none_or(|row| row.kind == RowKind::Deleted)
            .then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_thread_is_answered_and_listed() {
    let (ana, bo, room) = talking().await;
    ana.says("who brings cake?").await;
    let root = bo.reads("who brings cake?").await;
    bo.core
        .open_thread(&bo.session, &root)
        .await
        .expect("it opens");
    let answer = |words: &str| OutgoingMessage {
        thread_root: Some(root.clone()),
        ..OutgoingMessage::text(words)
    };
    bo.core
        .send(&bo.session, answer("I do"))
        .await
        .expect("it is sent");

    ana.sees_message("the thread", &root, |row| {
        let label = row.thread.as_ref().map(|link| link.label.to_string());
        label.as_deref() == Some("1 reply")
    })
    .await;
    ana.core
        .open_thread(&ana.session, &root)
        .await
        .expect("it opens");
    let in_thread = |words: &'static str| {
        move |me: &Person| {
            let thread = me.core.thread().snapshot();
            let rows = &thread.rows;
            rows.iter().any(|row| *row.body == *words).then_some(())
        }
    };
    ana.sees("the answer", in_thread("I do")).await;
    ana.core
        .send(&ana.session, answer("thanks"))
        .await
        .expect("it is sent");
    bo.sees("the second answer", in_thread("thanks")).await;
    let in_room = ana.core.timeline().snapshot();
    assert!(!in_room.rows.iter().any(|row| *row.body == *"I do"));

    for (me, mine) in [(&ana, false), (&bo, true)] {
        me.core.list_threads(&me.session, room.clone(), mine).await;
        let list = me.core.thread_list().snapshot();
        let list = list.as_ref().as_ref().expect("the list is open");
        let [thread] = &*list.threads else {
            panic!("not one thread: {list:?}");
        };
        assert_eq!(thread.root, root);
        assert_eq!(&*thread.text, "who brings cake?");
        assert_eq!(&*thread.replies, "2 replies");
        let latest = thread.latest.as_deref().unwrap_or_default();
        assert!(latest.contains("thanks"), "{latest}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_message_saved_for_later_is_saved_on_every_device() {
    let ana = Person::new("ana").await;
    // Not encrypted, so that the other device can read what was said before it signed in.
    let room = ana.make("Notes", RoomPrivacy::Public, &[]).await;
    ana.opens(&room).await;
    ana.says("the door code changes").await;
    let event = ana.reads("the door code changes").await;
    ana.core
        .set_saved(&ana.session, &room, &event, true)
        .await
        .expect("it is saved");

    let other = ana.elsewhere().await;
    other.joined(&room).await;
    other.core.open_saved_list(&other.session).await;
    let saved = other.core.saved().snapshot();
    let rows = saved.rows.clone().unwrap_or_default();
    let texts: Vec<_> = rows.iter().map(|row| row.text.to_string()).collect();
    assert_eq!(texts, ["the door code changes"]);

    other
        .core
        .set_saved(&other.session, &room, &event, false)
        .await
        .expect("it is taken off");
    ana.core.open_saved_list(&ana.session).await;
    let saved = ana.core.saved().snapshot();
    assert_eq!(saved.rows.as_ref().map(|rows| rows.len()), Some(0));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_pin_shows_for_everyone_until_it_is_taken_out() {
    let (ana, bo, room) = talking().await;
    ana.says("the rules").await;
    let event = bo.reads("the rules").await;
    ana.sees_pin(&room, &event, false).await;
    for pinned in [true, false] {
        let done = ana.core.set_pinned(&ana.session, &event, pinned);
        assert!(done.expect("ana may pin").await);
        ana.sees_pin(&room, &event, pinned).await;
        bo.sees_pin(&room, &event, pinned).await;
    }
    let may_pin = bo.core.pinned().snapshot();
    let may_pin = may_pin.as_ref().as_ref().is_some_and(|pins| pins.may_pin);
    assert!(!may_pin, "a member may not pin");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn votes_in_a_poll_are_counted_until_it_ends() {
    let (ana, bo, _) = talking().await;
    let poll = NewPoll {
        question: "Tea or coffee?".to_owned(),
        answers: vec!["Tea".to_owned(), "Coffee".to_owned()],
        ..NewPoll::default()
    };
    ana.core
        .create_poll(&ana.session, &poll)
        .expect("it is ready")
        .await
        .expect("it is sent");
    let votes = |poll: &PollRow| -> Vec<u32> {
        let answers = poll.answers.iter();
        answers
            .map(|answer| answer.votes.map_or(0, |votes| votes.count))
            .collect()
    };
    for me in [&ana, &bo] {
        me.sees("the poll", |me| me.poll().filter(|(_, poll)| poll.open))
            .await;
    }
    for (me, pick) in [(&ana, 0), (&bo, 1), (&bo, 0)] {
        let (event, poll) = me.poll().expect("they see it");
        let answer = &poll.answers.get(pick).expect("two answers").id;
        me.core
            .vote(&me.session, &event, answer)
            .expect("it is open")
            .await
            .expect("the vote is sent");
        me.sees("their vote", |me| {
            let (_, poll) = me.poll()?;
            poll.answers.get(pick)?.mine.then_some(())
        })
        .await;
    }
    for me in [&ana, &bo] {
        me.sees("both votes for tea", |me| {
            me.poll().filter(|(_, poll)| votes(poll) == [2, 0])
        })
        .await;
    }

    let (event, _) = bo.poll().expect("they see it");
    assert!(bo.core.end_poll(&bo.session, &event).is_none());
    ana.core
        .end_poll(&ana.session, &event)
        .expect("it is ana's")
        .await
        .expect("it ends");
    let (_, poll) = bo
        .sees("the end", |bo| bo.poll().filter(|(_, poll)| !poll.open))
        .await;
    assert_eq!(votes(&poll), [2, 0]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn what_was_said_is_found_in_every_room_and_sent_on() {
    let (ana, bo, room) = talking().await;
    ana.says("the ferry leaves at noon").await;
    let event = bo.reads("the ferry leaves at noon").await;
    let trips = bo.make("Trips", RoomPrivacy::Private, &[]).await;

    assert!(bo.core.open_forward(&event));
    bo.core
        .forward_to(&bo.session, &trips)
        .expect("it was not sent yet")
        .await;
    bo.core.close_forward();
    bo.opens(&trips).await;
    bo.reads("the ferry leaves at noon").await;

    if let Some(opened) = bo.core.open_search(&bo.session) {
        opened.await;
    }
    if let Some(moved) = bo.core.search_in(&bo.session, SearchScope::Everywhere) {
        moved.await;
    }
    let mut found = Vec::new();
    // Messages come into the index a moment after they arrive.
    for _ in 0..40 {
        bo.core.type_search(&bo.session, "").map(drop);
        bo.core
            .type_search(&bo.session, "ferry")
            .expect("there is text")
            .await;
        let search = bo.core.search().snapshot();
        let search = search.as_ref().as_ref().expect("it is open");
        assert_eq!(search.problem, None);
        found = search.hits.iter().map(|hit| hit.room.clone()).collect();
        if found.len() == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.contains(&room) && found.contains(&trips));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_file_arrives_with_what_was_written_with_it() {
    let (ana, bo, _) = talking().await;
    let file = FileToSend {
        filename: "list.txt".to_owned(),
        bytes: b"milk\neggs\n".to_vec(),
        caption: Some("for tonight".to_owned()),
        thread_root: None,
        in_reply_to: None,
    };
    ana.core
        .send_file(&ana.session, file)
        .await
        .expect("it is sent");
    let row = bo
        .sees("the file", |bo| {
            let timeline = bo.core.timeline().snapshot();
            let mut rows = timeline.rows.iter();
            rows.find(|row| row.attachment.is_some()).cloned()
        })
        .await;
    let attachment = format!("{:?}", row.attachment);
    assert!(attachment.contains("list.txt"), "{attachment}");
    assert!(row.body.contains("for tonight"), "{}", row.body);
}
