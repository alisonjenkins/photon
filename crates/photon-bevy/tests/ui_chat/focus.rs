#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::composer::*;
use crate::older_history::*;
use crate::read_receipts::*;
use crate::shortcuts::*;
use crate::sign_in_form::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- focus --------------------------------------------------------------------------------

pub fn tap(app: &mut App, keys: &[KeyCode]) {
    app.init_resource::<ButtonInput<KeyCode>>();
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

pub fn stop(app: &App) -> FocusStop {
    app.world().resource::<UiFocus>().stop
}

pub fn focused(app: &App) -> Option<Entity> {
    app.world().resource::<InputFocus>().get()
}

pub fn spawn_composer(app: &mut App, text: &str) -> Entity {
    app.world_mut()
        .spawn((ComposerInput, EditableText::new(text)))
        .id()
}

pub fn composer_text(app: &mut App) -> String {
    let mut query = app.world_mut().query::<(&ComposerInput, &EditableText)>();
    query
        .iter(app.world())
        .next()
        .map(|(_, input)| input.value().to_string())
        .expect("a composer")
}

pub fn set_composer_text(app: &mut App, text: &str) {
    let mut query = app
        .world_mut()
        .query_filtered::<&mut EditableText, With<ComposerInput>>();
    let mut input = query.single_mut(app.world_mut()).expect("a composer");
    input.clear();
    input.editor_mut().set_text(text);
    app.update();
}

#[test]
pub fn an_unsent_draft_stays_with_its_room() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    spawn_composer(&mut app, "half a thought");
    app.update();

    open(&mut app, "!b:example.org");
    assert_eq!(
        composer_text(&mut app),
        "",
        "the draft for General must not follow into Releases"
    );
    set_composer_text(&mut app, "release notes");

    open(&mut app, "!a:example.org");
    assert_eq!(composer_text(&mut app), "half a thought");

    open(&mut app, "!b:example.org");
    assert_eq!(composer_text(&mut app), "release notes");
}

#[test]
pub fn enter_in_another_room_does_not_send_the_draft_written_for_the_first() {
    let mut app = signed_in_app(&chatty());
    open(&mut app, "!a:example.org");
    spawn_composer(&mut app, "meant for General");
    app.update();
    open(&mut app, "!b:example.org");

    app.world_mut()
        .write_message(photon_bevy::ui::composer::SubmitComposer);
    for _ in 0..10 {
        app.update();
    }

    assert_eq!(app.world().resource::<OutgoingState>().sent, 0);
    assert_eq!(bodies(&app), ["shipped"]);
}

#[test]
pub fn a_thread_keeps_its_own_draft_apart_from_its_room() {
    let mut app = signed_in_app(&threaded());
    open(&mut app, "!a:example.org");
    spawn_composer(&mut app, "for the room");
    app.update();

    open_thread(&mut app, "!a:example.org", "$1");
    assert_eq!(
        composer_text(&mut app),
        "",
        "the room's draft must not enter the thread"
    );
    set_composer_text(&mut app, "for the thread");

    app.world_mut().write_message(CloseThreadRequested);
    app.update();
    assert_eq!(composer_text(&mut app), "for the room");

    open_thread(&mut app, "!a:example.org", "$1");
    assert_eq!(composer_text(&mut app), "for the thread");
}

/// Sign in, open the first room, add a composer and move the focus to it.
pub fn app_with_composer_focused(client: &FakeClient, text: &str) -> (App, Entity) {
    let mut app = signed_in_app(client);
    open(&mut app, "!a:example.org");
    let composer = spawn_composer(&mut app, text);
    tap(&mut app, &[KeyCode::Tab]);
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::Composer);
    (app, composer)
}

pub fn field_entity(app: &mut App, wanted: SignInField) -> Entity {
    let mut fields = app.world_mut().query::<(Entity, &SignInField)>();
    fields
        .iter(app.world())
        .find_map(|(entity, kind)| (*kind == wanted).then_some(entity))
        .expect("field")
}

