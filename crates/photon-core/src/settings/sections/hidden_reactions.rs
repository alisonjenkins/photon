//! Whose emoji the user does not see in calls. Chosen on a person's tile, so no page shows it.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::settings::Setting;

/// The people, by user id.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HiddenReactions {
    pub people: BTreeSet<String>,
}

impl Setting for HiddenReactions {
    const KEY: &'static str = "hidden_call_reactions";
}
