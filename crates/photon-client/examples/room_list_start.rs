//! How long the room list of a kept store takes to its first rows, before anything is synced.
//!
//! `cargo run --release -p photon-client --example room_list_start [rooms]`

#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::print_stdout,
    reason = "a measuring tool"
)]

#[cfg(not(target_arch = "wasm32"))]
mod measure {
    use std::time::{Duration, Instant};

    use matrix_sdk::ruma::{RoomId, UserId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::JoinedRoomBuilder;
    use photon_client::CorrelationId;
    use photon_client::{
        AccountSession, AuthKind, ListDiff, SessionMeta, SessionSecrets, SyncHandle,
    };
    use serde_json::json;

    /// How often each start is measured.
    const STARTS: usize = 15;
    const ME: &str = "@alice:example.org";

    fn session(homeserver: &str) -> AccountSession {
        AccountSession::new(
            SessionMeta {
                user_id: ME.into(),
                device_id: "STARTDEV".into(),
                homeserver: homeserver.into(),
                auth_kind: AuthKind::Password,
                oauth_client_id: None,
            },
            SessionSecrets {
                access_token: "syt_start".into(),
                refresh_token: None,
                store_passphrase: vec![0xAB; 32],
            },
        )
    }

    fn state(kind: &str, key: &str, at: usize, content: &serde_json::Value) -> serde_json::Value {
        json!({
            "type": kind,
            "state_key": key,
            "sender": ME,
            "event_id": format!("$e{at}-{kind}-{}", key.replace([':', '@', '!'], "-")),
            "origin_server_ts": 1_700_000_000_000_u64,
            "content": content,
        })
    }

    /// Room `at`: every third is a direct message, every tenth a space with ten children, every
    /// fifth of the rest has a tag.
    fn room(at: usize) -> JoinedRoomBuilder {
        let id = RoomId::parse(format!("!r{at}:example.org")).expect("a room id");
        let space = at.is_multiple_of(10);
        let create = if space {
            json!({"room_version": "10", "creator": ME, "type": "m.space"})
        } else {
            json!({"room_version": "10", "creator": ME})
        };
        let mut events = vec![
            state("m.room.create", "", at, &create),
            state("m.room.power_levels", "", at, &json!({"users": {ME: 100}})),
            state("m.room.member", ME, at, &json!({"membership": "join"})),
        ];
        let partner = format!("@friend{at}:example.org");
        let about = json!({
            "membership": "join", "displayname": "Friend", "avatar_url": "mxc://example.org/f",
        });
        events.push(state("m.room.member", &partner, at, &about));
        if space {
            for child in 1..=10 {
                let key = format!("!r{}:example.org", at + child);
                events.push(state(
                    "m.space.child",
                    &key,
                    at,
                    &json!({"via": ["example.org"]}),
                ));
            }
        } else if !at.is_multiple_of(3) {
            events.push(state(
                "m.room.name",
                "",
                at,
                &json!({"name": format!("Room {at}")}),
            ));
        }
        let mut room = JoinedRoomBuilder::new(&id);
        for event in events {
            room = room.add_state_event(
                matrix_sdk::ruma::serde::Raw::new(&event)
                    .expect("json")
                    .cast_unchecked::<matrix_sdk::ruma::events::AnySyncStateEvent>(),
            );
        }
        if at.is_multiple_of(5) {
            let tag =
                json!({"type": "m.tag", "content": {"tags": {"m.favourite": {"order": 0.5}}}});
            room = room.add_account_data(
                matrix_sdk::ruma::serde::Raw::new(&tag)
                    .expect("json")
                    .cast_unchecked::<matrix_sdk::ruma::events::AnyRoomAccountDataEvent>(),
            );
        }
        room
    }

    async fn fill(server: &MatrixMockServer, store: &std::path::PathBuf, rooms: usize) {
        let client = session(&server.uri())
            .restore_client(store)
            .await
            .expect("a store");
        let direct: serde_json::Map<String, serde_json::Value> = (0..rooms)
            .filter(|at| at.is_multiple_of(3) && !at.is_multiple_of(10))
            .map(|at| {
                let partner = UserId::parse(format!("@friend{at}:example.org")).expect("a user id");
                (partner.to_string(), json!([format!("!r{at}:example.org")]))
            })
            .collect();
        let direct = json!({"type": "m.direct", "content": direct});
        server
            .mock_sync()
            .ok_and_run(&client, |sync| {
                for at in 0..rooms {
                    sync.add_joined_room(room(at));
                }
                sync.add_global_account_data(
                    matrix_sdk::ruma::serde::Raw::new(&direct)
                        .expect("json")
                        .cast_unchecked::<matrix_sdk::ruma::events::AnyGlobalAccountDataEvent>(),
                );
            })
            .await;
    }

    /// From asking for the list to the first batch with rows, and to all `rooms` of them.
    async fn start(uri: &str, store: &std::path::PathBuf, rooms: usize) -> (Duration, Duration) {
        let client = session(uri).restore_client(store).await.expect("a store");
        let sync = SyncHandle::new(client, &CorrelationId::new())
            .await
            .expect("sync");
        let asked = Instant::now();
        let mut list = sync.room_list().await.expect("a list");
        let mut first = None;
        let mut rows = 0;
        while rows < rooms {
            let Some(diffs) = list.updates.try_next() else {
                tokio::time::sleep(Duration::from_micros(100)).await;
                continue;
            };
            for diff in diffs {
                match diff {
                    ListDiff::Reset { values } => rows = values.len(),
                    ListDiff::Append { values } => rows += values.len(),
                    _ => {}
                }
            }
            if rows > 0 {
                first.get_or_insert_with(|| asked.elapsed());
            }
        }
        let all = asked.elapsed();
        (first.unwrap_or(all), all)
    }

    pub async fn run() {
        let rooms = std::env::args()
            .nth(1)
            .and_then(|n| n.parse().ok())
            .unwrap_or(300);
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let dir = tempfile::tempdir().expect("a folder");
        let store = dir.path().to_path_buf();
        fill(&server, &store, rooms).await;
        let mut starts = Vec::new();
        for _ in 0..STARTS {
            starts.push(start(&server.uri(), &store, rooms).await);
        }
        let median = |mut times: Vec<Duration>| {
            times.sort();
            times.get(times.len() / 2).copied().unwrap_or_default()
        };
        println!(
            "{rooms} rooms, median of {STARTS} starts: first rows {:.1?}, all rows {:.1?}",
            median(starts.iter().map(|(first, _)| *first).collect()),
            median(starts.iter().map(|(_, all)| *all).collect()),
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[tokio::main]
async fn main() {
    measure::run().await;
}

#[cfg(target_arch = "wasm32")]
fn main() {}
