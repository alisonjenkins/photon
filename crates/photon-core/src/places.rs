//! Where each account signed in on this device is kept (backlog row B125).
//!
//! The first account stays where Photon always kept its one account: `store` and `session.json`
//! in the data folder, its secrets under their plain names. Each other account has a folder of
//! its own, `accounts/<number>`, with the same two names in it, and its number added to the names
//! of its secrets. So no account can reach another's store or overwrite its secrets, not even two
//! sign-ins to one account, and nothing of the first account moves.
//!
//! Which accounts there are is read from their session files. `accounts/current` only says which
//! one to start with.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_client::StoreLocation;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::BoxFuture;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::SecretDeleteError;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::SecretGetError;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::SecretSetError;
use photon_platform::SecretStore;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::SecretStoreCaps;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::SecretStoreKind;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::SecretValue;

use crate::session_meta::SessionMetaFile;

/// The account that is where Photon always kept its one account.
const FIRST: AccountId = AccountId::new(1);

/// Where one account is kept.
#[derive(Clone)]
pub struct Place {
    pub id: AccountId,
    pub store: StoreLocation,
    /// `None` on a target that keeps no session between launches.
    pub session_file: Option<SessionMetaFile>,
    /// The secret store, as this account sees it.
    pub secrets: Arc<dyn SecretStore>,
}

/// An account signed in on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedAccount {
    pub id: AccountId,
    pub user_id: String,
    pub in_use: bool,
}

/// Something new for an account that is not in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherNews {
    pub account: AccountId,
    pub news: photon_client::AccountNews,
}

/// The places of the accounts on this device, one of which is in use.
pub struct Places {
    first: Place,
    /// The folder of the other accounts; `None` where only one can be kept.
    others: Option<PathBuf>,
    current: Mutex<Place>,
}

impl Places {
    /// The places beside the first account's `store` and `session_file`, using the account that
    /// was used last.
    pub fn new(
        secrets: Arc<dyn SecretStore>,
        store: StoreLocation,
        session_file: Option<SessionMetaFile>,
    ) -> Self {
        // The browser's stores are not files, and its sign-in page loads Photon again.
        let others = if cfg!(target_arch = "wasm32") {
            None
        } else {
            session_file
                .as_ref()
                .map(|file| file.path().with_file_name("accounts"))
        };
        let first = Place {
            id: FIRST,
            store,
            session_file,
            secrets,
        };
        let places = Self {
            current: Mutex::new(first.clone()),
            first,
            others,
        };
        if let Some(place) = places.to_start_with() {
            places.use_place(place);
        }
        places
    }

    /// The place of the account in use, or that signs in next.
    pub fn current(&self) -> Place {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether more than one account can be kept.
    pub const fn keeps_several(&self) -> bool {
        self.others.is_some()
    }

    /// The accounts signed in on this device, the first place first.
    pub fn saved(&self) -> Vec<SavedAccount> {
        let in_use = self.current().id;
        self.ids()
            .into_iter()
            .filter_map(|id| {
                Some(SavedAccount {
                    id,
                    user_id: user_of(&self.place(id)?)?,
                    in_use: id == in_use,
                })
            })
            .collect()
    }

    /// The places of the accounts signed in on this device that are not in use.
    pub fn others(&self) -> Vec<Place> {
        let others = self.saved().into_iter().filter(|saved| !saved.in_use);
        others.filter_map(|saved| self.place(saved.id)).collect()
    }

    /// Use the place of `next` from now on. `false`, with nothing changed, when there is no such
    /// account or no second one can be kept.
    pub fn choose(&self, next: AccountChoice) -> bool {
        let place = match next {
            AccountChoice::Saved(id) => self.place(id).filter(|place| user_of(place).is_some()),
            AccountChoice::New => self.free_place(),
        };
        place.is_some_and(|place| {
            tracing::info!(
                account = place.id.get(),
                ?next,
                "using another account's place"
            );
            self.use_place(place);
            true
        })
    }

    /// Start with the account of `place` next time.
    ///
    /// # Errors
    /// The file that says so cannot be read or written.
    pub fn remember(&self, place: &Place) -> std::io::Result<()> {
        let Some(file) = self.current_file() else {
            return Ok(());
        };
        // Someone with one account has no use for the file.
        if place.id == FIRST && crate::runtime::read_session_meta(&file)?.is_none() {
            return Ok(());
        }
        crate::runtime::write_session_meta(&file, place.id.get().to_string().as_bytes())
    }

    fn use_place(&self, place: Place) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = place;
    }

    fn current_file(&self) -> Option<PathBuf> {
        Some(self.others.as_ref()?.join("current"))
    }

