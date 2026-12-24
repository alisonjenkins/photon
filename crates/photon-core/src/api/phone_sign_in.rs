//! [`PhoneSignInApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::SessionPort;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use futures_util::future::join;
use photon_api::Observable;
use photon_api::phone_sign_in::PhoneSignInApi;
use photon_api::phone_sign_in::PhoneSignInVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SessionState;
use photon_api::session::SignInFailed;
use photon_api::session::SignedIn;
use photon_api::session::SignedOut;
use std::sync::Arc;
use tracing::Instrument;

impl<P: SessionPort> PhoneSignInApi for Core<P> {
    fn phone_sign_in(&self) -> &Observable<Option<PhoneSignInVm>> {
        self.phone_sign_in.vm()
    }

    fn sign_in_with_phone(
        &self,
        session: Session<SignedOut>,
        homeserver: String,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        let shared = Arc::clone(&self.session);
        let phone = Arc::clone(&self.phone_sign_in);
        let signing = session.begin();
        shared.show(SessionState::SigningIn, None);
        let digits = phone.start();
        let (steps, mut taken) = unbounded();
        let attempt = self.port.sign_in_with_phone(homeserver, steps, digits);
        Box::pin(
            async move {
                // Both end together: the sign-in drops its end of `steps` when it is over.
                let follow = async {
                    while let Some(step) = taken.next().await {
                        phone.step(step);
                    }
                };
                let (answer, ()) = join(attempt, follow).await;
                phone.end();
                match answer {
                    Err(ClientPortError::SsoCancelled) => Err(shared.cancelled(signing)),
                    answer => shared.sign_in_finished(signing, answer, "Signing in with a phone"),
                }
            }
            .instrument(tracing::info_span!("session.sign_in_phone")),
        )
    }

    fn send_phone_digits(&self, typed: &str) -> bool {
        self.phone_sign_in.send(typed)
    }
}
