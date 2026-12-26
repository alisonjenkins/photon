//! People on the homeserver of `test-env`, each signed in through the real client, with nothing
//! faked but the keyring.
#![allow(dead_code, reason = "each test file uses its own part of this")]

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
use photon_api::addresses::AddressesApi;
use photon_api::edit_room::EditRoomApi;
use photon_api::edit_room::RoomEdit;
use photon_api::moderation::ModerationApi;
use photon_api::moderation::ModerationStep;
use photon_api::moderation::ModerationVm;
use photon_api::navigation::NavigationApi;
use photon_api::navigation::RailEntry;
use photon_api::room_info::RoomInfoApi;
use photon_api::room_info::RoomInfoVm;
use photon_api::room_menu::RoomMenuApi;
use photon_api::room_menu::RoomTag;
use photon_api::rooms::Membership;
use photon_api::rooms::NewRoom;
use photon_api::rooms::RoomPrivacy;
use photon_api::rooms::RoomRow;
use photon_api::rooms::RoomsApi;
use photon_api::session::Password;
use photon_api::session::PasswordSignIn;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SessionSlot;
use photon_api::session::SignedIn;
use photon_api::space_rooms::SpaceChange;
use photon_api::space_rooms::SpaceRoomsApi;
use photon_api::spaces::SpacesApi;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::TimelineApi;
use photon_core::Core;
use photon_core::client_port::RealPort;
use photon_core::client_port::RealPortConfig;
use photon_core::proxy::ProxySettings;
use photon_core::session_meta::SessionMetaFile;
use photon_core::settings::MemoryStorage;
use photon_platform::fake::FakeSecretStore;
use tempfile::TempDir;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::watch;

/// Where the homeserver of `test-env` listens.
pub const HOMESERVER: &str = "localhost:8008";
pub const PASSWORD: &str = "a password for a test";
/// How long the homeserver may take to tell a client of a change.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// Someone signed in on a device of their own.
pub struct Person {
    pub user: UserId,
    pub name: String,
    pub core: Core<RealPort>,
    pub session: Session<SignedIn>,
    device: Device,
}

/// What a device keeps while the app is closed.
struct Device {
    secrets: Arc<FakeSecretStore>,
    files: TempDir,
}

impl Device {
    fn port(&self) -> RealPort {
        let secrets = Arc::clone(&self.secrets);
        RealPort::new(RealPortConfig {
            secrets,
            store: self.files.path().join("store"),
            proxy: ProxySettings::kept_in(Arc::new(MemoryStorage::default()), None),
            device_name: "Photon".to_owned(),
            session_file: Some(SessionMetaFile::new(self.files.path().join("session.json"))),
        })
        .expect("the port")
    }
}

/// The app of someone who is signed in, while it is closed.
pub struct Closed {
    name: String,
    device: Device,
}

impl Closed {
    pub async fn starts(self) -> Person {
        let (core, entry) = Core::new(self.device.port());
        let SessionSlot::SignedIn(session) = core.restore(entry).await else {
            panic!("{} is signed out", self.name);
        };
        Person::begin(self.name, core, session, self.device).await
    }
}

/// A way to the homeserver that can be cut, as when a laptop loses its network.
pub struct Link {
    pub address: String,
    open: watch::Sender<bool>,
}

impl Link {
    /// Opens a way that runs on `runtime`.
    pub fn new(runtime: &Runtime) -> Self {
        // As long as the homeserver's own address, which it is put in place of.
        let (door, address) = (9_100..10_000)
            .find_map(|port| {
                let door = std::net::TcpListener::bind(("127.0.0.1", port)).ok()?;
                Some((door, format!("localhost:{port}")))
            })
            .expect("a free port");
        door.set_nonblocking(true).expect("it can be");
        let (open, is_open) = watch::channel(true);
        let own = address.clone();
        runtime.spawn(async move {
            let door = TcpListener::from_std(door).expect("it is not blocking");
            while let Ok((client, _)) = door.accept().await {
                let mut is_open = is_open.clone();
                let own = own.clone();
                tokio::spawn(async move {
                    if *is_open.borrow() {
                        tokio::select! {
                            _ = join(client, &own) => {}
                            _ = is_open.wait_for(|open| !open) => {}
                        }
                    }
                });
            }
        });
        Self { address, open }
    }

    pub fn cut(&self) {
        self.open.send_replace(false);
    }

    pub fn mend(&self) {
        self.open.send_replace(true);
    }
}

