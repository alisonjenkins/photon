//! [`CaptionsApi`](photon_api) for [`Core`].

use std::sync::{Arc, PoisonError};

use photon_api::Observable;
use photon_api::calls::{Call, Joined};
use photon_api::captions::{CaptionsApi, CaptionsVm};
use photon_api::session::{Session, SignedIn};
use tracing::Instrument;

use crate::Core;
use crate::client_port::CallsPort;

impl<P: CallsPort> CaptionsApi for Core<P> {
    fn captions(&self) -> &Observable<CaptionsVm> {
        self.calls.captions().vm()
    }

    fn show_captions(&self, _: &Session<SignedIn>, _: &Call<Joined>, on: bool) {
        let shared = self.calls.captions();
        if !shared.show(on) {
            return;
        }
        let fetcher = match self.port.file_fetcher() {
            Ok(fetcher) => fetcher,
            Err(error) => {
                tracing::warn!(%error, "no speech model without an account");
                shared.show(false);
                return;
            }
        };
        let fetch = Arc::clone(shared).fetch(move |url, part| {
            fetcher(
                url,
                Box::new(move |bytes| {
                    let mut part = part.lock().unwrap_or_else(PoisonError::into_inner);
                    part.take(bytes)
                }),
            )
        });
        self.calls.spawn(Box::pin(
            fetch.instrument(tracing::info_span!("call.speech_model")),
        ));
    }
}
