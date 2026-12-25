//! The room features of spec 021 against a real homeserver, with nothing faked but the keyring:
//! what one person does is looked at from another's client, or from a second device.
//!
//! It needs the homeserver of `test-env`, so it is ignored by default: run
//! `just test-rooms-homeserver`.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

use std::io::Read as _;
use std::io::Write as _;
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::addresses::AddressEdit;
use photon_api::addresses::AddressFailure;
use photon_api::addresses::AddressesApi;
use photon_api::edit_room::EditRoomApi;
use photon_api::edit_room::RoomEdit;
use photon_api::explore::ExploreApi;
use photon_api::ignore::IgnoreApi;
use photon_api::invite::InviteApi;
use photon_api::invite_block::InviteBlockApi;
use photon_api::join::JoinApi;
use photon_api::join::Requests;
use photon_api::join_requests::Answer;
use photon_api::join_requests::JoinRequestsApi;
use photon_api::jump::JumpApi;
use photon_api::leave::LeaveApi;
use photon_api::moderation::ModerationApi;
use photon_api::moderation::ModerationStep;
use photon_api::moderation::ModerationVm;
use photon_api::moderation::RoomRole;
use photon_api::moderation::RoomStanding;
use photon_api::navigation::NavigationApi;
use photon_api::navigation::RailEntry;
use photon_api::people::PeopleApi;
use photon_api::removed::RemovedApi;
use photon_api::room_access::JoinChoice;
use photon_api::room_access::WhoJoins;
use photon_api::room_info::RoomInfoApi;
use photon_api::room_info::RoomInfoVm;
use photon_api::room_menu::DropAt;
use photon_api::room_menu::RoomMenuApi;
use photon_api::room_menu::RoomTag;
use photon_api::rooms::Membership;
use photon_api::rooms::NewRoom;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomPrivacy;
use photon_api::rooms::RoomRow;
use photon_api::rooms::RoomsApi;
use photon_api::rooms::UnreadBadge;
use photon_api::session::Password;
use photon_api::session::PasswordSignIn;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SessionSlot;
use photon_api::session::SignedIn;
use photon_api::space_folders::RailPart;
use photon_api::space_folders::SpaceFoldersApi;
use photon_api::space_rooms::SpaceChange;
use photon_api::space_rooms::SpaceRoomsApi;
use photon_api::spaces::SpacesApi;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::TimelineApi;
use photon_api::unread_from::UnreadFromApi;
use photon_core::Core;
use photon_core::client_port::RealPort;
use photon_core::client_port::RealPortConfig;
use photon_core::proxy::ProxySettings;
use photon_core::session_meta::SessionMetaFile;
use photon_core::settings::MemoryStorage;
use photon_platform::fake::FakeSecretStore;
use tempfile::TempDir;

/// Where the homeserver of `test-env` listens.
const HOMESERVER: &str = "localhost:8008";
const PASSWORD: &str = "a password for a test";
/// How long the homeserver may take to tell a client of a change.
const PATIENCE: Duration = Duration::from_secs(20);

/// Someone signed in on a device of their own.
struct Person {
    user: UserId,
    name: String,
    core: Core<RealPort>,
    session: Session<SignedIn>,
    _files: TempDir,
}

/// Makes an account on the homeserver, whose name starts with `name`.
fn register(name: &str) -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("the time");
    let name = format!("{name}{}", now.as_nanos());
    let body = format!(
        r#"{{"username":"{name}","password":"{PASSWORD}","auth":{{"type":"m.login.dummy"}},"inhibit_login":true}}"#
    );
    let mut server = TcpStream::connect(HOMESERVER).expect("is the homeserver of test-env up?");
    write!(
        server,
        "POST /_matrix/client/v3/register HTTP/1.1\r\nHost: {HOMESERVER}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .expect("the request is sent");
    let mut answer = String::new();
    server.read_to_string(&mut answer).expect("an answer");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    name
}

impl Person {
    /// Someone new, signed in, with their room list running.
    async fn new(name: &str) -> Self {
        Self::sign_in(register(name)).await
    }

    /// The same person on another device.
    async fn elsewhere(&self) -> Self {
        Self::sign_in(self.name.clone()).await
    }