#[test]
pub fn tab_walks_the_sign_in_fields_and_buttons_and_wraps_both_ways() {
    let mut app = form_app(&fake(), "https://example.org", USER, PASSWORD);
    let (server, user, password) = (
        field_entity(&mut app, SignInField::Homeserver),
        field_entity(&mut app, SignInField::Username),
        field_entity(&mut app, SignInField::Password),
    );
    assert_eq!(stop(&app), FocusStop::Homeserver);

    for (want, on) in [
        (FocusStop::Username, Some(user)),
        (FocusStop::Password, Some(password)),
        (FocusStop::SignInButton, None),
        (FocusStop::SignInSsoButton, None),
        (FocusStop::Homeserver, Some(server)),
    ] {
        tap(&mut app, &[KeyCode::Tab]);
        assert_eq!((stop(&app), focused(&app)), (want, on));
    }
    for (want, on) in [
        (FocusStop::SignInSsoButton, None),
        (FocusStop::SignInButton, None),
        (FocusStop::Password, Some(password)),
        (FocusStop::Username, Some(user)),
        (FocusStop::Homeserver, Some(server)),
    ] {
        tap(&mut app, &[KeyCode::ShiftLeft, KeyCode::Tab]);
        assert_eq!((stop(&app), focused(&app)), (want, on));
    }
}

pub fn app_on_button(client: &FakeClient, user: &str, password: &str, tabs: usize) -> App {
    let mut app = form_app(client, "https://example.org", user, password);
    for _ in 0..tabs {
        tap(&mut app, &[KeyCode::Tab]);
    }
    app
}

#[test]
pub fn enter_on_the_sign_in_button_submits_the_password_form() {
    let mut app = app_on_button(&fake(), USER, PASSWORD, 3);
    assert_eq!(stop(&app), FocusStop::SignInButton);

    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    assert_eq!(password_field_text(&mut app), "");
    assert!(
        app.world()
            .resource::<SessionShown>()
            .vm()
            .user
            .as_ref()
            .is_some_and(|account| account.user_id.as_str() != "@oauth:example.org")
    );
}

#[test]
pub fn space_on_the_sso_button_signs_in_with_sso_and_does_not_submit_the_form() {
    let mut app = app_on_button(&fake(), "", "", 4);
    assert_eq!(stop(&app), FocusStop::SignInSsoButton);

    tap(&mut app, &[KeyCode::Space]);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    assert!(
        app.world()
            .resource::<SessionShown>()
            .vm()
            .user
            .as_ref()
            .is_some_and(|account| account.user_id.as_str() == "@oauth:example.org")
    );
    assert_eq!(
        app.world().resource::<SignInFormError>().0,
        None,
        "the SSO button must not also submit the password form"
    );
}

pub fn ring_visible(app: &App, entity: Entity) -> bool {
    app.world()
        .get::<Outline>(entity)
        .is_some_and(|outline| outline.color != Color::NONE)
}

#[test]
pub fn a_focused_button_shows_a_ring_that_goes_when_focus_leaves() {
    let mut app = form_app(&fake(), "https://example.org", USER, PASSWORD);
    app.add_plugins(FocusRingViewPlugin);
    let button = app.world_mut().spawn(ring(FocusStop::SignInButton)).id();
    let sso = app.world_mut().spawn(ring(FocusStop::SignInSsoButton)).id();
    tap(&mut app, &[]);
    assert!(!ring_visible(&app, button) && !ring_visible(&app, sso));

    for _ in 0..3 {
        tap(&mut app, &[KeyCode::Tab]);
    }
    assert!(ring_visible(&app, button) && !ring_visible(&app, sso));

    tap(&mut app, &[KeyCode::Tab]);
    assert!(!ring_visible(&app, button) && ring_visible(&app, sso));

    tap(&mut app, &[KeyCode::Tab]);
    assert!(!ring_visible(&app, button) && !ring_visible(&app, sso));
}

