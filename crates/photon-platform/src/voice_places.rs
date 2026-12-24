//! From where between the speakers each person in a call is heard.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Where each person is heard from, once turned on; until then everyone is in the middle.
///
/// Shared by the settings that turn it on, the GUI that says where each person stands and the
/// call audio that follows. Every clone is the same one, so a running call changes at once.
#[derive(Debug, Clone, Default)]
pub struct VoicePlaces(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    on: AtomicBool,
    /// Matrix user id -> place. Whoever is missing is in the middle.
    places: Mutex<HashMap<String, f32>>,
}

impl VoicePlaces {
    pub fn turn(&self, on: bool) {
        self.0.on.store(on, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_on(&self) -> bool {
        self.0.on.load(Ordering::Relaxed)
    }

    /// Everyone's place from now on: -1 is the far left, 0 the middle and 1 the far right.
    pub fn place(&self, places: impl IntoIterator<Item = (String, f32)>) {
        let mut kept = self.places();
        kept.clear();
        kept.extend(places);
    }

    /// The place `user_id` is heard from now.
    #[must_use]
    pub fn of(&self, user_id: &str) -> f32 {
        if !self.is_on() {
            return 0.0;
        }
        let place = self.places().get(user_id).copied().unwrap_or_default();
        if place.is_finite() { place.clamp(-1.0, 1.0) } else { 0.0 }
    }

    fn places(&self) -> MutexGuard<'_, HashMap<String, f32>> {
        self.0.places.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "the values are given back as they came")]
mod tests {
    use super::*;

    #[test]
    fn places_count_only_while_on_and_a_stranger_is_in_the_middle() {
        let places = VoicePlaces::default();
        let same = places.clone();
        same.place([("@a:x".to_owned(), -0.5)]);
        assert_eq!(places.of("@a:x"), 0.0);
        places.turn(true);
        assert_eq!(places.of("@a:x"), -0.5);
        assert_eq!(places.of("@b:x"), 0.0);
        places.place([("@b:x".to_owned(), 7.0), ("@c:x".to_owned(), f32::NAN)]);
        assert_eq!(places.of("@a:x"), 0.0, "each telling replaces the one before");
        assert_eq!(places.of("@b:x"), 1.0);
        assert_eq!(places.of("@c:x"), 0.0);
    }
}
