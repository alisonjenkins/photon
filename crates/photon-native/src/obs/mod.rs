//! Sharing what OBS makes (spec 012), wired the same for every GUI: the core's OBS page over
//! the platform's secret store, and the provider a call opens when the user shares from OBS.
//!
//! The page keeps what the user chose (on or off, the port, the stream key) in an
//! [`photon_core::obs::ObsWhipShared`] that the provider reads each time a share is asked
//! for, so a change applies to the next share without a restart. Linux only for now: a
//! browser page cannot listen on a port.

pub mod provider;

use std::sync::Arc;

use elementium_platform::SecretStore;
use elementium_platform::encoded_share::EncodedShareProvider;
use photon_core::obs::keys::{SecretStreamKeys, StreamKeyStore};
use photon_core::runtime::Spawner;
use photon_core::settings::sections::obs::ObsPage;

pub use provider::WhipShareProvider;

/// The client's handle on the secret store, and the OBS page's.
pub type SharedSecrets = (Option<Box<dyn SecretStore>>, Option<Arc<dyn SecretStore>>);

/// Split the platform's secret store so the client and the OBS page share it: the client
/// keeps its session in it, the page the stream key.
#[must_use]
pub fn share_secrets(secrets: Option<Box<dyn SecretStore>>) -> SharedSecrets {
    let shared: Option<Arc<dyn SecretStore>> = secrets.map(Arc::from);
    let client = shared
        .clone()
        .map(|store| -> Box<dyn SecretStore> { Box::new(store) });
    (client, shared)
}

/// The core's OBS page and where its stream key is kept.
#[derive(Clone)]
pub struct Obs {
    page: Arc<ObsPage>,
    keys: Option<Arc<dyn StreamKeyStore>>,
}

impl std::fmt::Debug for Obs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Obs")
            .field("has_store", &self.keys.is_some())
            .finish_non_exhaustive()
    }
}

impl Obs {
    /// The core's OBS `page`, keeping its key in `secrets`; with none it has nowhere to.
    #[must_use]
    pub fn new(page: Arc<ObsPage>, secrets: Option<Arc<dyn SecretStore>>) -> Self {
        Self {
            page,
            keys: secrets
                .map(|store| -> Arc<dyn StreamKeyStore> { Arc::new(SecretStreamKeys::new(store)) }),
        }
    }

    /// Read the kept key, or make one, on `spawner`'s runtime. With no runtime or no store
    /// the page says the key has nowhere to be kept.
    pub fn start(&self, spawner: Option<Spawner>) {
        if spawner.is_none() {
            tracing::warn!("obs: no async runtime to read the stream key on");
        }
        self.page.start(self.keys.clone().zip(spawner));
    }

    /// What a call opens when the user shares from OBS.
    #[must_use]
    pub fn provider(&self) -> Arc<dyn EncodedShareProvider> {
        Arc::new(WhipShareProvider::new(self.page.shared().clone()))
    }
}

#[cfg(test)]
mod tests {
    use elementium_platform::SecretValue;
    use elementium_platform::encoded_share::EncodedShareOpenError;
    use elementium_platform::fake::FakeSecretStore;
    use photon_api::settings::Edit;
    use photon_api::share::ObsKeyState;
    use photon_core::CallShared;
    use photon_core::settings::SettingsService;

    use super::*;

    fn page() -> Arc<ObsPage> {
        Arc::new(ObsPage::new(Arc::new(SettingsService::in_memory(|| {}))))
    }

    #[tokio::test]
    async fn the_provider_reads_what_the_page_chose() {
        let page = page();
        let obs = Obs::new(Arc::clone(&page), None);
        let provider = obs.provider();
        assert!(page.edit("enabled", &Edit::Toggle(false)).is_ok());
        assert!(matches!(
            provider.open().await,
            Err(EncodedShareOpenError::Disabled)
        ));
    }

    #[tokio::test]
    async fn the_client_and_the_page_share_one_store() {
        assert!(matches!(share_secrets(None), (None, None)));
        let (client, page) = share_secrets(Some(Box::new(FakeSecretStore::default())));
        assert!(client.is_some() && page.is_some(), "both halves hold the store");
        let (Some(client), Some(page)) = (client, page) else {
            return;
        };
        let set = client
            .set("session", SecretValue::new(b"kept".to_vec()))
            .await;
        assert!(set.is_ok(), "{set:?}");
        let read = page.get("session").await.map(|value| value.expose().to_vec());
        assert_eq!(read.ok(), Some(b"kept".to_vec()));
    }

    #[tokio::test]
    async fn with_no_store_there_is_no_key_and_a_share_asks_for_setup() {
        let page = page();
        let calls = Arc::new(CallShared::new());
        page.use_calls(Arc::clone(&calls));
        let obs = Obs::new(page, None);
        obs.start(None);
        assert!(
            matches!(
                calls.vm().snapshot().obs_endpoint.as_ref().map(|e| &e.key),
                Some(ObsKeyState::Missing { .. })
            ),
            "starting says there is nowhere to keep a key"
        );
        assert!(matches!(
            obs.provider().open().await,
            Err(EncodedShareOpenError::NotSetUp)
        ));
        assert_eq!(format!("{obs:?}"), "Obs { has_store: false, .. }");
    }
}
