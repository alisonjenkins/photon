//! The tray icon: whether there is one, and what it says.
//!
//! It shows while the user wants it, with what is unread over every room. While it is in a
//! tray, closing the window leaves Photon running.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::events::Event;
use photon_api::navigation::RailUnread;
use photon_api::rooms::badge_text;
use photon_platform::tray::{Tray, TrayPress, TrayState};
use photon_text::tr;

use crate::events::Events;

#[derive(Default)]
struct State {
    tray: Option<Arc<dyn Tray>>,
    on: bool,
    unread: RailUnread,
}

/// What the icon was last told, and the tray it is in.
pub struct TrayShared {
    events: Arc<Events>,
    state: Mutex<State>,
}

impl std::fmt::Debug for TrayShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrayShared").finish_non_exhaustive()
    }
}

impl TrayShared {
    pub(crate) fn new(events: Arc<Events>) -> Self {
        Self {
            events,
            state: Mutex::default(),
        }
    }

    /// Put the icon in `tray`, while it is switched on.
    pub(crate) fn use_tray(&self, tray: Arc<dyn Tray>) {
        let events = Arc::clone(&self.events);
        tray.listen(Arc::new(move |press| {
            events.push(match press {
                TrayPress::Show => Event::ShowWindow,
                TrayPress::Quit => Event::Quit,
            });
        }));
        self.lock().tray = Some(tray);
    }

    /// Whether the platform has a tray to offer.
    pub(crate) fn is_offered(&self) -> bool {
        self.lock().tray.is_some()
    }

    /// Show the icon, or take it away.
    pub(crate) fn switch(&self, on: bool) {
        let mut state = self.lock();
        if state.on == on {
            return;
        }
        state.on = on;
        if let Some(tray) = &state.tray {
            if on {
                tray.show(state_of(state.unread));
            } else {
                tray.hide();
            }
        }
        drop(state);
    }

    /// What is unread over every room is now `unread`.
    pub(crate) fn unread(&self, unread: RailUnread) {
        let mut state = self.lock();
        if state.unread == unread {
            return;
        }
        state.unread = unread;
        if state.on
            && let Some(tray) = &state.tray
        {
            tray.show(state_of(unread));
        }
        drop(state);
    }

    /// Photon's name with what is unread before it, as pages in a browser's tab are named.
    pub(crate) fn window_title(&self) -> String {
        badge_text(u64::from(self.lock().unread.count))
            .map_or_else(|| "Photon".to_owned(), |count| format!("({count}) Photon"))
    }

    /// Whether the icon is there to bring a closed window back.
    pub(crate) fn is_visible(&self) -> bool {
        let state = self.lock();
        state.on && state.tray.as_ref().is_some_and(|tray| tray.is_visible())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn state_of(unread: RailUnread) -> TrayState {
    let label = match badge_text(u64::from(unread.count)) {
        Some(count) => tr!("Photon: {count} unread", count = count),
        None if unread.unread => "Photon: unread messages".to_owned(),
        None => "Photon".to_owned(),
    };
    TrayState {
        label,
        mentioned: unread.mentioned,
        unread: unread.unread || unread.count > 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_counts_what_is_unread_before_the_name() {
        let tray = TrayShared::new(Arc::default());
        assert_eq!(tray.window_title(), "Photon");
        let unread = |count| RailUnread {
            count,
            mentioned: false,
            unread: true,
        };
        tray.unread(unread(0));
        assert_eq!(tray.window_title(), "Photon", "nothing that notifies");
        tray.unread(unread(3));
        assert_eq!(tray.window_title(), "(3) Photon");
        tray.unread(unread(120));
        assert_eq!(tray.window_title(), "(99+) Photon");
    }
}
