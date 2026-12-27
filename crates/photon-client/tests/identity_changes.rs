//! Someone's identity changes under a client: who is told, what waits, and what accepting the
//! new one does, over the SDK's mock homeserver.
#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::encryption::LocalTrust;
use matrix_sdk::encryption::identities::Device;
use matrix_sdk::ruma::device_id;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{RoomId, event_id, owned_device_id, owned_user_id, room_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_base::crypto::CollectStrategy;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_api::call_trust::CallTrust;
use photon_client::{
    AccountSession, AuthKind, ChangedIdentity, CorrelationId, DirectFileError, IdentityWatch,
    PushRules, SessionMeta, SessionSecrets, SignedIn, TrustWatch, UnsignedDevices,
    accept_identity, call_device_trust, direct_peer,
};

const BOB: &str = "@bob:example.org";

fn room_id() -> &'static RoomId {
    room_id!("!general:example.org")
}

struct Pair {
    server: MatrixMockServer,
    alice: Client,
    bob: Client,
    room: Room,
}

impl Pair {
    /// Alice and Bob in an encrypted room, on a server that takes messages.
    async fn new() -> Self {
        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let alice = server
            .client_builder_for_crypto_end_to_end(
                &owned_user_id!("@alice:example.org"),
                &owned_device_id!("4L1C3"),
            )
            // As `build_client` sets it.
            .on_builder(|builder| {
                builder
                    .with_room_key_recipient_strategy(CollectStrategy::ErrorOnVerifiedUserProblem)
            })
            .build()
            .await;
        let bob = server
            .client_builder_for_crypto_end_to_end(
                &owned_user_id!("@bob:example.org"),
                &owned_device_id!("B0B0B0B0B"),
            )
            .build()
            .await;
        for client in [&alice, &bob] {
            let made = client.encryption().bootstrap_cross_signing(None).await;
            made.expect("an identity");
        }
        server.exchange_e2ee_identities(&alice, &bob).await;

        let members = EventFactory::new().room(room_id());
        let encryption = members
            .room_encryption()
            .sender(user_id!("@alice:example.org"))
            .into_raw_sync_state();
        let member = |user| members.member(user).into_raw_sync_state();
        server
            .mock_sync()
            .ok_and_run(&alice, |sync| {
                sync.add_joined_room(
                    JoinedRoomBuilder::new(room_id())
                        .add_state_bulk([
                            encryption,
                            member(user_id!("@alice:example.org")),
                            member(user_id!("@bob:example.org")),
                        ]),
                );
            })
            .await;
        server.mock_room_state_encryption().encrypted().mount().await;
        server
            .mock_get_members()
            .ok(vec![
                members.member(user_id!("@alice:example.org")).into_raw(),
                members.member(user_id!("@bob:example.org")).into_raw(),
            ])
            .mount()
            .await;
        server
            .mock_send_to_device()
            .expect_any_access_token()
            .ok()
            .mount()
            .await;
        server
            .mock_room_send()
            .expect_any_access_token()
            .ok(event_id!("$sent"))
            .mount()
            .await;
        let room = alice.get_room(room_id()).expect("the room");
        Self {
            server,
            alice,
            bob,
            room,
        }
    }

    async fn verify_bob(&self) {
        let bob = self
            .alice
            .encryption()
            .get_user_identity(user_id!("@bob:example.org"))
            .await
            .expect("the store")
            .expect("bob's identity");
        bob.verify().await.expect("verified");
        self.alice_hears_of_bob().await;
    }

    /// Alice's account notes the room as her chat with Bob.
    async fn chat_is_direct(&self) {
        let direct = EventFactory::new().direct();
        self.server
            .mock_sync()
            .ok_and_run(&self.alice, |sync| {
                sync.add_global_account_data(direct.add_user(user_id!("@bob:example.org"), room_id()));
            })
            .await;
    }

    async fn reset_bob(&self) {
        let asked = self.bob.encryption().reset_cross_signing().await;
        assert!(asked.expect("a new identity").is_none(), "no password asked");
        self.alice_hears_of_bob().await;
    }

    /// Alice reads Bob's keys again, as she does when the homeserver says they changed.
    async fn alice_hears_of_bob(&self) {
        self.alice
            .encryption()
            .request_user_identity(user_id!("@bob:example.org"))
            .await
            .expect("bob's keys");
    }

    async fn messages_sent(&self) -> usize {
        let requests = self.server.server().received_requests().await;
        requests
            .expect("recorded")
            .iter()
            .filter(|request| request.url.path().contains("/send/m.room.encrypted/"))
            .count()
    }

