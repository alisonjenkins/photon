//! [`FriendsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_util::future::join;
use futures_util::future::join_all;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::friends::FriendsApi;
use photon_api::friends::FriendsVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ProfilesPort;
use crate::friends::FriendsShared;
use crate::friends::Named;
use crate::profile::Profile;
use crate::profiles::presence_of;
use crate::rooms::failure_of;
use crate::runtime;

impl<P: ProfilesPort + Clone + Send + 'static> FriendsApi for Core<P> {
    fn friends(&self) -> &Observable<FriendsVm> {
        self.friends.vm()
    }

    fn read_friends(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let generation = self.friends.reading();
        let read = self.port.friends();
        let shared = Arc::clone(&self.friends);
        Box::pin(
            async move {
                let answer = read.await;
                shared.read(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Reading your friends")),
                );
            }
            .instrument(tracing::info_span!("friends.read")),
        )
    }

    fn open_friends(&self, session: &Session<SignedIn>) -> BoxFuture<()> {
        self.friends.set_open(true);
        let read = self.read_friends(session);
        let shared = Arc::clone(&self.friends);
        let port = self.port.clone();
        Box::pin(
            async move {
                read.await;
                join(ask_names(port.clone(), &shared), ask_presences(port, &shared)).await;
            }
            .instrument(tracing::info_span!("friends.open")),
        )
    }

    fn close_friends(&self) {
        self.friends.set_open(false);
    }

    fn friends_refresh(&self) -> Option<BoxFuture<()>> {
        let ends = self.friends.start_refresh()?;
        let every = self.friends.refresh_every();
        let shared = Arc::clone(&self.friends);
        let port = self.port.clone();
        Some(Box::pin(
            async move {
                let _ends = ends;
                runtime::sleep(every).await;
                ask_presences(port, &shared).await;
            }
            .instrument(tracing::info_span!("friends.presence_refresh")),
        ))
    }

    fn set_friend(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        friend: bool,
    ) -> Option<BoxFuture<()>> {
        if user == session.user().user_id {
            tracing::debug!("nobody is their own friend");
            return None;
        }
        let generation = self.friends.changing(user.clone())?;
        let change = self.port.set_friend(user.to_string(), friend);
        let shared = Arc::clone(&self.friends);
        let port = self.port.clone();
        Some(Box::pin(
            async move {
                let answer = change.await;
                shared.changed(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Changing your friends")),
                );
                if friend {
                    join(ask_names(port.clone(), &shared), ask_presences(port, &shared)).await;
                }
            }
            .instrument(tracing::info_span!("friends.set", friend)),
        ))
    }
}

/// Ask the friends' servers for their names and pictures, all at once.
async fn ask_names<P: ProfilesPort + Send>(port: P, shared: &FriendsShared) {
    let asks = shared.to_ask().into_iter().map(|user| {
        let ask = port.fetch_profile(user.to_string());
        async move {
            let named = ask.await.ok().map(|fields| {
                let profile = Profile::from_fields(&fields);
                Named {
                    name: profile.display_name,
                    avatar: profile.avatar,
                }
            });
            (user, named)
        }
    });
    let answers = join_all(asks.collect::<Vec<_>>()).await;
    shared.named(answers);
}

/// Ask the friends' servers for their presence, all at once.
async fn ask_presences<P: ProfilesPort + Send>(port: P, shared: &FriendsShared) {
    let asks = shared.to_ask().into_iter().map(|user| {
        let ask = port.fetch_presence(user.to_string());
        async move { (user, ask.await.ok().map(presence_of)) }
    });
    let answers = join_all(asks.collect::<Vec<_>>()).await;
    shared.seen(answers);
}
