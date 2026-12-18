//! The passphrase prompt's logic with no GUI: the gate's state machine, what it shows, and whole
//! flows against a fake vault, as the browser's store behaves. Every call the fake answers is
//! ready at once, so a flow runs by polling each future once.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::significant_drop_tightening,
    clippy::unwrap_used
)]

use std::sync::{Arc, Mutex};

use elementium_platform::BoxFuture;
use futures_util::FutureExt;
use photon_core::client_port::Password;
use photon_core::passphrase::{
    Gate, GateError, Mode, PromptFields, Stage, VaultError, VaultPort, Work, view_model,
};

const PASSPHRASE: &str = "correct horse battery staple";

#[derive(Default)]
struct VaultState {
    /// The passphrase the store was created with.
    saved: Option<String>,
    unlocked: bool,
    forgets: u32,
}

/// A store that remembers one passphrase, as the browser's does.
#[derive(Clone, Default)]
struct FakeVault(Arc<Mutex<VaultState>>);

impl FakeVault {
    fn with_saved(passphrase: &str) -> Self {
        let vault = Self::default();
        vault.0.lock().unwrap().saved = Some(passphrase.to_owned());
        vault
    }

    fn state<R>(&self, read: impl FnOnce(&VaultState) -> R) -> R {
        read(&self.0.lock().unwrap())
    }
}

impl VaultPort for FakeVault {
    fn exists(&self) -> BoxFuture<'static, Result<bool, VaultError>> {
        let answer = self.state(|s| s.saved.is_some());
        Box::pin(async move { Ok(answer) })
    }

    fn create(&self, passphrase: Password) -> BoxFuture<'static, Result<(), VaultError>> {
        let state = Arc::clone(&self.0);
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            if state.saved.is_some() {
                return Err(VaultError::AlreadyExists);
            }
            state.saved = Some(passphrase.expose().to_owned());
            state.unlocked = true;
            Ok(())
        })
    }

    fn unlock(&self, passphrase: Password) -> BoxFuture<'static, Result<(), VaultError>> {
        let state = Arc::clone(&self.0);
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            match state.saved.as_deref() {
                None => Err(VaultError::Missing),
                Some(saved) if saved == passphrase.expose() => {
                    state.unlocked = true;
                    Ok(())
                }
                Some(_) => Err(VaultError::WrongPassphrase),
            }
        })
    }

    fn forget(&self) -> BoxFuture<'static, Result<(), VaultError>> {
        let state = Arc::clone(&self.0);
        Box::pin(async move {
            let mut state = state.lock().unwrap();
            state.saved = None;
            state.unlocked = false;
            state.forgets += 1;
            Ok(())
        })
    }
}

/// A gate that has asked `vault` whether a store exists.
fn probed_against(vault: &FakeVault) -> Gate {
    let mut gate = Gate::new();
    gate.probed(vault.exists().now_or_never().unwrap());
    gate
}

/// Submit the two texts and, when the gate accepts them, run the attempt against `vault`.
fn submit(gate: &mut Gate, vault: &FakeVault, passphrase: &str, confirm: &str) {
    if let Some(attempt) = gate.submit(passphrase.to_owned(), confirm.to_owned()) {
        gate.opened(attempt.run(vault).now_or_never().unwrap());
    }
}

fn asking(mode: Mode) -> Gate {
    let mut gate = Gate::new();
    gate.probed(Ok(mode == Mode::Unlock));
    gate
}

#[test]
fn a_missing_store_asks_to_create_and_a_present_one_to_unlock() {
    assert_eq!(asking(Mode::Create).stage(), Stage::Ask(Mode::Create));
    assert_eq!(asking(Mode::Unlock).stage(), Stage::Ask(Mode::Unlock));
}

#[test]
fn a_store_that_cannot_be_probed_can_be_asked_again() {
    let mut gate = Gate::new();
    gate.probed(Err(VaultError::Storage));
    assert_eq!(gate.stage(), Stage::Unavailable);
    assert_eq!(gate.error(), Some(VaultError::Storage.into()));
    assert!(gate.retry());
    assert_eq!(gate.stage(), Stage::Checking);
    assert_eq!(gate.error(), None);
    assert!(!gate.retry());
}

#[test]
fn create_refuses_an_empty_passphrase() {
    let mut gate = asking(Mode::Create);
    assert!(gate.submit(String::new(), String::new()).is_none());
    assert_eq!(gate.error(), Some(GateError::Empty));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
}

