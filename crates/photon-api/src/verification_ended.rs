//! Why a verification ended without success, and what to do next, in words for the user.

use photon_text::tr;

use crate::encryption::VerificationSession;

/// Why a verification was cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelReason {
    /// Someone pressed cancel.
    Pressed,
    /// It took too long.
    Timeout,
    /// Another session of the account answered it.
    AnsweredElsewhere,
    /// The emoji, numbers or keys of the two sides differ.
    Mismatch,
    /// The other side cannot verify the way that was picked.
    Unsupported,
    /// A message was missing, out of turn or broken, or the other side gave a reason nobody
    /// knows.
    OutOfStep,
}

/// What happened to `session`, cancelled `by_us` or by the other side for `reason`, then what
/// the user can do.
#[must_use]
pub fn cancelled_words(
    session: &VerificationSession,
    reason: CancelReason,
    by_us: bool,
) -> [String; 2] {
    let is_self = session.is_self;
    let who = if is_self {
        tr!("Your other session")
    } else {
        &session.other_user_id
    };
    let again = tr!("Start again when both sides are at hand.");
    let (happened, next) = match reason {
        CancelReason::Pressed if by_us => (tr!("You cancelled the verification.").to_owned(), again),
        CancelReason::Pressed => (tr!("{who} cancelled the verification.", who = who), again),
        CancelReason::Timeout => (
            tr!("The verification took too long, so it ended.").to_owned(),
            if is_self {
                tr!("Open the app on your other session first, then start again.")
            } else {
                tr!("Agree on a time with them, then start again.")
            },
        ),
        CancelReason::AnsweredElsewhere => (
            tr!("Another of your sessions answered this verification.").to_owned(),
            tr!("Finish it there. There is nothing to do here."),
        ),
        CancelReason::Mismatch if is_self => (
            tr!("The two sessions did not match, so nothing was verified.").to_owned(),
            tr!("Start again and compare with care. If they differ again, sign the other session out: it may not be yours."),
        ),
        CancelReason::Mismatch => (
            tr!("The two sides did not match, so {who} is not verified.", who = who),
            tr!("Start again and compare in person or on a call. If they differ again, someone may be reading your messages: share nothing secret."),
        ),
        CancelReason::Unsupported => (
            tr!("{who} cannot verify by comparing emoji.", who = who),
            tr!("Update the app there, or use another one, then start again."),
        ),
        CancelReason::OutOfStep => (
            tr!("The two sides lost track of each other, so nothing was verified.").to_owned(),
            tr!("Start again. If it keeps happening, restart the app on both sides first."),
        ),
    };
    [happened, next.to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encryption::VerificationState;

    const EVERY: [CancelReason; 6] = [
        CancelReason::Pressed,
        CancelReason::Timeout,
        CancelReason::AnsweredElsewhere,
        CancelReason::Mismatch,
        CancelReason::Unsupported,
        CancelReason::OutOfStep,
    ];

    fn with(is_self: bool) -> VerificationSession {
        VerificationSession {
            other_user_id: if is_self { "" } else { "@bob:example.org" }.to_owned(),
            we_started: true,
            is_self,
            state: VerificationState::Waiting,
        }
    }

    #[test]
    fn every_reason_says_what_happened_and_what_to_do() {
        for is_self in [true, false] {
            let mut said: Vec<_> = EVERY
                .iter()
                .map(|reason| cancelled_words(&with(is_self), *reason, false))
                .collect();
            assert!(said.iter().flatten().all(|line| line.ends_with('.')));
            said.sort();
            said.dedup();
            assert_eq!(said.len(), EVERY.len(), "two reasons say the same");
        }
    }

    #[test]
    fn who_cancelled_is_named() {
        let first = |is_self, by_us| {
            let [happened, _] = cancelled_words(&with(is_self), CancelReason::Pressed, by_us);
            happened
        };
        assert_eq!(first(false, true), "You cancelled the verification.");
        assert_eq!(
            first(false, false),
            "@bob:example.org cancelled the verification."
        );
        assert_eq!(
            first(true, false),
            "Your other session cancelled the verification."
        );
    }

    #[test]
    fn a_mismatch_with_someone_else_warns_about_secrets() {
        let [happened, next] = cancelled_words(&with(false), CancelReason::Mismatch, true);
        assert!(happened.contains("@bob:example.org is not verified"));
        assert!(next.contains("share nothing secret"));
    }
}
