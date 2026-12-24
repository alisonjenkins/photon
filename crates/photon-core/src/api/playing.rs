//! The game being played as the user's status, for [`Core`]: what a frontend wires.

use std::sync::Arc;

use photon_api::UserId;
use photon_platform::BoxFuture;
use photon_platform::games::GameWatch;
use photon_platform::music::MusicWatch;

use crate::Core;
use crate::calls::CallSpawn;
use crate::client_port::ClientPortError;
use crate::client_port::ProfilesPort;
use crate::client_port::SessionPort;
use crate::playing::StatusAccount;
use crate::profile::Profile;
use crate::profile::Save;
use crate::profile::Status;
use crate::profile::save_for;
use crate::profiles::ProfilesShared;
use photon_api::profiles::ProfileEdit;

impl<P: ProfilesPort + SessionPort + Clone + Send + Sync + 'static> Core<P> {
    /// Offer the switch that shows the game `games` tells of as the user's status. `spawn` runs
    /// what asks the homeserver.
    pub fn use_games(&self, games: Arc<dyn GameWatch>, spawn: CallSpawn) {
        self.playing
            .wire_games(games, self.status_account(), spawn, Arc::clone(&self.settings));
    }

    /// Offer the switch that shows the music `music` tells of as the user's status, while no
    /// game does. `spawn` is as for [`Self::use_games`].
    pub fn use_music(&self, music: Arc<dyn MusicWatch>, spawn: CallSpawn) {
        self.playing
            .wire_music(music, self.status_account(), spawn, Arc::clone(&self.settings));
    }

    fn status_account(&self) -> Arc<dyn StatusAccount> {
        Arc::new(PortAccount {
            port: self.port.clone(),
            profiles: Arc::clone(&self.profiles),
        })
    }
}

impl<P> Core<P> {
    /// Photon quits: what takes the game's status away, if it shows one. It ends within
    /// seconds, answer or not.
    #[must_use]
    pub fn stop_playing(&self) -> Option<BoxFuture<'static, ()>> {
        self.playing.leave()
    }
}

struct PortAccount<P> {
    port: P,
    profiles: Arc<ProfilesShared>,
}

impl<P: ProfilesPort + SessionPort + Clone + Send + Sync + 'static> StatusAccount
    for PortAccount<P>
{
    fn read(&self, user: &UserId) -> BoxFuture<'static, Result<Option<Status>, ClientPortError>> {
        let fetch = self.port.fetch_profile(user.as_str().to_owned());
        Box::pin(async move { Ok(Profile::from_fields(&fetch.await?).status) })
    }

    fn write(
        &self,
        user: &UserId,
        status: Option<Status>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let (emoji, text) = status.map_or((None, None), |status| (status.emoji, status.text));
        let Ok(Save::Field(key, value)) = save_for(ProfileEdit::Status { emoji, text }) else {
            // A status is a field, and its text is cut to fit before it comes here.
            return Box::pin(async { Ok(()) });
        };
        let save = self.port.save_profile_field(key, value);
        // Lazy: it asks the homeserver only if awaited, once the save is through.
        let reload = self.port.fetch_profile(user.as_str().to_owned());
        let profiles = Arc::clone(&self.profiles);
        let user = user.clone();
        Box::pin(async move {
            save.await?;
            if let Some(generation) = profiles.own_changed(&user) {
                let answer = reload.await;
                profiles.profile_arrived(generation, &user, answer, web_time::Instant::now());
            }
            Ok(())
        })
    }

    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        // Asked for only when awaited: a port lets the account go as soon as it is asked.
        let port = self.port.clone();
        Box::pin(async move { port.sign_out().await })
    }
}
