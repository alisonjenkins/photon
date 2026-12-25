//! The app closed and started again, and without a network, against a real homeserver: nothing
//! written is lost, and nothing goes out twice.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-homeserver`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

mod homeserver;

use std::time::Duration;

use homeserver::Closed;
use homeserver::Link;
use homeserver::Person;
use photon_api::RoomId;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftsApi;
use photon_api::kept_drafts::KeptDraftsApi;
use photon_api::rooms::RoomPrivacy;
use photon_api::sync::SyncApi;
use photon_api::sync::SyncConnection;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::TimelineApi;
use tokio::runtime::Runtime;

/// The messages of the open room that start with "note", as `me` sees them.
fn notes(me: &Person) -> Vec<String> {
    let timeline = me.core.timeline().snapshot();
    let bodies = timeline.rows.iter().map(|row| row.body.to_string());
    bodies.filter(|body| body.starts_with("note")).collect()
}

/// Run `use_it`, then end everything the app still does, as when it closes.
fn until_closed<T>(use_it: impl Future<Output = T>) -> T {
    let app = Runtime::new().expect("a runtime");
    let left = app.block_on(use_it);
    app.shutdown_timeout(Duration::from_secs(5));
    left
}

impl Person {
    /// Follow the sync, as a GUI does, until it is as `online` says.
    async fn is_online(&self, online: bool) {
        self.sees(if online { "the network" } else { "no network" }, |me| {
            if let Some(ended) = me.core.poll_sync(&me.session) {
                tokio::spawn(ended);
            }
            let connected = me.core.sync().snapshot().connection == SyncConnection::Connected;
            (connected == online).then_some(())
        })
        .await;
    }
}

/// Ana and Bo have one room, where Bo said "note one". Bo reaches the homeserver at `address`.
async fn one_note(address: &str) -> (Person, Person, RoomId) {
    let ana = Person::new("ana").await;
    let bo = Person::sign_in_through(homeserver::register("bo"), address).await;
    let room = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.opens(&room).await;
    bo.opens(&room).await;
    bo.says("note one").await;
    ana.reads("note one").await;
    (ana, bo, room)
}

/// Both start the app again and go to `room`.
async fn again(ana: Closed, bo: Closed, room: &RoomId) -> (Person, Person) {
    let (ana, bo) = (ana.starts().await, bo.starts().await);
    for me in [&ana, &bo] {
        me.joined(room).await;
        me.opens(room).await;
    }
    (ana, bo)
}

#[test]
#[ignore = "needs the homeserver of test-env"]
fn a_restart_keeps_messages_and_drafts() {
    let (ana, bo, room) = until_closed(async {
        let (ana, bo, room) = one_note(homeserver::HOMESERVER).await;
        bo.core.read_kept_drafts(&bo.session).await;
        let draft = bo.core.composer_draft_id(room.as_str(), None);
        bo.core
            .edit_draft(&draft, DraftEdit::ReplaceAll("half a thou".to_owned()))
            .expect("it is text");
        bo.core
            .keep_drafts(&bo.session)
            .expect("there is one to keep")
            .await;
        (ana.closes(), bo.closes(), room)
    });

    until_closed(async {
        let (ana, bo) = again(ana, bo, &room).await;
        bo.core.read_kept_drafts(&bo.session).await;
        let draft = bo.core.composer_draft_id(room.as_str(), None);
        assert_eq!(&*bo.core.draft(&draft).text, "half a thou");
        ana.reads("note one").await;
        ana.says("note two").await;
        bo.reads("note two").await;
        bo.says("note three").await;
        ana.reads("note three").await;
        for me in [&ana, &bo] {
            assert_eq!(notes(me), ["note one", "note two", "note three"]);
        }
    });
}

#[test]
#[ignore = "needs the homeserver of test-env"]
fn what_is_written_without_a_network_goes_out_once_and_in_order() {
    let network = Runtime::new().expect("a runtime");
    let link = Link::new(&network);
    until_closed(async {
        let (ana, bo, _) = one_note(&link.address).await;
        bo.is_online(true).await;

        link.cut();
        bo.is_online(false).await;
        for words in ["note two", "note three", "note four"] {
            bo.core
                .send(&bo.session, OutgoingMessage::text(words))
                .await
                .expect("it waits");
        }
        ana.says("note from ana").await;
        assert_eq!(notes(&ana), ["note one", "note from ana"]);

        link.mend();
        bo.is_online(true).await;
        ana.reads("note four").await;
        let all = [
            "note one",
            "note from ana",
            "note two",
            "note three",
            "note four",
        ];
        assert_eq!(notes(&ana), all);
        for words in all {
            bo.reads(words).await;
        }
        assert_eq!(notes(&bo).len(), all.len(), "{:?}", notes(&bo));
    });
}

#[test]
#[ignore = "needs the homeserver of test-env"]
fn what_waited_for_the_network_goes_out_after_a_restart() {
    let network = Runtime::new().expect("a runtime");
    let link = Link::new(&network);
    let (ana, bo, room) = until_closed(async {
        let (ana, bo, room) = one_note(&link.address).await;
        link.cut();
        bo.is_online(false).await;
        bo.core
            .send(&bo.session, OutgoingMessage::text("note two"))
            .await
            .expect("it waits");
        (ana.closes(), bo.closes(), room)
    });

    until_closed(async {
        let (ana, bo) = again(ana, bo, &room).await;
        bo.sees("what waits", |bo| {
            (notes(bo).last()? == "note two").then_some(())
        })
        .await;

        link.mend();
        ana.reads("note two").await;
        bo.reads("note two").await;
        assert_eq!(notes(&bo), ["note one", "note two"]);
        assert_eq!(notes(&ana), ["note one", "note two"]);
    });
}
