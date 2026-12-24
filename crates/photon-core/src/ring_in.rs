//! Whom this user rang into the running call, served through `RingInApi` (spec 021 B19).

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::ring_in::{RingIn, RingInVm};
use photon_api::{Observable, UserId};
use photon_client::RINGS_FOR;

use crate::request_ui_wake;
use crate::runtime::{KeyClock, shared_clock};

pub struct RingInShared {
    vm: Observable<RingInVm>,
    clock: Mutex<Arc<dyn KeyClock + Send + Sync>>,
}

impl std::fmt::Debug for RingInShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingInShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl Default for RingInShared {
    fn default() -> Self {
        Self {
            vm: Observable::new(RingInVm::default(), request_ui_wake),
            clock: Mutex::new(shared_clock()),
        }
    }
}

impl RingInShared {
    pub const fn vm(&self) -> &Observable<RingInVm> {
        &self.vm
    }

    /// Time the ringing by `clock` from now on.
    pub fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        *self.clock.lock().unwrap_or_else(PoisonError::into_inner) = clock;
    }

    /// Whether `user` rings now.
    pub fn is_ringing(&self, user: &UserId) -> bool {
        let vm = self.vm.snapshot();
        vm.rung
            .iter()
            .any(|(of, ring)| of == user && *ring == RingIn::Ringing)
    }

    /// `user`'s ringing stands at `ring` now, or is over.
    pub fn set(&self, user: &UserId, now: Option<RingIn>) {
        let vm = self.vm.snapshot();
        let others = vm.rung.iter().filter(|(of, _)| of != user).cloned();
        let rung = others
            .chain(now.map(|ring| (user.clone(), ring)))
            .collect();
        self.vm.publish(RingInVm { rung });
    }

    /// Wait until a ringing that starts now is over.
    pub async fn ring_out(&self) {
        let clock = Arc::clone(&self.clock.lock().unwrap_or_else(PoisonError::into_inner));
        let rings_for = u64::try_from(RINGS_FOR.as_millis()).unwrap_or(u64::MAX);
        clock.sleep(rings_for).await;
    }
}
