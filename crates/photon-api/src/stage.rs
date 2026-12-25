//! The stage of a call (spec 021 B24): while a call has one, only its hosts and those they let
//! speak are heard.

use crate::calls::Call;
use crate::calls::Joined;
use crate::ids::UserId;
use crate::observable::Observable;
use crate::session::BoxFuture;

/// The stage of the call this device is in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageVm {
    /// The call has a stage. Without one everybody speaks.
    pub on: bool,
    /// This user may set one up, take it away, and say who speaks.
    pub hosting: bool,
    /// This user is on no stage that is there: they hear, and nobody hears them.
    pub listening: bool,
    /// The people let speak, sorted.
    pub invited: Vec<UserId>,
    /// The people who always speak, as they may change the stage, sorted.
    pub hosts: Vec<UserId>,
}

impl StageVm {
    /// What a host can do about `user`: let them speak (`true`), or have them listen (`false`).
    /// `None` where there is nothing to do.
    #[must_use]
    pub fn offer(&self, user: &UserId) -> Option<bool> {
        (self.on && self.hosting && !self.hosts.contains(user))
            .then(|| !self.invited.contains(user))
    }
}

/// Changes who is heard in a call. A change shows at once, and goes back with a toast when the
/// room did not take it.
pub trait StageApi: Sized {
    /// The stage of the call this device is in.
    fn stage(&self) -> &Observable<StageVm>;

    /// Give the call a stage, on which only its hosts speak at first, or take it away.
    fn set_stage(&self, call: &Call<Joined>, on: bool) -> BoxFuture<()>;

    /// Let `user` speak on the stage, or have them listen again.
    fn let_speak(&self, call: &Call<Joined>, user: &UserId, on: bool) -> BoxFuture<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_can_change_everybody_but_the_hosts_and_only_on_a_stage() {
        let [amy, bob, cat] = ["@amy:x", "@bob:x", "@cat:x"].map(UserId::new);
        let mut stage = StageVm {
            on: true,
            hosting: true,
            listening: false,
            invited: vec![bob.clone()],
            hosts: vec![amy.clone()],
        };
        assert_eq!(stage.offer(&amy), None);
        assert_eq!(stage.offer(&bob), Some(false));
        assert_eq!(stage.offer(&cat), Some(true));
        stage.hosting = false;
        assert_eq!(stage.offer(&cat), None);
        stage = StageVm {
            on: false,
            hosting: true,
            ..stage
        };
        assert_eq!(stage.offer(&cat), None);
    }
}