/// Makes an account on the homeserver, whose name starts with `name`.
pub fn register(name: &str) -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("the time");
    let name = format!("{name}{}", now.as_nanos());
    let body = format!(
        r#"{{"username":"{name}","password":"{PASSWORD}","auth":{{"type":"m.login.dummy"}},"inhibit_login":true}}"#
    );
    ask("POST", "register", None, &body);
    name
}

/// Ask the homeserver for `path` as another app would, with `token` once signed in.
fn ask(method: &str, path: &str, token: Option<&str>, body: &str) -> String {
    let token = token.map(|token| format!("Authorization: Bearer {token}\r\n"));
    let mut server = TcpStream::connect(HOMESERVER).expect("is the homeserver of test-env up?");
    write!(
        server,
        "{method} /_matrix/client/v3/{path} HTTP/1.1\r\nHost: {HOMESERVER}\r\nConnection: close\r\n\
         {}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        token.unwrap_or_default(),
        body.len()
    )
    .expect("the request is sent");
    let mut answer = String::new();
    server.read_to_string(&mut answer).expect("an answer");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    answer
}

impl Person {
    /// Someone new, signed in, with their room list running.
    pub async fn new(name: &str) -> Self {
        Self::sign_in(register(name)).await
    }

    /// Do what Photon cannot do yet, as another app of theirs: put `body` at `path`.
    pub fn puts(&self, path: &str, body: &str) {
        ask("PUT", path, Some(&self.token()), body);
    }

    /// What the homeserver keeps at `path`, as this person may read it.
    pub fn kept_at(&self, path: &str) -> String {
        ask("GET", path, Some(&self.token()), "")
    }

