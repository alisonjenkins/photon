//! The open member list, served through `MembersApi` (spec 018 US2).
//!
//! Opening a list publishes it at once, loading, and the room's members arrive and fill it
//! in, grouped by role. Each open bumps a generation, so an answer for a list that was closed
//! or replaced is dropped.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use elementium_client::RoomMember;
use photon_api::members::{MemberGroup, MemberGroupVm, MemberRow, MembersVm};
use photon_api::{Observable, RoomId, UserId};

use crate::client_port::ClientPortError;
use crate::profile::{Role, role};
use crate::request_ui_wake;

/// The open member list.
#[derive(Debug)]
pub struct MembersShared {
    vm: Observable<Option<MembersVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<MembersVm>,
    open_generation: u64,
}

impl Default for MembersShared {
    fn default() -> Self {
        Self::new()
    }
}

impl MembersShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<MembersVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open `room`'s list, replacing any open list, and publish it loading. Returns the
    /// generation its members are read for.
    pub fn open(&self, room: RoomId) -> u64 {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let list = MembersVm::opening(room);
        state.open = Some(list.clone());
        state.open_generation = generation;
        drop(state);
        self.vm.publish(Some(list));
        generation
    }

    /// The members of the list opened as `generation` arrived, or could not be read.
    pub fn arrived(
        &self,
        generation: u64,
        answer: Result<Vec<RoomMember>, ClientPortError>,
        own: &UserId,
    ) {
        let mut state = self.state();
        if state.open_generation != generation {
            return;
        }
        let Some(list) = state.open.as_mut() else {
            return;
        };
        list.loading = false;
        match answer {
            Ok(members) => {
                let groups = group(members, own);
                list.count = groups.iter().map(|group| group.members.len()).sum();
                list.groups = groups.into();
                list.failed = false;
            }
            Err(error) => {
                tracing::debug!(%error, "members not read; the list shows what it has");
                list.failed = true;
            }
        }
        let list = list.clone();
        drop(state);
        self.vm.publish(Some(list));
    }

    /// Close the open list; answers still on their way for it are dropped.
    pub fn close(&self) {
        let mut state = self.state();
        state.open = None;
        state.open_generation = 0;
        drop(state);
        self.vm.publish(None);
    }
}

/// The group `power_level` lists a member under.
const fn group_of(power_level: i64) -> MemberGroup {
    match role(power_level, 0) {
        Some(Role::Admin) => MemberGroup::Admins,
        Some(Role::Moderator) => MemberGroup::Moderators,
        Some(Role::Custom(_)) | None => MemberGroup::Members,
    }
}

/// `members` in [`MemberGroup`] order, each group sorted by name ignoring case, then by
/// user id; empty groups left out.
fn group(members: Vec<RoomMember>, own: &UserId) -> Vec<MemberGroupVm> {
    let mut rows: Vec<(MemberGroup, String, MemberRow)> = members
        .into_iter()
        .map(|member| {
            let name = member
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(&member.user_id)
                .to_owned();
            let user = UserId::new(member.user_id.as_str());
            let row = MemberRow {
                is_me: &user == own,
                user,
                name: Arc::from(name.as_str()),
                avatar: member.avatar.as_deref().map(Arc::from),
            };
            (group_of(member.power_level), name.to_lowercase(), row)
        })
        .collect();
    rows.sort_by(|a, b| (a.0, &a.1, a.2.user.as_str()).cmp(&(b.0, &b.1, b.2.user.as_str())));
    let mut groups: Vec<MemberGroupVm> = Vec::new();
    let mut current: Option<(MemberGroup, Vec<MemberRow>)> = None;
    for (kind, _, row) in rows {
        match current.as_mut() {
            Some((open, members)) if *open == kind => members.push(row),
            _ => {
                if let Some((done, members)) = current.take() {
                    groups.push(MemberGroupVm {
                        group: done,
                        members: members.into(),
                    });
                }
                current = Some((kind, vec![row]));
            }
        }
    }
    if let Some((done, members)) = current {
        groups.push(MemberGroupVm {
            group: done,
            members: members.into(),
        });
    }
    groups
}

#[cfg(test)]
#[allow(
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;

    fn member(user_id: &str, name: Option<&str>, power_level: i64) -> RoomMember {
        RoomMember {
            user_id: user_id.to_owned(),
            display_name: name.map(ToOwned::to_owned),
            avatar: None,
            power_level,
        }
    }

    fn me() -> UserId {
        UserId::new("@me:example.org")
    }

    fn room() -> RoomId {
        RoomId::new("!room:example.org")
    }

    fn list(shared: &MembersShared) -> MembersVm {
        shared
            .vm()
            .snapshot()
            .as_ref()
            .clone()
            .unwrap_or_else(|| panic!("no list is open"))
    }

    fn names(group: &MemberGroupVm) -> Vec<&str> {
        group.members.iter().map(|row| row.name.as_ref()).collect()
    }

    #[test]
    fn a_list_opens_loading_and_fills_in_grouped_by_role() {
        let shared = MembersShared::new();
        let generation = shared.open(room());
        assert!(list(&shared).loading);

        shared.arrived(
            generation,
            Ok(vec![
                member("@zed:example.org", Some("zed"), 0),
                member("@ann:example.org", Some("Ann"), 50),
                member("@me:example.org", None, 0),
                member("@boss:example.org", Some("Boss"), i64::MAX),
                member("@bea:example.org", Some("Bea"), 100),
                member("@al:example.org", Some("  "), 10),
            ]),
            &me(),
        );

        let shown = list(&shared);
        assert!(!shown.loading);
        assert_eq!(shown.count, 6);
        let groups: Vec<_> = shown.groups.iter().map(|group| group.group).collect();
        assert_eq!(
            groups,
            [
                MemberGroup::Admins,
                MemberGroup::Moderators,
                MemberGroup::Members
            ]
        );
        assert_eq!(names(&shown.groups[0]), ["Bea", "Boss"]);
        assert_eq!(names(&shown.groups[1]), ["Ann"]);
        assert_eq!(
            names(&shown.groups[2]),
            ["@al:example.org", "@me:example.org", "zed"]
        );
        assert!(shown.groups[2].members[1].is_me);
    }

    #[test]
    fn a_failed_read_says_so_and_stops_loading() {
        let shared = MembersShared::new();
        let generation = shared.open(room());
        shared.arrived(generation, Err(ClientPortError::NotSignedIn), &me());
        let shown = list(&shared);
        assert!(shown.failed);
        assert!(!shown.loading);
    }

    #[test]
    fn an_answer_for_a_replaced_or_closed_list_is_dropped() {
        let shared = MembersShared::new();
        let first = shared.open(room());
        let second = shared.open(RoomId::new("!other:example.org"));
        shared.arrived(first, Ok(vec![member("@a:example.org", None, 0)]), &me());
        assert!(list(&shared).loading, "the first room's answer was drawn");

        shared.close();
        shared.arrived(second, Ok(vec![member("@a:example.org", None, 0)]), &me());
        assert!(shared.vm().snapshot().is_none());
    }
}
