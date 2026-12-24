//! Linking another device in the fake: a phone that scans the code when the test says so.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_channel::oneshot;
use futures_util::StreamExt as _;
use futures_util::future::{Either, select};

use super::{FakeClient, FakeError, Operation};
use crate::{LinkCommand, LinkDeviceError, LinkStep};

/// The digits the fake phone shows.
pub const LINK_DIGITS: u8 = 7;
/// The page that allows the fake phone.
pub const LINK_PAGE: &str = "https://account.example.org/link?code=N32YVC";

/// The linking under way.
#[derive(Debug, Default)]
pub struct Linking {
    /// The homeserver does not sign devices in with a QR code.
    not_offered: bool,
    /// Fires when the phone does what is waited for: it scans the code, or is allowed in.
    phone: Option<oneshot::Sender<()>>,
}

impl FakeClient {
    /// Have the homeserver sign no device in with a QR code.
    #[must_use]
    pub fn without_link_device(self) -> Self {
        self.state().linking.not_offered = true;
        self
    }

    /// The phone scans the code on show; `false` when there is none.
    #[must_use]
    pub fn scan_link_code(&self) -> bool {
        self.phone_goes_on()
    }

    /// The user allows the phone on the open page; `false` when none waits for it.
    #[must_use]
    pub fn allow_link_phone(&self) -> bool {
        self.phone_goes_on()
    }

    fn phone_goes_on(&self) -> bool {
        let phone = self.state().linking.phone.take();
        phone.is_some_and(|phone| phone.send(()).is_ok())
    }

    /// Whether the phone went on before the linking was given up.
    async fn phone(
        &self,
        then: impl FnOnce() + Send,
        commands: &mut UnboundedReceiver<LinkCommand>,
    ) -> bool {
        let (phone, went_on) = oneshot::channel();
        self.state().linking.phone = Some(phone);
        then();
        matches!(
            select(went_on, commands.next()).await,
            Either::Left((Ok(()), _))
        )
    }

    /// Link the fake phone, as [`crate::link_device`] would.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    pub async fn link_device(
        &self,
        steps: UnboundedSender<LinkStep>,
        mut commands: UnboundedReceiver<LinkCommand>,
    ) -> Result<Result<(), LinkDeviceError>, FakeError> {
        {
            let mut state = self.state();
            Self::check(&mut state, Operation::LinkDevice)?;
            Self::signed_in(&state, Operation::LinkDevice)?;
            if state.linking.not_offered {
                return Ok(Err(LinkDeviceError::NotOffered));
            }
        }
        let say = |step| {
            let _ = steps.unbounded_send(step);
        };
        let show = || say(LinkStep::Code(b"photon".to_vec()));
        if !self.phone(show, &mut commands).await {
            return Ok(Err(LinkDeviceError::Cancelled));
        }
        say(LinkStep::Scanned);
        match commands.next().await {
            Some(LinkCommand::Digits(LINK_DIGITS)) => {}
            Some(_) => return Ok(Err(LinkDeviceError::WrongDigits)),
            None => return Ok(Err(LinkDeviceError::Cancelled)),
        }
        say(LinkStep::Allow(LINK_PAGE.to_owned()));
        if commands.next().await.is_none() {
            return Ok(Err(LinkDeviceError::Cancelled));
        }
        if !self.phone(|| (), &mut commands).await {
            return Ok(Err(LinkDeviceError::Cancelled));
        }
        say(LinkStep::SendingKeys);
        Ok(Ok(()))
    }
}
