//! One call over the media servers of every homeserver in it (spec 021 T022).
//!
//! Each homeserver runs its own SFU and its members publish there. [`MultiSfu`] joins ours as
//! the call's media session, and behind that same session joins every other member's SFU just
//! to receive, as Element Call does. The call above sees one session: it publishes, subscribes
//! and sets keys as it would on one SFU, and which server that reaches is decided here from
//! the members' memberships ([`SfuPlan`](photon_matrixrtc::sfu_plan::SfuPlan)).
//!
//! The other servers are joined in the background, each on its own ([`links`]): the call is
//! connected once ours is, and one that is slow, down or lost touches only its own people.
//! Those read as not on the SFU, so the call drops their tiles and tries them again exactly
//! as it does someone who has not reached ours yet.
//!
//! A server is trusted only for its own people. It is given only their identities and keys,
//! and who it reports as speaking or sending is dropped unless they are its own: every member
//! holds every key, so a server run by one of them could otherwise play as anyone.

mod links;

use std::sync::Arc;

use photon_matrixrtc::http::HttpPort;
use photon_matrixrtc::sfu_grant::remote::RemoteGrants;
use photon_matrixrtc::sfu_grant::{GrantRequest, SfuGrantError};
use photon_matrixrtc::sfu_plan::HomeSfu;
use photon_platform::call_media::LinkQuality;
use photon_platform::call_media::WordsHeard;
use photon_platform::call_media::{
    CallMediaBackend, CallMediaCaps, CameraView, ConnectError, FrameKey, FrameSlot, MediaSession,
    MediaWriter, MissingSfu, ParticipantId, PausedMedia, PublishSpec, SessionError, SfuAddress, SfuGrant,
    TrackId, TrackKind, TransportStats, UnsupportedMedia,
};
use photon_platform::{BoxFuture, MaybeSend, MaybeSync};

use links::{Dialler, Links, Place};

/// Gets a grant for the SFU of another homeserver.
pub trait RemoteSfus: MaybeSend + MaybeSync {
    /// # Errors
    /// [`SfuGrantError`] when no way to that SFU gave a grant.
    fn grant<'a>(&'a self, sfu: &'a SfuAddress) -> BoxFuture<'a, Result<SfuGrant, SfuGrantError>>;
}

/// [`RemoteSfus`] over the homeserver HTTP port, for one call.
#[derive(Debug, Clone)]
pub struct HttpRemoteSfus<P> {
    grants: RemoteGrants<P>,
    request: GrantRequest,
}

impl<P> HttpRemoteSfus<P> {
    #[must_use]
    pub const fn new(grants: RemoteGrants<P>, request: GrantRequest) -> Self {
        Self { grants, request }
    }
}

impl<P: HttpPort + Clone + MaybeSend> RemoteSfus for HttpRemoteSfus<P> {
    fn grant<'a>(&'a self, sfu: &'a SfuAddress) -> BoxFuture<'a, Result<SfuGrant, SfuGrantError>> {
        Box::pin(async move {
            let grant = self.grants.grant(sfu, &self.request).await?;
            Ok(SfuGrant {
                url: grant.url,
                token: grant.jwt.expose().to_owned(),
            })
        })
    }
}

/// [`CallMediaBackend`] that spans the SFUs of every homeserver in the call.
pub struct MultiSfu {
    media: Arc<dyn CallMediaBackend>,
    remotes: Arc<dyn RemoteSfus>,
    service_url: String,
    server_name: String,
}

impl std::fmt::Debug for MultiSfu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MultiSfu")
            .field("server_name", &self.server_name)
            .finish_non_exhaustive()
    }
}

impl MultiSfu {
    /// Joins SFUs through `media`, the others' with grants from `remotes`. Our own grants
    /// come from `service_url`, and our homeserver is `server_name`.
    #[must_use]
    pub fn new(
        media: Arc<dyn CallMediaBackend>,
        remotes: Arc<dyn RemoteSfus>,
        service_url: impl Into<String>,
        server_name: impl Into<String>,
    ) -> Self {
        Self {
            media,
            remotes,
            service_url: service_url.into(),
            server_name: server_name.into(),
        }
    }
}

