//! Asking the homeserver for the presences of a list's people.
//!
//! Sliding sync carries no presence, so each person is a request of their own. They go a few at a
//! time, only while the user looks at the window, and less and less often to a server that tells
//! nothing: one with presence turned off answers every request, always the same.

use std::time::Duration;

use futures_util::StreamExt as _;
use photon_api::UserId;
use photon_client::SeenPresence;
use tokio::sync::watch;

use crate::client_port::ClientPortError;
use crate::client_port::ProfilesPort;

/// How many are asked for at once. A homeserver answers other requests, such as a message being
/// sent, only between these.
const AT_ONCE: usize = 4;

/// How often the wait before a refresh doubles, at most: a minute grows to 16.
const DOUBLINGS: u32 = 4;

/// A person asked about, and what the server said.
pub type Answer = (UserId, Result<SeenPresence, ClientPortError>);

/// Ask for the presence of each of `users`, [`AT_ONCE`] at a time. The answers come in any order.
pub async fn ask_presences<P: ProfilesPort>(port: P, users: Vec<UserId>) -> Vec<Answer> {
    // A port may start asking as soon as it is called, so it is called only as a place is free.
    futures_util::stream::iter(users)
        .map(move |user| {
            let ask = port.fetch_presence(user.as_str().to_owned());
            async move { (user, ask.await) }
        })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await
}

/// How long a list waits before it asks again, by what the last answers told.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Rounds in a row that told nothing.
    silent: u32,
}

impl Pace {
    /// A round of `answers` ended.
    pub fn heard(&mut self, answers: &[Answer]) {
        let told_nothing = |answer: &Answer| {
            matches!(
                answer.1,
                Ok(SeenPresence::NeverActive | SeenPresence::NotTold)
            )
        };
        if answers.is_empty() {
            return;
        }
        // A request that failed says nothing of the server, and the next may not fail.
        self.silent = if answers.iter().all(told_nothing) {
            self.silent.saturating_add(1)
        } else {
            0
        };
    }

    /// The wait before the next round, `every` as long as the server tells something.
    pub fn wait(self, every: Duration) -> Duration {
        every.saturating_mul(1 << self.silent.min(DOUBLINGS))
    }
}

/// Whether the user looks at the window the lists are in.
#[derive(Debug, Clone)]
pub struct Looking(watch::Sender<bool>);

impl Default for Looking {
    fn default() -> Self {
        Self(watch::Sender::new(true))
    }
}

impl Looking {
    pub fn set(&self, looking: bool) {
        self.0.send_replace(looking);
    }

    pub fn now(&self) -> bool {
        *self.0.borrow()
    }

    /// Wait until the user looks; at once when they do already.
    pub async fn wait(&self) {
        // Fails only once every sender is gone, and `self` is one.
        let _ = self.0.subscribe().wait_for(|looking| *looking).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: Duration = Duration::from_mins(1);

    fn answer(said: Result<SeenPresence, ClientPortError>) -> Answer {
        (UserId::new("@bob:example.org"), said)
    }

    fn after(rounds: &[&[Answer]]) -> Duration {
        let mut pace = Pace::default();
        for round in rounds {
            pace.heard(round);
        }
        pace.wait(EVERY)
    }

    #[test]
    fn a_server_that_tells_nothing_is_asked_less_and_less_often() {
        let silent = [
            answer(Ok(SeenPresence::NeverActive)),
            answer(Ok(SeenPresence::NotTold)),
        ];
        let minutes = |rounds| after(&vec![&silent[..]; rounds]).as_secs() / 60;
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 40].map(minutes),
            [1, 2, 4, 8, 16, 16, 16]
        );
    }

    #[test]
    fn one_answer_that_tells_something_brings_the_minute_back() {
        let silent = [answer(Ok(SeenPresence::NeverActive))];
        let told = [
            answer(Ok(SeenPresence::NeverActive)),
            answer(Ok(SeenPresence::Offline)),
        ];
        assert_eq!(after(&[&silent, &silent, &told]), EVERY);
    }

    #[test]
    fn a_failed_request_and_an_empty_list_say_nothing_of_the_server() {
        let failed = [answer(Err(ClientPortError::NotSignedIn))];
        assert_eq!(after(&[&failed, &failed]), EVERY);
        assert_eq!(after(&[&[], &[]]), EVERY);
    }
}
