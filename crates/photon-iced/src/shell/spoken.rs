//! Keeping the screen reader told of what the windows show, while one listens.

use std::sync::Arc;

use iced::Subscription;
use iced::Task;
use iced::advanced::widget::operate;
use iced::window;
use photon_api::PhotonCore;
use photon_platform::screen_reader::Asked;
use photon_platform::screen_reader::Screen;
use photon_platform::screen_reader::ScreenReader;

use super::Message;
use super::Shell;
use super::receipts;
use crate::spoken;
use crate::spoken::ReaderAsks;
use crate::spoken::SpokenMsg;

/// The way to the screen reader, and what it was told.
#[derive(Default)]
pub(super) struct Reader {
    way: Option<Arc<dyn ScreenReader>>,
    asks: ReaderAsks,
    told: Told,
}

/// How far the screen reader is told.
#[derive(Default)]
enum Told {
    /// None listens, so nothing is read from the windows.
    #[default]
    Nothing,
    /// It has this.
    Screen(Screen),
    /// The windows are being read, after it had this. `true` when they changed since.
    Reading(Screen, bool),
}

impl<C: PhotonCore> Shell<C> {
    /// Tell the screen reader `way` leads to what the windows show, and do what it `asks`.
    #[must_use]
    pub fn with_screen_reader(mut self, way: Arc<dyn ScreenReader>, asks: ReaderAsks) -> Self {
        self.reader.way = Some(way);
        self.reader.asks = asks;
        self
    }

    /// `done`, then the screen reader is told what it changed.
    pub(super) fn tell_reader(&mut self, done: Task<Message>) -> Task<Message> {
        self.reader.told = match std::mem::take(&mut self.reader.told) {
            Told::Nothing => return done,
            Told::Reading(screen, _) => {
                self.reader.told = Told::Reading(screen, true);
                return done;
            }
            Told::Screen(screen) => Told::Reading(screen, false),
        };
        // After what `done` does at once, such as moving the focus.
        Task::batch([done, read()])
    }

    pub(super) fn spoken(&mut self, message: SpokenMsg) -> Task<Message> {
        match message {
            SpokenMsg::Read(screen) => self.screen_read(screen),
            SpokenMsg::Window(_, focused) => {
                if let Some(way) = &self.reader.way {
                    way.window_focused(focused);
                }
                Task::none()
            }
        }
    }

    fn screen_read(&mut self, screen: Screen) -> Task<Message> {
        let Told::Reading(before, changed) = std::mem::take(&mut self.reader.told) else {
            // It stopped listening meanwhile.
            return Task::none();
        };
        if screen != before
            && let Some(way) = &self.reader.way
        {
            way.show(&screen);
        }
        if changed {
            self.reader.told = Told::Reading(screen, false);
            read()
        } else {
            self.reader.told = Told::Screen(screen);
            Task::none()
        }
    }

    /// Do what the screen reader asked since the last wake.
    pub(super) fn follow_reader(&mut self) -> Task<Message> {
        let done = self.reader.asks.take().into_iter().map(|asked| match asked {
            Asked::Started => {
                tracing::info!("a screen reader listens");
                if let Some(way) = &self.reader.way {
                    way.window_focused(self.focused);
                }
                self.reader.told = Told::Screen(Screen::default());
                // What came in before it listened is not new to it.
                drop(self.core.newly_said());
                Task::none()
            }
            Asked::Stopped => {
                tracing::info!("no screen reader listens any more");
                self.reader.told = Told::Nothing;
                Task::none()
            }
            Asked::Focus(part) => operate(spoken::focus(part)).discard(),
            Asked::Press(part) => operate(spoken::press(part)).discard(),
        });
        Task::batch(done.collect::<Vec<_>>())
    }

    /// Have the screen reader say what others just wrote in the open room. A notice tells of it
    /// while the window does not have the keyboard.
    pub(super) fn say_new_messages(&self) {
        if matches!(self.reader.told, Told::Nothing) {
            return;
        }
        let said = self.core.newly_said();
        if !said.is_empty()
            && self.is_read()
            && let Some(way) = &self.reader.way
        {
            way.say(&said.join("\n"));
        }
    }

    /// Which window has the keyboard, for the screen reader.
    pub(super) fn reader_subscription(&self) -> Subscription<Message> {
        if matches!(self.reader.told, Told::Nothing) {
            return Subscription::none();
        }
        iced::event::listen_with(receipts::window_focus)
            .map(|(window, focused): (window::Id, bool)| {
                Message::Spoken(SpokenMsg::Window(window, focused))
            })
    }
}

/// Reads what the windows show.
fn read() -> Task<Message> {
    operate(spoken::read()).map(|screen| Message::Spoken(SpokenMsg::Read(screen)))
}
