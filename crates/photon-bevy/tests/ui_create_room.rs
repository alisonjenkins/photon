//! The create-room dialog, headless, against the client fake: it opens only when signed in,
//! keeps the keyboard while open, creates and opens the room, and keeps what was typed when
//! the server says no.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::text::EditableText;
use elementium_client::fake::{FakeClient, Operation};
use photon_api::rooms::RoomPrivacy;
use photon_bevy::client_bridge::{ClientHandle, RoomOpenState, SessionControl};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::create_room::{
    CreateRoomField, CreateRoomForm, CreateRoomFormError, OpenCreateRoomRequested,
};
use photon_bevy::ui::focus::{FocusStop, OpenPanels, UiFocus, stops_with};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";

const OPEN: [KeyCode; 3] = [KeyCode::ControlLeft, KeyCode::ShiftLeft, KeyCode::KeyN];

fn fake() -> FakeClient {
    FakeClient::new().with_account(USER, PASSWORD)
}

fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

/// The app with the dialog's two text fields spawned, as the view would.
fn app(client: &FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client.clone()))))
        .init_resource::<ButtonInput<KeyCode>>();
    app.world_mut()
        .spawn((EditableText::new(""), CreateRoomField::Name));
    app.world_mut()
        .spawn((EditableText::new(""), CreateRoomField::Topic));
    app
}

/// Whether the fake server holds the room `name` encrypted. Room list rows carry no encryption.
fn encrypted_on_server(client: &FakeClient, name: &str) -> Option<bool> {
    let rooms = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime to ask the fake server")
        .block_on(client.room_list())
        .expect("the fake server lists its rooms");
    rooms
        .iter()
        .find(|room| room.display_name == name)
        .map(|room| room.encrypted)
}

fn signed_in_app(client: &FakeClient) -> App {
    let mut app = app(client);
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    app
}

fn tap(app: &mut App, keys: &[KeyCode]) {
    {
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        for key in keys {
            input.press(*key);
        }
    }
    app.update();
    let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    for key in keys {
        input.release(*key);
    }
    input.clear();
}

fn stop(app: &App) -> FocusStop {
    app.world().resource::<UiFocus>().stop
}

fn is_open(app: &App) -> bool {
    app.world().resource::<OpenPanels>().create_room
}

fn type_into(app: &mut App, wanted: CreateRoomField, text: &str) {
    let world = app.world_mut();
    let mut fields = world.query::<(Entity, &CreateRoomField)>();
    let found: Vec<Entity> = fields
        .iter(world)
        .filter(|(_, field)| **field == wanted)
        .map(|(entity, _)| entity)
        .collect();
    for entity in found {
        world.entity_mut(entity).insert(EditableText::new(text));
    }
}

fn typed(app: &mut App, wanted: CreateRoomField) -> String {
    let world = app.world_mut();
    let mut fields = world.query::<(&CreateRoomField, &EditableText)>();
    fields
        .iter(world)
        .find(|(field, _)| **field == wanted)
        .map(|(_, input)| input.value().to_string())
        .unwrap_or_default()
}

fn open(app: &mut App) {
    app.world_mut().write_message(OpenCreateRoomRequested);
    app.update();
    assert!(is_open(app));
}

#[test]
fn the_dialog_opens_only_when_signed_in_and_keeps_the_keyboard() {
    let client = fake();
    let mut app = app(&client);
    app.update();
    app.world_mut().write_message(OpenCreateRoomRequested);
    app.update();
    tap(&mut app, &OPEN);
    assert!(!is_open(&app), "signed out: no dialog");

    let mut app = signed_in_app(&client);
    open(&mut app);
    assert_eq!(stop(&app), FocusStop::CreateRoomName);
    let panels = *app.world().resource::<OpenPanels>();
    assert_eq!(
        stops_with(true, false, panels),
        vec![
            FocusStop::CreateRoomName,
            FocusStop::CreateRoomTopic,
            FocusStop::CreateRoomPrivacy,
            FocusStop::CreateRoomSubmit,
            FocusStop::CreateRoomCancel,
        ],
        "nothing behind the dialog takes keys"
    );
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::CreateRoomTopic);
    tap(&mut app, &[KeyCode::ShiftLeft, KeyCode::Tab]);
    tap(&mut app, &[KeyCode::ShiftLeft, KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::CreateRoomCancel, "Tab wraps");

    tap(&mut app, &OPEN);
    assert!(!is_open(&app), "the shortcut closes it again");
    assert_eq!(stop(&app), FocusStop::RoomList);
    tap(&mut app, &OPEN);
    assert!(is_open(&app), "and opens it");
    assert_eq!(stop(&app), FocusStop::CreateRoomName);
}

