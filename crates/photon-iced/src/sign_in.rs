//! The sign-in area: the account form, and where the session stands.
//!
//! The core's `SessionVm` says where the session stands; the area keeps only that copy and the
//! text being typed, which no other part of Photon needs until the form is sent.

use iced::Widget as _;
use iced::widget::{Column, column, container, text};
use iced::{Element, Fit};
use photon_api::find_server::{FindServerVm, FoundServer};
use photon_api::frontend::SignInView;
use photon_api::session::{Password, PasswordSignIn, SessionState, SessionVm, SsoSignIn};
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::phone_sign_in::{PhoneSignInArea, PhoneSignInMsg};
use crate::shell::Message;

/// The field for the user ID or server, which takes focus when another server is wanted.
pub const SERVER_FIELD: &str = "sign-in-server";

/// The field for the username.
const USERNAME_FIELD: &str = "sign-in-username";

/// The field for the password.
const PASSWORD_FIELD: &str = "sign-in-password";

/// Something about finding the homeserver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindServerMsg {
    /// Find the server for what was typed.
    Submit,
    /// The search ended; the core has published what it found.
    Answered,
    /// Ask for the server again.
    Change,
}

/// A text field of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The user ID, or the server's name or address.
    Homeserver,
    Username,
    Password,
}

/// The sign-in area as the iced GUI draws it.
#[derive(Debug)]
pub struct SignInArea {
    session: SessionVm,
    server: FindServerVm,
    homeserver: String,
    username: String,
    password: Password,
    /// A single sign-on is waiting on the user's browser.
    sso_waiting: bool,
    /// The sign-in with a phone, which stands in for the form while it runs.
    pub(crate) phone: PhoneSignInArea,
}

impl Default for SignInArea {
    fn default() -> Self {
        Self {
            session: SessionVm::default(),
            server: FindServerVm::default(),
            homeserver: String::new(),
            username: String::new(),
            password: Password::new(String::new()),
            sso_waiting: false,
            phone: PhoneSignInArea::default(),
        }
    }
}

impl SignInView for SignInArea {
    fn show_session(&mut self, session: &SessionVm) {
        self.session.clone_from(session);
    }
}

/// What the window says while the account is on its way in or out, where the form stands.
fn waiting(says: &str) -> Element<'_, Message> {
    container(text(says))
        .center_x(iced::Fill)
        .padding([48, 0])
        .boxed()
}

impl SignInArea {
    /// Show where finding the homeserver stands. A user ID it was found from goes on into the
    /// username.
    pub fn show_server(&mut self, server: &FindServerVm) {
        let username = server.found().and_then(|found| found.username.as_deref());
        if let Some(username) = username {
            username.clone_into(&mut self.username);
        }
        self.server.clone_from(server);
    }

    /// Offer `server`, the last one signed in to, unless something is typed already.
    pub fn offer_server(&mut self, server: &str) {
        if self.homeserver.is_empty() {
            server.clone_into(&mut self.homeserver);
        }
    }

    /// Empty the form for another account. The server stays, as it may well be the same.
    pub fn ask_for_another(&mut self) {
        self.username.clear();
        self.password = Password::new(String::new());
    }

    /// What was typed to find the homeserver from.
    #[must_use]
    pub fn typed_server(&self) -> String {
        self.homeserver.clone()
    }

