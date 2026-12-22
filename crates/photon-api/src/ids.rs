//! Identifier and unit newtypes: no bare `String` or `u64` crosses a contract.
//!
//! Ids are built only by the core, from the SDK's already-parsed ids, so a GUI cannot invent
//! one from a string. The constructors are behind feature `implementor`.

use std::fmt;
use std::sync::Arc;

macro_rules! id_newtype {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Arc<str>);

        impl $name {
            /// Wrap an id the core has already validated.
            #[cfg(any(test, feature = "implementor"))]
            #[must_use]
            pub fn new(id: impl Into<Arc<str>>) -> Self {
                Self(id.into())
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_newtype!(
    /// A Matrix room.
    RoomId
);
id_newtype!(
    /// A Matrix event.
    EventId
);
id_newtype!(
    /// A Matrix user.
    UserId
);
id_newtype!(
    /// One device of a user.
    DeviceId
);
id_newtype!(
    /// A message of the user's own that has not been sent, so has no [`EventId`] yet.
    UnsentId
);

/// The user and device that stand in for nobody, under one made-up name. A GUI may name them
/// too, so they do not need the `implementor` feature.
pub(crate) fn stand_ins(name: &'static str) -> (UserId, DeviceId) {
    (UserId(name.into()), DeviceId(name.into()))
}

/// Which text field a draft belongs to. The core owns draft text per field (R12).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DraftId {
    Composer(RoomId),
    /// The composer of a thread, apart from its room's.
    Thread {
        room: RoomId,
        root: EventId,
    },
    SignInHomeserver,
    SignInUsername,
    SearchQuery,
    CreateRoomName,
    CreateRoomTopic,
    StartDmUser,
}

/// A volume from 0 to 100 percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Volume(u8);

impl Volume {
    /// The loudest volume.
    pub const MAX: u8 = 100;

    /// A volume of `percent`, clamped to [`Volume::MAX`].
    #[must_use]
    pub const fn new(percent: u8) -> Self {
        Self(if percent > Self::MAX {
            Self::MAX
        } else {
            percent
        })
    }

    #[must_use]
    pub const fn percent(self) -> u8 {
        self.0
    }
}

/// A duration in whole milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Millis(pub u64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_clamps_to_one_hundred() {
        assert_eq!(Volume::new(101).percent(), 100);
        assert_eq!(Volume::new(255).percent(), 100);
        assert_eq!(Volume::new(100).percent(), 100);
        assert_eq!(Volume::new(0).percent(), 0);
        assert_eq!(Volume::new(37).percent(), 37);
    }

    #[test]
    fn ids_compare_by_text() {
        let room = RoomId::new("!a:example.org");
        assert_eq!(room, RoomId::new("!a:example.org"));
        assert_ne!(room, RoomId::new("!b:example.org"));
        assert_eq!(room.as_str(), "!a:example.org");
        assert_eq!(room.to_string(), "!a:example.org");
        assert_eq!(format!("{room:?}"), "RoomId(!a:example.org)");
    }

    #[test]
    fn cloning_an_id_shares_the_text() {
        let user = UserId::new("@a:example.org");
        let copy = user.clone();
        assert!(std::ptr::eq(user.as_str(), copy.as_str()));
    }

    #[test]
    fn draft_ids_for_different_rooms_differ() {
        assert_ne!(
            DraftId::Composer(RoomId::new("!a:x")),
            DraftId::Composer(RoomId::new("!b:x"))
        );
    }
}
