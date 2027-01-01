//! When the system's question to the person, whether the app may use something, is answered.
//!
//! Only an activity written in Java is told the answer, and the app has none of its own. What
//! it can see is whether the permission is there, and whether its window has the focus: the
//! question takes the focus and gives it back.

use std::time::Duration;

/// How long the question may take to appear. Android shows none when the person has refused for
/// good, and then the focus never goes.
const APPEARS_WITHIN: Duration = Duration::from_secs(2);

/// How long to wait for an answer: what asked, a call being joined perhaps, waits with it.
const ANSWERED_WITHIN: Duration = Duration::from_secs(60);

/// A question put to the person.
#[derive(Debug, Default)]
pub struct Question {
    appeared: bool,
}

impl Question {
    /// The answer, if there is one `waited` after asking. No answer in time is a refusal, for now:
    /// the next try finds the permission if the person gives it later.
    pub fn answer(&mut self, allowed: bool, focused: bool, waited: Duration) -> Option<bool> {
        if allowed {
            return Some(true);
        }
        self.appeared |= !focused;
        let over = if self.appeared {
            focused
        } else {
            waited >= APPEARS_WITHIN
        };
        (over || waited >= ANSWERED_WITHIN).then_some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(200);

    #[test]
    fn a_question_that_has_not_appeared_yet_is_waited_for() {
        assert_eq!(Question::default().answer(false, true, SOON), None);
    }

    #[test]
    fn a_question_on_the_screen_is_waited_for() {
        let mut question = Question::default();
        assert_eq!(question.answer(false, false, SOON), None);
        assert_eq!(question.answer(false, false, APPEARS_WITHIN), None);
    }

    #[test]
    fn allowing_is_a_yes_even_before_the_focus_is_back() {
        let mut question = Question::default();
        assert_eq!(question.answer(false, false, SOON), None);
        assert_eq!(question.answer(true, false, SOON), Some(true));
    }

    #[test]
    fn the_focus_coming_back_without_the_permission_is_a_no() {
        let mut question = Question::default();
        assert_eq!(question.answer(false, false, SOON), None);
        assert_eq!(question.answer(false, true, SOON), Some(false));
    }

    #[test]
    fn a_question_that_never_appears_is_a_no() {
        let mut question = Question::default();
        assert_eq!(question.answer(false, true, APPEARS_WITHIN), Some(false));
    }

    #[test]
    fn a_question_left_alone_is_a_no_in_the_end() {
        let mut question = Question::default();
        assert_eq!(question.answer(false, false, SOON), None);
        assert_eq!(question.answer(false, false, ANSWERED_WITHIN), Some(false));
    }
}
