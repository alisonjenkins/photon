//! A person's profile card, headless, against the client fake: a click on a sender's name fills
//! the card from the homeserver, and Close or Escape puts it away and hands focus back.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::text::EditableText;
use photon_client::fake::{FakeClient, Operation};
use photon_client::{Membership, RoomMember, RoomSummary, UnreadCounts};
use photon_api::profiles::PresenceChoice;
use photon_api::profiles::ProfileDraftField;
use photon_api::timeline::TimelineApi;
use photon_bevy::client_bridge::{
    ClientHandle, CloseProfileRequested, DesktopIdle, MyPresenceShown, OpenRoomRequested,
    RoomOpenState, SessionControl, SetPresenceRequested,
};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::focus::{FocusStop, OpenPanels, UiFocus};
use photon_bevy::ui::profile::ProfileClicked;
use photon_bevy::ui::profile_editor::{
    CancelProfileEditor, OpenProfileEditorRequested, ProfileEditor, ProfileEditorField,
    SubmitProfileEditor,
};
use serde_json::json;

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const BOB: &str = "@bob:example.org";
const ROOM: &str = "!a:example.org";

fn member(user_id: &str) -> RoomMember {
    RoomMember {
        power_level: 0,
        user_id: user_id.to_owned(),
        display_name: None,
        avatar: None,
    }
}

fn fake() -> FakeClient {
    let serde_json::Value::Object(bob) = json!({
        "displayname": "Bob",
        "com.alisonjenkins.photon.about": "hi",
    }) else {
        panic!("an object");
    };
    let serde_json::Value::Object(me) = json!({
        "displayname": "Tester",
        "m.tz": "Europe/London",
    }) else {
        panic!("an object");
    };
    FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(
            RoomSummary {
                powers: photon_client::RoomPowers::default(),
                marks: photon_client::RoomMarks::default(),
                topic: None,
                versions: photon_client::RoomVersions::default(),
                public: false,
                call: Vec::new(),
                avatar: None,
                room_id: ROOM.to_owned(),
                display_name: "General".to_owned(),
                encrypted: false,
                call_intent: photon_client::CallIntent::Unspecified,
                unread: UnreadCounts::default(),
                membership: Membership::Joined,
                kind: photon_client::RoomKind::Room,
            },
            vec![],
        )
        .with_members(ROOM, vec![member(USER), member(BOB)])
        .with_profile(BOB, bob)
        .with_profile(USER, me)
}

/// Update until `done` holds, at most five seconds, so a broken test fails instead of hanging.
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

fn signed_in_app(client: &FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client.clone()))))
        .init_resource::<ButtonInput<KeyCode>>();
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
    app.world_mut().write_message(OpenRoomRequested {
        room_id: ROOM.to_owned(),
    });
    assert!(run_until(&mut app, |w| matches!(
        w.resource::<RoomOpenState>(),
        RoomOpenState::Open(_)
    )));
    app
}

fn click_bob(app: &mut App) {
    let bob = app
        .world()
        .resource::<ClientHandle>()
        .core()
        .parse_user_id(BOB)
        .expect("a user id");
    app.world_mut()
        .write_message(ProfileClicked { user_id: bob });
    assert!(
        run_until(app, |w| w
            .resource::<BevyFrontend>()
            .shown_profile()
            .is_some_and(|card| !card.loading)),
        "the card never finished loading"
    );
}

fn card_closed(world: &World) -> bool {
    world.resource::<BevyFrontend>().shown_profile().is_none()
        && !world.resource::<OpenPanels>().profile
}

#[test]
fn clicking_a_name_fills_the_card_and_close_puts_it_away() {
    let mut app = signed_in_app(&fake());

    click_bob(&mut app);

    let world = app.world();
    let card = world.resource::<BevyFrontend>().shown_profile().unwrap();
    assert_eq!(&*card.title, "Bob");
    assert_eq!(card.about.as_deref(), Some("hi"));
    assert!(!card.is_me);
    assert!(world.resource::<OpenPanels>().profile);
    assert_eq!(world.resource::<UiFocus>().stop, FocusStop::Profile);

    app.world_mut().write_message(CloseProfileRequested);

    assert!(run_until(&mut app, card_closed), "the card stayed open");
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Timeline);
}

#[test]
fn escape_closes_the_card() {
    let mut app = signed_in_app(&fake());
    click_bob(&mut app);

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);

    assert!(
        run_until(&mut app, card_closed),
        "Escape left the card open"
    );
}

/// Open one's own card, then the editor over it, with a headless field for each of its fields.
fn open_editor(app: &mut App) {
    for field in ProfileDraftField::ALL {
        app.world_mut()
            .spawn((EditableText::new(""), ProfileEditorField(field)));
    }
    let me = app
        .world()
        .resource::<ClientHandle>()
        .core()
        .parse_user_id(USER)
        .expect("a user id");
    app.world_mut()
        .write_message(ProfileClicked { user_id: me });
    assert!(
        run_until(app, |w| w
            .resource::<BevyFrontend>()
            .shown_profile()
            .is_some_and(|card| card.is_me && !card.loading)),
        "my card never finished loading"
    );
    app.world_mut().write_message(OpenProfileEditorRequested);
    assert!(
        run_until(app, |w| w.resource::<OpenPanels>().profile_editor),
        "the editor never opened"
    );
}

fn field_text(app: &mut App, wanted: ProfileDraftField) -> String {
    app.world_mut()
        .query::<(&EditableText, &ProfileEditorField)>()
        .iter(app.world())
        .find(|(_, field)| field.0 == wanted)
        .map(|(text, _)| text.value().to_string())
        .expect("the field")
}

