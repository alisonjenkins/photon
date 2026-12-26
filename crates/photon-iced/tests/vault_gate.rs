//! The browser's passphrase gate in front of restoring the saved session, over the real core
//! with an in-memory store (spec 017, T048).
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_platform::BoxFuture;
use photon_api::session::Password;
use photon_api::vault::VaultError;
use photon_core::passphrase::VaultPort;
use photon_core::{Core, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_iced::vault_gate::{GateField, GateMsg, PASSPHRASE_FIELD, REPEAT_FIELD};
use support::keyboard::{Key, Keyboard};
use support::{click, client, room, run, send, shows};

const GENERAL: &str = "!general:example.org";
const PASSPHRASE: &str = "invented passphrase words";

#[derive(Default)]
struct Store {
    saved: Option<String>,
    broken: bool,
}

/// The browser's store, in memory.
#[derive(Clone, Default)]
struct FakeVault(Arc<Mutex<Store>>);

impl FakeVault {
    fn saved(passphrase: &str) -> Self {
        let vault = Self::default();
        vault.0.lock().unwrap().saved = Some(passphrase.to_owned());
        vault
    }
}

impl VaultPort for FakeVault {
    fn exists(&self) -> BoxFuture<'static, Result<bool, VaultError>> {
        let store = self.0.lock().unwrap();
        let answer = if store.broken {
            Err(VaultError::Storage)
        } else {
            Ok(store.saved.is_some())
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

/// A client with a saved session whose rooms include General.
fn saved_client() -> photon_client::fake::FakeClient {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let mut first = support::shell(client.clone());
    support::sign_in(&mut first);
    client
}

fn restoring(client: photon_client::fake::FakeClient, vault: &FakeVault) -> Shell<FakeCore> {
    let (core, signed_out) = Core::new(FakePort::new(client));
    let core = core.with_vault(Arc::new(vault.clone()));
    let (mut shell, task) = Shell::restoring(Arc::new(core), signed_out);
    run(&mut shell, task);
    shell
}

fn type_in(shell: &mut Shell<FakeCore>, field: GateField, text: &str) {
    send(shell, Message::Gate(GateMsg::Typed(field, text.to_owned())));
}

#[test]
fn the_first_run_chooses_a_passphrase_then_shows_the_sign_in_form() {
    let vault = FakeVault::default();
    let mut shell = restoring(client(), &vault);
    assert!(shows(&shell, "Choose a passphrase"));
    assert!(!shows(&shell, "Sign in"), "the form showed past the gate");

    type_in(&mut shell, GateField::Passphrase, PASSPHRASE);
    type_in(&mut shell, GateField::Confirm, PASSPHRASE);
    click(&mut shell, "Save passphrase");

    assert!(!shows(&shell, "Choose a passphrase"));
    assert!(
        shows(&shell, "Sign in"),
        "nothing was saved, so the form shows"
    );
    assert_eq!(vault.0.lock().unwrap().saved.as_deref(), Some(PASSPHRASE));
}

#[test]
fn enter_goes_on_to_the_repeat_and_then_saves() {
    let mut shell = restoring(client(), &FakeVault::default());
    let mut keyboard = Keyboard::new();

    keyboard.focus(shell.view(), PASSPHRASE_FIELD);
    let first = keyboard.press(shell.view(), Key::Enter);
    assert!(matches!(first[..], [Message::Gate(GateMsg::Repeat)]));
    send(&mut shell, Message::Gate(GateMsg::Repeat));

    keyboard.focus(shell.view(), REPEAT_FIELD);
    let second = keyboard.press(shell.view(), Key::Enter);
    assert!(matches!(second[..], [Message::Gate(GateMsg::Submit)]));
}

#[test]
fn two_different_passphrases_are_refused() {
    let mut shell = restoring(client(), &FakeVault::default());

    type_in(&mut shell, GateField::Passphrase, PASSPHRASE);
    type_in(&mut shell, GateField::Confirm, "something else");
    click(&mut shell, "Save passphrase");

    assert!(shows(&shell, "The two passphrases are not the same."));
    assert!(shows(&shell, "Choose a passphrase"));
}

#[test]
fn the_right_passphrase_unlocks_and_restores_the_saved_session() {
    let mut shell = restoring(saved_client(), &FakeVault::saved(PASSPHRASE));
    assert!(shows(&shell, "Enter your passphrase"));

    type_in(&mut shell, GateField::Passphrase, "not it");
    click(&mut shell, "Unlock");
    assert!(shows(
        &shell,
        "That passphrase does not open the saved sign-in. Try again."
    ));

    type_in(&mut shell, GateField::Passphrase, PASSPHRASE);
    click(&mut shell, "Unlock");
    send(&mut shell, Message::CoreChanged);

    assert!(!shows(&shell, "Enter your passphrase"));
    assert!(
        shows(&shell, "General"),
        "the saved session was not restored"
    );
}

#[test]
fn forgetting_the_saved_sign_in_asks_for_a_new_passphrase() {
    let vault = FakeVault::saved(PASSPHRASE);
    let mut shell = restoring(client(), &vault);

    click(&mut shell, "Forget saved sign-in");

    assert!(shows(&shell, "Choose a passphrase"));
    assert_eq!(vault.0.lock().unwrap().saved, None);
}

#[test]
fn an_unreachable_store_offers_to_try_again() {
    let vault = FakeVault::default();
    vault.0.lock().unwrap().broken = true;
    let mut shell = restoring(client(), &vault);
    assert!(shows(&shell, "Photon cannot reach this browser's storage"));

    vault.0.lock().unwrap().broken = false;
    click(&mut shell, "Try again");

    assert!(shows(&shell, "Choose a passphrase"));
}

#[test]
fn a_step_the_gate_cannot_take_now_is_ignored() {
    let mut shell = restoring(client(), &FakeVault::default());

    send(&mut shell, Message::Gate(GateMsg::Retry));
    send(&mut shell, Message::Gate(GateMsg::Forget));

    assert!(
        shows(&shell, "Choose a passphrase"),
        "an ignored step lost the gate"
    );
    type_in(&mut shell, GateField::Passphrase, PASSPHRASE);
    type_in(&mut shell, GateField::Confirm, PASSPHRASE);
    click(&mut shell, "Save passphrase");
    assert!(shows(&shell, "Sign in"));
}

#[test]
fn enter_on_the_focused_unlock_button_submits() {
    use support::keyboard::{Key, Keyboard};
    let shell = restoring(saved_client(), &FakeVault::saved(PASSPHRASE));

    // The passphrase field, then Unlock, then Forget.
    let mut keys = Keyboard::new();
    for _ in 0..2 {
        let _ = keys.press(shell.view(), Key::Tab);
    }
    assert_eq!(
        keys.press(shell.view(), Key::Enter),
        vec![Message::Gate(GateMsg::Submit)]
    );
    let _ = keys.press(shell.view(), Key::Tab);
    assert_eq!(
        keys.press(shell.view(), Key::Space),
        vec![Message::Gate(GateMsg::Forget)]
    );
}

#[test]
fn without_a_gate_the_restore_goes_straight_through() {
    let (core, signed_out) = Core::new(FakePort::new(saved_client()));
    let (mut shell, task) = Shell::restoring(Arc::new(core), signed_out);
    run(&mut shell, task);
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "General"));
}

#[test]
fn enter_in_the_field_submits_only_when_it_is_the_last_one() {
    use support::keyboard::{Key, Keyboard};
    let unlock = restoring(saved_client(), &FakeVault::saved(PASSPHRASE));
    let mut keys = Keyboard::new();
    let _ = keys.press(unlock.view(), Key::Tab);
    assert_eq!(
        keys.press(unlock.view(), Key::Enter),
        vec![Message::Gate(GateMsg::Submit)],
        "Enter in the only field did not unlock"
    );

    let create = restoring(client(), &FakeVault::default());
    let mut keys = Keyboard::new();
    let _ = keys.press(create.view(), Key::Tab);
    assert_eq!(
        keys.press(create.view(), Key::Enter),
        Vec::<Message>::new(),
        "Enter in the first of two fields submitted"
    );
    let _ = keys.press(create.view(), Key::Tab);
    assert_eq!(
        keys.press(create.view(), Key::Enter),
        vec![Message::Gate(GateMsg::Submit)],
        "Enter in the repeat field did not submit"
    );
}
