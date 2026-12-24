//! [`SessionsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::DevicesPort;
use crate::runtime::unix_now_ms;
use photon_api::DeviceId;
use photon_api::Observable;
use photon_api::new_sessions::NewSession;
use photon_api::session::BoxFuture;
use photon_api::session::Password;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::sessions::SessionsApi;
use photon_api::sessions::SessionsVm;
use std::sync::Arc;
use tracing::Instrument;

impl<P: DevicesPort> SessionsApi for Core<P> {
    fn sessions(&self) -> &Observable<Option<SessionsVm>> {
        self.sessions.vm()
    }

    fn open_sessions(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let read = self.sessions.open();
        let answer = self.port.account_devices();
        let shared = Arc::clone(&self.sessions);
        let new = Arc::clone(&self.new_sessions);
        Box::pin(
            async move {
                let answer = answer.await;
                if let Ok(devices) = &answer {
                    new.listed(devices);
                }
                shared.listed(read, answer, unix_now_ms());
            }
            .instrument(tracing::info_span!("sessions.read")),
        )
    }

    fn close_sessions(&self) {
        self.sessions.close();
    }

    fn new_sessions(&self) -> &Observable<Arc<[NewSession]>> {
        self.new_sessions.vm()
    }

    fn accept_sessions(&self, _: &Session<SignedIn>, shown: &[DeviceId]) {
        let accepted = self.new_sessions.accept(shown);
        if !accepted.is_empty() {
            tracing::info!(sessions = accepted.len(), "new sessions accepted");
            self.port.accept_new_devices(accepted);
        }
    }

    fn rename_session(
        &self,
        _: &Session<SignedIn>,
        device: &DeviceId,
        name: &str,
    ) -> Option<BoxFuture<()>> {
        let (opened, name) = self.sessions.start_rename(device, name)?;
        let answer = self.port.rename_device(device.to_string(), name.clone());
        let shared = Arc::clone(&self.sessions);
        let device = device.clone();
        Some(Box::pin(
            async move { shared.renamed(opened, &device, &name, answer.await) }
                .instrument(tracing::info_span!("sessions.rename")),
        ))
    }

    fn ask_end_session(&self, devices: &[DeviceId]) {
        self.sessions.ask_end(devices);
    }

    fn keep_other_session(&self) {
        self.sessions.keep();
    }

    fn end_session(
        &self,
        _: &Session<SignedIn>,
        password: Option<Password>,
    ) -> Option<BoxFuture<Option<Arc<str>>>> {
        let (opened, devices) = self.sessions.confirm_end(password.is_some())?;
        let ids = devices.iter().map(ToString::to_string).collect();
        let answer = self.port.sign_out_devices(ids, password);
        let shared = Arc::clone(&self.sessions);
        Some(Box::pin(
            async move { shared.ended(opened, &devices, answer.await) }
                .instrument(tracing::info_span!("sessions.end")),
        ))
    }
}
