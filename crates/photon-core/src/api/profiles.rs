//! [`ProfilesApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::ProfilesPort;
use crate::notifications::CAME_ONLINE;
use crate::photo_details::without_details;
use crate::presence;
use crate::profile;
use crate::runtime;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::profiles::MeVm;
use photon_api::profiles::MyPresenceVm;
use photon_api::profiles::PresenceChoice;
use photon_api::profiles::ProfileCardVm;
use photon_api::profiles::ProfileEdit;
use photon_api::profiles::ProfileSaveFailure;
use photon_api::profiles::ProfilesApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_client::SeenPresence;
use photon_text::tr;
use std::sync::Arc;
use tracing::Instrument;

impl<P: ProfilesPort + Clone + Send + 'static> ProfilesApi for Core<P> {
    fn profile_card(&self) -> &Observable<Option<ProfileCardVm>> {
        self.profiles.vm()
    }

    #[tracing::instrument(name = "profile.open", skip_all)]
    fn open_profile(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        room: Option<RoomId>,
    ) -> Option<BoxFuture<()>> {
        let now = web_time::Instant::now();
        // Read from this device's store, so it comes before the server's answers.
        let room_name = room.as_ref().map(|room| {
            self.port
                .room_name_of(room.as_str().to_owned(), user.as_str().to_owned())
        });
        let fetch = self
            .profiles
            .open(user.clone(), room, &session.user().user_id, now);
        let profile = fetch
            .profile
            .then(|| self.port.fetch_profile(user.as_str().to_owned()));
        let mutual = self.port.mutual_rooms(user.as_str().to_owned());
        let presence = self.port.fetch_presence(user.as_str().to_owned());
        let shared = Arc::clone(&self.profiles);
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                if let Some(room_name) = room_name {
                    shared.room_name_arrived(fetch.generation, room_name.await);
                }
                if let Some(profile) = profile {
                    let answer = profile.await;
                    shared.profile_arrived(
                        fetch.generation,
                        &user,
                        answer,
                        web_time::Instant::now(),
                    );
                }
                let answer = mutual.await;
                shared.mutual_arrived(fetch.generation, answer, &rooms.list().snapshot());
                shared.presence_arrived(fetch.generation, presence.await);
            }
            .instrument(tracing::info_span!("profile.fetch")),
        ))
    }

    #[tracing::instrument(name = "profile.close", skip_all)]
    fn close_profile(&self) {
        self.profiles.close();
    }

    #[tracing::instrument(name = "profile.save", skip_all)]
    fn save_profile(
        &self,
        session: &Session<SignedIn>,
        edit: ProfileEdit,
    ) -> BoxFuture<Result<(), ProfileSaveFailure>> {
        let save = match profile::save_for(edit) {
            Ok(save) => save,
            Err(failure) => return Box::pin(async move { Err(failure) }),
        };
        let own = session.user().user_id.clone();
        let port = self.port.clone();
        let shared = Arc::clone(&self.profiles);
        let strip = self.strips_photo_details();
        Box::pin(
            async move {
                let (saved, sent) = match save {
                    profile::Save::Field(key, value) => {
                        (key, port.save_profile_field(key, value))
                    }
                    profile::Save::Picture(Some(bytes)) if strip => {
                        let bytes = without_details(bytes).map_err(|error| {
                            tracing::warn!(%error, "own picture not changed");
                            ProfileSaveFailure::DetailsNotRemoved
                        })?;
                        ("picture", port.set_own_picture(Some(bytes)))
                    }
                    profile::Save::Picture(picture) => ("picture", port.set_own_picture(picture)),
                };
                sent.await.map_err(|error| match error {
                    ClientPortError::Unsupported { .. } => ProfileSaveFailure::Unsupported,
                    ClientPortError::NotSignedIn | ClientPortError::SessionEnded => {
                        ProfileSaveFailure::NotSignedIn
                    }
                    other => ProfileSaveFailure::Failed {
                        reason: other.to_string(),
                    },
                })?;
                tracing::info!(saved, "profile saved");
                if let Some(generation) = shared.own_changed(&own) {
                    // Asked only now: some ports start asking at once, and would read what the
                    // save replaced.
                    let answer = port.fetch_profile(own.as_str().to_owned()).await;
                    shared.profile_arrived(generation, &own, answer, web_time::Instant::now());
                }
                Ok(())
            }
            .instrument(tracing::info_span!("profile.save.send")),
        )
    }

    fn presence_refresh(&self) -> Option<BoxFuture<()>> {
        let (user, generation) = self.profiles.start_refresh()?;
        let every = self.profiles.refresh_every();
        let looking = self.looking.clone();
        // Lazy: it asks the server only once awaited, after the wait.
        let ask = self.port.fetch_presence(user.as_str().to_owned());
        let shared = Arc::clone(&self.profiles);
        // Ends the refresh however the future goes, run to the end or dropped before it.
        let ended = crate::profiles::RefreshEnds::new(Arc::clone(&shared), generation);
        Some(Box::pin(
            async move {
                let _ended = ended;
                runtime::sleep(every).await;
                if !looking.now() {
                    shared.tick(generation);
                } else if shared.is_open(generation) {
                    shared.presence_arrived(generation, ask.await);
                }
            }
            .instrument(tracing::info_span!("profile.presence_refresh")),
        ))
    }

    fn looks_at_people(&self, looking: bool) {
        self.looking.set(looking);
    }

    #[tracing::instrument(name = "profile.tell_when_online", skip(self, _session, user))]
    fn tell_when_online(
        &self,
        _session: &Session<SignedIn>,
        user: UserId,
        on: bool,
    ) -> Option<BoxFuture<()>> {
        if !on {
            self.profiles.stop_waiting(&user);
            return None;
        }
        let wait = self.profiles.wait_online(&user)?;
        let every = self.profiles.wait_every();
        let port = self.port.clone();
        let shared = Arc::clone(&self.profiles);
        let events = Arc::clone(&self.events);
        Some(Box::pin(
            async move {
                loop {
                    runtime::sleep(every).await;
                    if !shared.still_waiting(&user, wait.number) {
                        return;
                    }
                    let asked = port.fetch_presence(user.as_str().to_owned());
                    match asked.await {
                        Ok(SeenPresence::Online) => break,
                        Ok(_) => {}
                        Err(error) => tracing::debug!(%error, "presence not read; asking later"),
                    }
                }
                // Called off while the server was asked: say nothing.
                if shared.still_waiting(&user, wait.number) {
                    shared.stop_waiting(&user);
                    tracing::info!("someone waited for came online");
                    events.notify(NotificationVm {
                        room: wait.room,
                        title: wait.name,
                        body: tr(CAME_ONLINE).to_owned(),
                        kind: NotificationKind::Online,
                    });
                }
            }
            .instrument(tracing::info_span!("profile.wait_online")),
        ))
    }

    fn me(&self) -> &Observable<MeVm> {
        self.profiles.me()
    }

    #[tracing::instrument(name = "profile.read_me", skip_all)]
    fn read_me(&self, session: &Session<SignedIn>) -> BoxFuture<()> {
        let own = session.user().user_id.clone();
        self.profiles.signed_in(&own);
        let answer = self.port.fetch_profile(own.as_str().to_owned());
        let shared = Arc::clone(&self.profiles);
        Box::pin(
            async move {
                let answer = answer.await;
                shared.read(&own, answer, web_time::Instant::now());
            }
            .instrument(tracing::info_span!("profile.read_me.fetch")),
        )
    }

    fn my_presence(&self) -> &Observable<MyPresenceVm> {
        self.presence.vm()
    }

    #[tracing::instrument(name = "presence.choose", skip_all, fields(?choice))]
    fn set_presence(&self, _session: &Session<SignedIn>, choice: PresenceChoice) -> BoxFuture<()> {
        self.events
            .set_quiet(choice == PresenceChoice::DoNotDisturb);
        self.playing.invisible(choice == PresenceChoice::Invisible);
        let send = self.presence.choose(choice);
        self.send_presence(send)
            .unwrap_or_else(|| Box::pin(async {}))
    }

    fn notice_idle(&self, _session: &Session<SignedIn>, idle: bool) -> Option<BoxFuture<()>> {
        let send = self.presence.idle(idle);
        self.send_presence(send)
    }
}

