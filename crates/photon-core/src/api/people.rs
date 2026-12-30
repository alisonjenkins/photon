//! [`PeopleApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ProfilesPort;
use crate::people::LIMIT;
use crate::people::PeopleShared;
use crate::runtime;
use futures_util::future::join;
use futures_util::future::join_all;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::people::PeopleApi;
use photon_api::people::PeopleVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::FoundUser;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tracing::Instrument;

impl<P: ProfilesPort + Clone + Send + 'static> PeopleApi for Core<P> {
    fn people(&self) -> &Observable<PeopleVm> {
        self.people.vm()
    }

    fn find_people(&self, session: &Session<SignedIn>, query: &str) -> Option<BoxFuture<()>> {
        let own = session.user().user_id.clone();
        let generation = self.people.search(query, &own)?;
        let pause = self.people.pause();
        let shared = Arc::clone(&self.people);
        let port = self.port.clone();
        Some(Box::pin(
            async move {
                let known = read_known(port.clone(), &shared, &own);
                let (shared, own) = (&shared, &own);
                let asked = async move {
                    if !pause.is_zero() {
                        runtime::sleep(pause).await;
                    }
                    // Typed on since: the newer search asks.
                    let Some(term) = shared.wanted(generation) else {
                        return;
                    };
                    let find = port.find_people(term.to_string(), LIMIT);
                    let answer = find.await;
                    shared.answered(generation, answer, own);
                };
                join(known, asked).await;
            }
            .instrument(tracing::info_span!("people.search")),
        ))
    }

    fn forget_people(&self) {
        self.people.forget();
    }
}

/// The most friends whose names are asked for: each is a request.
const FRIENDS: usize = 100;

/// Tell the open search whom the account knows, unless it was told: first those this device
/// can tell of, so that they show at once, then the rest of the small rooms' members and the
/// friends. The homeserver's directory may have neither.
async fn read_known<P: ProfilesPort>(port: P, shared: &PeopleShared, own: &UserId) {
    let Some(opened) = shared.read_known() else {
        return;
    };
    for fetch in [false, true] {
        let read = port.known_people(fetch);
        match read.await {
            Ok(people) => shared.known_read(opened, &people, own),
            Err(error) => tracing::warn!(%error, "who the account knows was not read"),
        }
    }
    let read = port.friends();
    let friends = read.await.unwrap_or_else(|error| {
        tracing::warn!(%error, "friends not read for the search");
        Vec::new()
    });
    let mut friends = shared.unknown(friends);
    friends.truncate(FRIENDS);
    // Each is asked for before anything waits: the port need not be shared between threads.
    let asked: Vec<_> = friends
        .into_iter()
        .map(|user_id| (port.fetch_profile(user_id.clone()), user_id))
        .collect();
    let named = asked.into_iter().map(|(profile, user_id)| async move {
        let fields = profile.await.unwrap_or_default();
        let text = |key| fields.get(key).and_then(Value::as_str).map(ToOwned::to_owned);
        FoundUser {
            display_name: text("displayname"),
            avatar: text("avatar_url"),
            user_id,
        }
    });
    let friends = join_all(named).await;
    if !friends.is_empty() {
        shared.known_read(opened, &friends, own);
    }
}

impl<P> Core<P> {
    /// Wait `pause`, not a quarter of a second, for the typing to pause before each people
    /// search.
    pub fn set_people_pause(&self, pause: Duration) {
        self.people.set_pause(pause);
    }
}
