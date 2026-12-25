//! A locked call: only the people let in hear and see each other (spec 021 B27).
//!
//! No Matrix spec has one, so it is a state event of our own, under an empty state key, that
//! other clients ignore. The room's power levels say who may write it, and the homeserver
//! holds everybody to them. It hides the call from those who wait because each device keeps
//! its key from them; it does not keep them off the media server.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::namespace::extension_name;

/// Who is let into a locked call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallLock {
    /// User ids.
    admitted: BTreeSet<String>,
    /// When the devices that were in the call joined it, as their memberships say. Once all of
    /// those joins are over, so is the call that was locked.
    joins: BTreeSet<u64>,
}

impl CallLock {
    #[must_use]
    pub const fn new(admitted: BTreeSet<String>, joins: BTreeSet<u64>) -> Self {
        Self { admitted, joins }
    }

    /// The lock a state event's content carries; `None` for an open call, or for content that
    /// cannot be read.
    #[must_use]
    pub fn of(content: &Value) -> Option<Self> {
        let list = |name| content.get(name).and_then(Value::as_array);
        let admitted = list("admitted")?.iter();
        let joins = list("joins")?.iter();
        Some(Self {
            admitted: admitted
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect(),
            joins: joins.filter_map(Value::as_u64).collect(),
        })
    }

    /// The content, as [`Self::of`] reads it.
    #[must_use]
    pub fn to_content(&self) -> Value {
        json!({ "admitted": self.admitted, "joins": self.joins })
    }

    #[must_use]
    pub fn admits(&self, user_id: &str) -> bool {
        self.admitted.contains(user_id)
    }

    #[must_use]
    pub const fn admitted(&self) -> &BTreeSet<String> {
        &self.admitted
    }

    /// Whether it is about the call that these joins make up, and not about an earlier one.
    #[must_use]
    pub fn is_about(&self, joins: &BTreeSet<u64>) -> bool {
        !self.joins.is_disjoint(joins)
    }
}

/// The content that opens a call again.
#[must_use]
pub fn open_content() -> Value {
    json!({})
}

/// The type of the state event that holds a [`CallLock`].
#[must_use]
pub fn event_type() -> String {
    extension_name("call_lock")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock() -> CallLock {
        CallLock::new(["@amy:x".to_owned()].into(), [7, 9].into())
    }

    #[test]
    fn a_lock_reads_back_as_it_was_written() {
        assert_eq!(CallLock::of(&lock().to_content()), Some(lock()));
        assert!(lock().admits("@amy:x"));
        assert!(!lock().admits("@bob:x"));
    }

    #[test]
    fn an_open_call_or_content_of_another_shape_is_no_lock() {
        for content in [
            open_content(),
            Value::Null,
            json!({ "admitted": ["@amy:x"] }),
            json!({ "admitted": "@amy:x", "joins": [7] }),
        ] {
            assert_eq!(CallLock::of(&content), None);
        }
    }

    #[test]
    fn it_ends_with_the_joins_it_was_made_for() {
        assert!(lock().is_about(&[9, 11].into()));
        assert!(!lock().is_about(&[11].into()));
        assert!(!lock().is_about(&BTreeSet::new()));
    }
}