#[test]
fn create_refuses_two_passphrases_that_differ() {
    let mut gate = asking(Mode::Create);
    assert!(gate.submit("one".into(), "two".into()).is_none());
    assert_eq!(gate.error(), Some(GateError::Mismatch));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
}

#[test]
fn create_with_matching_passphrases_starts_work_and_opens() {
    let mut gate = asking(Mode::Create);
    let attempt = gate.submit("one".into(), "one".into()).unwrap();
    assert_eq!(attempt.mode, Mode::Create);
    assert_eq!(attempt.passphrase.expose(), "one");
    assert_eq!(gate.stage(), Stage::Working(Work::Opening(Mode::Create)));
    gate.opened(Ok(()));
    assert!(gate.is_open());
}

#[test]
fn unlock_ignores_the_confirmation_field() {
    let mut gate = asking(Mode::Unlock);
    let attempt = gate.submit("one".into(), "different".into()).unwrap();
    assert_eq!(attempt.mode, Mode::Unlock);
}

#[test]
fn unlock_refuses_an_empty_passphrase() {
    let mut gate = asking(Mode::Unlock);
    assert!(gate.submit(String::new(), "x".into()).is_none());
    assert_eq!(gate.error(), Some(GateError::Empty));
}

#[test]
fn a_wrong_passphrase_shows_an_error_and_allows_a_retry() {
    let mut gate = asking(Mode::Unlock);
    gate.submit("nope".into(), String::new()).unwrap();
    gate.opened(Err(VaultError::WrongPassphrase));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Unlock));
    assert_eq!(gate.error(), Some(VaultError::WrongPassphrase.into()));
    let retry = gate.submit("right".into(), String::new());
    assert!(retry.is_some());
    assert_eq!(gate.error(), None);
    gate.opened(Ok(()));
    assert!(gate.is_open());
}

#[test]
fn a_create_that_finds_a_store_falls_back_to_unlock() {
    let mut gate = asking(Mode::Create);
    gate.submit("one".into(), "one".into()).unwrap();
    gate.opened(Err(VaultError::AlreadyExists));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Unlock));
}

#[test]
fn an_unlock_that_finds_no_store_falls_back_to_create() {
    let mut gate = asking(Mode::Unlock);
    gate.submit("one".into(), String::new()).unwrap();
    gate.opened(Err(VaultError::Missing));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
}

#[test]
fn a_storage_failure_returns_to_the_same_question() {
    let mut gate = asking(Mode::Create);
    gate.submit("one".into(), "one".into()).unwrap();
    gate.opened(Err(VaultError::Storage));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
    assert_eq!(gate.error(), Some(VaultError::Storage.into()));
}

#[test]
fn submits_while_working_or_open_are_ignored() {
    let mut gate = asking(Mode::Unlock);
    gate.submit("one".into(), String::new()).unwrap();
    assert!(gate.submit("two".into(), String::new()).is_none());
    gate.opened(Ok(()));
    assert!(gate.submit("two".into(), String::new()).is_none());
    assert!(gate.is_open());
}

#[test]
fn forgetting_deletes_and_goes_to_create() {
    let mut gate = asking(Mode::Unlock);
    gate.submit("nope".into(), String::new()).unwrap();
    gate.opened(Err(VaultError::WrongPassphrase));
    assert!(gate.forget());
    assert_eq!(gate.stage(), Stage::Working(Work::Forgetting));
    gate.forgot(Ok(()));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
    assert_eq!(gate.error(), None);
}

#[test]
fn a_failed_forget_returns_to_unlock_with_the_reason() {
    let mut gate = asking(Mode::Unlock);
    assert!(gate.forget());
    gate.forgot(Err(VaultError::Storage));
    assert_eq!(gate.stage(), Stage::Ask(Mode::Unlock));
    assert_eq!(gate.error(), Some(VaultError::Storage.into()));
}

#[test]
fn forget_is_only_offered_when_unlocking() {
    assert!(!asking(Mode::Create).forget());
    assert!(!Gate::new().forget());
}

#[test]
fn an_error_names_what_to_do_and_a_passphrase_is_never_printed() {
    let text = GateError::from(VaultError::WrongPassphrase).to_string();
    assert!(text.contains("Try again"));
    let attempt = asking(Mode::Unlock)
        .submit("hunter2".into(), String::new())
        .unwrap();
    assert!(!format!("{attempt:?}").contains("hunter2"));
}

