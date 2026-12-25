//! Finding the homeserver to sign in to, served through `FindServerApi`.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::Observable;
use photon_api::find_server::{FindServerFailure, FindServerVm, FoundServer};
use photon_client::FoundServer as Answered;

use crate::client_port::ClientPortError;
use crate::request_ui_wake;

/// What the user typed, as a server to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    /// The server's name or address.
    pub server: Arc<str>,
    /// The user ID, when one was typed.
    pub username: Option<Arc<str>>,
}

impl Wanted {
    /// Read `typed`: a user ID, a server's name or an address. `None` for anything else.
    pub fn read(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        if typed.contains(char::is_whitespace) {
            return None;
        }
        let (server, username) = match typed.strip_prefix('@') {
            Some(user) => {
                let (name, server) = user.split_once(':')?;
                if name.is_empty() {
                    return None;
                }
                (server, Some(Arc::from(typed)))
            }
            None => (typed, None),
        };
        (!server.is_empty()).then(|| Self {
            server: Arc::from(server),
            username,
        })
    }

    /// What the user knows the server by.
    pub fn name(&self) -> Arc<str> {
        let name = self.server.trim_start_matches("https://");
        Arc::from(name.trim_end_matches('/'))
    }
}

/// Where finding the homeserver stands, and which search is the latest.
#[derive(Debug)]
pub struct FindServerShared {
    vm: Observable<FindServerVm>,
    latest: Mutex<u64>,
}

impl FindServerShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(FindServerVm::default(), request_ui_wake),
            latest: Mutex::new(0),
        }
    }

    pub const fn vm(&self) -> &Observable<FindServerVm> {
        &self.vm
    }

    /// Show `vm` for a new search, whose number is returned. Answers to earlier ones are
    /// dropped from now on.
    pub fn show(&self, vm: FindServerVm) -> u64 {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        *latest = latest.wrapping_add(1);
        let search = *latest;
        self.vm.publish(vm);
        drop(latest);
        search
    }

    /// The search numbered `search` for `wanted` ended.
    pub fn answered(
        &self,
        search: u64,
        wanted: &Wanted,
        answer: Result<Answered, ClientPortError>,
    ) {
        let latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        if *latest == search {
            self.vm.publish(shown(wanted, answer));
        }
        drop(latest);
    }
}

fn shown(wanted: &Wanted, answer: Result<Answered, ClientPortError>) -> FindServerVm {
    let name = wanted.name();
    match answer {
        Ok(found) if !found.password && !found.sso => {
            FindServerVm::Failed(FindServerFailure::NoWayIn { server: name })
        }
        Ok(found) => FindServerVm::Found(FoundServer {
            name,
            homeserver: found.homeserver.into(),
            username: wanted.username.clone(),
            password: found.password,
            sso: found.sso,
            sign_up: found.sign_up,
            phone: found.phone,
        }),
        Err(ClientPortError::Proxy { reason, .. }) => {
            tracing::warn!(%reason, "homeserver not looked for: the proxy cannot be used");
            FindServerVm::Failed(FindServerFailure::Proxy {
                reason: reason.into(),
            })
        }
        Err(ClientPortError::HomeserverThroughProxy { proxy, source, .. }) => {
            tracing::warn!(%proxy, %source, "homeserver not found through the proxy");
            FindServerVm::Failed(FindServerFailure::NotFoundThroughProxy {
                server: name,
                proxy: proxy.into(),
            })
        }
        Err(ClientPortError::HomeserverCertificate { problem, .. }) => {
            tracing::warn!(%problem, "the homeserver's certificate is not trusted");
            FindServerVm::Failed(FindServerFailure::Certificate {
                server: name,
                problem: problem.to_string().into(),
            })
        }
        Err(ClientPortError::HomeserverNotSecure) => {
            FindServerVm::Failed(FindServerFailure::NotSecure { server: name })
        }
        Err(error) => {
            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "homeserver not found");
            FindServerVm::Failed(FindServerFailure::NotFound { server: name })
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    #[test]
    fn a_user_id_names_its_server_and_the_user() {
        let wanted = Wanted::read(" @ali:example.org:8448 ");
        assert_eq!(
            wanted,
            Some(Wanted {
                server: Arc::from("example.org:8448"),
                username: Some(Arc::from("@ali:example.org:8448")),
            })
        );
    }

    #[test]
    fn a_server_or_an_address_names_no_user() {
        for typed in ["example.org", "https://matrix.example.org/"] {
            let wanted = Wanted::read(typed);
            assert_eq!(
                wanted,
                Some(Wanted {
                    server: Arc::from(typed),
                    username: None,
                })
            );
        }
    }

    #[test]
    fn anything_else_is_not_looked_for() {
        for typed in ["", "  ", "@ali", "@ali:", "@:example.org", "my server"] {
            assert_eq!(Wanted::read(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn an_answer_to_an_older_search_changes_nothing() {
        let shared = FindServerShared::new();
        let Some(wanted) = Wanted::read("example.org") else {
            panic!("a server");
        };
        let answer = || {
            Ok(Answered {
                homeserver: "https://matrix.example.org/".to_owned(),
                password: true,
                sso: false,
                sign_up: false,
                phone: false,
            })
        };
        let older = shared.show(FindServerVm::Finding);
        let _ = shared.show(FindServerVm::Asking);
        shared.answered(older, &wanted, answer());
        assert_eq!(*shared.vm().snapshot(), FindServerVm::Asking);

        let latest = shared.show(FindServerVm::Finding);
        shared.answered(latest, &wanted, answer());
        assert!(shared.vm().snapshot().found().is_some());
    }

    #[test]
    fn a_homeserver_without_encryption_is_refused_by_name() {
        let Some(wanted) = Wanted::read("example.org") else {
            panic!("a server");
        };
        let refused = shown(&wanted, Err(ClientPortError::HomeserverNotSecure));
        let server = Arc::from("example.org");
        assert_eq!(
            refused,
            FindServerVm::Failed(FindServerFailure::NotSecure { server })
        );
    }

    #[test]
    fn a_proxy_in_the_way_is_named() {
        let Some(wanted) = Wanted::read("example.org") else {
            panic!("a server");
        };
        let failure = shown(
            &wanted,
            Err(ClientPortError::HomeserverThroughProxy {
                homeserver: "example.org".to_owned(),
                proxy: "the proxy socks5h://127.0.0.1:9050".to_owned(),
                source: "refused".into(),
            }),
        );
        assert_eq!(
            failure,
            FindServerVm::Failed(FindServerFailure::NotFoundThroughProxy {
                server: Arc::from("example.org"),
                proxy: Arc::from("the proxy socks5h://127.0.0.1:9050"),
            })
        );
        let unusable = shown(
            &wanted,
            Err(ClientPortError::Proxy {
                reason: "no proxy address is entered".to_owned(),
                source: "none".into(),
            }),
        );
        assert_eq!(
            unusable,
            FindServerVm::Failed(FindServerFailure::Proxy {
                reason: Arc::from("no proxy address is entered"),
            })
        );
    }

    #[test]
    fn a_server_is_shown_by_its_name() {
        let name = |typed| Wanted::read(typed).map(|wanted| wanted.name().to_string());
        assert_eq!(
            name("https://matrix.example.org/").as_deref(),
            Some("matrix.example.org")
        );
        assert_eq!(
            name("http://localhost:8008").as_deref(),
            Some("http://localhost:8008"),
            "an address without encryption says so"
        );
    }
}