    async fn sign_in(name: String) -> Self {
        let files = tempfile::tempdir().expect("a folder");
        let port = RealPort::new(RealPortConfig {
            secrets: Arc::new(FakeSecretStore::default()),
            store: files.path().join("store"),
            proxy: ProxySettings::kept_in(Arc::new(MemoryStorage::default()), None),
            device_name: "Photon".to_owned(),
            session_file: Some(SessionMetaFile::new(files.path().join("session.json"))),
        })
        .expect("the port");
        let (core, entry) = Core::new(port);
        let SessionSlot::SignedOut(entry) = core.restore(entry).await else {
            panic!("a new device has a session");
        };
        let request = PasswordSignIn {
            homeserver: format!("http://{HOMESERVER}"),
            username: name.clone(),
            password: Password::new(PASSWORD.to_owned()),
        };
        let session = core
            .sign_in_password(entry, request)
            .await
            .unwrap_or_else(|failed| panic!("not signed in: {}", failed.failure));
        core.start_room_list(&session).await.expect("the room list");
        Self {
            user: session.user().user_id.clone(),
            name,
            core,
            session,
            _files: files,
        }
    }

    /// Wait until the client shows something, which `find` looks for.
    async fn sees<T>(&self, what: &str, find: impl Fn(&Self) -> Option<T>) -> T {
        let began = std::time::Instant::now();
        loop {
            self.core.poll_room_list(&self.session);
            self.core.pump();
            if let Some(found) = find(self) {
                return found;
            }
            assert!(
                began.elapsed() < PATIENCE,
                "{} never saw {what}; their rooms: {:#?}",
                self.name,
                self.core
                    .room_list()
                    .snapshot()
                    .iter()
                    .map(|row| (
                        row.name.clone(),
                        row.id.clone(),
                        row.membership,
                        row.place,
                        row.tag
                    ))
                    .collect::<Vec<_>>()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn row(&self, room: &RoomId) -> Option<RoomRow> {
        let rows = self.core.room_list().snapshot();
        rows.iter().find(|row| row.id == *room).cloned()
    }

    /// Wait until `room` is in the list and is as `fits` says.
    async fn sees_room(
        &self,
        what: &str,
        room: &RoomId,
        fits: impl Fn(&RoomRow) -> bool + Send + Sync,
    ) {
        self.sees(what, |me| me.row(room).filter(&fits)).await;
    }

    async fn joined(&self, room: &RoomId) {
        self.sees_room("a room they joined", room, |row| {
            row.membership == Membership::Joined
        })
        .await;
    }

    async fn make(&self, name: &str, privacy: RoomPrivacy, invite: &[&Self]) -> RoomId {
        let room = self
            .core
            .create_room(&self.session, plan(name, privacy, invite));
        let room = room.await.expect("the room is made");
        self.joined(&room).await;
        room
    }

    async fn make_space(&self, name: &str, privacy: RoomPrivacy, invite: &[&Self]) -> RoomId {
        let space = self
            .core
            .create_space(&self.session, plan(name, privacy, invite));
        let space = space.await.expect("the space is made");
        self.joined(&space).await;
        space
    }

    /// Go to `room`, as a press on it does.
    async fn opens(&self, room: &RoomId) {
        self.core
            .open_room(&self.session, room.clone())
            .await
            .expect("the room opens");
        self.core.show_room(Some(room.as_str()));
    }

    async fn says(&self, words: &str) {
        self.core
            .send(&self.session, OutgoingMessage::text(words))
            .await
            .expect("it is sent");
        self.reads(words).await;
    }

    /// Wait for a message in the open room that the homeserver has.
    async fn reads(&self, words: &str) -> EventId {
        self.sees(words, |me| {
            let timeline = me.core.timeline().snapshot();
            let row = timeline.rows.iter().find(|row| *row.body == *words)?;
            row.event_id.clone()
        })
        .await
    }

    async fn accept(&self, room: &RoomId) {
        self.sees_room("an invite", room, |row| {
            row.membership == Membership::Invited
        })
        .await;
        self.core
            .answer_invite(&self.session, room.clone(), true)
            .await
            .expect("the invite is accepted");
        self.joined(room).await;
    }

    async fn put_in(&self, space: &RoomId, room: &RoomId) {
        let core = &self.core;
        core.open_space_rooms(&self.session, space.clone())
            .expect("the space opens")
            .await;
        core.change_space(&self.session, SpaceChange::Add(room.clone()))
            .expect("they may change it")
            .await;
        let list = core.space_rooms().snapshot();
        let list = list.as_ref().as_ref().expect("the list is open");
        assert!(!list.save_failed, "the room was not added");
        core.close_space_rooms();
    }

    /// The panel of `room`, read afresh.
    async fn info(&self, room: &RoomId) -> RoomInfoVm {
        self.core.close_room_info();
        let reading = self
            .core
            .open_room_info(&self.session, room.clone())
            .expect("the panel opens");
        reading.await;
        let info = self.core.room_info().snapshot();
        info.as_ref().clone().expect("the panel is open")
    }

    /// Follow the panel of `room`, as a GUI does, until it is as `fits` says.
    async fn sees_info(
        &self,
        what: &str,
        room: &RoomId,
        fits: impl Fn(&RoomInfoVm) -> bool + Send + Sync,
    ) {
        self.info(room).await;
        let shown = || self.core.room_info().snapshot();
        let followed = tokio::time::timeout(PATIENCE, async {
            while !shown().as_ref().as_ref().is_some_and(&fits) {
                let next = self.core.follow_room_info().expect("the panel is open");
                assert!(next.await, "the panel closed");
            }
        });
        assert!(followed.await.is_ok(), "no {what} in {:#?}", shown());
    }

    /// Whether the change was made to the addresses in the open panel.
    async fn change_address(&self, edit: AddressEdit) -> bool {
        self.core
            .load_addresses(&self.session)
            .expect("the addresses are read")
            .await;
        let change = self.core.change_addresses(&self.session, edit);
        change.expect("they may change it").await
    }

    async fn edit(&self, room: &RoomId, edits: Vec<RoomEdit>) {
        self.info(room).await;
        let edited = self
            .core
            .edit_room(&self.session, edits)
            .expect("they may edit");
        assert!(edited.await, "{:?}", self.core.room_info().snapshot());
    }

    async fn place_of(&self, user: &UserId, room: &RoomId) -> ModerationVm {
        self.core
            .open_moderation(&self.session, room.clone(), user.clone())
            .expect("the room is listed")
            .await;
        let place = self.core.moderation().snapshot();
        place.as_ref().clone().expect("their place is known")
    }

    async fn moderate(&self, user: &UserId, room: &RoomId, step: ModerationStep) {
        let place = self.place_of(user, room).await;
        assert!(place.steps.contains(&step), "{step:?} is not in {place:?}");
        self.core.ask_moderation(step);
        self.core
            .confirm_moderation(&self.session, "a test")
            .expect("the step is asked about")
            .await;
        let place = self.core.moderation().snapshot();
        let asking = place
            .as_ref()
            .as_ref()
            .and_then(|place| place.asking.clone());
        assert!(asking.is_none(), "{step:?} did not work: {asking:?}");
    }

    async fn tag(&self, room: &RoomId, tag: RoomTag) {
        self.core.open_room_menu(room);
        self.core
            .tag_room(&self.session, tag)
            .expect("the tag changes")
            .await;
        self.sees_room("the tag", room, |row| row.tag == tag).await;
    }

    /// The rooms and spaces of `among`, in the order the client shows them: the list, then the
    /// rail.
    fn order(&self, among: &[&RoomId]) -> Vec<RoomId> {
        let shown = self.core.navigation().snapshot();
        let spaces = shown.rail.iter().filter_map(|item| match &item.entry {
            RailEntry::Space(space) => Some(space),
            RailEntry::People | RailEntry::Home => None,
        });
        shown
            .visible
            .iter()
            .chain(spaces)
            .filter(|room| among.contains(room))
            .cloned()
            .collect()
    }
}

fn plan(name: &str, privacy: RoomPrivacy, invite: &[&Person]) -> NewRoom {
    NewRoom {
        name: name.to_owned(),
        topic: String::new(),
        privacy,
        invite: invite
            .iter()
            .map(|person| person.user.to_string())
            .collect(),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn favourites_dragged_into_an_order_have_it_on_every_device() {
    let ana = Person::new("ana").await;
    let mut rooms = Vec::new();
    for name in ["One", "Two", "Three"] {
        let room = ana.make(name, RoomPrivacy::Private, &[]).await;
        ana.tag(&room, RoomTag::Favourite).await;
        rooms.push(room);
    }
    let [one, two, three] = rooms.as_slice() else {
        panic!("three rooms");
    };
    let all = [one, two, three];
    let before = ana.order(&all);
    let (first, last) = (
        before.first().expect("three"),
        before.last().expect("three"),
    );

    ana.core
        .drop_room(&ana.session, last, first, DropAt::Above)
        .expect("it can go there")
        .await
        .expect("the order is saved");

    let after = [last, first, before.get(1).expect("three")].map(Clone::clone);
    let done = |me: &Person| (me.order(&all) == after).then_some(());
    ana.sees("the new order", done).await;
    ana.elsewhere().await.sees("the new order", done).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_heading_and_the_archive_are_the_same_on_every_device() {
    let ana = Person::new("ana").await;
    let plans = ana.make("Plans", RoomPrivacy::Private, &[]).await;
    let old = ana.make("Old", RoomPrivacy::Private, &[]).await;
    ana.core.open_room_menu(&plans);
    ana.core
        .set_own_section(&ana.session, Some("Holidays"))
        .expect("the heading changes")
        .await;
    ana.core.open_room_menu(&old);
    ana.core
        .archive_room(&ana.session, true)
        .expect("the room is archived")
        .await;

    let other = ana.elsewhere().await;
    for device in [&ana, &other] {
        device
            .sees_room("the heading", &plans, |row| {
                row.own_section.as_deref() == Some("Holidays")
            })
            .await;
        device
            .sees_room("the archived room", &old, |row| row.archived)
            .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn spaces_dragged_into_an_order_have_it_on_every_device() {
    let ana = Person::new("ana").await;
    let work = ana.make_space("Work", RoomPrivacy::Private, &[]).await;
    let games = ana.make_space("Games", RoomPrivacy::Private, &[]).await;
    let club = ana.make_space("Club", RoomPrivacy::Private, &[]).await;
    let all = [&work, &games, &club];
    let before = ana.order(&all);
    let (first, last) = (
        before.first().expect("three"),
        before.last().expect("three"),
    );
    let part = |space: &RoomId| RailPart::Space(space.clone());
    let running = ana.elsewhere().await;
    for space in all {
        running.joined(space).await;
    }

    ana.core
        .drop_on_rail(&ana.session, &part(last), &part(first), DropAt::Above)
        .expect("it can go there")
        .await
        .expect("the order is saved");

    let after = [last, first, before.get(1).expect("three")].map(Clone::clone);
    let done = |me: &Person| (me.order(&all) == after).then_some(());
    ana.sees("the new order", done).await;
    running.sees("the new order", done).await;
    ana.elsewhere().await.sees("the new order", done).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn members_of_a_space_find_its_rooms_and_join_them_all() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let space = ana.make_space("Club", RoomPrivacy::Private, &[&bo]).await;
    let chat = ana.make("Chat", RoomPrivacy::Private, &[]).await;
    let news = ana.make("News", RoomPrivacy::Private, &[]).await;
    for room in [&chat, &news] {
        ana.put_in(&space, room).await;
        ana.edit(room, vec![RoomEdit::JoinsFrom(vec![space.clone()])])
            .await;
        ana.sees_info("the space's members", room, |info| {
            let access = info.access.as_ref();
            access.is_some_and(|access| access.joins == WhoJoins::SpaceMembers)
        })
        .await;
    }
    bo.accept(&space).await;
    bo.sees("both rooms in the space", |bo| {
        let row = bo.row(&space)?;
        let RoomKind::Space { children } = &row.kind else {
            return None;
        };
        (children.len() == 2).then_some(())
    })
    .await;

    bo.core
        .explore_space(&bo.session, space.clone())
        .expect("the space's rooms are listed")
        .await;
    let listed = bo.core.exploring().snapshot();
    let names: Vec<_> = listed
        .as_ref()
        .as_ref()
        .expect("the list is open")
        .rooms
        .iter()
        .map(|room| room.name.to_string())
        .collect();
    assert_eq!(names, ["Chat", "News"]);
    bo.core
        .join_listed(&bo.session)
        .expect("there are rooms to join")
        .await;

    bo.joined(&chat).await;
    bo.joined(&news).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_invite_says_who_sent_it_and_their_invites_can_be_refused_for_good() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let shared = ana.make("Garden", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&shared).await;
    let first = ana.make("Shed", RoomPrivacy::Private, &[&bo]).await;
    let second = ana.make("Pond", RoomPrivacy::Private, &[&bo]).await;
    let invited = |row: &RoomRow| row.membership == Membership::Invited;
    bo.sees_room("the first invite", &first, invited).await;
    bo.sees_room("the second invite", &second, invited).await;

    bo.core
        .open_room(&bo.session, first.clone())
        .await
        .expect("the invite opens");
    let from = bo
        .core
        .rooms()
        .snapshot()
        .inviter
        .clone()
        .expect("who sent it");
    assert_eq!(from.user, ana.user);
    let rooms: Vec<_> = from.shared.iter().map(ToString::to_string).collect();
    assert_eq!(rooms, ["Garden"]);

    bo.core.read_ignored(&bo.session).await;
    bo.core
        .refuse_invites_from(&bo.session, ana.user.clone())
        .await
        .expect("the invites are refused");
    let gone = |me: &Person| (me.row(&first).is_none() && me.row(&second).is_none()).then_some(());
    bo.sees("the invites gone", gone).await;
    assert_eq!(bo.core.ignored().snapshot().ignores(&ana.user), Some(true));
    let third = ana.make("Fence", RoomPrivacy::Private, &[&bo]).await;
    let other = bo.elsewhere().await;
    other.joined(&shared).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    for device in [&bo, &other] {
        device.core.poll_room_list(&device.session);
        assert_eq!(device.row(&third), None, "an ignored person's invite shows");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn someone_who_asks_is_let_in() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Quiet", RoomPrivacy::Private, &[]).await;
    ana.edit(&room, vec![RoomEdit::Joins(JoinChoice::Asking)])
        .await;
    let name = format!("quiet{}", ana.name);
    ana.info(&room).await;
    let added = ana.change_address(AddressEdit::Add(name.clone())).await;
    assert!(added, "{:?}", ana.core.room_info().snapshot());
    let address = format!("#{name}:localhost");

    let card = |bo: &Person| {
        bo.core
            .joining()
            .snapshot()
            .as_ref()
            .clone()
            .expect("the card")
    };
    bo.core
        .look_up_room(&bo.session, &address)
        .expect("it is an address")
        .await;
    let found = card(&bo).room.unwrap_or_else(|| panic!("{:?}", card(&bo)));
    assert_eq!((found.room, found.requests), (room.clone(), Requests::Open));
    bo.core
        .ask_to_join(&bo.session, "Hello, it's me")
        .expect("they can ask")
        .await;
    assert!(card(&bo).can_take_back(), "{:?}", card(&bo));

    let mut asked = Vec::new();
    for _ in 0..40 {
        asked = ana.info(&room).await.requests.people.to_vec();
        if !asked.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(asked.len(), 1, "the request does not show");
    ana.core
        .answer_request(&ana.session, &bo.user, Answer::LetIn)
        .expect("ana may answer")
        .await;

    bo.accept(&room).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_public_room_is_found_and_joined_and_people_are_found_by_name() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let name = format!("Square {}", ana.name);
    let room = ana.make(&name, RoomPrivacy::Public, &[]).await;
    ana.sees_info("the name", &room, |info| *info.name == *name)
        .await;
    // The homeserver lists a room only once it has such an address.
    let failed = || {
        let info = ana.core.room_info().snapshot();
        info.as_ref()
            .as_ref()
            .and_then(|info| info.addresses.failure)
    };
    assert!(!ana.change_address(AddressEdit::List(true)).await);
    assert_eq!(failed(), Some(AddressFailure::Refused));
    let address = AddressEdit::Add(format!("listed-{}", ana.name));
    assert!(ana.change_address(address).await, "{:?}", failed());
    assert!(
        ana.change_address(AddressEdit::List(true)).await,
        "{:?}",
        failed()
    );

    bo.core.browse_rooms(&bo.session, &ana.name).await;
    let found = bo.core.exploring().snapshot();
    let found = found.as_ref().as_ref().expect("the list is open");
    assert_eq!(found.rooms.len(), 1, "{found:?}");
    let address = found.rooms.first().expect("one").address.to_string();
    bo.core
        .look_up_room(&bo.session, &address)
        .expect("it is an address")
        .await;
    let joined = bo.core.confirm_join(&bo.session).expect("anyone can join");
    assert_eq!(joined.await, Some(room.clone()));
    bo.joined(&room).await;

    bo.core
        .find_people(&bo.session, &ana.name)
        .expect("a search")
        .await;
    let people = bo.core.people().snapshot();
    assert!(
        people.people.iter().any(|person| person.user == ana.user),
        "{people:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_ban_from_a_whole_space_reaches_its_rooms_and_can_be_lifted() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let space = ana.make_space("Club", RoomPrivacy::Private, &[&bo]).await;
    let chat = ana.make("Chat", RoomPrivacy::Private, &[&bo]).await;
    let news = ana.make("News", RoomPrivacy::Private, &[&bo]).await;
    for room in [&chat, &news] {
        ana.put_in(&space, room).await;
    }
    for room in [&space, &chat, &news] {
        bo.accept(room).await;
    }
    ana.sees("both rooms in the space", |ana| {
        let row = ana.row(&space)?;
        matches!(&row.kind, RoomKind::Space { children } if children.len() == 2).then_some(())
    })
    .await;

    ana.moderate(&bo.user, &chat, ModerationStep::BanEverywhere)
        .await;
    bo.sees("every room gone", |bo| {
        [&chat, &news]
            .iter()
            .all(|room| bo.row(room).is_none())
            .then_some(())
    })
    .await;
    assert_eq!(
        ana.place_of(&bo.user, &news).await.standing,
        RoomStanding::Banned
    );

    ana.moderate(&bo.user, &chat, ModerationStep::UnbanEverywhere)
        .await;
    for room in [&chat, &news] {
        assert_eq!(
            ana.place_of(&bo.user, room).await.standing,
            RoomStanding::Away
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_role_is_given_and_a_room_handed_over_before_leaving() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Boat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    let role = ModerationStep::SetRole(RoomRole::Moderator);
    ana.moderate(&bo.user, &room, role).await;
    bo.sees_room("the powers of a moderator", &room, |row| {
        row.moderate.is_some()
    })
    .await;

    ana.core
        .ask_leave(&ana.session, room.clone())
        .expect("the card opens")
        .await;
    ana.core
        .hand_over(&ana.session, &bo.user)
        .expect("bo can be the next admin")
        .await;
    let card = ana.core.leaving().snapshot();
    let card = card.as_ref().as_ref().expect("the card is open");
    assert_eq!(card.failure, None);
    assert!(card.new_admin.is_some(), "{card:?}");
    ana.core
        .confirm_leave(&ana.session)
        .expect("ana may leave")
        .await
        .expect("ana leaves");
    ana.sees("the room gone", |ana| {
        ana.row(&room).is_none().then_some(())
    })
    .await;
    let standing = bo.place_of(&bo.user, &room).await.standing;
    assert_eq!(standing, RoomStanding::Role(RoomRole::Admin));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_invite_from_the_room_panel_arrives() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Kitchen", RoomPrivacy::Private, &[]).await;
    ana.info(&room).await;
    let sent = ana
        .core
        .invite(&ana.session, bo.user.clone())
        .expect("ana may invite");
    assert!(sent.await, "{:?}", ana.core.room_info().snapshot());
    bo.accept(&room).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn a_room_marked_unread_from_a_message_is_unread_everywhere_until_it_is_read() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Notes", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.opens(&room).await;
    for words in ["one", "two", "three"] {
        ana.says(words).await;
    }
    let other = bo.elsewhere().await;
    bo.opens(&room).await;
    bo.reads("three").await;
    let from = bo.reads("two").await;
    let read = |row: &RoomRow| row.unread == UnreadBadge::None;
    bo.core.open_room_menu(&room);
    if let Some(marked) = bo.core.mark_room_read(&bo.session) {
        marked.await;
    }
    for device in [&bo, &other] {
        device.sees_room("the room read", &room, read).await;
    }

    let marked = bo
        .core
        .mark_unread_from(&bo.session, &from)
        .expect("the message is on screen");
    assert!(marked.await);
    for device in [&bo, &other] {
        device
            .sees_room("the room unread", &room, |row| !read(row))
            .await;
    }

    other.core.open_room_menu(&room);
    other
        .core
        .mark_room_read(&other.session)
        .expect("it is unread")
        .await;
    for device in [&other, &bo] {
        device.sees_room("the room read again", &room, read).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn someone_removed_hears_why_and_their_messages_can_go() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Boat", RoomPrivacy::Private, &[&bo]).await;
    bo.accept(&room).await;
    ana.opens(&room).await;
    bo.opens(&room).await;
    for words in ["buy this", "and this"] {
        bo.says(words).await;
        ana.reads(words).await;
    }

    ana.moderate(&bo.user, &room, ModerationStep::DeleteMessages)
        .await;
    ana.sees("the messages gone", |ana| {
        let timeline = ana.core.timeline().snapshot();
        let left = timeline.rows.iter().any(|row| row.body.contains("this"));
        (!left).then_some(())
    })
    .await;

    ana.moderate(&bo.user, &room, ModerationStep::Remove).await;
    let told = bo
        .sees("that they were removed", |bo| {
            bo.core.removed().snapshot().first().cloned()
        })
        .await;
    assert_eq!(told.room, room);
    assert_eq!(told.reason.as_deref(), Some("a test"));
    assert!(told.line.contains("Boat"), "{}", told.line);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_account_that_refuses_invites_gets_none() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Kitchen", RoomPrivacy::Private, &[]).await;
    let invite = || async {
        ana.info(&room).await;
        let sent = ana.core.invite(&ana.session, bo.user.clone());
        sent.expect("ana may invite").await
    };
    bo.core.read_invite_block(&bo.session).await;
    bo.core
        .block_invites(&bo.session, true)
        .expect("nothing else is changing it")
        .await;
    assert!(!invite().await, "the homeserver took the invite");

    bo.core
        .block_invites(&bo.session, false)
        .expect("nothing else is changing it")
        .await;
    assert!(invite().await, "{:?}", ana.core.room_info().snapshot());
    bo.accept(&room).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the homeserver of test-env"]
async fn an_answered_message_far_back_is_shown_and_left_again_for_its_reply() {
    let (ana, bo) = (Person::new("ana").await, Person::new("bo").await);
    let room = ana.make("Notes", RoomPrivacy::Public, &[&bo]).await;
    ana.opens(&room).await;
    ana.says("the question").await;
    let question = ana.reads("the question").await;
    for nth in 0..60 {
        ana.says(&format!("message {nth}")).await;
    }
    let answer = OutgoingMessage {
        in_reply_to: Some(question.clone()),
        ..OutgoingMessage::text("the answer")
    };
    ana.core
        .send(&ana.session, answer)
        .await
        .expect("it is sent");
    bo.accept(&room).await;
    bo.opens(&room).await;
    let reply = bo.reads("the answer").await;
    let shows = |words: &str| {
        let timeline = bo.core.timeline().snapshot();
        timeline.rows.iter().any(|row| *row.body == *words)
    };
    assert!(!shows("the question"), "too few messages are in between");

    bo.core
        .show_answered(&bo.session, room.clone(), &reply, &question)
        .await
        .expect("it is found");
    assert_eq!(bo.reads("the question").await, question);
    assert!(!shows("the answer"), "too few messages are in between");

    bo.core
        .back_to_reply(&bo.session)
        .expect("there is a way back")
        .await
        .expect("it is found");
    assert_eq!(bo.reads("the answer").await, reply);
}
