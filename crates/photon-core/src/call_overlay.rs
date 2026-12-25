//! Who is in the call and who talks, shown over other windows while the user plays (B15).

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::UserId;
use photon_api::calls::{CallVm, ParticipantRow};
use photon_platform::overlay::{Corner, Overlay, OverlayPerson, OverlayView, Quiet};

/// The most people listed; the rest are a number.
const ROOM: usize = 8;

/// Whom the overlay lists.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Listed {
    #[default]
    Nobody,
    Talking,
    Everyone,
}

/// Keeps the desktop's overlay in step with the call, the user's choice and Photon's window.
#[derive(Default)]
pub struct CallOverlay {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Set once by the frontend; until then there is no overlay to offer.
    desktop: Option<Arc<dyn Overlay>>,
    listed: Listed,
    corner: Corner,
    /// The people in the call, while one is held.
    people: Option<Arc<[ParticipantRow]>>,
    /// Another window has the keyboard, so Photon's own is likely out of sight.
    away: bool,
    /// The lock hides who is in the call here as in the windows.
    locked: bool,
    /// What the desktop was last told.
    told: Option<OverlayView>,
}

impl std::fmt::Debug for CallOverlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallOverlay")
            .field("offered", &self.is_offered())
            .finish_non_exhaustive()
    }
}

impl CallOverlay {
    pub fn use_desktop(&self, desktop: Arc<dyn Overlay>) {
        self.change(|state| state.desktop = Some(desktop));
    }

    /// Whether this desktop can show one.
    pub fn is_offered(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.desktop.is_some()
    }

    /// `call` changed; `held` while there is one to show.
    pub fn follow(&self, call: &CallVm, held: bool) {
        self.change(|state| state.people = held.then(|| Arc::clone(&call.participants)));
    }

    pub fn choose(&self, listed: Listed, corner: Corner) {
        self.change(|state| {
            state.listed = listed;
            state.corner = corner;
        });
    }

    /// Photon's window got the keyboard, or lost it.
    pub fn window_focused(&self, focused: bool) {
        self.change(|state| state.away = !focused);
    }

    /// Photon was locked, or unlocked.
    pub fn locked(&self, locked: bool) {
        self.change(|state| state.locked = locked);
    }

    /// Makes `change`, and tells the desktop when what it was told no longer holds.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state);
        let view = state.view();
        if view != state.told
            && let Some(desktop) = state.desktop.clone()
        {
            state.told.clone_from(&view);
            // Told under the lock, so that two changes racing cannot reach it out of order.
            desktop.show(view);
        }
        drop(state);
    }
}

impl State {
    /// What to show; `None` with no call, or nobody to list.
    fn view(&self) -> Option<OverlayView> {
        let people = self.people.as_deref()?;
        let listed = |person: &&ParticipantRow| match self.listed {
            Listed::Nobody => false,
            Listed::Talking => person.speaking,
            Listed::Everyone => true,
        };
        if self.listed == Listed::Nobody {
            return None;
        }
        let listed: Vec<&ParticipantRow> = if self.away && !self.locked {
            people.iter().filter(listed).collect()
        } else {
            Vec::new()
        };
        let more = listed.len().saturating_sub(ROOM);
        Some(OverlayView {
            corner: self.corner,
            people: fitting(&listed).map(row).collect(),
            more,
        })
    }
}

/// Those of `listed` there is room for, in their own order: whoever talks before the others.
fn fitting<'a>(listed: &[&'a ParticipantRow]) -> impl Iterator<Item = &'a ParticipantRow> {
    let talking = listed.iter().filter(|person| person.speaking).count();
    let mut talkers = talking.min(ROOM);
    let mut others = ROOM.saturating_sub(talkers);
    listed.iter().copied().filter(move |person| {
        let places = if person.speaking {
            &mut talkers
        } else {
            &mut others
        };
        let fits = *places > 0;
        *places = places.saturating_sub(1);
        fits
    })
}

fn row(person: &ParticipantRow) -> OverlayPerson {
    OverlayPerson {
        name: local_part(&person.user).to_owned(),
        speaking: person.speaking,
        quiet: if person.deafened {
            Some(Quiet::Deafened)
        } else {
            person.microphone_muted.then_some(Quiet::Muted)
        },
    }
}

/// The name on a person's tile in the call: their id without its server.
fn local_part(user: &UserId) -> &str {
    let id = user.as_str();
    let id = id.strip_prefix('@').unwrap_or(id);
    id.split(':').next().unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use photon_api::calls::LinkQuality;

    use super::*;

    fn person(name: &str, speaking: bool) -> ParticipantRow {
        ParticipantRow {
            user: UserId::new(format!("@{name}:example.org")),
            me: false,
            speaking,
            microphone_muted: false,
            deafened: false,
            music: false,
            connection: LinkQuality::default(),
        }
    }

    fn view(listed: Listed, people: Vec<ParticipantRow>) -> Option<OverlayView> {
        State {
            listed,
            people: Some(people.into()),
            away: true,
            ..State::default()
        }
        .view()
    }

    fn names(view: Option<OverlayView>) -> Vec<String> {
        let people = view.map(|view| view.people).unwrap_or_default();
        people.into_iter().map(|person| person.name).collect()
    }

    #[test]
    fn it_lists_whom_the_user_asked_for() {
        let people = || vec![person("ana", false), person("bo", true)];
        assert_eq!(names(view(Listed::Everyone, people())), ["ana", "bo"]);
        assert_eq!(names(view(Listed::Talking, people())), ["bo"]);
        assert_eq!(view(Listed::Nobody, people()), None);
    }

    #[test]
    fn whoever_talks_has_a_place_in_a_full_call() {
        let mut people: Vec<_> = (0..12).map(|n| person(&format!("p{n}"), false)).collect();
        people.push(person("late", true));
        let shown = view(Listed::Everyone, people);
        assert_eq!(shown.as_ref().map(|view| view.more), Some(5));
        let expected = ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "late"];
        assert_eq!(names(shown), expected);
    }

    #[test]
    fn a_deafened_person_is_not_only_muted() {
        let deafened = ParticipantRow {
            microphone_muted: true,
            deafened: true,
            ..person("ana", false)
        };
        assert_eq!(row(&deafened).quiet, Some(Quiet::Deafened));
    }
}
