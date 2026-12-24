//! Linking another device with a QR code, served through `LinkDeviceApi`.

use std::sync::{Arc, Mutex, PoisonError};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use photon_api::Observable;
use photon_api::link_device::{LinkDeviceVm, LinkFailure};
use photon_client::{LinkCommand, LinkStep};

use crate::client_port::{ClientPortError, LinkEnd};
use crate::sessions::is_web_page;
use crate::{qr, request_ui_wake};

/// The open card.
#[derive(Debug)]
pub struct LinkShared {
    vm: Observable<Option<LinkDeviceVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Bumped by each start and close, so what an older linking says is dropped.
    run: u64,
    card: Option<LinkDeviceVm>,
    /// Where the linking takes the user's answers; dropping it gives the linking up.
    answers: Option<UnboundedSender<LinkCommand>>,
    /// The web page that allows the new device.
    page: Option<Arc<str>>,
}

/// Which linking a step belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run(u64);

impl State {
    /// Forget the linking that runs, and give it up.
    fn reset(&mut self) {
        self.run = self.run.wrapping_add(1);
        self.answers = None;
        self.page = None;
    }
}

impl LinkShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<LinkDeviceVm>> {
        &self.vm
    }

    /// Change the state, and publish the card if that changed it. The state stays locked until
    /// then: the linking and the GUI change the card from different threads, and the older of
    /// two changes must not come out last.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let before = state.card.clone();
        let changed = change(&mut state);
        if state.card != before {
            self.vm.publish(state.card.clone());
        }
        drop(state);
        changed
    }

    /// Open the card for a new linking, which reads the user's answers from the receiver.
    pub fn start(&self) -> (Run, UnboundedReceiver<LinkCommand>) {
        let (answers, taken) = unbounded();
        let run = self.change(|state| {
            state.reset();
            state.answers = Some(answers);
            state.card = Some(LinkDeviceVm::Starting);
            Run(state.run)
        });
        (run, taken)
    }

    /// The linking `run` came to `step`.
    pub fn step(&self, run: Run, step: LinkStep) {
        self.change(|state| {
            if state.run != run.0 {
                return;
            }
            let card = match step {
                LinkStep::Code(bytes) => qr::picture(&bytes).map(LinkDeviceVm::Scan),
                LinkStep::Scanned => Some(LinkDeviceVm::Digits),
                LinkStep::Allow(page) if is_web_page(&page) => {
                    state.page = Some(Arc::from(page));
                    Some(LinkDeviceVm::Allow)
                }
                LinkStep::Allow(_) => {
                    tracing::warn!("the page that allows a new device is not a web address");
                    None
                }
                LinkStep::SendingKeys => Some(LinkDeviceVm::SendingKeys),
            };
            state.card = Some(card.unwrap_or_else(|| {
                state.reset();
                LinkDeviceVm::Failed(LinkFailure::Other)
            }));
        });
    }

    /// The linking `run` ended.
    pub fn ended(&self, run: Run, answer: Result<LinkEnd, ClientPortError>) {
        self.change(|state| {
            if state.run != run.0 {
                return;
            }
            state.reset();
            state.card = Some(match answer {
                Ok(LinkEnd::Linked) => LinkDeviceVm::Done,
                Ok(LinkEnd::NotLinked(failure)) => LinkDeviceVm::Failed(failure),
                Err(error) => {
                    tracing::warn!(%error, "device not linked");
                    LinkDeviceVm::Failed(LinkFailure::Other)
                }
            });
        });
    }

    /// Send the digits `typed`; `false` when they are not two, or none are asked for.
    pub fn digits(&self, typed: &str) -> bool {
        let Some(digits) = two_digits(typed) else {
            return false;
        };
        self.change(|state| {
            let asked = state.card == Some(LinkDeviceVm::Digits);
            let sent = asked && state.answer(LinkCommand::Digits(digits));
            if sent {
                state.card = Some(LinkDeviceVm::Checking);
            }
            sent
        })
    }

    /// The page that allows the new device, which the GUI opens now.
    pub fn allow(&self) -> Option<Arc<str>> {
        self.change(|state| {
            let page = state.page.clone()?;
            // The page can be opened again while the new device waits for it.
            if state.card == Some(LinkDeviceVm::Allow) {
                if !state.answer(LinkCommand::PageOpened) {
                    return None;
                }
                state.card = Some(LinkDeviceVm::Allowing);
            }
            Some(page)
        })
    }

    /// Close the card, and give up the linking that runs.
    pub fn close(&self) {
        self.change(|state| {
            if state.card.take().is_some() {
                state.reset();
            }
        });
    }
}

impl State {
    fn answer(&self, command: LinkCommand) -> bool {
        self.answers
            .as_ref()
            .is_some_and(|answers| answers.unbounded_send(command).is_ok())
    }
}

/// The number that `typed`, two digits with or without spaces around them, stands for.
pub fn two_digits(typed: &str) -> Option<u8> {
    let typed = typed.trim();
    let digits = typed.len() == 2 && typed.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| typed.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_digits_are_sent() {
        assert_eq!(two_digits("07"), Some(7));
        assert_eq!(two_digits(" 42 "), Some(42));
        for typed in ["", "7", "123", "+7", "4a", "٤٢"] {
            assert_eq!(two_digits(typed), None, "{typed}");
        }
    }
}
