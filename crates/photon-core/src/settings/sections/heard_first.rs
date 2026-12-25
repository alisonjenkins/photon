//! Whom the user hears over the others in calls (spec 021 B32). Chosen on a person's tile, so
//! no page shows it.

use std::collections::BTreeSet;
use std::sync::Arc;

use photon_api::UserId;
use serde::{Deserialize, Serialize};

use super::calls::CallsPage;
use crate::call::heard_first::HeardFirst;
use crate::settings::{Setting, SettingsError};

/// The people, by user id.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptHeardFirst {
    pub(super) people: BTreeSet<String>,
}

impl Setting for KeptHeardFirst {
    const KEY: &'static str = "heard_first";
}

impl CallsPage {
    /// Whom every call plays over the others.
    pub(crate) const fn heard_first(&self) -> &Arc<HeardFirst> {
        &self.heard_first
    }

    /// Play `user` over the others from now on, or like them again.
    ///
    /// # Errors
    /// [`SettingsError`] when its file could not be written; the choice holds for this run.
    pub(crate) fn hear_first(&self, user: &UserId, first: bool) -> Result<(), SettingsError> {
        let mut people = self.heard_first.people();
        if first {
            people.insert(user.as_str().to_owned());
        } else {
            people.remove(user.as_str());
        }
        self.heard_first.set(people.clone());
        self.kept_in().set(&KeptHeardFirst { people }).map(|_| ())
    }
}
