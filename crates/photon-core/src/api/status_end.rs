//! [`StatusEndApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_util::future::Either;
use futures_util::future::select;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::profiles::ProfileEdit;
use photon_api::profiles::ProfileSaveFailure;
use photon_api::profiles::ProfilesApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::status_end::StatusEnd;
use photon_api::status_end::StatusEndApi;
use photon_api::status_end::StatusEndVm;
use serde_json::Map;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::ProfilesPort;
use crate::profile::Profile;
use crate::profile::Save;
use crate::profile::keys;
use crate::profile::save_for;
use crate::profiles::ProfilesShared;
use crate::runtime;
use crate::status_end::Ending;
use crate::status_end::StatusEndShared;
use crate::status_end::Wait;

/// The wait before a status the homeserver did not take away is tried again.
const RETRY: std::time::Duration = std::time::Duration::from_mins(5);

impl<P: ProfilesPort + Clone + Send + 'static> StatusEndApi for Core<P> {
    fn status_end(&self) -> &Observable<Option<StatusEndVm>> {
        self.status_end.vm()
    }

    #[tracing::instrument(name = "status.save", skip_all)]
    fn save_status(
        &self,
        session: &Session<SignedIn>,
        emoji: Option<String>,
        text: Option<String>,
        end: StatusEnd,
    ) -> BoxFuture<Result<(), ProfileSaveFailure>> {
        let user = session.user().user_id.clone();
        let edit = ProfileEdit::Status { emoji, text };
        let ending = match self.ending(&user, edit.clone(), &end) {
            Ok(ending) => ending,
            Err(failure) => return Box::pin(async move { Err(failure) }),
        };
        let save = self.save_profile(session, edit);
        let shared = Arc::clone(&self.status_end);
        Box::pin(async move {
            save.await?;
            shared.saved(&user, ending);
            Ok(())
        })
    }

    fn wait_status_end(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let user = session.user().user_id.clone();
        let Wait {
            ending,
            mut called_off,
        } = self.status_end.wait(&user)?;
        let shared = Arc::clone(&self.status_end);
        let profiles = Arc::clone(&self.profiles);
        let port = self.port.clone();
        Some(Box::pin(
            async move {
                loop {
                    let sleep = if let Some(left) = shared.left(&ending) {
                        left
                    } else {
                        match take_away(port.clone(), &shared, &profiles, &user, &ending).await {
                            Ok(()) => return shared.over(&ending),
                            Err(error) => {
                                tracing::warn!(%error, "status not taken away; trying later");
                            }
                        }
                        RETRY
                    };
                    let sleep = Box::pin(runtime::sleep(sleep));
                    if let Either::Right(_) = select(sleep, &mut called_off).await {
                        return;
                    }
                }
            }
            .instrument(tracing::info_span!("status.end")),
        ))
    }
}

impl<P> Core<P> {
    /// What is to be kept of the status `edit` gives `user`; `None` when nothing ends.
    fn ending(
        &self,
        user: &UserId,
        edit: ProfileEdit,
        end: &StatusEnd,
    ) -> Result<Option<Ending>, ProfileSaveFailure> {
        // As it reads once it has been to the homeserver and back.
        let status = match save_for(edit)? {
            Save::Field(key, Some(value)) => {
                Profile::from_fields(&Map::from_iter([(key.to_owned(), value)])).status
            }
            _ => None,
        };
        let Some(status) = status else {
            return Ok(None);
        };
        let ends_at = self.status_end.ends_at(user, end)?;
        Ok(ends_at.map(|at| Ending::new(user, status, at)))
    }
}

/// Take `user`'s status away if it is still the one that ends, and show that on an open card.
async fn take_away<P: ProfilesPort + Send>(
    port: P,
    shared: &StatusEndShared,
    profiles: &ProfilesShared,
    user: &UserId,
    ending: &Ending,
) -> Result<(), ClientPortError> {
    let asked = port.fetch_profile(user.as_str().to_owned());
    let status = Profile::from_fields(&asked.await?).status;
    if !ending.is_of(status.as_ref()) || !shared.holds(ending) {
        tracing::info!("the status was changed since; leaving it");
        return Ok(());
    }
    port.save_profile_field(keys::STATUS, None).await?;
    tracing::info!("the status ended");
    if let Some(generation) = profiles.own_changed(user) {
        let asked = port.fetch_profile(user.as_str().to_owned());
        let answer = asked.await;
        profiles.profile_arrived(generation, user, answer, web_time::Instant::now());
    }
    Ok(())
}
