//! Asking the user which screen or window to share, where the system has no picker of its own.
//!
//! Linux and the browser show a picker themselves. Windows lists its screens and windows but
//! leaves the choosing to the app. The capture backend calls [`SourceChooser::ask`] with that
//! list and awaits the answer; the UI shows [`SourceChooser::prompt`] and answers it with
//! [`choose`](SourceChooser::choose) or [`cancel`](SourceChooser::cancel). Both hold a clone of
//! the same chooser.

use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};

use futures_channel::oneshot;

use crate::{PickError, ShareSource, ui_wake};

/// What the user is being asked to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePrompt {
    /// Names this prompt in the answer, so that a late answer to an earlier one is ignored.
    pub id: u64,
    pub sources: Vec<ShareSource>,
}

/// The one question open at a time, shared by the backend that asks it and the UI.
#[derive(Debug, Clone, Default)]
pub struct SourceChooser {
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    last_id: u64,
    open: Option<Open>,
}

#[derive(Debug)]
struct Open {
    prompt: SourcePrompt,
    answer: oneshot::Sender<ShareSource>,
}

impl SourceChooser {
    /// Ask the user to choose one of `sources`.
    ///
    /// The prompt is open from this call until it is answered or the returned [`Choice`] is
    /// dropped. Asking again closes an earlier prompt, whose choice is then
    /// [`PickError::Cancelled`].
    #[must_use = "dropping the choice closes the prompt"]
    pub fn ask(&self, sources: Vec<ShareSource>) -> Choice {
        let (answer, chosen) = oneshot::channel();
        let mut state = self.lock();
        let id = state.last_id.wrapping_add(1);
        state.last_id = id;
        let prompt = SourcePrompt { id, sources };
        let replaced = state.open.replace(Open { prompt, answer });
        drop(state);
        tracing::debug!(
            prompt = id,
            replaced = replaced.is_some(),
            "share prompt opened"
        );
        ui_wake::request();
        Choice {
            chooser: self.clone(),
            id,
            chosen,
        }
    }

    /// The prompt to show, if one is open.
    #[must_use]
    pub fn prompt(&self) -> Option<SourcePrompt> {
        self.lock().open.as_ref().map(|open| open.prompt.clone())
    }

    /// Answer the prompt named `prompt_id` with one of its sources.
    ///
    /// Returns whether it was answered: an answer to a prompt that has closed, or with a
    /// source it did not offer, changes nothing.
    #[must_use]
    pub fn choose(&self, prompt_id: u64, source: &ShareSource) -> bool {
        let Some(open) = self.close(prompt_id, |prompt| prompt.sources.contains(source)) else {
            return false;
        };
        open.answer.send(source.clone()).is_ok()
    }

    /// Close the prompt named `prompt_id` without choosing.
    ///
    /// Returns whether it was open.
    #[must_use]
    pub fn cancel(&self, prompt_id: u64) -> bool {
        self.close(prompt_id, |_| true).is_some()
    }

    fn close(&self, prompt_id: u64, accepts: impl FnOnce(&SourcePrompt) -> bool) -> Option<Open> {
        let closed = self
            .lock()
            .open
            .take_if(|open| open.prompt.id == prompt_id && accepts(&open.prompt))?;
        tracing::debug!(prompt = prompt_id, "share prompt closed");
        ui_wake::request();
        Some(closed)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The user's answer, once they give one. Dropping it closes the prompt.
pub struct Choice {
    chooser: SourceChooser,
    id: u64,
    chosen: oneshot::Receiver<ShareSource>,
}

impl Future for Choice {
    type Output = Result<ShareSource, PickError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.chosen)
            .poll(context)
            .map(|chosen| chosen.map_err(|oneshot::Canceled| PickError::Cancelled))
    }
}

impl Drop for Choice {
    fn drop(&mut self) {
        let _ = self.chooser.cancel(self.id);
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt as _;

    use super::*;

    fn screen(id: &str) -> ShareSource {
        ShareSource::Monitor {
            id: format!("monitor-{id}"),
            name: format!("Screen {id}"),
        }
    }

    fn window(id: &str) -> ShareSource {
        ShareSource::Window {
            id: format!("window-{id}"),
            title: format!("Window {id}"),
        }
    }

    fn open_id(chooser: &SourceChooser) -> u64 {
        chooser.prompt().map_or(0, |prompt| prompt.id)
    }

    #[test]
    fn nothing_is_asked_at_first() {
        assert_eq!(SourceChooser::default().prompt(), None);
    }

    #[test]
    fn the_prompt_offers_the_sources_and_the_choice_is_the_answer() {
        let chooser = SourceChooser::default();
        let mut choice = chooser.ask(vec![screen("1"), window("2")]);
        let prompt = chooser.prompt();
        assert_eq!(
            prompt.map(|prompt| prompt.sources),
            Some(vec![screen("1"), window("2")])
        );
        assert!((&mut choice).now_or_never().is_none(), "not answered yet");

        assert!(chooser.choose(open_id(&chooser), &window("2")));

        assert_eq!(chooser.prompt(), None);
        assert!(matches!(choice.now_or_never(), Some(Ok(source)) if source == window("2")));
    }

    #[test]
    fn cancelling_the_prompt_cancels_the_choice() {
        let chooser = SourceChooser::default();
        let choice = chooser.ask(vec![screen("1")]);

        assert!(chooser.cancel(open_id(&chooser)));

        assert_eq!(chooser.prompt(), None);
        assert!(matches!(
            choice.now_or_never(),
            Some(Err(PickError::Cancelled))
        ));
    }

    #[test]
    fn dropping_the_choice_closes_the_prompt() {
        let chooser = SourceChooser::default();
        let choice = chooser.ask(vec![screen("1")]);
        assert!(chooser.prompt().is_some());

        drop(choice);

        assert_eq!(chooser.prompt(), None);
    }

    #[test]
    fn asking_again_cancels_the_first_choice_and_keeps_the_new_prompt() {
        let chooser = SourceChooser::default();
        let first = chooser.ask(vec![screen("1")]);
        let second = chooser.ask(vec![window("2")]);

        // Awaiting it drops it, which must not close the prompt that replaced it.
        assert!(matches!(
            first.now_or_never(),
            Some(Err(PickError::Cancelled))
        ));

        assert_eq!(
            chooser.prompt().map(|prompt| prompt.sources),
            Some(vec![window("2")])
        );
        assert!(chooser.choose(open_id(&chooser), &window("2")));
        assert!(matches!(second.now_or_never(), Some(Ok(_))));
    }

    #[test]
    fn a_late_answer_to_a_closed_prompt_is_ignored() {
        let chooser = SourceChooser::default();
        let first = chooser.ask(vec![screen("1")]);
        let first_id = open_id(&chooser);
        drop(first);
        let mut second = chooser.ask(vec![screen("1")]);

        assert!(!chooser.choose(first_id, &screen("1")));
        assert!(!chooser.cancel(first_id));

        assert!(chooser.prompt().is_some(), "the open prompt stays open");
        assert!((&mut second).now_or_never().is_none());
    }

    #[test]
    fn a_source_that_was_not_offered_is_ignored() {
        let chooser = SourceChooser::default();
        let mut choice = chooser.ask(vec![screen("1")]);

        assert!(!chooser.choose(open_id(&chooser), &screen("9")));

        assert!(chooser.prompt().is_some());
        assert!((&mut choice).now_or_never().is_none());
    }
}
