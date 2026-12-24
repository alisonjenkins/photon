//! The network page over in-memory files and secrets: what it keeps, what it refuses, and that
//! a proxy's password shows up nowhere but in the secret store.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used)]

mod support;
#[path = "../../photon-client/tests/tls/mod.rs"]
mod tls;

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use photon_api::settings::Control;
use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::SettingsApi;
use photon_api::settings::SettingsEditError;
use photon_client::ProxyAddress;
use photon_client::ProxyChoice;
use photon_core::FakeCore;
use photon_core::authorities::AuthorityPrefs;
use photon_core::authorities::AuthoritySettings;
use photon_core::own_certificate::OwnCertificatePrefs;
use photon_core::own_certificate::OwnCertificateSettings;
use photon_core::own_certificate::OwnCertificateSettingsError;
use photon_core::proxy::ProxyError;
use photon_core::proxy::ProxyPrefs;
use photon_core::proxy::ProxySettings;
use photon_core::runtime::Executor;
use photon_core::settings::MemoryStorage;
use photon_core::settings::SettingsStorage;
use photon_core::settings::setting_path;
use photon_platform::SecretStore;
use photon_platform::fake::FakeSecretStore;
use support::block_on;
use support::fake_client;
use support::fake_core;
use tls::TestAuthority;

const DIR: &str = "/settings";
const WAIT: Duration = Duration::from_secs(10);
const SYSTEM: usize = 0;
const DIRECT: usize = 1;
const PROXY: usize = 2;

struct Network {
    core: FakeCore,
    storage: Arc<MemoryStorage>,
    settings: ProxySettings,
    secrets: Arc<FakeSecretStore>,
    _executor: Executor,
}

impl Network {
    fn over(storage: Arc<MemoryStorage>, dir: Option<PathBuf>) -> Self {
        let files: Arc<dyn SettingsStorage> = Arc::<MemoryStorage>::clone(&storage);
        let settings = ProxySettings::kept_in(files, dir);
        let secrets = Arc::new(FakeSecretStore::default());
        let store: Arc<dyn SecretStore> = Arc::<FakeSecretStore>::clone(&secrets);
        let executor = Executor::new().expect("executor");
        let core = fake_core(&fake_client());
        core.network_page()
            .start(settings.clone(), store, executor.spawner());
        let network = Self {
            core,
            storage,
            settings,
            secrets,
            _executor: executor,
        };
        network.settled();
        network
    }

    fn new() -> Self {
        Self::over(Arc::default(), Some(PathBuf::from(DIR)))
    }

    fn page(&self) -> Page {
        self.core
            .settings()
            .snapshot()
            .pages
            .iter()
            .find(|page| page.info.id == "network")
            .expect("a network page")
            .clone()
    }

    fn text(&self) -> String {
        format!("{:?}", self.page())
    }

