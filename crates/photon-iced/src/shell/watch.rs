//! The watch party around a watched screen: folding the chat away and showing it again.

use iced::Subscription;
use iced::Task;
use iced::time::Instant;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::phone::IS_PHONE;
use crate::watch;
use crate::watch::CardClock;
use crate::watch::WatchMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something in the watch party.
    pub(super) fn watch(&mut self, message: WatchMsg) -> Task<Message> {
        self.sync_watching();
        match message {
            WatchMsg::Due => self.tell_watch(false, Instant::now()),
            WatchMsg::Input(at) if self.gui.watch.tell_input(at) => self.tell_watch(true, at),
            _ => {}
        }
        self.gui.watch.update(message);
        Task::none()
    }

    /// Note whether a screen fills the stage now, after the call or the pick changed, and
    /// tell the core when that changed.
    pub(super) fn sync_watching(&mut self) {
        let (watching, in_call) = (self.gui.call.watching(), self.gui.call.held());
        let one_at_a_time = self.one_at_a_time();
        self.gui.watch.set_in_call(in_call, one_at_a_time);
        if self.gui.watch.set_watching(watching) {
            tracing::debug!(watching, "watch party");
            self.tell_watch(false, Instant::now());
        }
    }

    /// Whether the call and its chat take turns on the window. A phone on its side is wider than
    /// `is_phone` allows, and too low for both all the same.
    pub(super) fn one_at_a_time(&self) -> bool {
        IS_PHONE || self.gui.panels().is_phone()
    }

    /// Tell the core whether a screen is watched and whether input came, and show its answer.
    fn tell_watch(&mut self, input: bool, at: Instant) {
        let watching = self.gui.watch.watching();
        let due = self
            .core
            .watch_activity(watching, input, self.gui.watch.millis(at));
        let calm = self.core.watch().snapshot().calm;
        self.gui.watch.show_calm(calm, due);
    }

    /// The keys, input and clocks the watch party needs; none outside one. Input wakes the
    /// shell for every mouse move, so it is listened to only while a screen is watched. A
    /// call that fills the window needs the cards' clock alone.
    pub(super) fn watch_subscription(&self) -> Subscription<Message> {
        let clock = match self.gui.watch.card_clock(Instant::now()) {
            Some(CardClock::Frames) => {
                iced::window::frames().map(|at| Message::Watch(WatchMsg::Frame(at)))
            }
            Some(CardClock::After(wait)) => {
                // On the web the timer hands its own Instant type, so read the clock afresh.
                iced::time::every(wait).map(|_| Message::Watch(WatchMsg::Frame(Instant::now())))
            }
            None => Subscription::none(),
        };
        if !self.gui.watch.watching() {
            return clock;
        }
        let due = self
            .gui
            .watch
            .due()
            .map_or_else(Subscription::none, |wait| {
                iced::time::every(wait).map(|_| Message::Watch(WatchMsg::Due))
            });
        Subscription::batch([iced::event::listen_with(watch::input_event), clock, due])
    }
}
