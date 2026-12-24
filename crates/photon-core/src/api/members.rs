//! [`MembersApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::ProfilesPort;
use crate::client_port::RoomsPort;
use crate::members::RefreshEnds;
use crate::runtime;
use photon_client::RoomMember;
use photon_client::SeenPresence;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::members::MemberGroup;
use photon_api::members::MembersApi;
use photon_api::members::MembersVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::future::Future;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort + ProfilesPort + Clone + Send + 'static> MembersApi for Core<P> {
    fn members(&self) -> &Observable<Option<MembersVm>> {
        self.members.vm()
    }

    #[tracing::instrument(name = "members.open", skip_all)]
    fn open_members(&self, session: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<()>> {
        let read = self.port.room_members(room.as_str().to_owned());
        // Only who may lift a ban has a use for the banned.
        let banned = self
            .rooms
            .list()
            .snapshot()
            .iter()
            .any(|row| row.id == room && row.moderate.is_some())
            .then(|| self.port.banned_members(room.as_str().to_owned()));
        let bots = self.port.room_bots(room.as_str().to_owned());
        let invited = self.port.invited_members(room.as_str().to_owned());
        let generation = self.members.open(room);
        let own = session.user().user_id.clone();
        let shared = Arc::clone(&self.members);
        let port = self.port.clone();
        Some(Box::pin(
            async move {
                let banned = async {
                    match banned {
                        Some(banned) => under(MemberGroup::Banned, banned.await),
                        None => Vec::new(),
                    }
                };
                let (answer, bots, invited, banned) =
                    futures_util::join!(read, bots, invited, banned);
                let bots = bots.unwrap_or_else(|error| {
                    tracing::debug!(%error, "bots not read; the list takes them for people");
                    Vec::new()
                });
                let bots = bots.iter().map(|id| UserId::new(id.as_str())).collect();
                shared.bots_arrived(generation, bots);
                let mut others = under(MemberGroup::Invited, invited);
                others.extend(banned);
                shared.arrived(generation, answer, others, &own);
                // Then the presences of the members at the top of the list.
                if let Some(targets) = shared.presence_targets(generation) {
                    let answers = ask_presences(&port, targets).await;
                    shared.presences_arrived(generation, answers);
                }
            }
            .instrument(tracing::info_span!("members.read")),
        ))
    }

    #[tracing::instrument(name = "members.close", skip_all)]
    fn close_members(&self) {
        self.members.close();
    }

    fn members_presence_refresh(&self) -> Option<BoxFuture<()>> {
        let generation = self.members.start_refresh()?;
        let every = self.members.refresh_every();
        let shared = Arc::clone(&self.members);
        let port = self.port.clone();
        // Ends the refresh however the future goes, run to the end or dropped before it.
        let ended = RefreshEnds::new(Arc::clone(&shared), generation);
        Some(Box::pin(
            async move {
                let _ended = ended;
                runtime::sleep(every).await;
                if let Some(targets) = shared.presence_targets(generation) {
                    let answers = ask_presences(&port, targets).await;
                    shared.presences_arrived(generation, answers);
                }
            }
            .instrument(tracing::info_span!("members.presence_refresh")),
        ))
    }
}

/// The people of `answer`, to list under `group`; nobody when they could not be read.
fn under(
    group: MemberGroup,
    answer: Result<Vec<RoomMember>, ClientPortError>,
) -> Vec<(MemberGroup, RoomMember)> {
    let people = answer.unwrap_or_else(|error| {
        tracing::warn!(%error, ?group, "people not read; the list leaves them out");
        Vec::new()
    });
    people.into_iter().map(|person| (group, person)).collect()
}

/// Ask `users`' servers for their presence, all at once.
fn ask_presences<P: ProfilesPort>(
    port: &P,
    users: Vec<UserId>,
) -> impl Future<Output = Vec<(UserId, Result<SeenPresence, ClientPortError>)>> + use<P> {
    let asks: Vec<_> = users
        .into_iter()
        .map(|user| {
            let ask = port.fetch_presence(user.as_str().to_owned());
            async move { (user, ask.await) }
        })
        .collect();
    futures_util::future::join_all(asks)
}