    fn token(&self) -> String {
        let name = &self.name;
        let login = format!(
            r#"{{"type":"m.login.password","identifier":{{"type":"m.id.user","user":"{name}"}},"password":"{PASSWORD}"}}"#
        );
        let answer = ask("POST", "login", None, &login);
        let token = answer
            .split_once(r#""access_token":""#)
            .and_then(|(_, rest)| rest.split('"').next());
        token.expect("a token").to_owned()
    }

    /// The same person on another device.
    pub async fn elsewhere(&self) -> Self {
        Self::sign_in(self.name.clone()).await
    }

    pub async fn sign_in(name: String) -> Self {
        Self::sign_in_through(name, HOMESERVER).await
    }

    /// Sign in where `address` leads, which is the homeserver itself or a [`Link`] to it.
    pub async fn sign_in_through(name: String, address: &str) -> Self {
        let device = Device {
            secrets: Arc::new(FakeSecretStore::default()),
            files: tempfile::tempdir().expect("a folder"),
        };
        let (core, entry) = Core::new(device.port());
        let SessionSlot::SignedOut(entry) = core.restore(entry).await else {
            panic!("a new device has a session");
        };
        let request = PasswordSignIn {
            homeserver: format!("http://{address}"),
            username: name.clone(),
            password: Password::new(PASSWORD.to_owned()),
        };
        let session = core
            .sign_in_password(entry, request)
            .await
            .unwrap_or_else(|failed| panic!("not signed in: {}", failed.failure));
        Self::begin(name, core, session, device).await
    }

    async fn begin(
        name: String,
        core: Core<RealPort>,
        session: Session<SignedIn>,
        device: Device,
    ) -> Self {
        core.start_room_list(&session).await.expect("the room list");
        Self {
            user: session.user().user_id.clone(),
            name,
            core,
            session,
            device,
        }
    }

    /// Close the app. What it still does ends only with the runtime it runs on.
    pub fn closes(self) -> Closed {
        Closed {
            name: self.name,
            device: self.device,
        }
    }

    /// Wait until the client shows something, which `find` looks for.
    pub async fn sees<T>(&self, what: &str, find: impl Fn(&Self) -> Option<T>) -> T {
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

    pub fn row(&self, room: &RoomId) -> Option<RoomRow> {
        let rows = self.core.room_list().snapshot();
        rows.iter().find(|row| row.id == *room).cloned()
    }

    /// Wait until `room` is in the list and is as `fits` says.
    pub async fn sees_room(
        &self,
        what: &str,
        room: &RoomId,
        fits: impl Fn(&RoomRow) -> bool + Send + Sync,
    ) {
        self.sees(what, |me| me.row(room).filter(&fits)).await;
    }

    pub async fn joined(&self, room: &RoomId) {
        self.sees_room("a room they joined", room, |row| {
            row.membership == Membership::Joined
        })
        .await;
    }

    pub async fn make(&self, name: &str, privacy: RoomPrivacy, invite: &[&Self]) -> RoomId {
        let room = self
            .core
            .create_room(&self.session, plan(name, privacy, invite));
        let room = room.await.expect("the room is made");
        self.joined(&room).await;
        room
    }

    pub async fn make_space(&self, name: &str, privacy: RoomPrivacy, invite: &[&Self]) -> RoomId {
        let space = self
            .core
            .create_space(&self.session, plan(name, privacy, invite));
        let space = space.await.expect("the space is made");
        self.joined(&space).await;
        space
    }

    /// Go to `room`, as a press on it does.
    pub async fn opens(&self, room: &RoomId) {
        self.core
            .open_room(&self.session, room.clone())
            .await
            .expect("the room opens");
        self.core.show_room(Some(room.as_str()));
    }

    pub async fn says(&self, words: &str) {
        self.core
            .send(&self.session, OutgoingMessage::text(words))
            .await
            .expect("it is sent");
        self.reads(words).await;
    }

    /// Wait for a message in the open room that the homeserver has.
    pub async fn reads(&self, words: &str) -> EventId {
        self.sees(words, |me| {
            let timeline = me.core.timeline().snapshot();
            let row = timeline.rows.iter().find(|row| *row.body == *words)?;
            row.event_id.clone()
        })
        .await
    }

    /// Wait for an invite, and say to what.
    pub async fn invited(&self) -> RoomId {
        self.sees("an invite", |me| {
            let rows = me.core.room_list().snapshot();
            let mut rows = rows.iter();
            let row = rows.find(|row| row.membership == Membership::Invited)?;
            Some(row.id.clone())
        })
        .await
    }

    pub async fn accept(&self, room: &RoomId) {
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

    pub async fn put_in(&self, space: &RoomId, room: &RoomId) {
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
    pub async fn info(&self, room: &RoomId) -> RoomInfoVm {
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
    pub async fn sees_info(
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
    pub async fn change_address(&self, edit: AddressEdit) -> bool {
        self.core
            .load_addresses(&self.session)
            .expect("the addresses are read")
            .await;
        let change = self.core.change_addresses(&self.session, edit);
        change.expect("they may change it").await
    }

    pub async fn edit(&self, room: &RoomId, edits: Vec<RoomEdit>) {
        self.info(room).await;
        let edited = self
            .core
            .edit_room(&self.session, edits)
            .expect("they may edit");
        assert!(edited.await, "{:?}", self.core.room_info().snapshot());
    }

    pub async fn place_of(&self, user: &UserId, room: &RoomId) -> ModerationVm {
        self.core
            .open_moderation(&self.session, room.clone(), user.clone())
            .expect("the room is listed")
            .await;
        let place = self.core.moderation().snapshot();
        place.as_ref().clone().expect("their place is known")
    }

    pub async fn moderate(&self, user: &UserId, room: &RoomId, step: ModerationStep) {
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

    pub async fn tag(&self, room: &RoomId, tag: RoomTag) {
        self.core.open_room_menu(room);
        self.core
            .tag_room(&self.session, tag)
            .expect("the tag changes")
            .await;
        self.sees_room("the tag", room, |row| row.tag == tag).await;
    }

    /// The rooms and spaces of `among`, in the order the client shows them: the list, then the
    /// rail.
    pub fn order(&self, among: &[&RoomId]) -> Vec<RoomId> {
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

/// Carry what `client` and the homeserver say. The homeserver says where it is, which must stay
/// `own`, or the client would go around the link.
async fn join(client: tokio::net::TcpStream, own: &str) -> std::io::Result<()> {
    let server = tokio::net::TcpStream::connect(HOMESERVER).await?;
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_server, mut to_server) = server.into_split();
    let there = async {
        tokio::io::copy(&mut from_client, &mut to_server)
            .await
            .map(drop)
    };
    let back = async {
        let mut part = vec![0; 64 * 1024];
        loop {
            let length = from_server.read(&mut part).await?;
            let Some(said) = part.get_mut(..length).filter(|said| !said.is_empty()) else {
                return Ok(());
            };
            for at in 0..said.len() {
                let word = said.get_mut(at..at.saturating_add(own.len()));
                if let Some(word) = word.filter(|word| **word == *HOMESERVER.as_bytes()) {
                    word.copy_from_slice(own.as_bytes());
                }
            }
            to_client.write_all(said).await?;
        }
    };
    tokio::try_join!(there, back).map(drop)
}

pub fn plan(name: &str, privacy: RoomPrivacy, invite: &[&Person]) -> NewRoom {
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