    /// The last account used, else any account that is signed in, else the last place used: an
    /// account the homeserver signed out left its room keys there for its next sign-in.
    fn to_start_with(&self) -> Option<Place> {
        let bytes = crate::runtime::read_session_meta(&self.current_file()?).ok()??;
        let last = std::str::from_utf8(&bytes).ok()?.trim().parse().ok()?;
        let last = self.place(AccountId::new(last))?;
        if user_of(&last).is_some() {
            return Some(last);
        }
        let other = self.saved().first().and_then(|saved| self.place(saved.id));
        Some(other.unwrap_or(last))
    }

    /// The numbers that have a place, in order.
    fn ids(&self) -> Vec<AccountId> {
        let entries = self
            .others
            .as_ref()
            .and_then(|others| std::fs::read_dir(others).ok());
        let mut ids: Vec<AccountId> = entries
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
            .filter(|id| *id > FIRST.get())
            .map(AccountId::new)
            .collect();
        ids.push(FIRST);
        ids.sort_unstable();
        ids
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn place(&self, id: AccountId) -> Option<Place> {
        if id == FIRST {
            return Some(self.first.clone());
        }
        let folder = self.others.as_ref()?.join(id.get().to_string());
        Some(Place {
            id,
            store: folder.join("store"),
            session_file: Some(SessionMetaFile::new(folder.join("session.json"))),
            secrets: Arc::new(OwnSecrets {
                secrets: Arc::clone(&self.first.secrets),
                id,
            }),
        })
    }

    #[cfg(target_arch = "wasm32")]
    fn place(&self, id: AccountId) -> Option<Place> {
        (id == FIRST).then(|| self.first.clone())
    }

    /// A place that holds nothing.
    #[cfg(not(target_arch = "wasm32"))]
    fn free_place(&self) -> Option<Place> {
        self.others.as_ref()?;
        let in_use = self.current().id;
        (FIRST.get()..=u32::MAX)
            .map(AccountId::new)
            .filter(|id| *id != in_use)
            .filter_map(|id| self.place(id))
            .find(|place| !holds_anything(place))
    }

    #[cfg(target_arch = "wasm32")]
    #[allow(clippy::unused_self, reason = "same signature as the native build")]
    const fn free_place(&self) -> Option<Place> {
        None
    }
}

/// Whether `place` has an account, or something an account left behind, such as the room keys of
/// one its homeserver signed out: a sign-in there as someone else would delete them.
#[cfg(not(target_arch = "wasm32"))]
fn holds_anything(place: &Place) -> bool {
    let session = place.session_file.as_ref().map(SessionMetaFile::path);
    let kept = place.store.with_extension("retired");
    // What cannot be looked at may be there.
    let there = |path: &std::path::Path| path.try_exists().unwrap_or(true);
    session.is_some_and(there) || there(&place.store) || there(&kept)
}

/// Who is signed in at `place`.
fn user_of(place: &Place) -> Option<String> {
    let file = place.session_file.as_ref()?;
    match file.load() {
        Ok(meta) => Some(meta?.user_id),
        Err(error) => {
            tracing::warn!(%error, account = place.id.get(), "a saved account could not be read");
            None
        }
    }
}

/// The secret store as an account other than the first sees it: every name has the account's
/// number in it.
#[cfg(not(target_arch = "wasm32"))]
struct OwnSecrets {
    secrets: Arc<dyn SecretStore>,
    id: AccountId,
}

#[cfg(not(target_arch = "wasm32"))]
impl OwnSecrets {
    fn own(&self, key: &str) -> String {
        format!("{key}#account-{}", self.id.get())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SecretStore for OwnSecrets {
    fn capabilities(&self) -> SecretStoreCaps {
        self.secrets.capabilities()
    }

    fn kind(&self) -> SecretStoreKind {
        self.secrets.kind()
    }

    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<SecretValue, SecretGetError>> {
        let key = self.own(key);
        Box::pin(async move { self.secrets.get(&key).await })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> BoxFuture<'a, Result<(), SecretSetError>> {
        let key = self.own(key);
        Box::pin(async move { self.secrets.set(&key, value).await })
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), SecretDeleteError>> {
        let key = self.own(key);
        Box::pin(async move { self.secrets.delete(&key).await })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::expect_used)]
mod tests {
    use std::path::Path;

    use photon_client::AuthKind;
    use photon_client::SessionMeta;
    use photon_platform::fake::FakeSecretStore;

    use super::*;

    fn places(dir: &Path) -> Places {
        Places::new(
            Arc::new(FakeSecretStore::default()),
            dir.join("store"),
            Some(SessionMetaFile::new(dir.join("session.json"))),
        )
    }

    fn sign_in(places: &Places, user_id: &str) -> Place {
        let place = places.current();
        let meta = SessionMeta {
            user_id: user_id.to_owned(),
            device_id: "D".to_owned(),
            homeserver: "https://example.org".to_owned(),
            auth_kind: AuthKind::Password,
            oauth_client_id: None,
        };
        let file = place.session_file.clone().expect("a session file");
        file.save(&meta).expect("saved");
        places.remember(&place).expect("remembered");
        place
    }

    fn users(places: &Places) -> Vec<(String, bool)> {
        let saved = places.saved().into_iter();
        saved.map(|saved| (saved.user_id, saved.in_use)).collect()
    }

    #[test]
    fn one_account_stays_where_it_always_was() {
        let dir = tempfile::tempdir().expect("temp dir");
        let places = places(dir.path());

        let place = sign_in(&places, "@a:example.org");

        assert_eq!(place.store, dir.path().join("store"));
        assert_eq!(users(&places), [("@a:example.org".to_owned(), true)]);
        assert!(
            !dir.path().join("accounts").exists(),
            "nothing is made for others"
        );
    }

    #[test]
    fn a_second_account_has_its_own_files_and_the_first_keeps_its_own() {
        let dir = tempfile::tempdir().expect("temp dir");
        let places = places(dir.path());
        let first = sign_in(&places, "@a:example.org");

        assert!(places.choose(AccountChoice::New));
        let second = sign_in(&places, "@b:example.org");

        assert_ne!(first.id, second.id);
        assert!(second.store.starts_with(dir.path().join("accounts")));
        assert_eq!(
            users(&places),
            [
                ("@a:example.org".to_owned(), false),
                ("@b:example.org".to_owned(), true)
            ]
        );
        assert!(places.choose(AccountChoice::Saved(first.id)));
        assert_eq!(places.current().store, first.store);
    }

    #[tokio::test]
    async fn two_sign_ins_to_one_account_do_not_share_a_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let places = places(dir.path());
        let first = sign_in(&places, "@a:example.org");
        assert!(places.choose(AccountChoice::New));
        let second = sign_in(&places, "@a:example.org");
        let secret = |bytes: &[u8]| SecretValue::new(bytes.to_vec());

        first.secrets.set("k", secret(b"one")).await.expect("set");
        second.secrets.set("k", secret(b"two")).await.expect("set");
        second.secrets.delete("k").await.expect("deleted");

        let kept = first.secrets.get("k").await.expect("still there");
        assert_eq!(kept.expose(), b"one");
        assert!(second.secrets.get("k").await.is_err());
    }

    #[test]
    fn the_next_start_uses_the_account_used_last() {
        let dir = tempfile::tempdir().expect("temp dir");
        let before = places(dir.path());
        let first = sign_in(&before, "@a:example.org");
        assert!(before.choose(AccountChoice::New));
        let second = sign_in(&before, "@b:example.org");
        assert_eq!(places(dir.path()).current().id, second.id);

        assert!(before.choose(AccountChoice::Saved(first.id)));
        before.remember(&first).expect("remembered");
        assert_eq!(places(dir.path()).current().id, first.id);
    }

    #[test]
    fn a_start_after_the_last_account_signed_out_uses_another() {
        let dir = tempfile::tempdir().expect("temp dir");
        let before = places(dir.path());
        let first = sign_in(&before, "@a:example.org");
        assert!(before.choose(AccountChoice::New));
        let second = sign_in(&before, "@b:example.org");
        let file = second.session_file.expect("a session file");
        file.clear().expect("cleared");

        assert_eq!(places(dir.path()).current().id, first.id);
    }

    #[test]
    fn an_account_not_added_after_all_is_not_started_with() {
        let dir = tempfile::tempdir().expect("temp dir");
        let before = places(dir.path());
        let first = sign_in(&before, "@a:example.org");

        assert!(before.choose(AccountChoice::New));

        assert_eq!(places(dir.path()).current().id, first.id);
    }

    #[test]
    fn a_place_that_still_has_room_keys_is_not_given_to_a_new_account() {
        let dir = tempfile::tempdir().expect("temp dir");
        let places = places(dir.path());
        sign_in(&places, "@a:example.org");
        assert!(places.choose(AccountChoice::New));
        let ended = sign_in(&places, "@b:example.org");
        assert!(places.choose(AccountChoice::Saved(FIRST)));
        ended
            .session_file
            .expect("a session file")
            .clear()
            .expect("cleared");
        let kept = ended.store.with_file_name("store.retired");
        std::fs::create_dir_all(&kept).expect("kept");

        assert!(places.choose(AccountChoice::New));

        assert_ne!(places.current().id, ended.id);
        assert!(kept.exists());
    }

    #[test]
    fn an_account_that_is_not_there_is_not_chosen() {
        let dir = tempfile::tempdir().expect("temp dir");
        let places = places(dir.path());
        let first = sign_in(&places, "@a:example.org");

        assert!(!places.choose(AccountChoice::Saved(AccountId::new(7))));

        assert_eq!(places.current().id, first.id);
    }

    #[test]
    fn a_target_that_saves_nothing_keeps_one_account() {
        let secrets = Arc::new(FakeSecretStore::default());
        let places = Places::new(secrets, PathBuf::from("store"), None);

        assert!(!places.keeps_several());
        assert!(!places.choose(AccountChoice::New));
    }
}