    /// Wait until `count` messages were sent.
    async fn sent(&self, count: usize) {
        for _ in 0..500 {
            if self.messages_sent().await == count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{} messages were sent, not {count}", self.messages_sent().await);
    }

    /// Bob signs in somewhere and never verifies that session.
    async fn bob_adds_an_unverified_device(&self) {
        let second = self
            .server
            .client_builder_for_crypto_end_to_end(
                &owned_user_id!("@bob:example.org"),
                &owned_device_id!("UNVERIFIED"),
            )
            .build()
            .await;
        // Uploads the device's keys.
        self.server.mock_sync().ok_and_run(&second, |_| {}).await;
        self.alice_hears_of_bob().await;
    }

    /// Queue "hello", and wait until it was sent or held back.
    async fn say_hello(&self) {
        let queue = self.room.send_queue();
        let (_, mut updates) = queue.subscribe().await.expect("the queue");
        queue
            .send(RoomMessageEventContent::text_plain("hello").into())
            .await
            .expect("queued");
        loop {
            use matrix_sdk::send_queue::RoomSendQueueUpdate as Update;
            let update = tokio::time::timeout(Duration::from_secs(20), updates.recv());
            match update.await.expect("in time").expect("the queue runs") {
                Update::SendError { .. } | Update::SentEvent { .. } => return,
                _ => {}
            }
        }
    }
}

fn signed_in(client: matrix_sdk::Client) -> SignedIn {
    SignedIn {
        session: AccountSession::new(
            SessionMeta {
                user_id: "@alice:example.org".into(),
                device_id: "4L1C3".into(),
                homeserver: "https://example.org".into(),
                auth_kind: AuthKind::Password,
                oauth_client_id: None,
            },
            SessionSecrets {
                access_token: "token".into(),
                refresh_token: None,
                store_passphrase: Vec::new(),
            },
        ),
        client,
        session_id: CorrelationId::new(),
        missed_keys: photon_client::MissedKeys::default(),
        push_rules: PushRules::default(),
    }
}

/// The next list, within a few seconds.
async fn next(watch: &mut IdentityWatch) -> Vec<ChangedIdentity> {
    for _ in 0..500 {
        if let Some(people) = watch.try_latest() {
            return people;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no list within 5 s");
}

fn bob(was_verified: bool) -> Vec<ChangedIdentity> {
    vec![ChangedIdentity {
        user_id: BOB.to_owned(),
        name: "bob".to_owned(),
        was_verified,
    }]
}

#[tokio::test]
async fn a_reset_is_told_and_accepting_it_ends_that() {
    let pair = Pair::new().await;
    let mut watch = IdentityWatch::watch(&pair.room);
    assert_eq!(next(&mut watch).await, [], "nobody changed yet");
    pair.reset_bob().await;
    assert_eq!(next(&mut watch).await, bob(false));
    pair.say_hello().await;
    assert_eq!(pair.messages_sent().await, 1, "he was never verified");

    accept_identity(&pair.alice, BOB).await.expect("accepted");
    assert_eq!(next(&mut watch).await, []);
}

#[tokio::test]
async fn messages_to_someone_verified_wait_until_that_is_withdrawn() {
    let pair = Pair::new().await;
    pair.verify_bob().await;
    pair.reset_bob().await;

    // The room is opened after the change: the first list has it already.
    let mut watch = IdentityWatch::watch(&pair.room);
    assert_eq!(next(&mut watch).await, bob(true));
    pair.say_hello().await;
    assert_eq!(pair.messages_sent().await, 0, "the message is held back");

    accept_identity(&pair.alice, BOB).await.expect("withdrawn");
    assert_eq!(next(&mut watch).await, []);
    pair.sent(1).await;
}

#[tokio::test]
async fn only_someone_with_an_identity_can_be_accepted() {
    let pair = Pair::new().await;
    for nobody in ["bob", "@carol:example.org"] {
        assert!(accept_identity(&pair.alice, nobody).await.is_err());
    }
}

#[tokio::test]
async fn an_unverified_device_of_someone_verified_holds_nothing() {
    for allowed in [false, true] {
        let pair = Pair::new().await;
        let _allow = allowed.then(|| UnsignedDevices::allow(&pair.alice));
        pair.verify_bob().await;
        pair.bob_adds_an_unverified_device().await;
        pair.say_hello().await;
        if allowed {
            pair.sent(1).await;
        } else {
            assert_eq!(pair.messages_sent().await, 0, "the SDK alone holds it back");
        }
    }
}

/// Bob's unverified device, as Alice's store has it.
async fn unverified_device(alice: &Client) -> Device {
    let bob = user_id!("@bob:example.org");
    let device = alice.encryption().get_device(bob, device_id!("UNVERIFIED")).await;
    device.expect("the store").expect("bob's second device")
}

/// Wait until messages may go to [`unverified_device`].
async fn allowed(alice: &Client) {
    for _ in 0..500 {
        if unverified_device(alice).await.local_trust_state() == LocalTrust::Ignored {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not allowed within 5 s");
}

#[tokio::test]
async fn the_devices_known_before_are_looked_at_once_and_not_at_every_start() {
    let pair = Pair::new().await;
    pair.verify_bob().await;
    pair.bob_adds_an_unverified_device().await;
    let first = UnsignedDevices::allow(&pair.alice);
    allowed(&pair.alice).await;
    // The look is noted once it is over, and nothing says when that is.
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(first);

    let device = unverified_device(&pair.alice).await;
    device.set_local_trust(LocalTrust::Unset).await.expect("set back");
    let _second = UnsignedDevices::allow(&pair.alice);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let device = unverified_device(&pair.alice).await;
    assert_eq!(device.local_trust_state(), LocalTrust::Unset, "nobody was looked at again");
    // A device that was missed still holds nothing.
    pair.say_hello().await;
    pair.sent(1).await;
}

#[tokio::test]
async fn a_new_identity_has_everyone_looked_at_again() {
    let pair = Pair::new().await;
    pair.verify_bob().await;
    pair.bob_adds_an_unverified_device().await;
    let watch = UnsignedDevices::allow(&pair.alice);
    allowed(&pair.alice).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(watch);

    let reset = pair.alice.encryption().reset_cross_signing().await;
    assert!(reset.expect("a new identity").is_none(), "no password asked");
    pair.verify_bob().await;
    let device = unverified_device(&pair.alice).await;
    device.set_local_trust(LocalTrust::Unset).await.expect("set back");
    let _watch = UnsignedDevices::allow(&pair.alice);
    allowed(&pair.alice).await;
}

#[tokio::test]
async fn a_call_knows_who_is_verified_and_whose_device_or_identity_needs_a_look() {
    let pair = Pair::new().await;
    let mut watch = TrustWatch::start(&pair.alice);
    let trust = async |device: &str| {
        let asked = vec![(BOB.to_owned(), device.to_owned())];
        let found = call_device_trust(&pair.alice, asked).await.expect("the store");
        assert_eq!(found.len(), 1);
        found.first().map(|(user, trust)| {
            assert_eq!(user, BOB);
            *trust
        })
    };
    assert_eq!(trust("B0B0B0B0B").await, Some(CallTrust::Unverified));
    assert_eq!(trust("NOWHERE").await, Some(CallTrust::UnknownDevice));

    pair.bob_adds_an_unverified_device().await;
    changed(&mut watch).await;
    assert_eq!(trust("UNVERIFIED").await, Some(CallTrust::UnsignedDevice));

    pair.verify_bob().await;
    changed(&mut watch).await;
    assert_eq!(trust("B0B0B0B0B").await, Some(CallTrust::Verified));
    assert_eq!(trust("UNVERIFIED").await, Some(CallTrust::UnsignedDevice));

    pair.reset_bob().await;
    changed(&mut watch).await;
    assert_eq!(trust("B0B0B0B0B").await, Some(CallTrust::IdentityChanged));
}

#[tokio::test]
async fn a_file_is_handed_to_nobody_whose_identity_changed_after_they_were_verified() {
    let pair = Pair::new().await;
    pair.verify_bob().await;
    pair.chat_is_direct().await;
    let signed_in = signed_in(pair.alice.clone());
    let peer = async || direct_peer(&signed_in, room_id().as_str()).await;
    let bob = peer().await.expect("his device");
    assert_eq!((&*bob.user_id, &*bob.devices), (BOB, &["B0B0B0B0B".to_owned()][..]));

    pair.reset_bob().await;
    assert!(matches!(peer().await, Err(DirectFileError::IdentityChanged)));

    accept_identity(&pair.alice, BOB).await.expect("accepted");
    assert!(peer().await.is_ok());
}

/// Wait until `watch` tells of a change.
async fn changed(watch: &mut TrustWatch) {
    let told = async {
        while !watch.try_changed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), told)
        .await
        .expect("a change is told");
}
