//! The open member list, served through `MembersApi` (spec 018 US2).
//!
//! Opening a list publishes it at once, loading, and the room's members arrive and fill it
//! in, grouped by role, with the bots that keep the room going apart from the people. Each open bumps a generation, so an answer for a list that was closed
//! or replaced is dropped. Once the members are in, the first [`PRESENCE_LIMIT`] of them, in
//! list order, have their presence asked for, and again once a minute while the list is open.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_client::{Moderation, RoomMember};
use photon_api::members::{MemberGroup, MemberGroupVm, MemberRow, MembersVm};
use photon_api::profiles::Presence;
use photon_api::{Observable, RoomId, UserId};

use crate::client_port::ClientPortError;
use crate::presence_asks::{Answer, Pace};
use crate::profile::{Role, role};
use crate::profiles::{PRESENCE_REFRESH, presence_of};
use crate::request_ui_wake;

/// How many members, from the top of the list, have their presence asked for. Each is one
/// request to the server, so a big room's list does not ask for everyone.
pub const PRESENCE_LIMIT: usize = 50;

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
    /// The bots of the room listed.
    bots: Vec<UserId>,
    /// The list whose presence refresh is on its way.
    refreshing: Option<u64>,
    /// How long a presence refresh waits; a minute unless a test says otherwise.
    refresh_every: Option<Duration>,
    pace: Pace,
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
        state.bots.clear();
        state.pace = Pace::default();
        drop(state);
        self.vm.publish(Some(list));
        generation
    }

    /// `bots` keep the room of the list opened as `generation` going, and are listed apart once its
    /// members arrive.
    pub fn bots_arrived(&self, generation: u64, bots: Vec<UserId>) {
        let mut state = self.state();
        if state.open_generation == generation {
            state.bots = bots;
        }
    }

    /// The members of the list opened as `generation` arrived, or could not be read. `others` are
    /// the people listed who are not in the room, each with the group to list them under.
    pub fn arrived(
        &self,
        generation: u64,
        answer: Result<Vec<RoomMember>, ClientPortError>,
        others: Vec<(MemberGroup, RoomMember)>,
        own: &UserId,
    ) {
        let mut state = self.state();
        if state.open_generation != generation {
            return;
        }
        let bots = std::mem::take(&mut state.bots);
        let Some(list) = state.open.as_mut() else {
            return;
        };
        list.loading = false;
        match answer {
            Ok(members) => {
                place(list, rows_of(members, &bots, others, own));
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

    /// The members of the open list `generation` whose presence to ask for: the first
    /// [`PRESENCE_LIMIT`] in list order, leaving out oneself. `None` once it is not open.
    pub fn presence_targets(&self, generation: u64) -> Option<Vec<UserId>> {
        let state = self.state();
        if state.open_generation != generation {
            return None;
        }
        let targets = state.open.as_ref().map(|list| {
            list.groups
                .iter()
                .filter(|group| group.group.is_joined())
                .flat_map(|group| group.members.iter())
                .filter(|row| !row.is_me)
                .take(PRESENCE_LIMIT)
                .map(|row| row.user.clone())
                .collect()
        });
        drop(state);
        targets
    }

    /// `moderation` was done to `user` in `room`: the open list, if it is that room's, says so
    /// at once.
    pub fn moderated(&self, room: &RoomId, user: &UserId, moderation: &Moderation) {
        let mut state = self.state();
        let Some(list) = state.open.as_mut().filter(|list| list.room == *room) else {
            return;
        };
        let to = match moderation {
            Moderation::Remove { .. } | Moderation::Unban => None,
            Moderation::Ban { .. } => Some(MemberGroup::Banned),
            Moderation::SetLevel(level) => Some(group_of(*level)),
            // Told as a level, once the list of timeouts says which.
            Moderation::TimeOut { .. } | Moderation::EndTimeout => return,
        };
        let rows = list
            .groups
            .iter()
            .flat_map(|group| group.members.iter().map(|row| (group.group, row.clone())))
            .filter_map(|(group, row)| {
                if row.user != *user {
                    return Some((group, row));
                }
                let presence = row.presence.filter(|_| to != Some(MemberGroup::Banned));
                // A bot stays one whatever its role.
                let to = to.map(|to| match group {
                    MemberGroup::Bots if to != MemberGroup::Banned => group,
                    _ => to,
                });
                to.map(|to| (to, MemberRow { presence, ..row }))
            })
            .collect();
        place(list, rows);
        let list = list.clone();
        drop(state);
        self.vm.publish(Some(list));
    }

    /// The presences asked for the list opened as `generation` arrived; one that could not
    /// be read shows none.
    pub fn presences_arrived(
        &self,
        generation: u64,
        answers: Vec<Answer>,
    ) {
        let mut state = self.state();
        if state.open_generation != generation {
            return;
        }
        state.pace.heard(&answers);
        let found: Vec<(UserId, Option<Presence>)> = answers
            .into_iter()
            .map(|(user, answer)| (user, answer.ok().and_then(presence_of)))
            .collect();
        let Some(list) = state.open.as_mut() else {
            return;
        };
        let mut changed = false;
        let rows = list
            .groups
            .iter()
            .flat_map(|group| group.members.iter().map(|row| (group.group, row.clone())))
            .map(|(group, mut row)| {
                let answer = found.iter().find(|(user, _)| *user == row.user);
                if let Some((_, presence)) = answer
                    && row.presence != *presence
                {
                    row.presence = *presence;
                    changed = true;
                }
                (group, row)
            })
            .collect();
        if !changed {
            return;
        }
        list.groups = group(rows).into();
        let list = list.clone();
        drop(state);
        self.vm.publish(Some(list));
    }

    /// Start a presence refresh for the open list, unless one is on its way. Returns the
    /// list's generation.
    pub fn start_refresh(&self) -> Option<u64> {
        let mut state = self.state();
        state.open.as_ref()?;
        let generation = state.open_generation;
        if state.refreshing == Some(generation) {
            return None;
        }
        state.refreshing = Some(generation);
        drop(state);
        Some(generation)
    }

    /// The refresh for `generation` ended.
    pub fn refresh_ended(&self, generation: u64) {
        let mut state = self.state();
        if state.refreshing == Some(generation) {
            state.refreshing = None;
        }
    }

    /// How long a presence refresh waits before it asks.
    pub fn refresh_every(&self) -> Duration {
        let state = self.state();
        let every = state.refresh_every.unwrap_or(PRESENCE_REFRESH);
        state.pace.wait(every)
    }

    /// Wait `every` before each presence refresh from now on.
    pub fn set_refresh_every(&self, every: Duration) {
        self.state().refresh_every = Some(every);
    }

    /// Close the open list if it is `room`'s.
    pub fn close_room(&self, room: &RoomId) {
        let open = self
            .state()
            .open
            .as_ref()
            .is_some_and(|list| list.room == *room);
        if open {
            self.close();
        }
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

/// A row for each of `members`, in the group their role puts them in or among the `bots`, and of `others`.
fn rows_of(
    members: Vec<RoomMember>,
    bots: &[UserId],
    others: Vec<(MemberGroup, RoomMember)>,
    own: &UserId,
) -> Vec<(MemberGroup, MemberRow)> {
    let row = |member: RoomMember| {
        let name = member
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&member.user_id);
        let user = UserId::new(member.user_id.as_str());
        MemberRow {
            is_me: &user == own,
            user,
            name: Arc::from(name),
            avatar: member.avatar.as_deref().map(Arc::from),
            presence: None,
        }
    };
    members
        .into_iter()
        .map(|member| {
            let role = group_of(member.power_level);
            let row = row(member);
            let is_bot = !row.is_me && bots.contains(&row.user);
            (if is_bot { MemberGroup::Bots } else { role }, row)
        })
        .chain(
            others
                .into_iter()
                .map(|(group, member)| (group, row(member))),
        )
        .collect()
}

/// Show `rows` in `list`, and count the people among them.
fn place(list: &mut MembersVm, rows: Vec<(MemberGroup, MemberRow)>) {
    let groups = group(rows);
    list.count = groups
        .iter()
        .filter(|group| group.group.is_joined())
        .map(|group| group.members.len())
        .sum();
    list.groups = groups.into();
}

/// Whether `row` is known to be there now, as the user is themselves.
const fn is_here(row: &MemberRow) -> bool {
    row.is_me || matches!(row.presence, Some(Presence::Online | Presence::Away | Presence::DoNotDisturb))
}

/// `rows` in [`MemberGroup`] order, in each group who is here first, then by name ignoring
/// case, then by user id; empty groups left out.
fn group(rows: Vec<(MemberGroup, MemberRow)>) -> Vec<MemberGroupVm> {
    let mut rows: Vec<(MemberGroup, String, MemberRow)> = rows
        .into_iter()
        .map(|(group, row)| (group, row.name.to_lowercase(), row))
        .collect();
    rows.sort_by_cached_key(|(group, name, row)| {
        (*group, !is_here(row), name.clone(), row.user.clone())
    });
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

/// Ends a member list's presence refresh when dropped, so a refresh future dropped before it
/// ends does not stop the next one from starting.
pub struct RefreshEnds {
    shared: Arc<MembersShared>,
    generation: u64,
}

impl RefreshEnds {
    pub const fn new(shared: Arc<MembersShared>, generation: u64) -> Self {
        Self { shared, generation }
    }
}

impl Drop for RefreshEnds {
    fn drop(&mut self) {
        self.shared.refresh_ended(self.generation);
    }
}

#[cfg(test)]
#[allow(
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use photon_client::SeenPresence;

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
            Vec::new(),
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
            ["@me:example.org", "@al:example.org", "zed"],
            "who is here comes first"
        );
        assert!(shown.groups[2].members[0].is_me);
    }

    #[test]
    fn the_invited_and_the_banned_are_listed_last_and_neither_counted_nor_asked_about() {
        let shared = MembersShared::new();
        let generation = shared.open(room());
        let members = vec![member("@bob:example.org", Some("Bob"), 0)];
        let others = vec![
            (MemberGroup::Banned, member("@al:example.org", Some("Al"), 0)),
            (MemberGroup::Invited, member("@cy:example.org", Some("Cy"), 0)),
        ];
        shared.arrived(generation, Ok(members), others, &me());
        let shown = list(&shared);
        assert_eq!(shown.count, 1);
        assert_eq!(shown.groups[1].group, MemberGroup::Invited);
        assert_eq!(names(&shown.groups[1]), ["Cy"]);
        assert_eq!(shown.groups[2].group, MemberGroup::Banned);
        assert_eq!(names(&shown.groups[2]), ["Al"]);
        assert_eq!(
            shared.presence_targets(generation),
            Some(vec![UserId::new("@bob:example.org")])
        );
    }

    #[test]
    fn a_rooms_bots_are_listed_apart_and_not_counted_whatever_their_role() {
        let shared = MembersShared::new();
        let generation = shared.open(room());
        let bot = UserId::new("@bridge:example.org");
        shared.bots_arrived(generation, vec![bot.clone(), me()]);
        let members = vec![
            member("@me:example.org", Some("Me"), 0),
            member("@bridge:example.org", Some("Bridge bot"), 100),
            member("@bob:example.org", Some("Bob"), 0),
        ];
        shared.arrived(generation, Ok(members), Vec::new(), &me());
        let groups = || -> Vec<_> {
            let shown = list(&shared);
            assert_eq!(shown.count, 2);
            shown.groups.iter().map(|group| (group.group, group.members.len())).collect()
        };
        let apart = [(MemberGroup::Members, 2), (MemberGroup::Bots, 1)];
        assert_eq!(groups(), apart);
        assert_eq!(
            shared.presence_targets(generation),
            Some(vec![UserId::new("@bob:example.org")])
        );
        shared.moderated(&room(), &bot, &Moderation::SetLevel(50));
        assert_eq!(groups(), apart);
        shared.moderated(&room(), &bot, &Moderation::Ban { reason: None });
        assert_eq!(groups(), [(MemberGroup::Members, 2), (MemberGroup::Banned, 1)]);
    }

    #[test]
    fn moderating_someone_moves_them_in_the_open_list_at_once() {
        let shared = MembersShared::new();
        let generation = shared.open(room());
        let members = vec![
            member("@me:example.org", Some("Me"), 100),
            member("@bob:example.org", Some("Bob"), 0),
        ];
        shared.arrived(generation, Ok(members), Vec::new(), &me());
        let bob = UserId::new("@bob:example.org");
        let groups = |shared: &MembersShared| {
            let shown = list(shared);
            let groups: Vec<_> = shown
                .groups
                .iter()
                .map(|group| (group.group, group.members.len()))
                .collect();
            (groups, shown.count)
        };
        let ban = Moderation::Ban { reason: None };

        shared.moderated(&RoomId::new("!other:example.org"), &bob, &ban);
        assert_eq!(names(&list(&shared).groups[1]), ["Bob"]);
        shared.moderated(&room(), &bob, &Moderation::SetLevel(100));
        assert_eq!(groups(&shared), (vec![(MemberGroup::Admins, 2)], 2));
        shared.moderated(&room(), &bob, &ban);
        assert_eq!(
            groups(&shared),
            (vec![(MemberGroup::Admins, 1), (MemberGroup::Banned, 1)], 1)
        );
        shared.moderated(&room(), &bob, &Moderation::Unban);
        assert_eq!(groups(&shared), (vec![(MemberGroup::Admins, 1)], 1));
    }

    #[test]
    fn presence_is_asked_for_the_top_of_the_list_leaving_out_oneself() {
        let shared = MembersShared::new();
        let generation = shared.open(room());
        let mut members: Vec<RoomMember> = (0..PRESENCE_LIMIT + 5)
            .map(|n| member(&format!("@user{n:03}:example.org"), None, 0))
            .collect();
        members.push(member("@me:example.org", None, 100));
        shared.arrived(generation, Ok(members), Vec::new(), &me());

        let targets = shared
            .presence_targets(generation)
            .unwrap_or_else(|| panic!("the list is open"));
        assert_eq!(targets.len(), PRESENCE_LIMIT);
        assert!(!targets.contains(&me()), "oneself is asked about");
        assert_eq!(targets[0].as_str(), "@user000:example.org");
        assert_eq!(shared.presence_targets(generation + 1), None);
    }

    #[test]
    fn presences_for_a_replaced_list_are_dropped_and_a_failed_one_shows_none() {
        let shared = MembersShared::new();
        let first = shared.open(room());
        shared.arrived(first, Ok(vec![member("@a:example.org", None, 0)]), Vec::new(), &me());
        let second = shared.open(room());
        shared.arrived(second, Ok(vec![member("@a:example.org", None, 0)]), Vec::new(), &me());
        let a = UserId::new("@a:example.org");

        shared.presences_arrived(first, vec![(a.clone(), Ok(SeenPresence::Online))]);
        assert_eq!(list(&shared).groups[0].members[0].presence, None);

        shared.presences_arrived(second, vec![(a.clone(), Ok(SeenPresence::Online))]);
        assert_eq!(
            list(&shared).groups[0].members[0].presence,
            Some(Presence::Online)
        );
        shared.presences_arrived(second, vec![(a, Err(ClientPortError::NotSignedIn))]);
        assert_eq!(list(&shared).groups[0].members[0].presence, None);
    }

    #[test]
    fn a_failed_read_says_so_and_stops_loading() {
        let shared = MembersShared::new();
        let generation = shared.open(room());
        shared.arrived(generation, Err(ClientPortError::NotSignedIn), Vec::new(), &me());
        let shown = list(&shared);
        assert!(shown.failed);
        assert!(!shown.loading);
    }

    #[test]
    fn an_answer_for_a_replaced_or_closed_list_is_dropped() {
        let shared = MembersShared::new();
        let first = shared.open(room());
        let second = shared.open(RoomId::new("!other:example.org"));
        shared.arrived(first, Ok(vec![member("@a:example.org", None, 0)]), Vec::new(), &me());
        assert!(list(&shared).loading, "the first room's answer was drawn");

        shared.close();
        shared.arrived(second, Ok(vec![member("@a:example.org", None, 0)]), Vec::new(), &me());
        assert!(shared.vm().snapshot().is_none());
    }
}
