//! Sessions that signed in to the account lately and that nobody has said are the user's.
//!
//! Someone who got hold of the account's password shows up here, so a GUI says it plainly and
//! offers the list of sessions ([`SessionsApi::open_sessions`]), where one is signed out.
//!
//! [`SessionsApi::open_sessions`]: crate::sessions::SessionsApi::open_sessions

use photon_text::tr;
use std::sync::Arc;

use crate::DeviceId;

/// A session of the account that is new to this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    pub device: DeviceId,
    /// What it calls itself, cut short, or its id. Whoever signed in chose the name.
    pub name: Arc<str>,
}

/// What a GUI says about `sessions`; `None` when there are none.
#[must_use]
pub fn new_sessions_words(sessions: &[NewSession]) -> Option<String> {
    let (first, more) = sessions.split_first()?;
    let name = &first.name;
    Some(match more.len() {
        0 => tr!("New sign-in to your account: “{name}”. Was this you?", name = name),
        1 => tr!(
            "New sign-ins to your account: “{name}” and one more. Were both you?",
            name = name
        ),
        more => tr!(
            "New sign-ins to your account: “{name}” and {more} more. Were they all you?",
            name = name,
            more = more
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sessions(names: &[&str]) -> Vec<NewSession> {
        names
            .iter()
            .map(|name| NewSession {
                device: DeviceId::new(*name),
                name: Arc::from(*name),
            })
            .collect()
    }

    #[test]
    fn the_words_name_the_first_and_count_the_rest() {
        assert_eq!(new_sessions_words(&[]), None);
        let words = |names| new_sessions_words(&sessions(names)).unwrap_or_default();
        assert_eq!(
            words(&["Phone"]),
            "New sign-in to your account: “Phone”. Was this you?"
        );
        assert!(words(&["Phone", "B"]).contains("“Phone” and one more"));
        assert!(words(&["Phone", "B", "C"]).contains("“Phone” and 2 more"));
    }
}