    fn settled(&self) {
        let start = Instant::now();
        while self.text().contains("Saving") {
            assert!(start.elapsed() < WAIT, "the page is still saving");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn edit(&self, row: &str, edit: Edit) -> Result<(), SettingsEditError> {
        let done = self.core.edit_setting("network", row, edit);
        self.settled();
        done
    }

    fn enter(&self, address: &str) {
        self.edit("mode", Edit::Choose(PROXY)).expect("the mode");
        self.edit("address", Edit::Text(address.to_owned()))
            .expect("the address");
    }

    fn choice(&self) -> Result<ProxyChoice, ProxyError> {
        block_on(self.settings.choice(&*self.secrets))
    }

    fn file(&self) -> String {
        let bytes = self
            .storage
            .read(&setting_path::<ProxyPrefs>(Path::new(DIR)))
            .expect("read")
            .unwrap_or_default();
        String::from_utf8(bytes).expect("text")
    }
}

fn through(address: &str) -> ProxyChoice {
    ProxyChoice::Through(ProxyAddress::parse(address).expect("a proxy address"))
}

fn selected(page: &Page) -> Option<usize> {
    page.rows.iter().find_map(|row| match &row.control {
        Control::Choice { selected, .. } => Some(*selected),
        _ => None,
    })
}

#[test]
fn the_page_is_shown_only_by_a_frontend_that_starts_it() {
    let core = fake_core(&fake_client());
    assert!(
        core.settings()
            .snapshot()
            .pages
            .iter()
            .all(|page| page.info.id != "network")
    );
    assert_eq!(selected(&Network::new().page()), Some(SYSTEM));
}

#[test]
fn each_choice_is_what_the_next_client_uses() {
    let network = Network::new();
    network.edit("mode", Edit::Choose(DIRECT)).expect("direct");
    assert_eq!(network.choice().expect("a choice"), ProxyChoice::Direct);

    network.enter("socks5h://127.0.0.1:9050");
    assert_eq!(
        network.choice().expect("a choice"),
        through("socks5h://127.0.0.1:9050")
    );

    network.edit("mode", Edit::Choose(SYSTEM)).expect("system");
    assert_eq!(network.choice().expect("a choice"), ProxyChoice::System);
    network.edit("mode", Edit::Choose(PROXY)).expect("proxy");
    assert_eq!(
        network.choice().expect("the address was kept"),
        through("socks5h://127.0.0.1:9050")
    );
}

#[test]
fn choosing_a_proxy_without_an_address_connects_to_nothing_and_says_so() {
    let network = Network::new();
    network.edit("mode", Edit::Choose(PROXY)).expect("proxy");
    assert!(matches!(network.choice(), Err(ProxyError::NoAddress)));
    let page = network.text();
    assert!(page.contains("Photon cannot connect"), "{page}");
    assert!(page.contains("no proxy address is entered"), "{page}");
}

#[test]
fn the_page_says_what_does_not_use_the_proxy_and_when_a_change_applies() {
    let page = Network::new().text();
    for said in [
        "Calls do not use the proxy",
        "media server",
        "restart Photon",
    ] {
        assert!(page.contains(said), "{said}: {page}");
    }
}

#[test]
fn a_bad_address_is_refused_without_repeating_it_and_changes_nothing() {
    let network = Network::new();
    network.enter("http://proxy.example:3128");
    let before = network.file();
    for bad in [
        "ftp://me:hunter2@proxy",
        "me:hunter2@proxy",
        "http://me:hunter2@",
    ] {
        let refused = network
            .edit("address", Edit::Text(bad.to_owned()))
            .expect_err("not a proxy address");
        assert!(matches!(refused, SettingsEditError::Refused { .. }));
        assert!(!format!("{refused} {refused:?}").contains("hunter2"));
    }
    assert_eq!(network.file(), before);
}

#[test]
fn a_password_is_only_in_the_secret_store() {
    let network = Network::new();
    network.enter("http://me:hunter2@proxy.example:3128");
    assert_eq!(
        network.choice().expect("a choice"),
        through("http://me:hunter2@proxy.example:3128")
    );
    assert!(!network.file().contains("hunter2"), "in the file");
    let shown = format!("{:?}", network.core.settings().snapshot());
    assert!(!shown.contains("hunter2"), "on the page");
    assert!(shown.contains("saved in your keyring"), "{shown}");
}

#[test]
fn the_password_stays_with_its_address_and_goes_with_it() {
    let network = Network::new();
    network.enter("http://me:hunter2@proxy.example:3128");
    // The page shows the address without the password; sending that back is no change.
    network.enter("http://me@proxy.example:3128");
    assert_eq!(
        network.choice().expect("a choice"),
        through("http://me:hunter2@proxy.example:3128")
    );

    network.enter("http://me@other.example:3128");
    assert_eq!(
        network.choice().expect("a choice"),
        through("http://me@other.example:3128")
    );
    assert!(block_on(network.secrets.get("network_proxy")).is_err());
}

#[test]
fn a_password_can_be_forgotten() {
    let network = Network::new();
    network.enter("http://me:hunter2@proxy.example:3128");
    network
        .edit("password", Edit::Action("forget"))
        .expect("forgotten");
    assert_eq!(
        network.choice().expect("a choice"),
        through("http://me@proxy.example:3128")
    );
    assert!(block_on(network.secrets.get("network_proxy")).is_err());
}

#[test]
fn the_last_of_several_quick_addresses_is_kept_with_its_password() {
    let network = Network::new();
    network.edit("mode", Edit::Choose(PROXY)).expect("proxy");
    for port in 1..=20 {
        network
            .core
            .edit_setting(
                "network",
                "address",
                Edit::Text(format!("http://me:pw{port}@proxy.example:{port}")),
            )
            .expect("an address");
    }
    network.settled();
    assert_eq!(
        network.choice().expect("a choice"),
        through("http://me:pw20@proxy.example:20")
    );
}

#[test]
fn a_file_that_does_not_read_lights_no_choice_and_choosing_again_mends_it() {
    let storage = Arc::<MemoryStorage>::default();
    storage
        .write(&setting_path::<ProxyPrefs>(Path::new(DIR)), b"broken")
        .expect("written");
    let network = Network::over(storage, Some(PathBuf::from(DIR)));
    assert!(network.choice().is_err());
    assert!(network.text().contains("Photon cannot connect"));
    assert!(selected(&network.page()).is_some_and(|lit| lit > PROXY));

    network.edit("mode", Edit::Choose(DIRECT)).expect("direct");
    assert_eq!(network.choice().expect("a choice"), ProxyChoice::Direct);
}

#[test]
fn a_choice_that_cannot_be_kept_is_refused() {
    let network = Network::over(Arc::default(), None);
    let refused = network.edit("mode", Edit::Choose(DIRECT));
    assert!(matches!(refused, Err(SettingsEditError::Save { .. })));
}

/// Enter the path of a file that holds `bytes`.
fn trust(network: &Network, bytes: &[u8]) -> Result<(), SettingsEditError> {
    network
        .storage
        .write(Path::new("/home/me/ca.crt"), bytes)
        .expect("written");
    network.edit("authority", Edit::Text(" /home/me/ca.crt ".to_owned()))
}

fn trusted(network: &Network) -> Vec<Vec<u8>> {
    AuthoritySettings::beside(network.settings.clone())
        .read()
        .expect("authorities")
        .der()
        .to_vec()
}

#[test]
fn an_authority_is_trusted_from_its_file_until_it_is_forgotten() {
    let network = Network::new();
    assert!(trusted(&network).is_empty());
    let authority = TestAuthority::new().der();
    trust(&network, &authority).expect("trusted");
    assert_eq!(trusted(&network), [authority]);
    let page = network.text();
    for said in [tls::NAME, "Valid until 2090-01-01", "SHA-256 "] {
        assert!(page.contains(said), "{said}: {page}");
    }

    // The copy is what counts, not the file.
    network
        .storage
        .write(Path::new("/home/me/ca.crt"), b"")
        .expect("written");
    assert_eq!(trusted(&network).len(), 1);

    network
        .edit("trusted", Edit::Action("forget_authority"))
        .expect("forgotten");
    assert!(trusted(&network).is_empty());
    assert!(!network.text().contains(tls::NAME));
}

#[test]
fn a_file_that_is_no_authority_is_refused_and_changes_nothing() {
    let network = Network::new();
    trust(&network, &TestAuthority::new().der()).expect("trusted");
    let before = trusted(&network);
    let refused = trust(&network, b"hello").expect_err("no certificate");
    assert!(refused.to_string().contains("holds no certificate"), "{refused}");
    for (path, reason) in [
        ("/home/me/missing.pem", "no such file"),
        ("ca.crt", "whole path"),
    ] {
        let refused = network
            .edit("authority", Edit::Text(path.to_owned()))
            .expect_err("no file");
        assert!(matches!(refused, SettingsEditError::Refused { .. }));
        assert!(refused.to_string().contains(reason), "{refused}");
    }
    assert_eq!(trusted(&network), before);
}

#[test]
fn a_damaged_copy_is_said_and_can_be_forgotten() {
    let storage = Arc::<MemoryStorage>::default();
    let kept = setting_path::<AuthorityPrefs>(Path::new(DIR));
    storage.write(&kept, b"broken").expect("written");
    let network = Network::over(storage, Some(PathBuf::from(DIR)));
    assert!(network.text().contains("the certificate settings cannot be read"));
    network
        .edit("trusted", Edit::Action("forget_authority"))
        .expect("forgotten");
    assert!(trusted(&network).is_empty());
    assert!(!network.text().contains("cannot connect"));
}

/// The path every test's own certificate is at.
const OWN: &str = "/home/me/me.pem";

fn show(network: &Network, file: &str) -> Result<(), SettingsEditError> {
    network
        .storage
        .write(Path::new(OWN), file.as_bytes())
        .expect("written");
    network.edit("own_certificate", Edit::Text(OWN.to_owned()))
}

fn own(network: &Network) -> Result<Option<Vec<Vec<u8>>>, OwnCertificateSettingsError> {
    let settings = OwnCertificateSettings::beside(network.settings.clone());
    let own = block_on(settings.certificate(&*network.secrets))?;
    Ok(own.map(|own| own.chain().der().to_vec()))
}

#[test]
fn an_own_certificate_is_kept_with_its_key_in_the_secret_store_alone() {
    let network = Network::new();
    let mine = TestAuthority::new().server(2090);
    show(&network, &mine.pem()).expect("kept");
    assert_eq!(own(&network).expect("usable"), Some(vec![mine.der.to_vec()]));

    let file = network
        .storage
        .read(&setting_path::<OwnCertificatePrefs>(Path::new(DIR)))
        .expect("read")
        .expect("a file");
    assert!(!String::from_utf8_lossy(&file).contains("PRIVATE"));
    let page = network.text();
    assert!(page.contains("Your certificate"), "{page}");
    assert!(!page.contains("PRIVATE"), "{page}");
    assert!(!page.contains("cannot connect"), "{page}");

    let changed = TestAuthority::new().server(2090);
    show(&network, &changed.pem()).expect("changed");
    assert_eq!(
        own(&network).expect("usable"),
        Some(vec![changed.der.to_vec()])
    );

    network
        .edit(
            "own_certificate_shown",
            Edit::Action("forget_own_certificate"),
        )
        .expect("forgotten");
    assert_eq!(own(&network).expect("none"), None);
    assert!(block_on(network.secrets.get("network_own_certificate")).is_err());
}

#[test]
fn a_file_without_a_key_changes_nothing() {
    let network = Network::new();
    let mine = TestAuthority::new().server(2090);
    show(&network, &mine.pem()).expect("kept");
    let whole = mine.pem();
    let (certificate, _) = whole.split_once("-----BEGIN PRIVATE").expect("a key");
    let refused = show(&network, certificate).expect_err("no key");
    assert!(refused.to_string().contains("no private key"), "{refused}");
    assert_eq!(own(&network).expect("usable"), Some(vec![mine.der.to_vec()]));
}

#[test]
fn an_own_certificate_whose_key_is_gone_connects_to_nothing_and_says_so() {
    let network = Network::new();
    show(&network, &TestAuthority::new().server(2090).pem()).expect("kept");
    block_on(network.secrets.delete("network_own_certificate")).expect("deleted");
    assert!(matches!(
        own(&network),
        Err(OwnCertificateSettingsError::KeyMissing)
    ));
    network.edit("mode", Edit::Choose(SYSTEM)).expect("system");
    let page = network.text();
    assert!(page.contains("Photon cannot connect"), "{page}");
    assert!(page.contains("add its file again"), "{page}");
}
