//! Choosing the screen or window to share, where the system has no picker of its own (spec 008).
//!
//! Linux and the browser show their own picker, and then there is never a question here.

/// Whether a [`ShareChoice`] is a whole screen or one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareChoiceKind {
    Screen,
    Window,
}

/// One screen or window the user can share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareChoice {
    /// Names it in the answer; no two choices of a question have the same.
    pub id: String,
    pub kind: ShareChoiceKind,
    pub title: String,
}

/// The question to put to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareQuestion {
    /// Names the question in the answer, so that a late answer to an earlier one does nothing.
    pub id: u64,
    pub choices: Vec<ShareChoice>,
}

/// What the core offers for choosing what to share.
pub trait SharePickerApi: Sized {
    /// The question to show now, if there is one. A share or a video of the screen waits for
    /// its answer. The core asks for a redraw when it comes or goes.
    fn share_question(&self) -> Option<ShareQuestion>;

    /// Answer question `question` with the choice named `choice`.
    fn choose_share(&self, question: u64, choice: &str);

    /// Close question `question` and share nothing.
    fn cancel_share_question(&self, question: u64);
}
