//! The Bevy mirror of a setting the core owns.
//!
//! The setting's type and its page live in photon-core, which names no Bevy. [`Mirror`] makes
//! one a resource, so the systems that watch `Res<T>` and the store's load and save systems
//! work on it as they did when the type was defined here. It reads and writes the same file
//! as the bare value, so a saved choice carries over.

use std::ops::{Deref, DerefMut};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::Setting;

/// `T` as a Bevy resource.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mirror<T: Send + Sync + 'static>(pub T);

impl<T: Send + Sync + 'static> Deref for Mirror<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Send + Sync + 'static> DerefMut for Mirror<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Setting> Setting for Mirror<T> {
    const KEY: &'static str = T::KEY;

    fn sanitised(self) -> Self {
        Self(self.0.sanitised())
    }
}

#[cfg(test)]
mod tests {
    use photon_core::settings::sections::notifications::NotificationPrefs;

    use super::*;

    #[test]
    fn the_mirror_reads_and_writes_the_same_file_as_the_bare_value() {
        let bare = serde_json::to_string(&NotificationPrefs { desktop: false });
        let mirrored = serde_json::to_string(&Mirror(NotificationPrefs { desktop: false }));
        assert_eq!(bare.ok(), mirrored.ok());
        assert_eq!(
            <Mirror<NotificationPrefs> as Setting>::KEY,
            NotificationPrefs::KEY
        );
    }
}
