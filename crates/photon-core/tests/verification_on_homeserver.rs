//! Verifying people and sessions against a real homeserver: a mock does not show how long a
//! client leaves its answers waiting.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-homeserver`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

mod homeserver;

use std::time::Duration;
use std::time::Instant;

use homeserver::Person;
use photon_api::encryption::EncryptionApi;
use photon_api::encryption::VerificationCommand;
use photon_api::encryption::VerificationState;
use photon_api::encryption::VerifyWith;
use photon_api::rooms::RoomPrivacy;

/// How long a comparison may take from the press to the end, which people sit and wait for.
/// The client's own sync may be asleep for 30 seconds.
const PROMPT: Duration = Duration::from_secs(12);

impl Person {
    /// Wait until the running verification is as `fits` says.
    async fn verifies<T>(
        &self,
        what: &str,
        fits: impl Fn(&VerificationState) -> Option<T> + Send + Sync,
    ) -> T {
        self.sees(what, |me| {
            me.core.poll_encryption(&me.session);
            let shown = me.core.encryption().snapshot();
            fits(&shown.verification.session.as_ref()?.state)
        })
        .await
    }

    async fn step(&self, command: VerificationCommand) {
        self.core.verification_step(&self.session, command).await;
        let shown = self.core.encryption().snapshot();
        assert_eq!(shown.verification.error, None, "{command:?}");
    }

    async fn emoji(&self) -> Vec<(String, String)> {
        self.verifies("the emoji", |state| match state {
            VerificationState::ShowingEmoji(emoji) => Some(emoji.clone()),
            _ => None,
        })
        .await
    }

    async fn is_done(&self) {
        self.verifies("the end", |state| {
            matches!(state, VerificationState::Done).then_some(())
        })
        .await;
    }
}

/// `asks` verifies `with`, which `answers` takes up, and `starts` presses "Compare emoji".
async fn verify(asks: &Person, answers: &Person, with: VerifyWith, starts: &Person) {
    asks.core.start_verification(&asks.session, with).await;
    answers
        .verifies("a request", |state| {
            matches!(state, VerificationState::Requested).then_some(())
        })
        .await;
    answers.step(VerificationCommand::Accept).await;
    for person in [asks, answers] {
        person
            .verifies("both ready", |state| {
                matches!(state, VerificationState::Ready { sas: true, .. }).then_some(())
            })
            .await;
    }

    let began = Instant::now();
    starts.step(VerificationCommand::StartSas).await;
    assert_eq!(asks.emoji().await, answers.emoji().await);
    asks.step(VerificationCommand::Confirm).await;
    answers.step(VerificationCommand::Confirm).await;
    asks.is_done().await;
    answers.is_done().await;
    let took = began.elapsed();
    assert!(took < PROMPT, "it took {took:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn verifying_someone_in_a_chat_does_not_wait_for_a_sync() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;

    let with = VerifyWith::Person(bo.user.clone());
    let asking = verify(&ana, &bo, with, &ana);
    let joining = async {
        // The direct message is made for it, and has to be joined.
        let direct = bo.invited().await;
        bo.accept(&direct).await;
    };
    tokio::join!(asking, joining);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_new_session_is_verified_whichever_side_compares_first() {
    let ana = Person::new("ana").await;
    for new_session_starts in [true, false] {
        let new = ana.elsewhere().await;
        let starts = if new_session_starts { &new } else { &ana };
        verify(&new, &ana, VerifyWith::OwnSessions, starts).await;
        new.sees("that it is verified", |me| {
            me.core.poll_encryption(&me.session);
            (me.core.encryption().snapshot().session_verified == Some(true)).then_some(())
        })
        .await;
    }
}
