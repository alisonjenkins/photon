//! Signing this window in with a phone, served through `PhoneSignInApi`.

use std::sync::{Mutex, PoisonError};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use photon_api::Observable;
use photon_api::phone_sign_in::PhoneSignInVm;
use photon_client::PhoneStep;

use crate::link_device::two_digits;
use crate::{qr, request_ui_wake};

/// The sign-in under way.
#[derive(Debug)]
pub struct PhoneShared {
    vm: Observable<Option<PhoneSignInVm>>,
    /// Where the sign-in takes the user's digits; dropping it gives the sign-in up. Only one
    /// runs at a time, as it holds the signed-out session.
    digits: Mutex<Option<UnboundedSender<u8>>>,
}

impl PhoneShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            digits: Mutex::new(None),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<PhoneSignInVm>> {
        &self.vm
    }

    /// Start a sign-in, which reads the user's digits from the receiver.
    pub fn start(&self) -> UnboundedReceiver<u8> {
        let (digits, taken) = unbounded();
        let mut held = self.digits.lock().unwrap_or_else(PoisonError::into_inner);
        *held = Some(digits);
        self.vm.publish(Some(PhoneSignInVm::Starting));
        drop(held);
        taken
    }

    /// The sign-in came to `step`. One that was given up shows nothing more.
    pub fn step(&self, step: PhoneStep) {
        let mut held = self.digits.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_some() {
            let shown = match step {
                PhoneStep::Code(bytes) => qr::picture(&bytes).map(PhoneSignInVm::Scan),
                PhoneStep::Scanned => Some(PhoneSignInVm::Digits),
                PhoneStep::Allow(code) => Some(PhoneSignInVm::Allow { code: code.into() }),
                PhoneStep::TakingKeys => Some(PhoneSignInVm::TakingKeys),
            };
            if shown.is_none() {
                tracing::warn!("the code does not fit in a picture; giving the sign-in up");
                *held = None;
            }
            self.vm.publish(shown);
        }
        drop(held);
    }

    /// Send the digits `typed`; `false` when they are not two, or none are asked for.
    pub fn send(&self, typed: &str) -> bool {
        let Some(digits) = two_digits(typed) else {
            return false;
        };
        let held = self.digits.lock().unwrap_or_else(PoisonError::into_inner);
        let asked = matches!(*self.vm.snapshot(), Some(PhoneSignInVm::Digits));
        let sent = asked
            && held
                .as_ref()
                .is_some_and(|held| held.unbounded_send(digits).is_ok());
        if sent {
            self.vm.publish(Some(PhoneSignInVm::Checking));
        }
        drop(held);
        sent
    }

    /// The sign-in ended, or the user gives it up. Whether one ran.
    pub fn end(&self) -> bool {
        let mut held = self.digits.lock().unwrap_or_else(PoisonError::into_inner);
        let ran = held.take().is_some();
        if ran {
            self.vm.publish(None);
        }
        drop(held);
        ran
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_that_was_given_up_shows_nothing_more() {
        let shared = PhoneShared::new();
        let _digits = shared.start();
        shared.step(PhoneStep::Scanned);
        assert!(shared.end());
        shared.step(PhoneStep::TakingKeys);
        assert_eq!(*shared.vm().snapshot(), None);
        assert!(!shared.end(), "it ended twice");
    }

    #[test]
    fn a_code_too_long_for_a_picture_ends_it() {
        let shared = PhoneShared::new();
        let mut digits = shared.start();
        shared.step(PhoneStep::Code(vec![7; 4000]));
        assert_eq!(*shared.vm().snapshot(), None);
        assert!(digits.try_recv().is_err_and(|gone| gone.is_closed()));
    }
}