fn type_into(app: &mut App, wanted: ProfileDraftField, text: &str) {
    let entity = app
        .world_mut()
        .query::<(Entity, &ProfileEditorField)>()
        .iter(app.world())
        .find_map(|(entity, field)| (field.0 == wanted).then_some(entity))
        .expect("the field");
    app.world_mut()
        .entity_mut(entity)
        .insert(EditableText::new(text));
}

#[test]
fn the_editor_opens_over_my_card_filled_from_it() {
    let mut app = signed_in_app(&fake());
    open_editor(&mut app);

    assert_eq!(
        app.world().resource::<UiFocus>().stop,
        FocusStop::ProfileField(ProfileDraftField::Name)
    );
    assert_eq!(field_text(&mut app, ProfileDraftField::Name), "Tester");
    assert_eq!(
        field_text(&mut app, ProfileDraftField::TimeZone),
        "Europe/London"
    );
    assert_eq!(field_text(&mut app, ProfileDraftField::About), "");
}

#[test]
fn the_editor_never_opens_over_someone_elses_card() {
    let mut app = signed_in_app(&fake());
    click_bob(&mut app);

    app.world_mut().write_message(OpenProfileEditorRequested);
    app.update();
    app.update();

    assert!(!app.world().resource::<OpenPanels>().profile_editor);
}

#[test]
fn saving_shows_the_change_on_my_card_and_closes_the_editor() {
    let mut app = signed_in_app(&fake());
    open_editor(&mut app);

    type_into(&mut app, ProfileDraftField::About, "Builds Photon");
    type_into(&mut app, ProfileDraftField::Pronouns, "she/her");
    app.world_mut().write_message(SubmitProfileEditor);

    assert!(
        run_until(&mut app, |w| !w.resource::<OpenPanels>().profile_editor),
        "the editor stayed open"
    );
    assert!(
        run_until(&mut app, |w| {
            w.resource::<BevyFrontend>()
                .shown_profile()
                .is_some_and(|card| {
                    card.about.as_deref() == Some("Builds Photon")
                        && card.pronouns.as_deref() == Some("she/her")
                })
        }),
        "my card never showed the new about text and pronouns"
    );
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Profile);
}

#[test]
fn a_refused_save_keeps_the_editor_and_says_why() {
    let client = fake();
    let mut app = signed_in_app(&client);
    open_editor(&mut app);
    client.fail_always(Operation::SaveProfile, "the server is down");

    type_into(&mut app, ProfileDraftField::Name, "Someone");
    app.world_mut().write_message(SubmitProfileEditor);

    assert!(
        run_until(&mut app, |w| w
            .resource::<ProfileEditor>()
            .status_line()
            .contains("not saved")),
        "the refusal never showed"
    );
    assert!(app.world().resource::<OpenPanels>().profile_editor);
    assert_eq!(field_text(&mut app, ProfileDraftField::Name), "Someone");
}

#[test]
fn escape_closes_the_editor_but_not_the_card() {
    let mut app = signed_in_app(&fake());
    open_editor(&mut app);

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);

    assert!(
        run_until(&mut app, |w| !w.resource::<OpenPanels>().profile_editor),
        "Escape left the editor open"
    );
    app.update();
    assert!(
        app.world()
            .resource::<BevyFrontend>()
            .shown_profile()
            .is_some()
    );
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Profile);
}

#[test]
fn cancel_drops_what_was_typed() {
    let mut app = signed_in_app(&fake());
    open_editor(&mut app);
    type_into(&mut app, ProfileDraftField::Name, "Someone");

    app.world_mut().write_message(CancelProfileEditor);
    assert!(run_until(&mut app, |w| !w
        .resource::<OpenPanels>()
        .profile_editor));

    app.world_mut().write_message(OpenProfileEditorRequested);
    assert!(run_until(&mut app, |w| w
        .resource::<OpenPanels>()
        .profile_editor));
    assert_eq!(field_text(&mut app, ProfileDraftField::Name), "Tester");
}

#[test]
fn picking_a_presence_sends_it_and_shows_it_as_mine() {
    let client = fake().with_busy_presence(true);
    let mut app = signed_in_app(&client);

    app.world_mut()
        .write_message(SetPresenceRequested(PresenceChoice::DoNotDisturb));

    assert!(
        run_until(&mut app, |w| w
            .resource::<MyPresenceShown>()
            .presence
            .do_not_disturb()),
        "my presence never became Do Not Disturb"
    );
    assert!(
        run_until(&mut app, |_| client.own_presence()
            == Some(photon_client::OwnPresence::Busy)),
        "the choice never reached the server"
    );
}

#[test]
fn the_desktop_going_idle_shows_away_and_coming_back_shows_online() {
    let client = fake();
    let mut app = signed_in_app(&client);
    let news: Arc<std::sync::Mutex<Option<bool>>> = Arc::new(std::sync::Mutex::new(None));
    let taken = Arc::clone(&news);
    app.insert_resource(DesktopIdle::new(move || {
        taken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }));

    *news.lock().unwrap() = Some(true);
    assert!(
        run_until(&mut app, |_| client.own_presence()
            == Some(photon_client::OwnPresence::Unavailable)),
        "going idle never showed as away"
    );
    *news.lock().unwrap() = Some(false);
    assert!(
        run_until(&mut app, |_| client.own_presence()
            == Some(photon_client::OwnPresence::Online)),
        "coming back never showed as online"
    );
}