    /// The field to type in next, once the homeserver is found and takes a password.
    #[must_use]
    pub fn next_field(&self) -> Option<&'static str> {
        self.server.found().filter(|found| found.password)?;
        Some(if self.username.is_empty() {
            USERNAME_FIELD
        } else {
            PASSWORD_FIELD
        })
    }

    /// The address to sign in at: the found homeserver's, else as typed.
    #[must_use]
    pub fn address(&self) -> String {
        self.server.found().map_or_else(
            || self.homeserver.trim().to_owned(),
            |found| found.homeserver.to_string(),
        )
    }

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
            homeserver: self.address(),
            username: self.username.trim().to_owned(),
            password: std::mem::replace(&mut self.password, Password::new(String::new())),
        }
    }

    /// Note that a single sign-on has started or ended, so the form can offer to cancel it.
    pub const fn set_sso_waiting(&mut self, waiting: bool) {
        self.sso_waiting = waiting;
    }

    /// The homeserver as a single sign-on request, for a new account when `create_account`:
    /// the credentials are typed into the identity
    /// provider's page, so the form keeps nothing else.
    #[must_use]
    pub fn sso_request(&self, create_account: bool) -> SsoSignIn {
        SsoSignIn {
            homeserver: self.address(),
            create_account,
        }
    }

    /// The sign-in form, or what it is waiting on; nothing once signed in, so the window
    /// gives no line to it then. Who is signed in shows on Settings › Account.
    ///
    /// `instead` is shown below the form: what one can do instead of signing in.
    #[must_use]
    pub fn view<'a>(&'a self, instead: Option<Element<'a, Message>>) -> Option<Element<'a, Message>> {
        if let Some(card) = self.phone.card() {
            return Some(card);
        }
        if self.sso_waiting {
            return Some(
                column![
                    text(tr!("Waiting for your browser…")),
                    focusable_button(tr!("Cancel"), Message::CancelSso),
                ]
                .spacing(6)
                .boxed(),
            );
        }
        Some(match &self.session.state {
            SessionState::SignedIn => return None,
            SessionState::SigningIn => waiting(tr!("Signing in…")),
            SessionState::SigningOut => waiting(tr!("Signing out…")),
            SessionState::SignedOut => self.form(None, instead),
            SessionState::Failed(failure) => self.form(Some(failure.to_string()), instead),
        })
    }

    /// The form: which server first, then the ways it offers to sign in.
    fn form<'a>(
        &'a self,
        failure: Option<String>,
        instead: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let lines = self
            .server
            .found()
            .map_or_else(|| self.server_lines(), |found| self.account_lines(found));
        let mut form = Column::with_children(lines)
            .spacing(8)
            .width(Fit.max(360));
        if let Some(failure) = failure {
            form = form.push(text(failure).style(look::alarm_text).boxed());
        }
        if let Some(instead) = instead {
            form = form.push(instead);
        }
        container(container(form).padding(24).style(look::raised))
            .center_x(iced::Fill)
            .padding([24, 0])
            .boxed()
    }

    /// The question which server the account is on.
    fn server_lines(&self) -> Vec<Element<'_, Message>> {
        let find = Message::FindServer(FindServerMsg::Submit);
        let mut lines = vec![
            title(tr!("Sign in")),
            label(tr!("User ID or server")).boxed(),
            text_input(tr!("@you:example.org or example.org"), &self.homeserver)
                .named(tr!("User ID or server"))
                .id(SERVER_FIELD)
                .on_input(|value| Message::SignIn(Field::Homeserver, value))
                .on_submit(find.clone())
                .padding(8)
                .style(look::field)
                .boxed(),
        ];
        match &self.server {
            FindServerVm::Finding => lines.push(text(tr!("Looking for your server…")).boxed()),
            FindServerVm::Failed(why) => {
                lines.push(wide(tr!("Continue"), find).style(look::primary).boxed());
                lines.push(text(why.to_string()).style(look::alarm_text).boxed());
            }
            FindServerVm::Asking | FindServerVm::Found(_) => {
                lines.push(wide(tr!("Continue"), find).style(look::primary).boxed());
            }
        }
        lines
    }

    /// Each way `found` offers to sign in, and the way back to another server.
    fn account_lines(&self, found: &FoundServer) -> Vec<Element<'_, Message>> {
        let mut lines = vec![title(tr!("Sign in to {server}", server = found.name))];
        if found.password {
            lines.extend([
                label(tr!("Username")).boxed(),
                text_input("@you:example.org", &self.username)
                    .named(tr!("Username"))
                    .id(USERNAME_FIELD)
                    .on_input(|value| Message::SignIn(Field::Username, value))
                    .padding(8)
                    .style(look::field)
                    .boxed(),
                label(tr!("Password")).boxed(),
                text_input("", self.password.expose())
                    .named(tr!("Password"))
                    .id(PASSWORD_FIELD)
                    .secure(true)
                    .on_input(|value| Message::SignIn(Field::Password, value))
                    .on_submit(Message::SubmitSignIn)
                    .padding(8)
                    .style(look::field)
                    .boxed(),
                wide(tr!("Sign in"), Message::SubmitSignIn)
                    .style(look::primary)
                    .boxed(),
            ]);
        }
        if found.sso {
            let button = wide(tr!("Sign in with SSO"), Message::SubmitSso);
            lines.push(if found.password {
                button.style(look::secondary).boxed()
            } else {
                button.style(look::primary).boxed()
            });
        }
        if found.phone {
            lines.push(
                wide(
                    tr!("Sign in with a phone"),
                    Message::PhoneSignIn(PhoneSignInMsg::Start),
                )
                .style(look::secondary)
                .boxed(),
            );
        }
        if found.sign_up {
            lines.push(
                wide(tr!("Create an account"), Message::CreateAccount)
                    .style(look::ghost)
                    .boxed(),
            );
        }
        lines.push(
            wide(
                tr!("Use another server"),
                Message::FindServer(FindServerMsg::Change),
            )
            .style(look::ghost)
            .boxed(),
        );
        lines
    }
}

fn title<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words)
        .size(look::size::TITLE)
        .style(look::quiet_text)
        .boxed()
}

/// A button across the whole form.
fn wide(words: &'static str, press: Message) -> FocusableButton<'static, Message> {
    focusable_button(container(text(words)).center_x(iced::Fill), press)
        .width(iced::Fill)
        .padding(8)
}

/// A field's label over it.
fn label(words: &str) -> iced::widget::Text<'_> {
    text(words).size(look::size::SMALL).style(look::quiet_text)
}
