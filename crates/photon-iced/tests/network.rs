//! The network page is reachable before anybody is signed in: a homeserver behind a proxy
//! cannot be signed in to until the proxy is chosen.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::settings::Edit;
use photon_core::proxy::ProxySettings;
use photon_core::runtime::Executor;
use photon_core::settings::MemoryStorage;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use photon_platform::fake::FakeSecretStore;
use support::click;
use support::client;
use support::send;
use support::shell_core_port;
use support::shows;

/// Where "Proxy address" stands among the choices.
const PROXY_ADDRESS: usize = 2;

#[test]
fn a_proxy_can_be_chosen_while_signed_out() {
    let executor = Executor::new().expect("executor");
    let (mut shell, core, _port) = shell_core_port(client());
    core.network_page().start(
        ProxySettings::kept_in(Arc::new(MemoryStorage::default()), Some("/settings".into())),
        Arc::new(FakeSecretStore::default()),
        executor.spawner(),
    );
    assert!(shows(&shell, "Sign in"));

    click(&mut shell, "Settings");
    click(&mut shell, "Network");
    assert!(shows(&shell, "Calls do not use the proxy"));
    assert!(!shows(&shell, "Photon cannot connect"));

    send(
        &mut shell,
        Message::Settings(SettingsMsg::Edit {
            page: "network",
            row: "mode",
            edit: Edit::Choose(PROXY_ADDRESS),
        }),
    );
    assert!(shows(&shell, "Photon cannot connect"));
}
