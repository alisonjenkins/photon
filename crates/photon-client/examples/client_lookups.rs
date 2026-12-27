//! What looking people up in a kept store costs: naming the readers of a busy room, and looking
//! through everyone's devices at the start.
//!
//! `cargo run --release -p photon-client --example client_lookups [readers] [people]`

#![recursion_limit = "256"]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::print_stdout,
    reason = "a measuring tool"
)]

#[cfg(target_os = "linux")]
mod measure {
    use std::path::PathBuf;
    use std::time::Duration;
    use std::time::Instant;

    use matrix_sdk::Client;
    use matrix_sdk::ruma::OwnedUserId;
    use matrix_sdk::ruma::UserId;
    use matrix_sdk::ruma::event_id;
    use matrix_sdk::ruma::events::receipt::ReceiptThread;
    use matrix_sdk::ruma::events::receipt::ReceiptType;
    use matrix_sdk::ruma::events::room::member::MembershipState;
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::ruma::user_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::JoinedRoomBuilder;
    use matrix_sdk_test::event_factory::EventFactory;
    use photon_client::AccountSession;
    use photon_client::AuthKind;
    use photon_client::CorrelationId;
    use photon_client::EventRef;
    use photon_client::ItemBody;
    use photon_client::ListDiff;
    use photon_client::SessionMeta;
    use photon_client::SessionSecrets;
    use photon_client::TimelineHandle;
    use photon_client::TimelineItem;
    use photon_client::UnsignedDevices;
    use photon_client::apply_diffs;

    /// How many receipts, and how many starts, are measured.
    const TIMES: usize = 25;
    const ME: &str = "@alice:example.org";

    fn session(homeserver: &str) -> AccountSession {
        AccountSession::new(
            SessionMeta {
                user_id: ME.into(),
                device_id: "LOOKUPS".into(),
                homeserver: homeserver.into(),
                auth_kind: AuthKind::Password,
                oauth_client_id: None,
            },
            SessionSecrets {
                access_token: "1234".into(),
                refresh_token: None,
                store_passphrase: vec![0xAB; 32],
            },
        )
    }

    fn person(at: usize) -> OwnedUserId {
        UserId::parse(format!("@person{at}:example.org")).expect("a user id")
    }

    /// The processor time this program has used, on every thread it still has.
    fn cpu() -> Duration {
        let tasks = std::fs::read_dir("/proc/self/task").expect("this program's threads");
        let used = tasks.flatten().filter_map(|task| {
            let line = std::fs::read_to_string(task.path().join("schedstat")).ok()?;
            line.split(' ').next()?.parse::<u64>().ok()
        });
        Duration::from_nanos(used.sum())
    }

    fn median(mut times: Vec<Duration>) -> Duration {
        times.sort();
        times.get(times.len() / 2).copied().unwrap_or_default()
    }

    async fn client(server: &MatrixMockServer, store: &PathBuf) -> Client {
        let session = session(&server.uri());
        session.restore_client(store).await.expect("a store")
    }

    /// Whether the readers of every message are named, and how many readers there are.
    fn named(items: &[TimelineItem]) -> (bool, usize) {
        let readers = items.iter().filter_map(|item| match &item.body {
            ItemBody::Event(event) => Some(&event.readers),
            _ => None,
        });
        let mut count = 0;
        let mut all = true;
        for reader in readers.flatten() {
            count += 1;
            all &= reader.display_name.is_some();
        }
        (all, count)
    }

    /// Whether `user` is shown, by name, as having read up to `event`.
    fn has_read(items: &[TimelineItem], event: &str, user: &UserId) -> bool {
        items.iter().any(|item| match &item.body {
            ItemBody::Event(shown) => {
                let this =
                    matches!(&shown.event_ref, EventRef::Remote { event_id } if event_id == event);
                let mut readers = shown.readers.iter();
                this && readers
                    .any(|reader| reader.user_id == *user && reader.display_name.is_some())
            }
            _ => false,
        })
    }

    async fn next(handle: &mut TimelineHandle) -> Vec<ListDiff<TimelineItem>> {
        loop {
            if let Some(batch) = handle.updates.try_next() {
                return batch;
            }
            tokio::time::sleep(Duration::from_micros(50)).await;
        }
    }

