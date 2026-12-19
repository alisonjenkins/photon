//! The browser wiring, run in a real browser (`wasm-bindgen-test`).
#![cfg(target_arch = "wasm32")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use photon_web::wire::{Options, secrets, secrets_database, wire};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
fn without_a_passphrase_the_gate_gets_a_vault_to_ask_through() {
    let (_secrets, vault) = secrets(None);
    assert!(vault.is_some());
}

#[wasm_bindgen_test]
fn a_given_passphrase_needs_no_prompt() {
    let (_secrets, vault) = secrets(Some("test-passphrase".to_owned()));
    assert!(vault.is_none());
}

#[wasm_bindgen_test]
fn the_secrets_live_in_their_own_database() {
    assert!(secrets_database().ends_with("-secrets"));
}

#[wasm_bindgen_test]
fn wiring_builds_the_client_and_its_calls_and_hides_the_passphrase() {
    let options = Options {
        secret_passphrase: Some("test-passphrase".to_owned()),
    };
    assert!(!format!("{options:?}").contains("test-passphrase"));
    let wired = wire(options).expect("the browser has a store");
    assert!(wired.vault.is_none());
    assert!(wired.secrets.capabilities().persistent);
}
