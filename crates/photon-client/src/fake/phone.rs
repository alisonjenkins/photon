//! Signing in with a phone in the fake: a phone that scans the code when the test says so.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_channel::oneshot;
use futures_util::StreamExt as _;
use futures_util::future::{Either, select};

use super::{FakeClient, FakeError, FakeSession, Operation};
use crate::{AuthKind, PhoneSignInError, PhoneStep};

/// The digits the fake phone shows.
pub const PHONE_DIGITS: u8 = 42;
/// The code the page on the fake phone shows.
pub const PHONE_CODE: &str = "N32YVC";

impl FakeClient {
    /// The phone goes on: it scans the code on show, or the user allows this device on it.
    /// `false` when no sign-in waits for it.
    #[must_use]
    pub fn sign_in_phone_goes_on(&self) -> bool {
        let phone = self.state().phone.take();
        phone.is_some_and(|phone| phone.send(()).is_ok())
    }

    /// Send `step`, and wait for the phone. Whether it went on before the user gave up.
    async fn at_phone(
        &self,
        steps: &UnboundedSender<PhoneStep>,
        step: PhoneStep,
        digits: &mut UnboundedReceiver<u8>,
    ) -> bool {
        let (phone, went_on) = oneshot::channel();
        self.state().phone = Some(phone);
        let _ = steps.unbounded_send(step);
        matches!(
            select(went_on, digits.next()).await,
            Either::Left((Ok(()), _))
        )
    }

    /// Sign in with the fake phone, as [`crate::sign_in_with_phone`] would.
    ///
    /// # Errors
    /// The scripted failure.
    pub async fn sign_in_with_phone(
        &self,
        steps: UnboundedSender<PhoneStep>,
        mut digits: UnboundedReceiver<u8>,
    ) -> Result<Result<FakeSession, PhoneSignInError>, FakeError> {
        Self::check(&mut self.state(), Operation::SignInPhone)?;
        let code = PhoneStep::Code(b"photon".to_vec());
        if !self.at_phone(&steps, code, &mut digits).await {
            return Ok(Err(PhoneSignInError::Cancelled));
        }
        let _ = steps.unbounded_send(PhoneStep::Scanned);
        match digits.next().await {
            Some(PHONE_DIGITS) => {}
            Some(_) => return Ok(Err(PhoneSignInError::WrongDigits)),
            None => return Ok(Err(PhoneSignInError::Cancelled)),
        }
        let allow = PhoneStep::Allow(PHONE_CODE.to_owned());
        if !self.at_phone(&steps, allow, &mut digits).await {
            return Ok(Err(PhoneSignInError::Cancelled));
        }
        let _ = steps.unbounded_send(PhoneStep::TakingKeys);
        let mut state = self.state();
        let user = state.oauth_user.clone();
        Ok(Ok(Self::start_session(&mut state, &user, AuthKind::Oidc)))
    }
}
