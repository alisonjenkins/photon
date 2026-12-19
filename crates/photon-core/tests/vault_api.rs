//! The passphrase gate through `VaultApi`, as a GUI that has only `photon-api` drives it: the
//! typestate steps, the view-model, and the restore only an open gate reaches. The fake vault
//! answers at once, as the browser's store does.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use elementium_platform::BoxFuture;
use photon_api::session::{Password, SessionSlot};
use photon_api::vault::{
    Asking, Mode, PromptFields, Stage, Vault, VaultApi, VaultError, VaultSlot,
};
use photon_core::passphrase::VaultPort;
use photon_core::{Core, FakeCore, FakePort};
use support::{block_on, fake_client};

const PASSPHRASE: &str = "invented passphrase words";

#[derive(Default)]
struct VaultState {
    saved: Option<String>,
    broken: bool,
}

#[derive(Clone, Default)]
struct FakeVault(Arc<Mutex<VaultState>>);

impl VaultPort for FakeVault {
    fn exists(&self) -> BoxFuture<'static, Result<bool, VaultError>> {
        let state = self.0.lock().unwrap();
        let answer = if state.broken {
            Err(VaultError::Storage)
        } else {
            Ok(state.saved.is_some())
        };
        Box::pin(async move { answer })
    }

    fn create(&self, passphrase: Password) -> BoxFuture<'static, Result<(), VaultError>> {
        self.0.lock().unwrap().saved = Some(passphrase.expose().to_owned());
        Box::pin(async { Ok(()) })
    }

    fn unlock(&self, passphrase: Password) -> BoxFuture<'static, Result<(), VaultError>> {
        let right = self.0.lock().unwrap().saved.as_deref() == Some(passphrase.expose());
        Box::pin(async move {
            if right {
                Ok(())
            } else {
                Err(VaultError::WrongPassphrase)
            }
        })
    }

    fn forget(&self) -> BoxFuture<'static, Result<(), VaultError>> {
        self.0.lock().unwrap().saved = None;
        Box::pin(async { Ok(()) })
    }
}

fn core_over(vault: &FakeVault) -> FakeCore {
    Core::new(FakePort::new(fake_client()))
        .0
        .with_vault(Arc::new(vault.clone()))
}

fn pass(text: &str) -> Password {
    Password::new(text.to_owned())
}

fn probe(core: &FakeCore) -> VaultSlot {
    block_on(core.probe(core.gate()))
}

fn asking(slot: VaultSlot) -> Vault<Asking> {
    match slot {
        VaultSlot::Asking(gate) => gate,
        other => panic!("expected a prompt, got {other:?}"),
    }
}

#[test]
fn a_first_run_asks_for_a_new_passphrase_twice_then_opens() {
    let vault = FakeVault::default();
    let core = core_over(&vault);
    let gate = asking(probe(&core));
    assert_eq!(gate.mode(), Mode::Create);
    let prompt = core.vault().snapshot().prompt.clone();
    assert_eq!(prompt.fields, PromptFields::PassphraseAndConfirm);

    let gate = asking(block_on(core.submit(gate, pass(PASSPHRASE), pass("other"))));
    assert!(!core.vault().snapshot().prompt.error.is_empty());

    let slot = block_on(core.submit(gate, pass(PASSPHRASE), pass(PASSPHRASE)));
    assert!(matches!(slot, VaultSlot::Open(_)));
    assert_eq!(core.vault().snapshot().stage, Stage::Open);
}

#[test]
fn a_wrong_passphrase_asks_again_and_the_right_one_opens() {
    let vault = FakeVault::default();
    vault.0.lock().unwrap().saved = Some(PASSPHRASE.to_owned());
    let core = core_over(&vault);
    let gate = asking(probe(&core));
    assert_eq!(gate.mode(), Mode::Unlock);

    let gate = asking(block_on(core.submit(gate, pass("nope"), pass(""))));
    let shown = core.vault().snapshot();
    assert_eq!(shown.stage, Stage::Ask(Mode::Unlock));
    assert!(shown.prompt.error.contains("does not open"));
    assert!(!format!("{shown:?}").contains("nope"));

    let slot = block_on(core.submit(gate, pass(PASSPHRASE), pass("")));
    assert!(matches!(slot, VaultSlot::Open(_)));
}

#[test]
fn forgetting_the_saved_sign_in_asks_for_a_new_passphrase() {
    let vault = FakeVault::default();
    vault.0.lock().unwrap().saved = Some(PASSPHRASE.to_owned());
    let core = core_over(&vault);
    let gate = asking(probe(&core));
    let gate = asking(block_on(core.forget_saved(gate)));
    assert_eq!(gate.mode(), Mode::Create);
    assert!(vault.0.lock().unwrap().saved.is_none());
}

#[test]
fn forgetting_from_a_create_prompt_changes_nothing() {
    let vault = FakeVault::default();
    let core = core_over(&vault);
    let gate = asking(probe(&core));
    let gate = asking(block_on(core.forget_saved(gate)));
    assert_eq!(gate.mode(), Mode::Create);
}

#[test]
fn an_unreachable_store_can_be_retried() {
    let vault = FakeVault::default();
    vault.0.lock().unwrap().broken = true;
    let core = core_over(&vault);
    let VaultSlot::Unavailable(gate) = probe(&core) else {
        panic!("expected unavailable");
    };
    assert!(core.vault().snapshot().prompt.offers_retry);

    vault.0.lock().unwrap().broken = false;
    let slot = block_on(core.probe(core.retry(gate)));
    assert_eq!(asking(slot).mode(), Mode::Create);
}

#[test]
fn a_core_with_no_gate_is_open_at_once_and_restore_follows() {
    let (core, entry) = Core::new(FakePort::new(fake_client()));
    let VaultSlot::Open(open) = probe(&core) else {
        panic!("expected open");
    };
    let restored = block_on(core.opened(open, entry));
    assert!(matches!(restored, SessionSlot::SignedOut(_)));
}
