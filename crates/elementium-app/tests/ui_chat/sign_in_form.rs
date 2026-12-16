#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::composer::*;
use crate::focus::*;
use crate::older_history::*;
use crate::read_receipts::*;
use crate::shortcuts::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- the sign-in form -------------------------------------------------------------------

pub fn form_app(client: &FakeClient, homeserver: &str, user: &str, password: &str) -> App {
    let mut app = app_over(client);
    for (field, text) in [
        (SignInField::Homeserver, homeserver),
        (SignInField::Username, user),
        (SignInField::Password, password),
    ] {
        app.world_mut().spawn((field, EditableText::new(text)));
    }
    app
}

pub fn password_field_text(app: &mut App) -> String {
    let mut query = app.world_mut().query::<(&SignInField, &EditableText)>();
    query
        .iter(app.world())
        .find(|(field, _)| **field == SignInField::Password)
        .map(|(_, input)| input.value().to_string())
        .expect("a password field")
}

#[test]
pub fn submitting_the_form_signs_in_and_clears_the_password_field() {
    let mut app = form_app(&fake(), "https://example.org", USER, PASSWORD);

    app.world_mut().write_message(SubmitSignIn);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    assert_eq!(password_field_text(&mut app), "");
}

#[test]
pub fn a_missing_field_is_reported_and_nothing_is_sent() {
    for (homeserver, user, password, expected) in [
        ("", USER, PASSWORD, FormError::MissingHomeserver),
        (
            "https://example.org",
            "  ",
            PASSWORD,
            FormError::MissingUsername,
        ),
        ("https://example.org", USER, "", FormError::MissingPassword),
    ] {
        let mut app = form_app(&fake(), homeserver, user, password);

        app.world_mut().write_message(SubmitSignIn);
        for _ in 0..5 {
            app.update();
        }

        assert_eq!(app.world().resource::<SignInFormError>().0, Some(expected));
        assert!(matches!(
            app.world().resource::<AuthState>(),
            AuthState::SignedOut
        ));
    }
}
