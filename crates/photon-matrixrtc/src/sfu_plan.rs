//! Which media servers a call needs: the one we publish on, and every other one a member
//! publishes on.
//!
//! Each homeserver runs its own SFU, and a client publishes on its own homeserver's only. So to
//! see and hear everyone we also join, just to receive, each SFU another member announces, as
//! Element Call does. This is the rule for that, with no I/O and no clock.
//!
//! The addresses come from other people's membership events. Two limits keep a hostile member
//! from abusing them: a plain-text address is refused, and only [`MAX_REMOTE_SFUS`] other
//! servers are joined at once.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use photon_platform::call_media::{ParticipantId, SfuAddress};

/// The most SFUs of other homeservers one call joins. Each costs two peer connections and a
/// signalling socket, and anyone in the room can announce one.
pub const MAX_REMOTE_SFUS: usize = 16;

/// The SFU we publish on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeSfu {
    /// The service our own token comes from.
    pub service_url: String,
    /// Our homeserver.
    pub server_name: String,
    /// The SFU itself, as our grant named it.
    pub url: String,
}

impl HomeSfu {
    /// Whether plain `http` and `ws` addresses are allowed: only when our own service is one,
    /// which is a test stack on this machine.
    #[must_use]
    pub fn allows_plain_text(&self) -> bool {
        self.service_url.starts_with("http://")
    }

    /// Whether `sfu` is the SFU and `LiveKit` room we are already in.
    fn is(&self, sfu: &SfuAddress) -> bool {
        let same_service = sfu
            .service_url
            .as_deref()
            .is_some_and(|url| trimmed(url) == trimmed(&self.service_url));
        let same_sfu = sfu
            .url
            .as_deref()
            .is_some_and(|url| trimmed(url) == trimmed(&self.url))
            && sfu.server_name == self.server_name;
        same_service || same_sfu
    }
}

/// Which SFU connection a member belongs to.
///
/// Two members with the same key are in the same `LiveKit` room, so they share one connection:
/// a second one would join under the same identity and throw the first out.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SfuKey {
    /// Reached through its token service. Two services never share a room, even on one SFU.
    Service(String),
    /// Reached through our homeserver (MSC4195).
    Homeserver { url: String, server_name: String },
}

/// Where one member's media is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// On the SFU we publish on.
    Home,
    /// On another one.
    Remote(SfuKey),
    /// Nowhere we can or will connect to.
    Refused(Refusal),
}

/// Why a member's SFU is not joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Its address is not a secure one.
    Insecure,
    /// The call already joins [`MAX_REMOTE_SFUS`] others.
    TooMany,
}

/// The SFUs a call needs, and who is on which.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SfuPlan {
    routes: HashMap<ParticipantId, Route>,
    remotes: BTreeMap<SfuKey, SfuAddress>,
}

impl SfuPlan {
    /// The SFUs for `members`, each with the address their membership announces.
    ///
    /// `joined` holds the ones the call is on already. They come first when there are too many,
    /// so a flood of new addresses cannot push out people who are being heard.
    #[must_use]
    pub fn new(
        home: &HomeSfu,
        members: &[(ParticipantId, SfuAddress)],
        joined: &BTreeSet<SfuKey>,
    ) -> Self {
        let plain_text = home.allows_plain_text();
        let mut wanted: BTreeMap<SfuKey, SfuAddress> = BTreeMap::new();
        for (_, sfu) in members.iter().filter(|(_, sfu)| !home.is(sfu)) {
            if let Some(key) = key_of(sfu, plain_text) {
                wanted.entry(key).or_insert_with(|| sfu.clone());
            }
        }
        let (kept, new): (Vec<_>, Vec<_>) = wanted
            .into_iter()
            .partition(|(key, _)| joined.contains(key));
        let remotes: BTreeMap<SfuKey, SfuAddress> =
            kept.into_iter().chain(new).take(MAX_REMOTE_SFUS).collect();
        let routes = members
            .iter()
            .map(|(member, sfu)| {
                let route = if home.is(sfu) {
                    Route::Home
                } else {
                    match key_of(sfu, plain_text) {
                        None => Route::Refused(Refusal::Insecure),
                        Some(key) if remotes.contains_key(&key) => Route::Remote(key),
                        Some(_) => Route::Refused(Refusal::TooMany),
                    }
                };
                (member.clone(), route)
            })
            .collect();
        Self { routes, remotes }
    }

    /// Where `member`'s media is. Someone whose membership named no SFU, ourselves included,
    /// is looked for at home.
    #[must_use]
    pub fn route(&self, member: &ParticipantId) -> &Route {
        self.routes.get(member).unwrap_or(&Route::Home)
    }

    /// The other SFUs to join.
    #[must_use]
    pub const fn remotes(&self) -> &BTreeMap<SfuKey, SfuAddress> {
        &self.remotes
    }
}

/// The connection `sfu` is reached over. The token service comes first: it works whether or not
/// our homeserver implements MSC4195.
fn key_of(sfu: &SfuAddress, plain_text: bool) -> Option<SfuKey> {
    if let Some(service_url) = usable_service_url(sfu, plain_text) {
        return Some(SfuKey::Service(service_url.to_owned()));
    }
    usable_sfu_url(sfu, plain_text).map(|url| SfuKey::Homeserver {
        url: url.to_owned(),
        server_name: sfu.server_name.clone(),
    })
}

/// The token service of `sfu`, when it names one it is safe to send a token to.
pub(crate) fn usable_service_url(sfu: &SfuAddress, plain_text: bool) -> Option<&str> {
    sfu.service_url
        .as_deref()
        .map(trimmed)
        .filter(|url| has_scheme(url, "https://", "http://", plain_text))
}

/// The SFU's own address, when it names one it is safe to connect to.
pub(crate) fn usable_sfu_url(sfu: &SfuAddress, plain_text: bool) -> Option<&str> {
    sfu.url
        .as_deref()
        .filter(|url| is_usable_sfu_url(url, plain_text))
}

/// Whether media may be fetched from `url`. The signalling client dials `https` as `wss`.
pub(crate) fn is_usable_sfu_url(url: &str, plain_text: bool) -> bool {
    has_scheme(url, "wss://", "ws://", plain_text)
        || has_scheme(url, "https://", "http://", plain_text)
}

/// Whether `url` has the `secure` scheme, or the `plain` one where that is allowed, and
/// something after it.
fn has_scheme(url: &str, secure: &str, plain: &str, plain_text: bool) -> bool {
    url.strip_prefix(secure)
        .or_else(|| url.strip_prefix(plain).filter(|_| plain_text))
        .is_some_and(|rest| !rest.is_empty())
}

fn trimmed(url: &str) -> &str {
    url.trim_end_matches('/')
}