#[test]
fn a_first_run_asks_to_create_and_a_mismatch_is_refused() {
    let vault = FakeVault::default();
    let mut gate = probed_against(&vault);
    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));

    submit(&mut gate, &vault, PASSPHRASE, "something else");

    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
    assert_eq!(
        gate.error().map(|e| e.to_string()).as_deref(),
        Some("The two passphrases are not the same.")
    );
    assert!(vault.state(|s| s.saved.is_none()));
}

#[test]
fn an_empty_passphrase_is_refused_and_nothing_is_saved() {
    let vault = FakeVault::default();
    let mut gate = probed_against(&vault);

    submit(&mut gate, &vault, "", "");

    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
    assert!(vault.state(|s| s.saved.is_none()));
}

#[test]
fn matching_passphrases_create_the_store_and_open_the_gate() {
    let vault = FakeVault::default();
    let mut gate = probed_against(&vault);

    submit(&mut gate, &vault, PASSPHRASE, PASSPHRASE);

    assert!(gate.is_open());
    assert_eq!(
        vault.state(|s| s.saved.clone()).as_deref(),
        Some(PASSPHRASE)
    );
    assert!(vault.state(|s| s.unlocked));
}

#[test]
fn a_later_run_unlocks_and_a_wrong_passphrase_can_be_retried() {
    let vault = FakeVault::with_saved(PASSPHRASE);
    let mut gate = probed_against(&vault);
    assert_eq!(gate.stage(), Stage::Ask(Mode::Unlock));

    submit(&mut gate, &vault, "not it", "");
    assert_eq!(gate.stage(), Stage::Ask(Mode::Unlock));
    let shown = gate.error().map(|e| e.to_string());
    assert!(shown.is_some_and(|text| text.contains("does not open")));
    assert!(!vault.state(|s| s.unlocked));

    submit(&mut gate, &vault, PASSPHRASE, "");
    assert!(gate.is_open());
    assert!(vault.state(|s| s.unlocked));
}

#[test]
fn forgetting_deletes_the_store_and_asks_for_a_new_passphrase() {
    let vault = FakeVault::with_saved(PASSPHRASE);
    let mut gate = probed_against(&vault);

    assert!(gate.forget());
    assert_eq!(gate.stage(), Stage::Working(Work::Forgetting));
    gate.forgot(vault.forget().now_or_never().unwrap());
    assert_eq!(gate.stage(), Stage::Ask(Mode::Create));
    assert_eq!(vault.state(|s| s.forgets), 1);
    assert!(vault.state(|s| s.saved.is_none()));

    submit(&mut gate, &vault, "a new one", "a new one");
    assert!(gate.is_open());
    assert_eq!(
        vault.state(|s| s.saved.clone()).as_deref(),
        Some("a new one")
    );
}

#[test]
fn a_create_that_loses_a_race_to_another_tab_falls_back_to_unlock() {
    let vault = FakeVault::default();
    let mut gate = probed_against(&vault);
    vault.0.lock().unwrap().saved = Some(PASSPHRASE.to_owned());

    submit(&mut gate, &vault, "mine", "mine");

    assert_eq!(gate.stage(), Stage::Ask(Mode::Unlock));
    assert_eq!(gate.error(), Some(VaultError::AlreadyExists.into()));
}

#[test]
fn create_asks_twice_and_unlock_asks_once_with_a_way_to_forget() {
    let create = view_model(&asking(Mode::Create));
    assert_eq!(create.fields, PromptFields::PassphraseAndConfirm);
    assert!(!create.offers_forget);
    let unlock = view_model(&asking(Mode::Unlock));
    assert_eq!(unlock.fields, PromptFields::Passphrase);
    assert!(unlock.offers_forget);
}

#[test]
fn nothing_can_be_typed_while_the_store_works() {
    let mut gate = asking(Mode::Unlock);
    let _ = gate.submit("x".into(), String::new());
    let shown = view_model(&gate);
    assert!(shown.fields == PromptFields::None && shown.submit.is_none());
}

#[test]
fn a_wrong_passphrase_is_shown_beside_the_field() {
    let mut gate = asking(Mode::Unlock);
    let _ = gate.submit("x".into(), String::new());
    gate.opened(Err(VaultError::WrongPassphrase));
    let shown = view_model(&gate);
    assert!(shown.error.contains("does not open"));
    assert_eq!(shown.fields, PromptFields::Passphrase);
}