impl<P: ProfilesPort> Core<P> {
    /// The future that sends `send` and records the answer; `None` when there is nothing to send.
    fn send_presence(&self, send: Option<presence::Send>) -> Option<BoxFuture<()>> {
        let send = send?;
        let request = self.port.set_presence(send.presence);
        let shared = Arc::clone(&self.presence);
        Some(Box::pin(
            async move {
                let answer = request.await.map_err(|error| error.to_string());
                if let Err(reason) = &answer {
                    tracing::warn!(%reason, "presence not set");
                }
                shared.answered(send.generation, answer);
            }
            .instrument(tracing::info_span!("presence.send")),
        ))
    }
}

impl<P> Core<P> {
    /// Wait `every`, not a minute, before each presence refresh of an open card or member
    /// list.
    pub fn set_presence_refresh(&self, every: std::time::Duration) {
        self.profiles.set_refresh_every(every);
        self.members.set_refresh_every(every);
        self.friends.set_refresh_every(every);
    }

    /// Read the wall clock from `clock`, in milliseconds since the Unix epoch, for the time
    /// shown on a profile card, for the quiet hours, for the reminder about the recovery key and
    /// for the end of a status.
    pub fn set_wall_clock(&self, clock: fn() -> u64) {
        self.events.use_wall_clock(clock);
        self.scheduled.use_clock(clock);
        self.key_check.use_wall_clock(clock);
        self.profiles.set_wall_clock(clock);
        self.status_end.use_wall_clock(clock);
    }

    /// Signed out: presence back to online and Photon no longer silenced, and nobody waited for.
    pub(crate) fn forget_presence(&self) {
        self.presence.reset();
        self.profiles.stop_all_waits();
        self.profiles.signed_out();
        self.status_end.stop();
        self.events.set_quiet(false);
        self.playing.invisible(false);
    }
}
