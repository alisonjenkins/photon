//! Whom this device knows from what sync brought, and who has a username.
#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::FoundUser;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::find_people;
use photon_client::known_people;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path;
use wiremock::matchers::path_regex;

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

    let partners = known_people(&session, false).await;
    assert_eq!(partners.len(), 1, "{partners:?}");
    let first = partners.first().expect("bob");
    assert_eq!(first.user_id, "@bob:example.org");
    assert_eq!(first.display_name.as_deref(), Some("Bob"));
}

async fn signed_in(dir: &std::path::Path, server: &MatrixMockServer) -> SignedIn {
    sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &dir.join("store"),
    )
    .await
    .expect("sign in")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_is_in_a_shared_room_is_known_and_the_rest_once_fetched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = homeserver::password_homeserver("syt_shared", "SHAREDDEV").await;
    let session = signed_in(dir.path(), &server).await;
    let club = room_id!("!club:example.org");
    let (bob, eve, dan) = (
        user_id!("@bob:example.org"),
        user_id!("@eve:example.org"),
        user_id!("@dan:example.org"),
    );
    let factory = EventFactory::new().room(club);
    let member = |id, name| factory.member(id).display_name(name);
    let joined = JoinedRoomBuilder::new(club)
        .add_state_event(member(bob, "Bob"))
        .add_state_event(member(dan, "Dan").membership(MembershipState::Leave));
    server.sync_room(&session.client, joined).await;
    let names = |people: Vec<FoundUser>| -> Vec<Option<String>> {
        people.into_iter().map(|person| person.display_name).collect()
    };
    assert_eq!(names(known_people(&session, false).await), [Some("Bob".to_owned())]);

    server
        .mock_get_members()
        .ok(vec![member(bob, "Bob").into_raw(), member(eve, "Eve").into_raw()])
        .mock_once()
        .mount()
        .await;
    let mut fetched = names(known_people(&session, true).await);
    fetched.sort();
    assert_eq!(fetched, [Some("Bob".to_owned()), Some("Eve".to_owned())]);
    // Fetched once: another request would fail the mock.
    assert_eq!(known_people(&session, true).await.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn someone_the_directory_leaves_out_is_found_by_username() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = homeserver::password_homeserver("syt_username", "USERNAMEDEV").await;
    let session = signed_in(dir.path(), &server).await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/user_directory/search"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [], "limited": false })),
        )
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/profile/(@|%40)bob(:|%3A)example\.org$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "displayname": "Bobby" })))
        .mount(server.server())
        .await;
    for term in ["bob", "@Bob"] {
        let found = find_people(&session, term, 20).await.expect("an answer");
        let bob = FoundUser {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bobby".to_owned()),
            avatar: None,
        };
        assert_eq!(found, [bob], "{term:?}");
    }
    for term in ["bo", "bob smith"] {
        let found = find_people(&session, term, 20).await.expect("an answer");
        assert!(found.is_empty(), "{term:?}: {found:?}");
    }
}