#[test]
fn an_unreachable_store_offers_a_retry() {
    let mut gate = Gate::new();
    gate.probed(Err(VaultError::Storage));
    assert!(view_model(&gate).offers_retry);
}

#[test]
fn every_stage_shows_its_own_title_body_and_submit_label() {
    let mut opened = asking(Mode::Create);
    let _ = opened.submit(PASSPHRASE.into(), PASSPHRASE.into());
    opened.opened(Ok(()));
    let mut opening_create = asking(Mode::Create);
    let _ = opening_create.submit(PASSPHRASE.into(), PASSPHRASE.into());
    let mut opening_unlock = asking(Mode::Unlock);
    let _ = opening_unlock.submit("x".into(), String::new());
    let mut forgetting = asking(Mode::Unlock);
    assert!(forgetting.forget());
    let mut unavailable = Gate::new();
    unavailable.probed(Err(VaultError::Storage));
    let cases = [
        (
            Gate::new(),
            Stage::Checking,
            "Looking for your saved sign-in",
            "",
            None,
        ),
        (
            unavailable,
            Stage::Unavailable,
            "Photon cannot reach this browser's storage",
            "Allow this site to store data, then try again.",
            None,
        ),
        (
            asking(Mode::Create),
            Stage::Ask(Mode::Create),
            "Choose a passphrase",
            "It protects your sign-in on this browser. Photon cannot recover it.",
            Some("Save passphrase"),
        ),
        (
            asking(Mode::Unlock),
            Stage::Ask(Mode::Unlock),
            "Enter your passphrase",
            "It opens the sign-in saved in this browser.",
            Some("Unlock"),
        ),
        (
            opening_create,
            Stage::Working(Work::Opening(Mode::Create)),
            "Saving your passphrase",
            "This takes a moment.",
            None,
        ),
        (
            opening_unlock,
            Stage::Working(Work::Opening(Mode::Unlock)),
            "Unlocking",
            "This takes a moment.",
            None,
        ),
        (
            forgetting,
            Stage::Working(Work::Forgetting),
            "Forgetting the saved sign-in",
            "",
            None,
        ),
        (opened, Stage::Open, "", "", None),
    ];
    for (gate, stage, title, body, submit) in cases {
        assert_eq!(
            gate.stage(),
            stage,
            "the gate is not in the stage under test"
        );
        let shown = view_model(&gate);
        assert_eq!(shown.title, title, "{stage:?}: title");
        assert_eq!(shown.body, body, "{stage:?}: body");
        assert_eq!(shown.submit, submit, "{stage:?}: submit label");
    }
}

#[test]
fn the_saved_session_is_restored_once_and_only_after_the_store_opens() {
    let vault = FakeVault::with_saved(PASSPHRASE);
    let mut gate = probed_against(&vault);
    assert!(!gate.take_restore(), "restored before the store opened");

    let attempt = gate.submit("not it".to_owned(), String::new()).unwrap();
    assert!(!gate.take_restore(), "restored while the store was working");
    gate.opened(attempt.run(&vault).now_or_never().unwrap());
    assert!(!gate.take_restore(), "restored after a wrong passphrase");

    submit(&mut gate, &vault, PASSPHRASE, "");
    assert!(gate.is_open());
    assert!(gate.take_restore(), "the open store did not restore");
    assert!(!gate.take_restore(), "restored a second time");
}

#[test]
fn the_sign_in_form_does_nothing_while_the_store_is_shut() {
    let vault = FakeVault::with_saved(PASSPHRASE);
    let mut gate = Gate::new();
    assert!(!gate.allows_sign_in(), "allowed while checking");
    gate.probed(vault.exists().now_or_never().unwrap());
    assert!(!gate.allows_sign_in(), "allowed while asking");
    let attempt = gate.submit(PASSPHRASE.to_owned(), String::new()).unwrap();
    assert!(!gate.allows_sign_in(), "allowed while opening");
    gate.opened(attempt.run(&vault).now_or_never().unwrap());
    assert!(gate.allows_sign_in(), "refused once the store is open");

    let mut unreachable = Gate::new();
    unreachable.probed(Err(VaultError::Storage));
    assert!(!unreachable.allows_sign_in(), "allowed with no storage");
}
