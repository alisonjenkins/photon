//! The sign-in area: the account form, and where the session stands.
//!
//! The core's `SessionVm` says where the session stands; the area keeps only that copy and the
//! text being typed, which no other part of Photon needs until the form is sent.

use iced::Widget as _;
use iced::widget::{column, container, text, text_input};
use iced::{Element, Fit};
use photon_api::frontend::SignInView;
use photon_api::session::{Password, PasswordSignIn, SessionState, SessionVm, SsoSignIn};

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// A text field of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Homeserver,
    Username,
    Password,
}

/// The sign-in area as the iced GUI draws it.
#[derive(Debug)]
pub struct SignInArea {
    session: SessionVm,
    homeserver: String,
    username: String,
    password: Password,
    /// A single sign-on is waiting on the user's browser.
    sso_waiting: bool,
}

impl Default for SignInArea {
    fn default() -> Self {
        Self {
            session: SessionVm::default(),
            homeserver: String::new(),
            username: String::new(),
            password: Password::new(String::new()),
            sso_waiting: false,
        }
    }
}

impl SignInView for SignInArea {
    fn show_session(&mut self, session: &SessionVm) {
        self.session.clone_from(session);
    }
}

impl SignInArea {
    /// Take what was typed into `field`.
    pub fn edit(&mut self, field: Field, value: String) {
        match field {
            Field::Homeserver => self.homeserver = value,
            Field::Username => self.username = value,
            Field::Password => self.password = Password::new(value),
        }
    }

    /// The form as a sign-in request. The password leaves the form, so it is not kept.
    #[must_use]
    pub fn take_request(&mut self) -> PasswordSignIn {
        PasswordSignIn {
            homeserver: self.homeserver.trim().to_owned(),
            username: self.username.trim().to_owned(),
            password: std::mem::replace(&mut self.password, Password::new(String::new())),
        }
    }

    /// Note that a single sign-on has started or ended, so the form can offer to cancel it.
    pub const fn set_sso_waiting(&mut self, waiting: bool) {
        self.sso_waiting = waiting;
    }

    /// The homeserver as a single sign-on request: the credentials are typed into the identity
    /// provider's page, so the form keeps nothing else.
    #[must_use]
    pub fn sso_request(&self) -> SsoSignIn {
        SsoSignIn {
            homeserver: self.homeserver.trim().to_owned(),
        }
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        if self.sso_waiting {
            return column![
                text("Waiting for your browser…"),
                focusable_button("Cancel", Message::CancelSso),
            ]
            .spacing(6)
            .boxed();
        }
        match &self.session.state {
            SessionState::SignedIn => {
                let who = self
                    .session
                    .user
                    .as_ref()
                    .map_or_else(String::new, |user| user.user_id.to_string());
                text(format!("Signed in as {who}"))
                    .size(look::size::SMALL)
                    .color(look::TEXT_3)
                    .boxed()
            }
            SessionState::SigningIn => text("Signing in…").boxed(),
            SessionState::SigningOut => text("Signing out…").boxed(),
            SessionState::SignedOut => self.form(None),
            SessionState::Failed(failure) => self.form(Some(failure.to_string())),
        }
    }

    fn form(&self, failure: Option<String>) -> Element<'_, Message> {
        let mut form = column![
            text("Sign in to your homeserver")
                .size(look::size::TITLE)
                .color(look::TEXT_2),
            label("Homeserver"),
            text_input("example.org", &self.homeserver)
                .on_input(|value| Message::SignIn(Field::Homeserver, value))
                .padding(8)
                .style(look::field),
            label("Username"),
            text_input("@you:example.org", &self.username)
                .on_input(|value| Message::SignIn(Field::Username, value))
                .padding(8)
                .style(look::field),
            label("Password"),
            text_input("", self.password.expose())
                .secure(true)
                .on_input(|value| Message::SignIn(Field::Password, value))
                .on_submit(Message::SubmitSignIn)
                .padding(8)
                .style(look::field),
            focusable_button(
                container(text("Sign in")).center_x(iced::Fill),
                Message::SubmitSignIn
            )
            .width(iced::Fill)
            .padding(8)
            .style(look::primary),
            focusable_button(
                container(text("Sign in with SSO")).center_x(iced::Fill),
                Message::SubmitSso
            )
            .width(iced::Fill)
            .padding(8)
            .style(look::secondary),
        ]
        .spacing(8)
        .width(Fit.max(360));
        if let Some(failure) = failure {
            form = form.push(text(failure).color(look::DANGER).boxed());
        }
        container(
            container(form)
                .padding(24)
                .style(look::raised),
        )
        .center_x(iced::Fill)
        .padding([24, 0])
        .boxed()
    }
}

/// A field's label over it.
fn label(words: &str) -> iced::widget::Text<'_> {
    text(words).size(look::size::SMALL).color(look::TEXT_2)
}
