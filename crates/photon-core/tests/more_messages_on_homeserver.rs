//! More of what people do with messages against a real homeserver: news about oneself from every
//! room, messages with invites, files that play, and messages sent later.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-homeserver`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

mod homeserver;

use std::time::Duration;
use std::time::SystemTime;

use homeserver::Person;
use photon_api::RoomId;
use photon_api::delete_several::DeleteSeveralApi;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftsApi;
use photon_api::invite::InviteApi;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomPrivacy;
use photon_api::rooms::RoomsApi;
use photon_api::scheduled::ScheduledApi;
use photon_api::scheduled::SendAt;
use photon_api::search::REACTIONS_TO_ME;
use photon_api::search::REPLIES_TO_ME;
use photon_api::search::SearchApi;
use photon_api::timeline::Attachment;
use photon_api::timeline::FileToSend;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::RowKind;
use photon_api::timeline::TimelineApi;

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
    /// What `text` finds, once it finds `count`: who each is about and what it says.
    async fn finds(&self, text: &str, count: usize) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for _ in 0..40 {
            drop(self.core.type_search(&self.session, ""));
            let search = self.core.type_search(&self.session, text);
            search.expect("there is text").await;
            let search = self.core.search().snapshot();
            let search = search.as_ref().as_ref().expect("it is open");
            assert_eq!(search.problem, None);
            let hits = search.hits.iter();
            found = hits
                .map(|hit| {
                    let text = hit.text.iter().map(|part| &*part.text).collect();
                    (hit.who(), text)
                })
                .collect();
            if found.len() == count {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        panic!("{count} wanted for {text:?}: {found:?}");
    }

    async fn sends_file(&self, name: &str, bytes: &[u8]) {
        let file = FileToSend {
            filename: name.to_owned(),
            bytes: bytes.to_vec(),
            caption: None,
            thread_root: None,
            in_reply_to: None,
        };
        let sent = self.core.send_file(&self.session, file).await;
        sent.expect("it is sent");
    }

    /// The first attachment `fits` says yes to.
    async fn gets(&self, what: &str, fits: impl Fn(&Attachment) -> bool + Sync) -> Attachment {
        self.sees(what, |me| {
            let timeline = me.core.timeline().snapshot();
            let mut files = timeline.rows.iter().filter_map(|row| row.attachment.clone());
            files.find(|file| fits(file))
        })
        .await
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn answers_and_reactions_to_ones_messages_are_listed_from_every_room() {
    let (ana, bo, _) = talking().await;
    ana.says("lunch at noon?").await;
    let question = bo.reads("lunch at noon?").await;
    bo.says("something else").await;
    let answer = OutgoingMessage {
        in_reply_to: Some(question.clone()),
        ..OutgoingMessage::text("at one")
    };
    bo.core.send(&bo.session, answer).await.expect("it is sent");
    let in_thread = OutgoingMessage {
        thread_root: Some(question.clone()),
        ..OutgoingMessage::text("and who cooks?")
    };
    bo.core.open_thread(&bo.session, &question).await.expect("it opens");
    bo.core.send(&bo.session, in_thread).await.expect("it is sent");
    bo.core.react(&bo.session, &question, "🎉").await.expect("it is sent");
    ana.reads("at one").await;
    let elsewhere = ana.make("Elsewhere", RoomPrivacy::Private, &[]).await;
    ana.opens(&elsewhere).await;

    ana.core.open_mentions(&ana.session).await;
    let answers = ana.finds(REPLIES_TO_ME, 2).await;
    let said: Vec<&str> = answers.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(said, ["and who cooks?", "at one"]);
    let reactions = ana.finds(REACTIONS_TO_ME, 1).await;
    let (who, text) = reactions.first().expect("one");
    assert!(who.ends_with(" reacted with 🎉"), "{who}");
    assert_eq!(text, "lunch at noon?");

    bo.core.open_mentions(&bo.session).await;
    drop(bo.core.type_search(&bo.session, REPLIES_TO_ME));
    assert!(bo.finds(REPLIES_TO_ME, 0).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_message_comes_with_an_invite() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Party", RoomPrivacy::Private, &[]).await;
    ana.info(&room).await;
    let sent = ana.core.invite(&ana.session, bo.user.clone(), "Bring cake");
    assert!(sent.expect("ana may invite").await);
    bo.sees_room("the invite", &room, |row| row.membership == Membership::Invited)
        .await;
    bo.core
        .open_room(&bo.session, room.clone())
        .await
        .expect("the invite opens");
    let inviter = bo.core.rooms().snapshot().inviter.clone();
    let inviter = inviter.expect("someone sent it");
    assert_eq!(inviter.user, ana.user);
    assert_eq!(inviter.message.as_deref(), Some("Bring cake"));
    bo.accept(&room).await;
    bo.opens(&room).await;
    ana.opens(&room).await;
    ana.says("welcome").await;
    bo.reads("welcome").await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_video_and_a_song_arrive_as_what_they_are() {
    let (ana, bo, _) = talking().await;
    ana.sends_file("clip.mp4", include_bytes!("data/small.mp4")).await;
    ana.sends_file("tune.flac", include_bytes!("data/song.flac")).await;

    let video = bo.gets("the video", |file| matches!(file, Attachment::Video { .. })).await;
    let Attachment::Video { width, height, length, size, .. } = video else {
        panic!("{video:?}");
    };
    assert!(width.is_some() && height.is_some() && length.is_some() && size.is_some());
    let song = bo.gets("the song", |file| matches!(file, Attachment::Audio { .. })).await;
    let Attachment::Audio { name, length, .. } = song else {
        panic!("{song:?}");
    };
    assert_eq!(&*name, "tune.flac");
    assert!(length.is_some());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_message_for_later_is_sent_at_its_time() {
    let (ana, bo, room) = talking().await;
    ana.core.read_scheduled(&ana.session).await;
    let draft = ana.core.composer_draft_id(room.as_str(), None);
    ana.core
        .edit_draft(&draft, DraftEdit::ReplaceAll("happy birthday".to_owned()))
        .expect("it is text");
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let hence = now.expect("the time") + Duration::from_secs(4);
    let at = SendAt::At(u64::try_from(hence.as_millis()).expect("it fits"));
    ana.core
        .schedule(&ana.session, &draft, &at)
        .expect("there is something to send")
        .await
        .expect("it is kept");
    assert_eq!(ana.core.scheduled().snapshot().rows.len(), 1);
    while let Some(wait) = ana.core.next_scheduled() {
        tokio::time::sleep(wait).await;
        ana.core.send_due(&ana.session).await;
    }
    bo.reads("happy birthday").await;
    assert_eq!(ana.core.scheduled().snapshot().rows.len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn several_messages_are_deleted_at_once() {
    let (ana, bo, _) = talking().await;
    let mut events = Vec::new();
    for words in ["one", "two", "three"] {
        ana.says(words).await;
        events.push(bo.reads(words).await);
    }
    assert!(bo.core.deletable(&events).is_empty(), "they are not bo's");
    let done = ana.core.delete_several(&ana.session, &events, "").await;
    assert!(done.is_ok());
    bo.sees("all of them gone", |bo| {
        let timeline = bo.core.timeline().snapshot();
        let left = timeline.rows.iter().filter(|row| {
            row.kind != RowKind::Deleted
                && row.event_id.as_ref().is_some_and(|event| events.contains(event))
        });
        (left.count() == 0).then_some(())
    })
    .await;
}
