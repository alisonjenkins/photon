//! The sign-in panel's form, headless: it leaves when someone signs in and comes back when they
//! sign out. No window, no GPU.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, clippy::panic)]

use bevy::camera::CameraPlugin;
use bevy::input::InputPlugin;
use bevy::input_focus::InputFocus;
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::picking::{InteractionPlugin, PickingPlugin};
use bevy::prelude::*;
use bevy::text::TextPlugin;
use bevy::ui::UiPlugin;
use photon_api::UserId;
use photon_api::session::{SessionState, SessionVm, UserSummary};
use photon_bevy::client_bridge::{SessionShown, SignInError};
use bevy::text::EditableText;
use photon_bevy::session_meta::SessionMetaFile;
use photon_bevy::ui::sign_in::{
    DEFAULT_SERVER, RememberedServer, SignInField, SignInFormError, SignInViewPlugin,
};
use elementium_client::CorrelationId;

fn app() -> App {
    app_remembering(RememberedServer::default())
}

fn app_remembering(remembered: RememberedServer) -> App {
    let mut app = App::new();
    app.insert_resource(remembered);
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        TransformPlugin,
        InputPlugin,
        CameraPlugin,
        TextPlugin,
        PickingPlugin,
        InteractionPlugin,
        UiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<TextureAtlasLayout>()
    .init_asset::<Mesh>()
    .init_asset::<SkinnedMeshInverseBindposes>()
    .init_asset::<StandardMaterial>()
    .init_resource::<InputFocus>()
    .init_resource::<SessionShown>()
    .init_resource::<SignInError>()
    .init_resource::<SignInFormError>()
    .add_plugins(SignInViewPlugin);
    app.update();
    app
}

fn fields(app: &mut App) -> Vec<SignInField> {
    let world = app.world_mut();
    let mut found: Vec<SignInField> = world.query::<&SignInField>().iter(world).copied().collect();
    found.sort_by_key(|field| format!("{field:?}"));
    found
}

fn set_session(app: &mut App, state: SessionState) {
    let user = (state == SessionState::SignedIn).then(|| UserSummary {
        user_id: UserId::new("@someone:example.org"),
        session_id: CorrelationId::new(),
    });
    *app.world_mut().resource_mut::<SessionShown>() =
        SessionShown::from_vm(SessionVm { state, user });
    app.update();
    app.update();
}

#[test]
fn the_form_is_there_at_start() {
    let mut app = app();
    assert_eq!(fields(&mut app).len(), 3, "{:?}", fields(&mut app));
}

/// Signing out used to leave the sign-in panel empty: the form was removed on sign-in and
/// nothing put it back, so there was no way to sign in again short of restarting.
#[test]
fn the_form_comes_back_after_signing_out() {
    let mut app = app();
    set_session(&mut app, SessionState::SignedIn);
    assert!(
        fields(&mut app).is_empty(),
        "the form leaves once signed in"
    );

    set_session(&mut app, SessionState::SigningOut);
    set_session(&mut app, SessionState::SignedOut);
    assert_eq!(fields(&mut app).len(), 3, "{:?}", fields(&mut app));

    set_session(&mut app, SessionState::SignedIn);
    set_session(&mut app, SessionState::SignedOut);
    assert_eq!(
        fields(&mut app).len(),
        3,
        "only one form, however often: {:?}",
        fields(&mut app)
    );
}

fn server_field(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query::<(&SignInField, &EditableText)>()
        .iter(world)
        .find(|(field, _)| **field == SignInField::Homeserver)
        .map(|(_, text)| text.value().to_string())
}

#[test]
fn with_nothing_remembered_the_form_offers_the_default_server() {
    let mut app = app();
    assert_eq!(server_field(&mut app).as_deref(), Some(DEFAULT_SERVER));
}

/// After the homeserver ended the session, the form offered matrix.org, and SSO went there
/// instead of the user's own server.
#[test]
fn the_form_offers_the_last_server_signed_in_to_even_after_signing_out() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    file.remember_homeserver("https://redwood.example").expect("remember");
    let mut app = app_remembering(RememberedServer(Some(file)));
    assert_eq!(server_field(&mut app).as_deref(), Some("https://redwood.example"));

    set_session(&mut app, SessionState::SignedIn);
    set_session(&mut app, SessionState::SigningOut);
    set_session(&mut app, SessionState::SignedOut);
    assert_eq!(server_field(&mut app).as_deref(), Some("https://redwood.example"));
}