    /// A room where `readers` people have read the last message but one; then one after the
    /// other they read the last. From the end of a sync to the timeline's update.
    async fn receipts(server: &MatrixMockServer, store: &PathBuf, readers: usize) {
        let client = client(server, store).await;
        let id = room_id!("!busy:example.org");
        let f = EventFactory::new()
            .room(id)
            .sender(user_id!("@writer:example.org"));
        let (one, two) = (event_id!("$one"), event_id!("$two"));
        let mut room = JoinedRoomBuilder::new(id);
        let mut read = f.read_receipts();
        for at in 0..readers {
            let user = person(at);
            let member = f.member(&user).membership(MembershipState::Join);
            room = room.add_state_event(member.display_name(format!("Person {at}")));
            read = read.add(one, &user, ReceiptType::Read, ReceiptThread::Unthreaded);
        }
        room = room
            .add_timeline_event(f.text_msg("one").event_id(one))
            .add_timeline_event(f.text_msg("two").event_id(two))
            .add_receipt(read.into_event());
        let room = server.sync_room(&client, room).await;
        let asked = Instant::now();
        let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
            .await
            .expect("opens");
        let mut items: Vec<TimelineItem> = Vec::new();
        while named(&items) != (true, readers) {
            let batch = next(&mut handle).await;
            apply_diffs(&mut items, batch).expect("diffs fit");
        }
        println!(
            "{readers} readers: opened with names in {:.1?}",
            asked.elapsed()
        );

        let mut waits = Vec::new();
        let before = cpu();
        for at in 0..TIMES {
            let receipt = f.read_receipts().add(
                two,
                person(at),
                ReceiptType::Read,
                ReceiptThread::Unthreaded,
            );
            let news = JoinedRoomBuilder::new(id).add_receipt(receipt.into_event());
            server.sync_room(&client, news).await;
            let synced = Instant::now();
            while !has_read(&items, "$two", &person(at)) {
                let batch = next(&mut handle).await;
                apply_diffs(&mut items, batch).expect("diffs fit");
            }
            waits.push(synced.elapsed());
        }
        let used = cpu().saturating_sub(before) / u32::try_from(TIMES).expect("few");
        println!(
            "{readers} readers: a receipt shows {:.2?} after its sync (median), {used:.2?} of \
             processor time each with the sync",
            median(waits)
        );
    }

    /// The processor time of following devices at the start, with `people` in encrypted rooms.
    async fn devices(server: &MatrixMockServer, store: &PathBuf, people: usize) {
        let client = client(server, store).await;
        let id = room_id!("!secret:example.org");
        let f = EventFactory::new()
            .room(id)
            .sender(user_id!("@alice:example.org"));
        let mut room = JoinedRoomBuilder::new(id).add_state_event(f.room_encryption());
        for at in 0..people {
            room = room.add_state_event(f.member(person(at)).membership(MembershipState::Join));
        }
        server.sync_room(&client, room).await;
        // With an identity of its own that is verified, as an account in use has.
        let made = client.encryption().bootstrap_cross_signing(None).await;
        made.expect("an identity");
        let tracked = client
            .encryption()
            .tracked_users()
            .await
            .expect("the store");
        let mut used = Vec::new();
        for _ in 0..TIMES {
            let before = cpu();
            let _allow = UnsignedDevices::allow(&client);
            // Nothing says when the look is done: wait until the program is idle.
            let mut last = before;
            loop {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let now = cpu();
                if now.saturating_sub(last) < Duration::from_micros(500) {
                    break;
                }
                last = now;
            }
            used.push(last.saturating_sub(before));
        }
        println!(
            "{} people followed: {:.1?} of processor time at the first start, then {:.1?} (median)",
            tracked.len(),
            used.first().copied().unwrap_or_default(),
            median(used)
        );
    }

    pub async fn run(readers: usize, people: usize) {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server.mock_upload_keys().ok().mount().await;
        server.mock_query_keys().ok().mount().await;
        server.mock_upload_cross_signing_keys().ok().mount().await;
        server
            .mock_upload_cross_signing_signatures()
            .ok()
            .mount()
            .await;
        let busy = tempfile::tempdir().expect("a folder");
        receipts(&server, &busy.path().to_path_buf(), readers).await;
        let secret = tempfile::tempdir().expect("a folder");
        devices(&server, &secret.path().to_path_buf(), people).await;
    }
}

#[cfg(target_os = "linux")]
#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let mut number = |otherwise| {
        let given = args.next().and_then(|n| n.parse().ok());
        given.unwrap_or(otherwise)
    };
    let (readers, people) = (number(150), number(2000));
    measure::run(readers, people).await;
}

#[cfg(not(target_os = "linux"))]
fn main() {}
