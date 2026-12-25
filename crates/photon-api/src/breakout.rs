//! The breakout rooms of a call (spec 021 B25): its people in groups for a while, each of which
//! hears its own people alone.

use photon_text::tr;

use crate::calls::Call;
use crate::calls::Joined;
use crate::ids::UserId;
use crate::observable::Observable;
use crate::session::BoxFuture;

/// The fewest and the most groups a host can split a call into.
pub const FEWEST_GROUPS: usize = 2;
pub const MOST_GROUPS: usize = 8;

/// The groups of the call this device is in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BreakoutVm {
    /// The people of each group; none while everybody is together. Who is in none stays in the
    /// main room.
    pub groups: Vec<Vec<UserId>>,
    /// The group this user is in.
    pub mine: Option<usize>,
    /// This user may split the call, move people, and bring everybody back.
    pub hosting: bool,
    /// The minutes until everybody comes back, rounded up; `None` without an end.
    pub minutes_left: Option<u64>,
}

impl BreakoutVm {
    /// The call is split.
    #[must_use]
    pub const fn split(&self) -> bool {
        !self.groups.is_empty()
    }

    /// The group `user` is in, or `None` for the main room.
    #[must_use]
    pub fn group_of(&self, user: &UserId) -> Option<usize> {
        self.groups.iter().position(|group| group.contains(user))
    }

    /// Whether this user hears `user`.
    #[must_use]
    pub fn hears(&self, user: &UserId) -> bool {
        self.group_of(user) == self.mine
    }

    /// Whether this user sees `user` in the call: a host sees everybody, to move them.
    #[must_use]
    pub fn sees(&self, user: &UserId) -> bool {
        self.hosting || self.hears(user)
    }
}

/// What a group is called: "Group 1", or the main room.
#[must_use]
pub fn group_name(group: Option<usize>) -> String {
    group.map_or_else(
        || tr!("Main room").to_owned(),
        |group| tr!("Group {number}", number = group.saturating_add(1)),
    )
}

/// Splits a call into groups. A change shows at once, and goes back with a toast when the room
/// did not take it.
pub trait BreakoutApi: Sized {
    /// The groups of the call this device is in.
    fn breakout(&self) -> &Observable<BreakoutVm>;

    /// Put the others in the call in this many groups, at random, for as many minutes, or until
    /// they are brought back. This user stays in the main room.
    fn split_call(&self, call: &Call<Joined>, groups: usize, minutes: Option<u64>)
    -> BoxFuture<()>;

    /// Put `user` in this group, or in the main room.
    fn move_to_group(
        &self,
        call: &Call<Joined>,
        user: &UserId,
        group: Option<usize>,
    ) -> BoxFuture<()>;

    /// Bring everybody back together.
    fn end_groups(&self, call: &Call<Joined>) -> BoxFuture<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_hears_its_own_and_the_main_room_those_in_none() {
        let [amy, bob, cat, dan] = ["@amy:x", "@bob:x", "@cat:x", "@dan:x"].map(UserId::new);
        let mut vm = BreakoutVm {
            groups: vec![vec![amy.clone()], vec![bob.clone()]],
            mine: Some(0),
            hosting: false,
            minutes_left: None,
        };
        assert!(vm.hears(&amy) && !vm.hears(&bob) && !vm.hears(&cat));
        assert!(!vm.sees(&bob));
        vm.mine = None;
        vm.hosting = true;
        assert!(vm.hears(&cat) && vm.hears(&dan) && !vm.hears(&amy));
        assert!(vm.sees(&amy));
        assert_eq!(group_name(vm.group_of(&bob)), "Group 2");
        assert_eq!(group_name(None), "Main room");
    }

    #[test]
    fn everybody_hears_everybody_while_together() {
        let vm = BreakoutVm::default();
        assert!(!vm.split() && vm.hears(&UserId::new("@amy:x")));
    }
}
