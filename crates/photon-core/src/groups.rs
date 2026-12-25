//! The groups of the person on the open card, served through `GroupsApi` (spec 021 B111).
//!
//! Each open bumps a generation, so an answer about someone who was closed or replaced is
//! dropped.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::groups::GROUP_NAME_CHARS;
use photon_api::groups::GroupsFailure;
use photon_api::groups::GroupsVm;
use photon_client::RoomGroups;

use crate::request_ui_wake;

#[derive(Debug)]
pub struct GroupsShared {
    vm: Observable<Option<GroupsVm>>,
    generation: Mutex<u64>,
}

/// A change to ask the homeserver for.
#[derive(Debug)]
pub struct Change {
    pub generation: u64,
    pub room: RoomId,
    pub user: UserId,
    pub name: String,
}

impl GroupsShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            generation: Mutex::new(0),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<GroupsVm>> {
        &self.vm
    }

    fn generation(&self) -> MutexGuard<'_, u64> {
        self.generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Show nobody. What is read from now on goes by the generation returned.
    pub fn close(&self) -> u64 {
        let mut generation = self.generation();
        *generation = generation.wrapping_add(1);
        if self.vm.snapshot().is_some() {
            self.vm.publish(None);
        }
        *generation
    }

    /// The groups of `room` are `groups`, asked for `user` in `generation`.
    pub fn read(&self, generation: u64, room: &RoomId, user: &UserId, groups: RoomGroups) {
        let current = self.generation();
        if *current != generation {
            return;
        }
        let may_change = groups.may_change;
        let (within, others): (Vec<_>, Vec<_>) = groups.groups.into_iter().partition(|group| {
            group.members.iter().any(|member| member == user.as_str())
        });
        let names = |groups: Vec<photon_client::Group>| -> Arc<[Arc<str>]> {
            groups.into_iter().map(|group| group.name.into()).collect()
        };
        self.vm.publish(Some(GroupsVm {
            room: room.clone(),
            user: user.clone(),
            within: names(within),
            others: names(others),
            may_change,
            busy: false,
            failure: None,
        }));
        drop(current);
    }

    /// A change of the group `name`, which is now under way; `None` when there is nothing to
    /// ask.
    pub fn change(&self, name: &str) -> Option<Change> {
        let generation = self.generation();
        let mut vm = (*self.vm.snapshot()).clone()?;
        if vm.busy || !vm.may_change {
            return None;
        }
        let name = written(name);
        vm.busy = name.is_some();
        vm.failure = name.is_none().then_some(GroupsFailure::Name);
        let change = name.map(|name| Change {
            generation: *generation,
            room: vm.room.clone(),
            user: vm.user.clone(),
            name,
        });
        self.vm.publish(Some(vm));
        drop(generation);
        change
    }

    /// The change was not made.
    pub fn failed(&self, change: &Change, failure: GroupsFailure) {
        let generation = self.generation();
        if *generation != change.generation {
            return;
        }
        if let Some(vm) = (*self.vm.snapshot()).clone() {
            self.vm.publish(Some(GroupsVm {
                busy: false,
                failure: Some(failure),
                ..vm
            }));
        }
        drop(generation);
    }
}

/// `typed` as a group's name; `None` when it cannot be one.
fn written(typed: &str) -> Option<String> {
    let words: Vec<&str> = typed.trim().trim_start_matches('@').split_whitespace().collect();
    let name = words.join(" ");
    let fits = !name.is_empty()
        && name.chars().count() <= GROUP_NAME_CHARS
        && !name.chars().any(char::is_control)
        && !name.eq_ignore_ascii_case("room");
    fits.then_some(name)
}

#[cfg(test)]
mod tests {
    use super::written;

    #[test]
    fn a_name_is_taken_without_its_sign_and_spare_blanks() {
        assert_eq!(written("  @Late  night "), Some("Late night".to_owned()));
    }

    #[test]
    fn a_name_that_says_nothing_or_everybody_is_refused() {
        for typed in ["", " @ ", "room", "@Room", &"x".repeat(33)] {
            assert_eq!(written(typed), None, "{typed:?}");
        }
    }
}
