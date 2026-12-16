//! The iced application over any `PhotonCore`.
//!
//! The core publishes each area's view-model in an `Observable` and calls the UI wake hook
//! when one changes. The shell turns that hook into a [`Message::CoreChanged`], copies every
//! view-model that moved into the [`IcedFrontend`], and `view()` draws what the frontend holds.

use std::sync::{Arc, Mutex, PoisonError};

use elementium_platform::ui_wake;
use iced::widget::{column, text};
use iced::{Element, Subscription, Task};
use photon_api::frontend::{NotYetBuilt, Reason, SignInView};
use photon_api::session::{Session, SignInFailed, SignedIn, SignedOut};
use photon_api::{Frontend, PhotonCore};

use crate::IcedFrontend;
use crate::sign_in::Field;

/// What the shell reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// The core published something new.
    CoreChanged,
    /// Close the window and end the app.
    Quit,
    /// Text typed into a sign-in field.
    SignIn(Field, String),
    /// Send the sign-in form to the core.
    SubmitSignIn,
    /// A sign-in ended, with the session it hands back.
    SignInFinished(Handoff<Result<Session<SignedIn>, SignInFailed>>),
}

/// A value that is not `Clone`, carried in a message, which iced needs to be `Clone`. The
/// first `take` gets it; every clone shares the one slot.
#[derive(Debug)]
pub struct Handoff<T>(Arc<Mutex<Option<T>>>);

impl<T> Handoff<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(Some(value))))
    }

    /// The value, unless a clone of this handoff took it first.
    pub fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl<T> Clone for Handoff<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Handoff<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Eq for Handoff<T> {}

/// The session the shell holds between core calls.
#[derive(Debug)]
enum Held {
    SignedOut(Session<SignedOut>),
    #[expect(
        dead_code,
        reason = "held for sign-out, which hands it back to the core; the spike has no sign-out yet"
    )]
    SignedIn(Session<SignedIn>),
    /// A core call has the session.
    Lent,
}

/// The iced app: one core and the GUI that shows it.
pub struct Shell<C> {
    core: Arc<C>,
    gui: IcedFrontend,
    session: Held,
    /// The session view-model version the GUI last showed; `None` before the first copy.
    shown_session: Option<u64>,
}

impl<C: PhotonCore> Shell<C> {
    #[must_use]
    pub fn new(core: Arc<C>, session: Session<SignedOut>) -> Self {
        Self::holding(core, Held::SignedOut(session))
    }

    /// A shell over a core whose session another owner holds: it shows the core but cannot
    /// sign in.
    #[must_use]
    pub fn without_session(core: Arc<C>) -> Self {
        Self::holding(core, Held::Lent)
    }

    fn holding(core: Arc<C>, session: Held) -> Self {
        let mut shell = Self {
            core,
            gui: IcedFrontend::new(),
            session,
            shown_session: None,
        };
        shell.refresh();
        shell
    }

    /// The core this shell shows.
    #[must_use]
    pub const fn core(&self) -> &Arc<C> {
        &self.core
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::CoreChanged => {
                // Everything published before this point is copied below; a later change
                // must wake the shell again.
                ui_wake::frame_started();
                self.refresh();
                Task::none()
            }
            Message::Quit => {
                tracing::info!("closing the window");
                iced::exit()
            }
            Message::SignIn(field, value) => {
                self.gui.sign_in_area().edit(field, value);
                Task::none()
            }
            Message::SubmitSignIn => self.submit_sign_in(),
            Message::SignInFinished(result) => {
                match result.take() {
                    Some(Ok(session)) => {
                        tracing::info!("signed in");
                        self.session = Held::SignedIn(session);
                    }
                    Some(Err(SignInFailed { session, failure })) => {
                        tracing::info!(%failure, "sign-in failed");
                        self.session = Held::SignedOut(session);
                    }
                    None => tracing::warn!("a sign-in result was delivered twice"),
                }
                self.refresh();
                Task::none()
            }
        }
    }

    /// Hand the form to the core, if nobody is signed in and no sign-in is running.
    fn submit_sign_in(&mut self) -> Task<Message> {
        let Held::SignedOut(session) = std::mem::replace(&mut self.session, Held::Lent) else {
            tracing::debug!("sign-in ignored: a session is signed in or busy");
            return Task::none();
        };
        let request = self.gui.sign_in_area().take_request();
        tracing::info!("signing in");
        Task::perform(self.core.sign_in_password(session, request), |result| {
            Message::SignInFinished(Handoff::new(result))
        })
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let mut lines = column![text("Photon").size(24), self.gui.view()]
            .spacing(8)
            .padding(16);
        for area in self.gui.unbuilt() {
            lines = lines.push(text(format!("{area}: {}", NotYetBuilt::WHY)));
        }
        lines.into()
    }

    /// A message each time the core asks the UI to wake.
    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::run(core_wakes)
    }

    /// Copy each view-model the core changed into the GUI.
    #[tracing::instrument(name = "iced.refresh", skip_all)]
    fn refresh(&mut self) {
        let session = self.core.session();
        let version = session.version();
        if self.shown_session != Some(version) {
            self.gui.sign_in().show_session(&session.snapshot());
            self.shown_session = Some(version);
            tracing::debug!(version, "showed session");
        }
    }
}

/// The core's wake requests as messages. The hook is global, so one shell owns it at a time.
fn core_wakes() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(1, async |sender| {
        let sender = Mutex::new(sender);
        ui_wake::install(move || {
            // A full channel already holds a wake that will copy this change too.
            let _ = sender
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_send(Message::CoreChanged);
        });
        std::future::pending::<()>().await;
    })
}
