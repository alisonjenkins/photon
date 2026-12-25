//! [`IgnoreApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ProfilesPort;
use crate::client_port::RoomsPort;
use crate::rooms::RoomsShared;
use crate::rooms::failure_of;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::ignore::IgnoreApi;
use photon_api::ignore::IgnoredVm;
use photon_api::rooms::RoomsFailure;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: ProfilesPort + RoomsPort + Clone + Send + Sync + 'static> IgnoreApi for Core<P> {
    fn ignored(&self) -> &Observable<IgnoredVm> {
        self.ignore.vm()
    }

    fn read_ignored(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        // Here and not with the core's other pages: its button needs a GUI that has the card.
        self.privacy_page().show();
        let generation = self.ignore.reading();
        let read = self.port.ignored_people();
        let shared = Arc::clone(&self.ignore);
        Box::pin(
            async move {
                let answer = read.await;
                shared.read(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Reading who you ignore")),
                );
            }
            .instrument(tracing::info_span!("ignore.read")),
        )
    }

    fn set_ignored(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        ignored: bool,
    ) -> Option<BoxFuture<()>> {
        if user == session.user().user_id {
            tracing::debug!("nobody can ignore themselves");
            return None;
        }
        let generation = self.ignore.changing(user.clone())?;
        let change = self.port.set_ignored(user.to_string(), ignored);
        let shared = Arc::clone(&self.ignore);
        Some(Box::pin(
            async move {
                let answer = change.await;
                shared.changed(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Changing who you ignore")),
                );
            }
            .instrument(tracing::info_span!("ignore.set", ignored)),
        ))
    }

    fn refuse_invites_from(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
    ) -> BoxFuture<Result<(), RoomsFailure>> {
        let rooms = Arc::clone(&self.rooms);
        if !rooms.begin_invite(false) {
            return Box::pin(std::future::ready(Err(RoomsFailure::Busy)));
        }
        let Some(ignore) = self.set_ignored(session, user.clone(), true) else {
            rooms.end_refusal(Some(RoomsFailure::Busy));
            return Box::pin(std::future::ready(Err(RoomsFailure::Busy)));
        };
        let ignored = Arc::clone(&self.ignore);
        let port = self.port.clone();
        let lasts = self.session_lasts();
        Box::pin(
            async move {
                ignore.await;
                let shown = ignored.vm().snapshot();
                let failure = if shown.ignores(&user) == Some(true) {
                    refuse_all(&port, &rooms, &user, &lasts).await
                } else {
                    shown.failure.clone()
                };
                // The next account's page is its own.
                if lasts() {
                    rooms.end_refusal(failure.clone());
                }
                failure.map_or(Ok(()), Err)
            }
            .instrument(tracing::info_span!("ignore.refuse_invites")),
        )
    }
}

/// Turn down every invite from `user` while the account that wanted it `lasts`, and say what kept
/// one from being turned down, if anything.
async fn refuse_all<P: RoomsPort + Sync>(
    port: &P,
    rooms: &RoomsShared,
    user: &UserId,
    lasts: &(impl Fn() -> bool + Sync),
) -> Option<RoomsFailure> {
    if !lasts() {
        return None;
    }
    let invites = match port.invites_from(user.to_string()).await {
        Ok(invites) => invites,
        Err(error) => return Some(failure_of(&error, "Reading the invites")),
    };
    let mut failure = None;
    for invite in invites {
        if !lasts() {
            break;
        }
        match port.decline_invite(invite.clone()).await {
            Ok(()) if lasts() => rooms.left(&RoomId::new(invite)),
            Ok(()) => {}
            Err(error) => failure = Some(failure_of(&error, "Declining the invite")),
        }
    }
    failure
}
