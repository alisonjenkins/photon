//! Who the account has direct chats with, from what sync brought.
#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::PasswordCredentials;
use photon_client::chat_partners;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_is_there_once_by_the_name_they_have_in_the_chat() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = homeserver::password_homeserver("syt_partners", "PARTNERSDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await
    .expect("sign in");
    let bob = user_id!("@bob:example.org");
    let factory = EventFactory::new().sender(bob);
    let chats = [room_id!("!one:example.org"), room_id!("!two:example.org")];
    for chat in chats {
        let member = factory.member(bob).display_name("Bob").room(chat);
        let joined = JoinedRoomBuilder::new(chat).add_state_event(member);
        server.sync_room(&session.client, joined).await;
    }
    let plain = JoinedRoomBuilder::new(room_id!("!plain:example.org"));
    server.sync_room(&session.client, plain).await;
    assert!(chat_partners(&session).await.is_empty(), "no chat is direct");

    let direct = chats
        .iter()
        .fold(EventFactory::new().direct(), |direct, chat| {
            direct.add_user(bob, *chat)
        });
    server
        .mock_sync()
        .ok_and_run(&session.client, |builder| {
            builder.add_global_account_data(direct);
        })
        .await;

    let partners = chat_partners(&session).await;
    assert_eq!(partners.len(), 1, "{partners:?}");
    let first = partners.first().expect("bob");
    assert_eq!(first.user_id, "@bob:example.org");
    assert_eq!(first.display_name.as_deref(), Some("Bob"));
}
