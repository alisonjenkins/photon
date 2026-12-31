//! Which screen shares of the call this client already asked to receive.

use photon_api::UserId;
use photon_api::share::RemoteShareVm;

/// Remembers the people whose running share was asked for, so each share is asked for once.
#[derive(Debug, Default)]
pub struct WatchedShares(Vec<UserId>);

impl WatchedShares {
    /// The people who started sharing since the last call. Someone who stopped is forgotten, so
    /// their next share counts as a new one.
    pub fn started(&mut self, shares: &[RemoteShareVm]) -> Vec<UserId> {
        let started = shares
            .iter()
            .map(|share| share.user.clone())
            .filter(|user| !self.0.contains(user))
            .collect();
        self.0 = shares.iter().map(|share| share.user.clone()).collect();
        started
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(user: &str) -> RemoteShareVm {
        RemoteShareVm {
            user: UserId::new(user),
            watching: false,
            sound_only: false,
        }
    }

    #[test]
    fn a_running_share_is_asked_for_once() {
        let mut watched = WatchedShares::default();
        let ann = share("@ann:x");
        let bob = share("@bob:x");
        assert_eq!(watched.started(&[]), []);
        assert_eq!(
            watched.started(std::slice::from_ref(&ann)),
            std::slice::from_ref(&ann.user)
        );
        assert_eq!(watched.started(&[ann, bob.clone()]), [bob.user]);
    }

    #[test]
    fn a_share_after_a_stopped_one_is_asked_for_again() {
        let mut watched = WatchedShares::default();
        let ann = share("@ann:x");
        watched.started(std::slice::from_ref(&ann));
        watched.started(&[]);
        assert_eq!(
            watched.started(std::slice::from_ref(&ann)),
            std::slice::from_ref(&ann.user)
        );
    }
}
