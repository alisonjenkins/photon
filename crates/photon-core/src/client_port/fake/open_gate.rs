//! A gate a test closes on `open_room`, to make one open slower than another.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use crate::client_port::ClientPortError;

type Answer = Result<(), ClientPortError>;

/// One held open: the answer once the test gives it, and who to wake for it.
#[derive(Debug, Default)]
struct Slot {
    answer: Option<Answer>,
    waker: Option<Waker>,
}

#[derive(Debug, Default)]
struct Gate {
    held: bool,
    /// The opens that have no answer yet, oldest first.
    waiting: VecDeque<Arc<Mutex<Slot>>>,
}

/// While held, each `open_room` waits here. An `Ok` answer lets the open go on to open the
/// room; an `Err` ends it with that error.
#[derive(Debug, Clone, Default)]
pub struct OpenGate(Arc<Mutex<Gate>>);

impl OpenGate {
    fn gate(&self) -> std::sync::MutexGuard<'_, Gate> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn hold(&self) {
        self.gate().held = true;
    }

    /// How many opens wait for an answer.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.gate().waiting.len()
    }

    /// Answer the oldest waiting open. `false` when none waits.
    pub fn answer_oldest(&self, answer: Result<(), ClientPortError>) -> bool {
        let next = self.gate().waiting.pop_front();
        let Some(slot) = next else {
            return false;
        };
        let waker = {
            let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
            slot.answer = Some(answer);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        true
    }

    /// Join the queue when held; `None` when the gate is open.
    pub(super) fn enter(&self) -> Option<Waiting> {
        let mut gate = self.gate();
        if !gate.held {
            return None;
        }
        let slot = Arc::new(Mutex::new(Slot::default()));
        gate.waiting.push_back(Arc::clone(&slot));
        drop(gate);
        Some(Waiting(slot))
    }
}

/// Resolves with the answer the test gives this open.
#[derive(Debug)]
pub(super) struct Waiting(Arc<Mutex<Slot>>);

impl Future for Waiting {
    type Output = Answer;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Answer> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(answer) = slot.answer.take() {
            return Poll::Ready(answer);
        }
        slot.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}
