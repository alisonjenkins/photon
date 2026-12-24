//! The leave card, served through `LeaveApi` (spec 021 T041).
//!
//! Each open bumps a generation, so the member check of a card that was closed or replaced
//! is dropped.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::leave::{Heir, LeaveVm, LeaveWarning};
use photon_api::rooms::RoomsFailure;
use photon_api::{Observable, RoomId, UserId};
use photon_client::RoomMember;

use crate::client_port::ClientPortError;
use crate::profile::{Role, role};
use crate::request_ui_wake;

/// The open leave card.
#[derive(Debug)]
pub struct LeaveShared {
    vm: Observable<Option<LeaveVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    card: Option<Card>,
}

#[derive(Debug)]
struct Card {
    vm: LeaveVm,
    /// The room is a direct chat.
    direct: bool,
}

/// The room a card is opened for.
#[derive(Debug, Clone)]
pub struct LeaveRoom {
    pub room: RoomId,
    pub name: Arc<str>,
    pub direct: bool,
    pub in_call: bool,
}

impl State {
    fn shown(&self) -> Option<LeaveVm> {
        self.card.as_ref().map(|card| card.vm.clone())
    }
}

impl LeaveShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<LeaveVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the card for `asked`, checking. Returns the generation its members are read for,
    /// or `None` while a room is being left.
    pub fn open(&self, asked: LeaveRoom) -> Option<u64> {
        let mut state = self.state();
        if state.card.as_ref().is_some_and(|card| card.vm.busy) {
            return None;
        }
        state.generation = state.generation.wrapping_add(1);
        state.card = Some(Card {
            direct: asked.direct,
            vm: LeaveVm {
                room: asked.room,
                name: asked.name,
                checking: true,
                warning: None,
                heirs: Arc::default(),
                new_admin: None,
                handing_over: false,
                in_call: asked.in_call,
                busy: false,
                failure: None,
            },
        });
        let generation = state.generation;
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some(generation)
    }

    /// Who is in the room of the card opened as `generation`, or why that is not known.
    pub fn checked(
        &self,
        generation: u64,
        members: Result<Vec<RoomMember>, ClientPortError>,
        own: &UserId,
    ) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(card) = state.card.as_mut() else {
            return;
        };
        card.vm.checking = false;
        card.vm.warning = match members {
            Ok(members) => {
                let warning = warning(&members, own, card.direct);
                if warning == Some(LeaveWarning::LastAdmin) {
                    card.vm.heirs = heirs(members, own);
                }
                warning
            }
            Err(error) => {
                tracing::warn!(%error, "members not read; leaving without knowing who stays");
                Some(if card.direct {
                    LeaveWarning::Direct
                } else {
                    LeaveWarning::Unchecked
                })
            }
        };
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// `user` is to be made an admin: the card's room, and the generation it is open as. `None`
    /// when the card does not offer them.
    pub fn hand_over(&self, user: &UserId) -> Option<(u64, RoomId)> {
        let mut state = self.state();
        let generation = state.generation;
        let card = state.card.as_mut().filter(|card| {
            card.vm.can_confirm() && card.vm.heirs.iter().any(|heir| heir.user == *user)
        })?;
        card.vm.handing_over = true;
        card.vm.failure = None;
        let room = card.vm.room.clone();
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some((generation, room))
    }

    /// `user` is an admin now, or why not, for the card opened as `generation`.
    pub fn handed_over(&self, generation: u64, user: &UserId, failure: Option<RoomsFailure>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(card) = state.card.as_mut() else {
            return;
        };
        card.vm.handing_over = false;
        if failure.is_some() {
            card.vm.failure = failure;
        } else {
            let heirs = std::mem::take(&mut card.vm.heirs);
            let heir = heirs.iter().find(|heir| heir.user == *user);
            card.vm.new_admin = heir.cloned();
            card.vm.warning = None;
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// The user said yes: the card's room, now being left. `None` when the card cannot be
    /// confirmed.
    pub fn confirm(&self) -> Option<RoomId> {
        let mut state = self.state();
        let card = state.card.as_mut().filter(|card| card.vm.can_confirm())?;
        card.vm.busy = true;
        card.vm.failure = None;
        let room = card.vm.room.clone();
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some(room)
    }

    /// The leave ended: the card closes, or says why the room was not left.
    pub fn ended(&self, room: &RoomId, failure: Option<RoomsFailure>) {
        let mut state = self.state();
        let Some(card) = state.card.as_mut().filter(|card| card.vm.room == *room) else {
            return;
        };
        if failure.is_some() {
            card.vm.busy = false;
            card.vm.failure = failure;
        } else {
            state.card = None;
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Close the card, unless its room is being left.
    pub fn keep(&self) {
        let mut state = self.state();
        if state.card.as_ref().is_some_and(|card| !card.vm.busy) {
            state.card = None;
            let shown = state.shown();
            drop(state);
            self.vm.publish(shown);
        }
    }

    /// Close the card whatever it is doing: the session ended.
    pub fn clear(&self) {
        let mut state = self.state();
        if state.card.take().is_some() {
            let shown = state.shown();
            drop(state);
            self.vm.publish(shown);
        }
    }
}

/// How many people the card offers to make an admin: more would make it a list to search,
/// which the room's people already are.
const HEIRS: usize = 5;

/// Whom of `members` `own` can make an admin, those with the most power first and then by name.
fn heirs(mut members: Vec<RoomMember>, own: &UserId) -> Arc<[Heir]> {
    members.retain(|member| member.user_id != own.as_str());
    let name = |member: &RoomMember| {
        let name = member.display_name.as_deref().unwrap_or_default();
        // The name goes on one line.
        let words: Vec<&str> = name.split_whitespace().collect();
        if words.is_empty() {
            member.user_id.clone()
        } else {
            words.join(" ")
        }
    };
    members.sort_by_cached_key(|member| {
        (
            std::cmp::Reverse(member.power_level),
            name(member).to_lowercase(),
        )
    });
    members
        .iter()
        .take(HEIRS)
        .map(|member| Heir {
            user: UserId::new(member.user_id.as_str()),
            name: name(member).into(),
        })
        .collect()
}

/// What to warn `own` about before they leave a room with the joined `members`.
fn warning(members: &[RoomMember], own: &UserId, direct: bool) -> Option<LeaveWarning> {
    let is_own = |member: &&RoomMember| member.user_id == own.as_str();
    let is_admin = |member: &RoomMember| role(member.power_level, 0) == Some(Role::Admin);
    let mut others = members.iter().filter(|member| !is_own(member)).peekable();
    if others.peek().is_none() {
        return Some(LeaveWarning::LastMember);
    }
    if direct {
        return Some(LeaveWarning::Direct);
    }
    let own_admin = members.iter().find(is_own).is_some_and(is_admin);
    (own_admin && !others.any(is_admin)).then_some(LeaveWarning::LastAdmin)
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    fn member(user_id: &str, power_level: i64) -> RoomMember {
        RoomMember {
            user_id: user_id.to_owned(),
            display_name: None,
            avatar: None,
            power_level,
        }
    }

    fn me() -> UserId {
        UserId::new("@me:example.org")
    }

    fn asked(room: &str) -> LeaveRoom {
        LeaveRoom {
            room: RoomId::new(room),
            name: Arc::from(room),
            direct: false,
            in_call: false,
        }
    }

    fn card(shared: &LeaveShared) -> LeaveVm {
        shared
            .vm()
            .snapshot()
            .as_ref()
            .clone()
            .unwrap_or_else(|| panic!("no card is open"))
    }

    fn opened(shared: &LeaveShared, room: &str) -> u64 {
        shared
            .open(asked(room))
            .unwrap_or_else(|| panic!("the card did not open"))
    }

    #[test]
    fn the_last_member_the_last_admin_and_a_direct_chat_are_warned() {
        let mine = member("@me:example.org", 100);
        let cases = [
            (vec![mine.clone()], false, Some(LeaveWarning::LastMember)),
            (vec![mine.clone()], true, Some(LeaveWarning::LastMember)),
            (
                vec![mine.clone(), member("@b:example.org", 99)],
                false,
                Some(LeaveWarning::LastAdmin),
            ),
            (
                vec![mine.clone(), member("@b:example.org", 100)],
                true,
                Some(LeaveWarning::Direct),
            ),
            (vec![mine, member("@b:example.org", 100)], false, None),
            (
                vec![member("@me:example.org", 50), member("@b:example.org", 0)],
                false,
                None,
            ),
        ];
        for (members, direct, expected) in cases {
            assert_eq!(
                warning(&members, &me(), direct),
                expected,
                "{members:?} direct {direct}"
            );
        }
    }

    #[test]
    fn a_failed_check_warns_and_can_still_be_confirmed() {
        let shared = LeaveShared::new();
        let generation = opened(&shared, "!a:example.org");
        shared.checked(generation, Err(ClientPortError::NotSignedIn), &me());
        assert_eq!(card(&shared).warning, Some(LeaveWarning::Unchecked));
        assert!(shared.confirm().is_some());
    }

    #[test]
    fn a_failed_check_of_a_direct_chat_still_says_it_is_one() {
        let shared = LeaveShared::new();
        let generation = shared
            .open(LeaveRoom {
                direct: true,
                ..asked("!a:example.org")
            })
            .unwrap_or_else(|| panic!("the card did not open"));
        shared.checked(generation, Err(ClientPortError::NotSignedIn), &me());
        assert_eq!(card(&shared).warning, Some(LeaveWarning::Direct));
    }

    #[test]
    fn the_check_of_a_replaced_or_closed_card_is_dropped() {
        let shared = LeaveShared::new();
        let first = opened(&shared, "!a:example.org");
        let second = opened(&shared, "!b:example.org");
        shared.checked(first, Ok(vec![member("@me:example.org", 0)]), &me());
        assert!(card(&shared).checking, "the first room's answer was used");
        shared.keep();
        shared.checked(second, Ok(vec![member("@me:example.org", 0)]), &me());
        assert!(shared.vm().snapshot().is_none(), "a closed card came back");
    }

    #[test]
    fn a_card_that_is_leaving_stays_until_it_ends() {
        let shared = LeaveShared::new();
        let generation = opened(&shared, "!a:example.org");
        shared.checked(generation, Ok(Vec::new()), &me());
        let room = shared
            .confirm()
            .unwrap_or_else(|| panic!("a checked card can be confirmed"));
        assert!(shared.confirm().is_none(), "a second yes left twice");
        shared.keep();
        assert!(shared.open(asked("!b:example.org")).is_none());
        assert_eq!(card(&shared).room, room);

        shared.ended(&room, Some(RoomsFailure::SessionEnded));
        assert_eq!(card(&shared).failure, Some(RoomsFailure::SessionEnded));
        assert!(card(&shared).can_confirm(), "a failed leave can be retried");

        assert!(shared.confirm().is_some());
        assert_eq!(card(&shared).failure, None, "a retry shows the old failure");
        shared.ended(&room, None);
        assert!(shared.vm().snapshot().is_none());
    }
}
