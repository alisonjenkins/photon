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
use photon_api::{Frontend, PhotonCore};

use crate::IcedFrontend;

/// What the shell reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// The core published something new.
    CoreChanged,
    /// Close the window and end the app.
    Quit,
}

/// The iced app: one core and the GUI that shows it.
pub struct Shell<C> {
    core: Arc<C>,
    gui: IcedFrontend,
    /// The session view-model version the GUI last showed; `None` before the first copy.
    shown_session: Option<u64>,
}

impl<C: PhotonCore> Shell<C> {
    #[must_use]
    pub fn new(core: Arc<C>) -> Self {
        let mut shell = Self {
            core,
            gui: IcedFrontend::new(),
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

    #[expect(
        clippy::needless_pass_by_value,
        reason = "iced hands each message to `update` by value"
    )]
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
        }
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let mut lines = column![text("Photon").size(24)].spacing(8).padding(16);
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