#[test]
pub fn a_focused_button_leaves_the_fields_and_the_keyboard_alone() {
    let mut app = app_on_button(&fake(), USER, PASSWORD, 3);

    assert_eq!(focused(&app), None, "no text field may hold Bevy's focus");
    tap(&mut app, &[KeyCode::KeyA]);
    assert_eq!(focused(&app), None);
    assert_eq!(password_field_text(&mut app), PASSWORD);
    assert!(app.world().resource::<SessionShown>().is_signed_out());
}

#[test]
pub fn clicking_a_field_moves_the_focus_model_to_it() {
    let mut app = form_app(&fake(), "https://example.org", USER, PASSWORD);
    let password = field_entity(&mut app, SignInField::Password);

    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(password, FocusCause::Navigated);
    tap(&mut app, &[]);

    assert_eq!(stop(&app), FocusStop::Password);
}

#[test]
pub fn tab_walks_list_timeline_and_composer_once_a_room_is_open() {
    let mut app = signed_in_app(&chatty());
    let composer = spawn_composer(&mut app, "");
    tap(&mut app, &[KeyCode::Tab]);
    // With no room open the list is the only place there is.
    assert_eq!(stop(&app), FocusStop::RoomList);
    assert_eq!(focused(&app), None);

    open(&mut app, "!a:example.org");
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::Timeline);
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!(
        (stop(&app), focused(&app)),
        (FocusStop::Composer, Some(composer))
    );
    tap(&mut app, &[KeyCode::Tab]);
    assert_eq!((stop(&app), focused(&app)), (FocusStop::RoomList, None));
    tap(&mut app, &[KeyCode::ShiftRight, KeyCode::Tab]);
    assert_eq!(stop(&app), FocusStop::Composer);
}

#[test]
pub fn escape_returns_to_the_room_list() {
    let (mut app, _) = app_with_composer_focused(&chatty(), "");

    tap(&mut app, &[KeyCode::Escape]);

    assert_eq!((stop(&app), focused(&app)), (FocusStop::RoomList, None));
}

#[test]
pub fn the_room_list_ignores_arrow_keys_while_the_composer_has_the_focus() {
    let (mut app, _) = app_with_composer_focused(&chatty(), "");

    tap(&mut app, &[KeyCode::ArrowDown]);

    assert_eq!(app.world().resource::<RoomSelection>().room_id, None);
}

#[test]
pub fn signing_in_moves_the_focus_from_the_form_to_the_room_list() {
    let app = signed_in_app(&fake());
    let mut app = app;
    tap(&mut app, &[]);

    assert_eq!(stop(&app), FocusStop::RoomList);
}

#[test]
pub fn the_pure_focus_order_wraps_and_recovers() {
    use photon_bevy::ui::focus::{settle, step, stops};
    assert_eq!(stops(false, true).len(), 5);
    assert_eq!(stops(true, false), [FocusStop::RoomList]);
    assert_eq!(
        step(FocusStop::RoomList, true, false, false),
        FocusStop::RoomList
    );
    assert_eq!(
        step(FocusStop::Composer, true, true, false),
        FocusStop::RoomList
    );
    assert_eq!(
        step(FocusStop::RoomList, true, true, true),
        FocusStop::Composer
    );
    // A stop from another screen starts the walk at the nearest end.
    assert_eq!(
        step(FocusStop::Username, true, true, false),
        FocusStop::RoomList
    );
    assert_eq!(
        settle(FocusStop::Composer, true, false),
        FocusStop::RoomList
    );
    assert_eq!(
        settle(FocusStop::Composer, false, false),
        FocusStop::Homeserver
    );
    assert_eq!(settle(FocusStop::Timeline, true, true), FocusStop::Timeline);
}