impl CallMediaBackend for MultiSfu {
    fn capabilities(&self) -> CallMediaCaps {
        self.media.capabilities()
    }

    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
        Box::pin(async move {
            let home = HomeSfu {
                service_url: self.service_url.clone(),
                server_name: self.server_name.clone(),
                url: sfu.url.clone(),
            };
            let session = self.media.connect(sfu).await?;
            let dialler = Dialler {
                media: Arc::clone(&self.media),
                remotes: Arc::clone(&self.remotes),
            };
            let session: Box<dyn MediaSession> = Box::new(MultiSession {
                home: session,
                links: Links::new(home, dialler),
            });
            Ok(session)
        })
    }
}

/// The session on our own SFU, and the links to the others. Dropping it leaves them all.
struct MultiSession {
    home: Box<dyn MediaSession>,
    links: Arc<Links>,
}

impl MultiSession {
    /// Everyone `read` finds on any SFU, each server heard only about its own people. `None`
    /// once any server cannot tell.
    fn gather(
        &self,
        read: impl Fn(&dyn MediaSession) -> Option<Vec<ParticipantId>>,
    ) -> Option<Vec<ParticipantId>> {
        let mut found = self.links.keep_own(None, read(&*self.home)?);
        for (key, session) in self.links.sessions() {
            found.extend(self.links.keep_own(Some(&key), read(&*session)?));
        }
        Some(found)
    }
}

