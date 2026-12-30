//! The open room menu, served through `RoomMenuApi`.
//!
//! Each open bumps a generation, so a request that ends after its menu was closed or replaced
//! leaves the menu open now alone.

use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::room_menu::RoomMenuVm;
use photon_api::rooms::RoomsFailure;

use crate::request_ui_wake;

/// The open room menu.
#[derive(Debug)]
pub struct RoomMenuShared {
    vm: Observable<Option<RoomMenuVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    menu: Option<RoomMenuVm>,
}

impl RoomMenuShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<RoomMenuVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Show `menu` in place of the one open.
    pub fn open(&self, menu: RoomMenuVm) {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        state.menu = Some(menu.clone());
        drop(state);
        self.vm.publish(Some(menu));
    }

    /// Close the menu, if one is open.
    pub fn close(&self) {
        let closed = self.state().menu.take().is_some();
        if closed {
            self.vm.publish(None);
        }
    }

    /// The room of the open menu, and the generation to say more about it with.
    pub fn asked(&self) -> Option<(u64, RoomId)> {
        let state = self.state();
        let menu = state.menu.as_ref()?;
        Some((state.generation, menu.room.clone()))
    }

    /// The room of the menu opened as `generation` is muted, or not, and the account may
    /// invite to it, or not.
    pub fn read(&self, generation: u64, muted: bool, may_invite: bool) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(menu) = state.menu.as_mut() else {
            return;
        };
        menu.muted = muted;
        menu.may_invite = may_invite;
        let shown = menu.clone();
        drop(state);
        self.vm.publish(Some(shown));
    }

    /// Start a request for the menu's room: the room, and the generation to end it with.
    /// `None` when no menu is open or one of its requests is running.
    pub fn begin(&self) -> Option<(u64, RoomId)> {
        let mut state = self.state();
        let generation = state.generation;
        let menu = state.menu.as_mut().filter(|menu| !menu.busy)?;
        menu.busy = true;
        menu.failure = None;
        let shown = menu.clone();
        drop(state);
        let room = shown.room.clone();
        self.vm.publish(Some(shown));
        Some((generation, room))
    }

    /// The request begun as `generation` ended: its menu closes, or says why it failed.
    pub fn ended(&self, generation: u64, failure: Option<RoomsFailure>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(menu) = state.menu.as_mut() else {
            return;
        };
        if failure.is_some() {
            menu.busy = false;
            menu.failure = failure;
        } else {
            state.menu = None;
        }
        let shown = state.menu.clone();
        drop(state);
        self.vm.publish(shown);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::room_menu::RoomTag;

    use super::*;

    fn opened(room: &str) -> RoomMenuShared {
        let shared = RoomMenuShared::new();
        shared.open(menu(room));
        shared
    }

    fn menu(room: &str) -> RoomMenuVm {
        RoomMenuVm {
            room: RoomId::new(room),
            tag: RoomTag::None,
            archived: false,
            own_section: None,
            own_sections: Arc::default(),
            may_move_up: false,
            may_move_down: false,
            may_invite: false,
            unread: false,
            muted: false,
            snoozed: None,
            busy: false,
            failure: None,
        }
    }

    fn shown(shared: &RoomMenuShared) -> Option<RoomMenuVm> {
        shared.vm().snapshot().as_ref().clone()
    }

    #[test]
    fn a_request_that_ends_closes_its_menu() {
        let shared = opened("!a:x");
        let begun = shared.begin();
        assert_eq!(begun, Some((1, RoomId::new("!a:x"))));
        assert!(shown(&shared).is_some_and(|menu| menu.busy));
        assert_eq!(shared.begin(), None, "a second request while one runs");
        shared.ended(1, None);
        assert_eq!(shown(&shared), None);
        assert_eq!(shared.begin(), None, "a request with no menu");
    }

    #[test]
    fn what_was_read_of_one_menu_is_not_shown_on_the_next() {
        let shared = opened("!a:x");
        assert_eq!(shared.asked(), Some((1, RoomId::new("!a:x"))));
        shared.open(menu("!b:x"));
        shared.read(1, true, true);
        assert_eq!(shown(&shared), Some(menu("!b:x")));
        shared.read(2, true, true);
        assert!(shown(&shared).is_some_and(|menu| menu.muted && menu.may_invite));
        shared.close();
        shared.read(2, true, true);
        assert_eq!(shown(&shared), None, "a closed menu opened again");
        assert_eq!(shared.asked(), None);
    }

    #[test]
    fn a_failed_request_keeps_the_menu_and_can_be_tried_again() {
        let shared = opened("!a:x");
        assert!(shared.begin().is_some());
        shared.ended(1, Some(RoomsFailure::SessionEnded));
        assert_eq!(
            shown(&shared),
            Some(RoomMenuVm {
                failure: Some(RoomsFailure::SessionEnded),
                ..menu("!a:x")
            })
        );
        assert!(shared.begin().is_some());
        assert_eq!(shown(&shared).and_then(|menu| menu.failure), None);
    }

    #[test]
    fn a_request_of_a_menu_since_replaced_leaves_the_new_one_open() {
        let shared = opened("!a:x");
        assert!(shared.begin().is_some());
        shared.open(menu("!b:x"));
        shared.ended(1, None);
        shared.ended(1, Some(RoomsFailure::SessionEnded));
        assert_eq!(shown(&shared), Some(menu("!b:x")));
    }

    #[test]
    fn a_request_of_a_closed_menu_does_not_bring_it_back() {
        let shared = opened("!a:x");
        assert!(shared.begin().is_some());
        shared.close();
        shared.ended(1, Some(RoomsFailure::SessionEnded));
        assert_eq!(shown(&shared), None);
    }
}