#[test]
fn enter_creates_the_room_opens_it_and_closes_the_dialog() {
    let client = fake();
    let mut app = signed_in_app(&client);
    open(&mut app);
    type_into(&mut app, CreateRoomField::Name, "  Plans ");
    type_into(&mut app, CreateRoomField::Topic, "What next");

    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| matches!(
        w.resource::<RoomOpenState>(),
        RoomOpenState::Open(_)
    )));
    let created = app
        .world()
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .create
        .done
        .clone()
        .expect("created")
        .to_string();
    let RoomOpenState::Open(opened) = app.world().resource::<RoomOpenState>() else {
        panic!("not open");
    };
    assert_eq!(opened.room_id, created);
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .rows()
        .iter()
        .any(
            |room| room.id.as_str() == created && &*room.name == "Plans"
        )));
    assert_eq!(encrypted_on_server(&client, "Plans"), Some(true));
    assert!(!is_open(&app), "the dialog closes");
    assert_eq!(typed(&mut app, CreateRoomField::Name), "");
    assert_eq!(typed(&mut app, CreateRoomField::Topic), "");
    assert!(!stop(&app).is_create_room());
}

#[test]
fn the_dialog_opens_again_after_a_room_was_created() {
    let client = fake();
    let mut app = signed_in_app(&client);
    open(&mut app);
    type_into(&mut app, CreateRoomField::Name, "Plans");
    tap(&mut app, &[KeyCode::Enter]);
    assert!(run_until(&mut app, |w| !w
        .resource::<OpenPanels>()
        .create_room));
    // The new room reaches the list while the dialog is shut.
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .rows()
        .iter()
        .any(|room| &*room.name == "Plans")));

    open(&mut app);
    for _ in 0..10 {
        app.update();
    }

    assert!(
        is_open(&app),
        "the last creation's result does not close the fresh dialog"
    );
}

#[test]
fn a_blank_name_sends_nothing() {
    let client = fake();
    let mut app = signed_in_app(&client);
    let before = app
        .world()
        .resource::<BevyFrontend>()
        .shown_rooms()
        .rows()
        .len();
    open(&mut app);
    type_into(&mut app, CreateRoomField::Name, "   ");

    tap(&mut app, &[KeyCode::Enter]);
    for _ in 0..10 {
        app.update();
    }

    assert_eq!(
        app.world().resource::<CreateRoomForm>().error,
        Some(CreateRoomFormError::MissingName)
    );
    let flow = &app
        .world()
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .create;
    assert!(!flow.busy && flow.done.is_none());
    assert_eq!(
        app.world()
            .resource::<BevyFrontend>()
            .shown_rooms()
            .rows()
            .len(),
        before
    );
    assert!(is_open(&app));
}

#[test]
fn a_refused_create_keeps_the_dialog_and_what_was_typed() {
    let client = fake();
    let mut app = signed_in_app(&client);
    open(&mut app);
    type_into(&mut app, CreateRoomField::Name, "Plans");
    client.fail_next(Operation::CreateRoom, "not allowed");

    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .create
        .failure
        .is_some()));
    assert!(is_open(&app));
    assert_eq!(typed(&mut app, CreateRoomField::Name), "Plans");

    // Trying again works, and opening the dialog afresh clears the old error.
    tap(&mut app, &[KeyCode::Enter]);
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .create
        .done
        .is_some()));
    assert!(
        app.world()
            .resource::<BevyFrontend>()
            .shown_rooms()
            .state()
            .create
            .failure
            .is_none()
    );
}

#[test]
fn space_on_privacy_makes_a_public_room() {
    let client = fake();
    let mut app = signed_in_app(&client);
    open(&mut app);
    assert_eq!(
        app.world().resource::<CreateRoomForm>().privacy,
        RoomPrivacy::Private,
        "private is the default"
    );
    type_into(&mut app, CreateRoomField::Name, "Lobby");
    tap(&mut app, &[KeyCode::Tab]);
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::CreateRoomPrivacy);
    tap(&mut app, &[KeyCode::Space]);
    assert_eq!(
        app.world().resource::<CreateRoomForm>().privacy,
        RoomPrivacy::Public
    );
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::CreateRoomSubmit);

    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .rows()
        .iter()
        .any(|room| &*room.name == "Lobby")));
    assert_eq!(encrypted_on_server(&client, "Lobby"), Some(false));
}

#[test]
fn escape_and_cancel_close_without_creating() {
    let client = fake();
    let mut app = signed_in_app(&client);
    let before = app
        .world()
        .resource::<BevyFrontend>()
        .shown_rooms()
        .rows()
        .len();
    open(&mut app);
    type_into(&mut app, CreateRoomField::Name, "Plans");
    tap(&mut app, &[KeyCode::Escape]);
    assert!(!is_open(&app));
    assert_eq!(stop(&app), FocusStop::RoomList);
    assert_eq!(typed(&mut app, CreateRoomField::Name), "", "cancel clears");

    open(&mut app);
    type_into(&mut app, CreateRoomField::Name, "Plans");
    tap(&mut app, &[KeyCode::ShiftLeft, KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::CreateRoomCancel);
    tap(&mut app, &[KeyCode::Enter]);
    assert!(!is_open(&app));
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(
        app.world()
            .resource::<BevyFrontend>()
            .shown_rooms()
            .rows()
            .len(),
        before
    );
}