impl MediaSession for MultiSession {
    fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.home.publish(track)
    }

    fn publish_with(
        &self,
        track: TrackKind,
        spec: PublishSpec,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.home.publish_with(track, spec)
    }

    fn unpublish(&self, track_id: TrackId) -> BoxFuture<'_, Result<(), SessionError>> {
        self.home.unpublish(track_id)
    }

    fn subscribe(
        &self,
        participant: ParticipantId,
        track: TrackKind,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        Box::pin(async move {
            match self.links.place(&participant) {
                Place::Home => {
                    let id = self.home.subscribe(participant.clone(), track).await?;
                    self.links.forget_tracks(&participant);
                    Ok(id)
                }
                Place::Away => Err(SessionError::ParticipantNotFound { participant }),
                Place::Link(link) => {
                    match link.session.subscribe(participant.clone(), track).await {
                        Ok(id) => {
                            self.links.hold_track(&link, participant, id.clone());
                            Ok(id)
                        }
                        // The server is gone but the link has not noticed: worth retrying.
                        Err(SessionError::Closed) => {
                            Err(SessionError::ParticipantNotFound { participant })
                        }
                        Err(error) => Err(error),
                    }
                }
            }
        })
    }

    fn set_frame_key(
        &self,
        participant: ParticipantId,
        index: u8,
        key: FrameKey,
    ) -> Result<(), SessionError> {
        self.links.set_frame_key(&participant, index, &key);
        self.home.set_frame_key(participant, index, key)
    }

    fn forget_frame_keys(&self, participant: &ParticipantId) {
        self.links.forget_frame_keys(participant);
        self.home.forget_frame_keys(participant);
    }

    fn stats(&self) -> TransportStats {
        let mut stats = self.home.stats();
        for (_, session) in self.links.sessions() {
            let remote = session.stats();
            stats.inbound.extend(remote.inbound);
            stats.call.participants = stats
                .call
                .participants
                .saturating_add(remote.call.participants);
        }
        stats
    }

    fn frame_slot(&self, track_id: &TrackId) -> Option<FrameSlot> {
        match self.links.session_of(track_id) {
            Some(session) => session?.frame_slot(track_id),
            None => self.home.frame_slot(track_id),
        }
    }

    fn take_unsupported_media(&self) -> Vec<UnsupportedMedia> {
        let mut found = self.home.take_unsupported_media();
        for (key, session) in self.links.sessions() {
            found.extend(
                session
                    .take_unsupported_media()
                    .into_iter()
                    .filter(|media| self.links.is_on(&media.participant, Some(&key))),
            );
        }
        found
    }

    fn paused_media(&self) -> Vec<PausedMedia> {
        let mut found = self.home.paused_media();
        found.retain(|media| self.links.is_on(&media.participant, None));
        for (key, session) in self.links.sessions() {
            found.extend(
                session
                    .paused_media()
                    .into_iter()
                    .filter(|media| self.links.is_on(&media.participant, Some(&key))),
            );
        }
        found
    }

    fn retry_paused(&self, participant: &ParticipantId, track: TrackKind) {
        self.home.retry_paused(participant, track);
        for (_, session) in self.links.sessions() {
            session.retry_paused(participant, track);
        }
    }

    fn media_writer(&self) -> Option<Arc<dyn MediaWriter>> {
        self.home.media_writer()
    }

    fn active_speakers(&self) -> Vec<ParticipantId> {
        self.gather(|session| Some(session.active_speakers()))
            .unwrap_or_default()
    }

    fn locked_media(&self) -> Vec<(ParticipantId, TrackKind)> {
        let mut found = self.home.locked_media();
        found.retain(|(participant, _)| self.links.is_on(participant, None));
        for (key, session) in self.links.sessions() {
            found.extend(
                session
                    .locked_media()
                    .into_iter()
                    .filter(|(participant, _)| self.links.is_on(participant, Some(&key))),
            );
        }
        found
    }

    fn weak_links(&self) -> Vec<(ParticipantId, LinkQuality)> {
        let mut found = self.home.weak_links();
        found.retain(|(participant, _)| self.links.is_on(participant, None));
        for (key, session) in self.links.sessions() {
            found.extend(
                session
                    .weak_links()
                    .into_iter()
                    .filter(|(participant, _)| self.links.is_on(participant, Some(&key))),
            );
        }
        found
    }

    fn screen_sharers(&self) -> Vec<ParticipantId> {
        self.gather(|session| Some(session.screen_sharers()))
            .unwrap_or_default()
    }

    fn sound_sharers(&self) -> Vec<ParticipantId> {
        self.gather(|session| Some(session.sound_sharers()))
            .unwrap_or_default()
    }

    fn camera_senders(&self) -> Option<Vec<ParticipantId>> {
        self.gather(|session| session.camera_senders())
    }

    fn microphone_senders(&self) -> Option<Vec<ParticipantId>> {
        self.gather(|session| session.microphone_senders())
    }

    /// Everybody who receives our media does so from our own server.
    fn send_words(&self, words: &[u8]) -> bool {
        self.home.send_words(words)
    }

    fn hear_words(&self, heard: WordsHeard) {
        self.home.hear_words(Arc::clone(&heard));
        self.links.hear_words(heard);
    }

    fn set_volume(&self, user_id: &str, gain: f32) {
        self.home.set_volume(user_id, gain);
        self.links.set_volume(user_id, gain);
    }

    fn set_share_audio_heard(&self, user_id: &str, heard: bool) {
        self.home.set_share_audio_heard(user_id, heard);
        self.links.set_share_audio_heard(user_id, heard);
    }

    fn set_deafened(&self, deafened: bool) {
        self.home.set_deafened(deafened);
        self.links.set_deafened(deafened);
    }

    fn hold_share(&self, held: bool) {
        self.home.hold_share(held);
    }

    fn set_share_volume(&self, user_id: &str, gain: f32) {
        self.home.set_share_volume(user_id, gain);
        self.links.set_share_volume(user_id, gain);
    }

    fn set_camera_views(&self, views: Vec<(ParticipantId, CameraView)>) {
        self.links.set_camera_views(views.clone());
        self.home.set_camera_views(views);
    }

    /// Someone on another SFU reads as gone while its link is down, and once more after it
    /// came back if a track of theirs is from before, since that track is dead.
    fn on_sfu(&self, participant: &ParticipantId) -> Option<bool> {
        match self.links.place(participant) {
            Place::Home => self.home.on_sfu(participant),
            Place::Link(link) if self.links.tracks_are_live(&link, participant) => {
                link.session.on_sfu(participant)
            }
            Place::Link(_) | Place::Away => {
                self.links.forget_tracks(participant);
                Some(false)
            }
        }
    }

    fn set_participant_identities(&self, identities: Vec<(String, ParticipantId)>) {
        self.links.set_identities(identities.clone());
        self.home.set_participant_identities(identities);
    }

    fn set_participant_sfus(&self, sfus: Vec<(ParticipantId, SfuAddress)>) {
        self.links.follow(&sfus);
    }

    fn missing_sfus(&self) -> Vec<MissingSfu> {
        self.links.missing()
    }

    /// Our own SFU's connection: [`Links`] looks after the others.
    fn resume(&self) {
        self.home.resume();
    }
}
