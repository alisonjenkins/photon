//! Keeping the screen reader told of what the windows show, while one listens.

use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;

use iced::Element;
use iced::Subscription;
use iced::Task;
use iced::advanced::Widget;
use iced::advanced::widget::operate;
use iced::window;
use photon_api::PhotonCore;
use photon_api::read_aloud::InFront;
use photon_platform::screen_reader::Asked;
use photon_platform::screen_reader::Screen;
use photon_platform::screen_reader::ScreenReader;
use photon_platform::screen_reader::WindowId;

use super::Message;
use super::Shell;
use super::receipts;
use crate::marked::Marked;
use crate::spoken;
use crate::spoken::ReaderAsks;
use crate::spoken::SpokenMsg;
use crate::spoken::WindowMark;
use crate::thread_window::OwnWindow;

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
    Screen(Vec<Screen>),
    /// The windows are being read, after it had this. `true` when they changed since.
    Reading(Vec<Screen>, bool),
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
            SpokenMsg::Window(id, focused) => {
                if self.gui.own_window_of(id) == Some(OwnWindow::Thread) {
                    self.gui.thread_window.focused = focused;
                }
                if let Some(way) = &self.reader.way {
                    way.window_focused(self.window_named(id), focused);
                }
                Task::none()
            }
        }
    }

    fn screen_read(&mut self, screens: Vec<Screen>) -> Task<Message> {
        let (before, changed) = match std::mem::take(&mut self.reader.told) {
            Told::Reading(before, changed) => (before, changed),
            // The windows were read twice, as it asked for all of them again meanwhile.
            Told::Screen(before) => (before, false),
            // It stopped listening meanwhile.
            Told::Nothing => return Task::none(),
        };
        if screens != before
            && let Some(way) = &self.reader.way
        {
            way.show(&screens);
        }
        if changed {
            self.reader.told = Told::Reading(screens, false);
            read()
        } else {
            self.reader.told = Told::Screen(screens);
            Task::none()
        }
    }

    /// Do what the screen reader asked since the last wake.
    pub(super) fn follow_reader(&mut self) -> Task<Message> {
        let done = self.reader.asks.take().into_iter().map(|asked| match asked {
            Asked::Started => {
                tracing::info!("a screen reader listens");
                if let Some(way) = &self.reader.way {
                    way.window_focused(WindowId::MAIN, self.focused);
                    for own in [&self.gui.room_window, &self.gui.thread_window] {
                        if let Some(id) = own.id() {
                            way.window_focused(self.window_named(id), own.focused);
                        }
                    }
                }
                self.reader.told = Told::Screen(Vec::new());
                // What came in before it listened is not new to it.
                drop(self.core.newly_said(None));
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
        let front = self.in_front();
        let said = self.core.newly_said(front.map(|(front, _)| front));
        if !said.is_empty()
            && let Some((_, window)) = front
            && let Some(way) = &self.reader.way
        {
            way.say(window, &said.join("\n"));
        }
    }

    /// The window that is being read, if it is one that shows messages.
    fn in_front(&self) -> Option<(InFront, WindowId)> {
        if self.gui.app_lock.is_locked() {
            return None;
        }
        if self.focused {
            return Some((InFront::Main, WindowId::MAIN));
        }
        let own = [
            (InFront::Room, &self.gui.room_window),
            (InFront::Thread, &self.gui.thread_window),
        ];
        own.into_iter()
            .filter(|(_, window)| window.focused)
            .find_map(|(front, window)| Some((front, self.window_named(window.id()?))))
    }

    /// What window `id` is to the screen reader.
    fn window_named(&self, id: window::Id) -> WindowId {
        let call = self.gui.call.windows().call() == Some(id);
        if !call && self.gui.own_window_of(id).is_none() && self.gui.call.window_title(id).is_none() {
            return WindowId::MAIN;
        }
        let mut hasher = DefaultHasher::new();
        id.hash(&mut hasher);
        WindowId(hasher.finish().max(1))
    }

    /// `view`, what window `id` shows, with the window's name for the screen reader.
    pub(super) fn named_window<'a>(
        &self,
        id: window::Id,
        view: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let says = WindowMark {
            window: self.window_named(id),
            title: self.title(id),
        };
        Marked {
            content: view,
            says,
        }
        ._boxed()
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
