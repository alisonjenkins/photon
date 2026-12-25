#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Reading the pictures and files of a room back through its history.

mod homeserver;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate;
use photon_client::Decryption;
use photon_client::ItemContent;
use photon_client::PasswordCredentials;
use photon_client::RoomFilesError;
use photon_client::RoomFilesPart;
use photon_client::SignedIn;
use photon_client::room_files;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::Value;
use serde_json::json;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

const ROOM: &str = "!files:example.org";

/// Alice signed in, in [`ROOM`], which is not encrypted.
async fn alice(store: &tempfile::TempDir) -> (SignedIn, MatrixMockServer) {
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "not encrypted" });
    let answer = ResponseTemplate::new(404).set_body_json(missing);
    alice_in(store, answer).await
}

/// Alice signed in, in [`ROOM`], whose encryption the homeserver tells with `encryption`.
async fn alice_in(
    store: &tempfile::TempDir,
    encryption: ResponseTemplate,
) -> (SignedIn, MatrixMockServer) {
    let server = homeserver::password_homeserver("syt_files", "FILESDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &store.path().join("store"),
    )
    .await
    .expect("sign in");
    wiremock::Mock::given(method("GET"))
        .and(path_regex("/state/m.room.encryption"))
        .respond_with(encryption)
        .mount(server.server())
        .await;
    let room = server
        .sync_joined_room(&session.client, room_id!("!files:example.org"))
        .await;
    room.request_encryption_state().await.expect("the state");
    (session, server)
}

fn event(id: &str, at: u64, content: &Value) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@bob:example.org",
        "room_id": ROOM,
        "origin_server_ts": at,
        "content": content,
    })
}

fn upload(kind: &str, name: &str) -> Value {
    json!({ "msgtype": kind, "body": name, "url": format!("mxc://example.org/{name}") })
}

/// Serve `events` for the part of the history that starts at `from`, once.
async fn serve(server: &MatrixMockServer, from: Option<&str>, events: Vec<Value>, end: Option<&str>) {
    let events = events
        .into_iter()
        .map(|event| serde_json::from_value(event).expect("an event"))
        .collect::<Vec<matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnyTimelineEvent>>>();
    let mut answer = RoomMessagesResponseTemplate::default().events(events);
    if let Some(end) = end {
        answer = answer.end_token(end);
    }
    let mut mock = server.mock_room_messages().expect_any_access_token();
    if let Some(from) = from {
        mock = mock.match_from(from);
    }
    mock.ok(answer).up_to_n_times(1).expect(1).mount().await;
}

fn names(part: &RoomFilesPart) -> Vec<(&str, &str)> {
    part.files
        .iter()
        .map(|file| match &file.content {
            ItemContent::Image { body, .. } => ("image", body.as_str()),
            ItemContent::File { name, .. } => ("file", name.as_str()),
            ItemContent::Audio { name, .. } => ("audio", name.as_str()),
            ItemContent::Video { name, .. } => ("video", name.as_str()),
            ItemContent::Voice { name, .. } => ("voice", name.as_str()),
            other => panic!("not a file: {other:?}"),
        })
        .collect()
}

#[tokio::test]
async fn files_are_gathered_newest_first_to_the_start_of_the_room() {
    let store = tempfile::tempdir().unwrap();
    let (alice, server) = alice(&store).await;
    let mut hello = upload("m.audio", "hello.ogg");
    hello["org.matrix.msc3245.voice"] = json!({});
    let mut edit = upload("m.image", "cat.png");
    edit["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": "$3" });
    edit["m.new_content"] = upload("m.image", "cat.png");
    serve(
        &server,
        None,
        vec![
            event("$5", 5, &edit),
            event("$4", 4, &json!({ "msgtype": "m.text", "body": "a link" })),
            event("$3", 3, &upload("m.image", "cat.png")),
        ],
        Some("older"),
    )
    .await;
    serve(
        &server,
        Some("older"),
        vec![
            event("$2", 2, &upload("m.video", "trip.mp4")),
            event("$1", 1, &upload("m.file", "notes.txt")),
            event("$s", 1, &upload("m.audio", "song.mp3")),
            event("$0", 0, &hello),
        ],
        None,
    )
    .await;

    let part = room_files(&alice, ROOM, None).await.expect("read");
    let all = [
        ("image", "cat.png"),
        ("video", "trip.mp4"),
        ("file", "notes.txt"),
        ("audio", "song.mp3"),
        ("voice", "hello.ogg"),
    ];
    assert_eq!(names(&part), all);
    assert_eq!(part.next, None);
    let first = &part.files[0];
    assert_eq!((first.event_id.as_str(), first.timestamp_ms), ("$3", 3));
    assert_eq!(first.sender.user_id, "@bob:example.org");
    assert_eq!(first.decryption, Decryption::Plain);

    // The homeserver leaves out what has no file, as the room is not encrypted.
    let requests = server.server().received_requests().await.unwrap();
    let filtered = requests
        .iter()
        .filter(|request| request.url.path().ends_with("/messages"))
        .all(|request| {
            request
                .url
                .query_pairs()
                .any(|(key, value)| key == "filter" && value.contains("\"contains_url\":true"))
        });
    assert!(filtered, "asked for every event");
}

#[tokio::test]
async fn a_plain_file_in_an_encrypted_room_says_so() {
    let store = tempfile::tempdir().unwrap();
    let encryption = json!({ "algorithm": "m.megolm.v1.aes-sha2" });
    let answer = ResponseTemplate::new(200).set_body_json(encryption);
    let (alice, server) = alice_in(&store, answer).await;
    let sent = vec![event("$1", 1, &upload("m.file", "notes.txt"))];
    serve(&server, None, sent, None).await;
    let part = room_files(&alice, ROOM, None).await.expect("read");
    assert_eq!(part.files[0].decryption, Decryption::SentInClear);
}

#[tokio::test]
async fn a_part_ends_once_it_has_enough_and_says_where_to_go_on() {
    let store = tempfile::tempdir().unwrap();
    let (alice, server) = alice(&store).await;
    let many = (0..40)
        .map(|at| event(&format!("$m{at}"), 100 - at, &upload("m.file", &format!("{at}.txt"))))
        .collect();
    serve(&server, None, many, Some("older")).await;
    let part = room_files(&alice, ROOM, None).await.expect("read");
    assert_eq!(part.files.len(), 40, "files of the last answer were dropped");
    assert_eq!(part.next.as_deref(), Some("older"));
}

#[tokio::test]
async fn an_unknown_room_and_a_silent_homeserver_are_told_apart() {
    let store = tempfile::tempdir().unwrap();
    let (alice, _server) = alice(&store).await;
    let unknown = room_files(&alice, "!nowhere:example.org", None).await;
    assert!(matches!(unknown, Err(RoomFilesError::UnknownRoom { .. })));
    // Nothing answers `/messages` here.
    let failed = room_files(&alice, ROOM, None).await;
    assert!(matches!(failed, Err(RoomFilesError::Read { .. })));
}
