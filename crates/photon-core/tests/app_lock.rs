//! Locking Photon with a PIN, over a fake secret store and a fake desktop.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use photon_api::app_lock::AppLockApi;
use photon_api::app_lock::PinChange;
use photon_api::app_lock::PinEntry;
use photon_api::app_lock::PinProblem;
use photon_api::contract::events::Recorder;
use photon_api::encryption::EncryptionApi;
use photon_api::events::Event;
use photon_api::events::EventsApi;
use photon_api::events::Surface;
use photon_api::session::Password;
use photon_api::session::SessionApi;
use photon_api::settings::Control;
use photon_api::settings::Edit;
use photon_api::settings::Row;
use photon_api::settings::SettingsApi;
use photon_client::fake::FakeClient;
use photon_core::Core;
use photon_core::FakeCore;
use photon_core::app_lock::SECRET_KEY;
use photon_core::client_port::FakePort;
use photon_core::settings::MemoryStorage;
use photon_core::settings::SettingsService;
use photon_platform::SecretGetError;
use photon_platform::SecretSetError;
use photon_platform::SecretStore;
use photon_platform::fake::FakeIdleWatch;
use photon_platform::fake::FakeSecretStore;
use support::block_on;
use support::fake_client;
use support::fresh_signed_in;

const PIN: &str = "2468";

/// What outlives a restart.
#[derive(Default)]
struct Computer {
    files: Arc<MemoryStorage>,
    secrets: Arc<FakeSecretStore>,
    desktop: FakeIdleWatch,
}

impl Computer {
    /// Photon as it starts on this computer.
    fn start(&self) -> FakeCore {
        self.start_with(fake_client())
    }

    /// [`Self::start`], over `client`.
    fn start_with(&self, client: FakeClient) -> FakeCore {
        let files = Arc::<MemoryStorage>::clone(&self.files);
        let core = Core::new(FakePort::new(client))
            .0
            .with_settings(SettingsService::new(
                files,
                Some(PathBuf::from("settings")),
                || {},
            ));
        core.use_lock_store(Arc::<FakeSecretStore>::clone(&self.secrets));
        core.use_idle_watch(Arc::new(self.desktop.clone()));
        core
    }

    /// [`Self::start`], with [`PIN`] set.
    fn with_pin(&self) -> FakeCore {
        let core = self.start();
        core.ask_pin(PinChange::Set);
        save(&core, "", PIN, PIN);
        assert!(core.app_lock().snapshot().on, "no PIN was set");
        core
    }
}

fn password(text: &str) -> Password {
    Password::new(text.to_owned())
}

fn save(core: &FakeCore, current: &str, new: &str, repeat: &str) {
    let saving = core.save_pin(PinEntry {
        current: password(current),
        new: password(new),
        repeat: password(repeat),
    });
    if let Some(saving) = saving {
        block_on(saving);
    }
}

fn unlock(core: &FakeCore, pin: &str) {
    if let Some(checking) = core.unlock_app(password(pin)) {
        block_on(checking);
    }
}

fn locked(core: &FakeCore) -> bool {
    core.app_lock().snapshot().locked
}

fn card_problem(core: &FakeCore) -> Option<PinProblem> {
    core.app_lock()
        .snapshot()
        .card
        .expect("the card is open")
        .problem
}

fn privacy_row(core: &FakeCore, id: &str) -> Option<Row> {
    core.settings()
        .snapshot()
        .pages
        .iter()
        .find(|page| page.info.id == "privacy")
        .and_then(|page| page.rows.iter().find(|row| row.id == id).cloned())
}

#[test]
fn without_a_pin_nothing_locks() {
    let computer = Computer::default();
    let core = computer.start();

    assert!(!core.lock_app());
    computer.desktop.set_idle(true);

    assert!(!locked(&core));
    assert_eq!(computer.desktop.watching(), 0);
}

#[test]
fn a_pin_locks_and_only_it_unlocks() {
    let core = Computer::default().with_pin();
    assert!(!locked(&core), "setting a PIN does not lock");

    assert!(core.lock_app());
    unlock(&core, "1357");
    assert!(locked(&core));
    assert_eq!(core.app_lock().snapshot().problem, Some(PinProblem::Wrong));

    unlock(&core, PIN);
    assert!(!locked(&core));
    assert_eq!(core.app_lock().snapshot().problem, None);
}

#[test]
fn photon_starts_locked_before_the_keyring_is_asked() {
    let computer = Computer::default();
    drop(computer.with_pin());

    let core = computer.start();

    assert!(locked(&core));
    unlock(&core, PIN);
    assert!(!locked(&core));
}

#[test]
fn a_keyring_that_does_not_answer_keeps_photon_locked_and_counts_no_try() {
    let computer = Computer::default();
    let core = computer.with_pin();
    core.lock_app();
    for _ in 0..8 {
        computer.secrets.get.set(SecretGetError::Locked);
        unlock(&core, PIN);
        assert!(locked(&core));
        assert_eq!(
            core.app_lock().snapshot().problem,
            Some(PinProblem::NotRead)
        );
    }

    unlock(&core, PIN);
    assert!(!locked(&core));
}

#[test]
fn a_pin_missing_from_the_keyring_does_not_open_photon() {
    let computer = Computer::default();
    let core = computer.with_pin();
    core.lock_app();
    block_on(computer.secrets.delete(SECRET_KEY)).expect("the PIN was there");

    unlock(&core, PIN);

    assert!(locked(&core));
    assert_eq!(
        core.app_lock().snapshot().problem,
        Some(PinProblem::NotRead)
    );
}

#[test]
fn wrong_pins_make_the_next_one_wait_also_after_a_restart() {
    static NOW: AtomicU64 = AtomicU64::new(1_000_000);
    fn now() -> u64 {
        NOW.load(Ordering::Relaxed)
    }
    let computer = Computer::default();
    let core = computer.with_pin();
    core.set_wall_clock(now);
    core.lock_app();
    for _ in 0..4 {
        unlock(&core, "1357");
        assert_eq!(core.app_lock().snapshot().problem, Some(PinProblem::Wrong));
    }
    unlock(&core, "1357");
    let too_many = Some(PinProblem::TooMany(1));
    assert_eq!(core.app_lock().snapshot().problem, too_many);

    unlock(&core, PIN);
    assert!(locked(&core), "the right PIN was read during the wait");

    let again = computer.start();
    again.set_wall_clock(now);
    assert!(again.unlock_app(password(PIN)).is_none());
    assert_eq!(again.app_lock().snapshot().problem, too_many);

    NOW.fetch_add(30_000, Ordering::Relaxed);
    unlock(&again, PIN);
    assert!(!locked(&again));
}

#[test]
fn a_clock_set_back_does_not_lock_the_user_out() {
    static NOW: AtomicU64 = AtomicU64::new(100_000_000);
    fn now() -> u64 {
        NOW.load(Ordering::Relaxed)
    }
    let core = Computer::default().with_pin();
    core.set_wall_clock(now);
    core.lock_app();
    for _ in 0..5 {
        unlock(&core, "1357");
    }

    NOW.store(1_000, Ordering::Relaxed);
    unlock(&core, PIN);

    assert!(!locked(&core));
}

#[test]
fn a_new_pin_is_long_enough_and_typed_twice() {
    let core = Computer::default().start();
    core.ask_pin(PinChange::Set);

    save(&core, "", "123", "123");
    assert_eq!(card_problem(&core), Some(PinProblem::TooShort));
    save(&core, "", PIN, "2469");
    assert_eq!(card_problem(&core), Some(PinProblem::NotSame));
    assert!(!core.app_lock().snapshot().on);

    save(&core, "", PIN, PIN);
    assert_eq!(core.app_lock().snapshot().card, None);
    assert!(core.app_lock().snapshot().on);
}

#[test]
fn a_pin_the_keyring_refuses_is_not_asked_for() {
    let computer = Computer::default();
    let core = computer.start();
    core.ask_pin(PinChange::Set);
    computer.secrets.set.set(SecretSetError::Locked);

    save(&core, "", PIN, PIN);

    assert_eq!(card_problem(&core), Some(PinProblem::NotSaved));
    assert!(!core.app_lock().snapshot().on);
    assert!(!core.lock_app());
}

#[test]
fn changing_or_turning_the_pin_off_wants_the_one_in_use() {
    let computer = Computer::default();
    let core = computer.with_pin();

    core.ask_pin(PinChange::Replace);
    save(&core, "1357", "8642", "8642");
    assert_eq!(card_problem(&core), Some(PinProblem::Wrong));
    save(&core, PIN, "8642", "8642");
    core.lock_app();
    unlock(&core, PIN);
    assert!(locked(&core), "the old PIN still works");
    unlock(&core, "8642");
    assert!(!locked(&core));

    core.ask_pin(PinChange::TurnOff);
    save(&core, "", "", "");
    assert_eq!(card_problem(&core), Some(PinProblem::Wrong));
    save(&core, "8642", "", "");
    assert!(!core.app_lock().snapshot().on);
    assert!(block_on(computer.secrets.get(SECRET_KEY)).is_err());
    assert!(!locked(&computer.start()));
}

#[test]
fn a_card_opens_only_for_what_can_be_changed() {
    let core = Computer::default().start();
    core.ask_pin(PinChange::Replace);
    core.ask_pin(PinChange::TurnOff);
    assert_eq!(core.app_lock().snapshot().card, None);

    core.ask_pin(PinChange::Set);
    core.close_pin();
    assert_eq!(core.app_lock().snapshot().card, None);
}

#[test]
fn locking_closes_the_card_and_none_opens_behind_the_lock() {
    let core = Computer::default().with_pin();
    core.ask_pin(PinChange::TurnOff);

    core.lock_app();
    assert_eq!(core.app_lock().snapshot().card, None);

    core.ask_pin(PinChange::TurnOff);
    assert_eq!(core.app_lock().snapshot().card, None);
}

#[test]
fn photon_locks_when_nobody_is_there_for_the_time_chosen() {
    let computer = Computer::default();
    let core = computer.with_pin();
    assert_eq!(computer.desktop.after(), Some(Duration::from_mins(15)));

    core.edit_setting("privacy", "lock-after", Edit::Choose(0))
        .expect("the row takes the choice");
    assert_eq!(computer.desktop.after(), Some(Duration::from_mins(1)));
    assert_eq!(computer.desktop.watching(), 1);

    computer.desktop.set_idle(true);
    assert!(locked(&core));
    computer.desktop.set_idle(false);
    assert!(locked(&core), "coming back does not unlock");
}

#[test]
fn never_stops_watching() {
    let computer = Computer::default();
    let core = computer.with_pin();

    core.edit_setting("privacy", "lock-after", Edit::Choose(4))
        .expect("the row takes the choice");

    assert_eq!(computer.desktop.watching(), 0);
}

#[test]
fn signing_out_ends_the_lock_and_deletes_the_pin() {
    let computer = Computer::default();
    let core = computer.with_pin();
    let session = fresh_signed_in(&core);
    core.lock_app();

    let ending = core.sign_out(session);
    assert!(locked(&core), "messages show until signing out ends");
    drop(block_on(ending));

    assert!(!core.app_lock().snapshot().on);
    assert!(!locked(&core));
    assert!(block_on(computer.secrets.get(SECRET_KEY)).is_err());
    assert_eq!(computer.desktop.watching(), 0);
    assert!(!locked(&computer.start()));
}

#[test]
fn the_privacy_page_offers_the_pin_only_where_it_can_be_kept() {
    let core = Core::new(FakePort::new(fake_client())).0;
    let session = fresh_signed_in(&core);
    block_on(photon_api::ignore::IgnoreApi::read_ignored(&core, &session));
    assert_eq!(privacy_row(&core, "pin"), None);

    core.use_lock_store(Arc::new(FakeSecretStore::default()));
    let row = privacy_row(&core, "pin").expect("the page has a row for the PIN");
    let actions: Vec<_> = row.actions.iter().map(|action| action.id).collect();
    assert_eq!(actions, ["set-pin"]);

    core.ask_pin(PinChange::Set);
    save(&core, "", PIN, PIN);
    let row = privacy_row(&core, "pin").expect("the page has a row for the PIN");
    let actions: Vec<_> = row.actions.iter().map(|action| action.id).collect();
    assert_eq!(actions, ["change-pin", "remove-pin"]);
    let after = privacy_row(&core, "lock-after").expect("a row says when it locks");
    assert!(matches!(after.control, Control::Choice { selected: 2, .. }));
    assert!(
        after.hint.expect("a hint").contains("does not tell Photon"),
        "no desktop says when nobody is there"
    );
}

#[test]
fn the_buttons_open_the_card_or_lock_at_once() {
    let core = Computer::default().with_pin();
    let recorder = Arc::new(Recorder::default());
    core.attach_events(Arc::<Recorder>::clone(&recorder));

    core.edit_setting("privacy", "pin", Edit::Action("change-pin"))
        .expect("the button is there");
    assert_eq!(
        recorder.events(),
        vec![Event::Open(Surface::Pin(PinChange::Replace))]
    );
    core.edit_setting("privacy", "lock-now", Edit::Action("lock-now"))
        .expect("the button is there");
    assert!(locked(&core));
}

#[test]
fn a_new_sign_in_is_told_while_locked_without_its_name() {
    let computer = Computer::default();
    drop(computer.with_pin());
    let client = fake_client();
    let core = computer.start_with(client.clone());
    let session = fresh_signed_in(&core);
    core.poll_encryption(&session);
    let recorder = Arc::new(Recorder::default());
    core.attach_events(Arc::<Recorder>::clone(&recorder));
    let told = |name| {
        client.sign_in_elsewhere(name, Some(name));
        core.poll_encryption(&session);
        recorder.events().into_iter().rev().find_map(|event| match event {
            Event::NewSession(words) => Some(words),
            _ => None,
        })
    };

    assert!(locked(&core));
    let words = told("PHONE").expect("told while locked");
    assert!(words.contains("sign-in") && !words.contains("PHONE"), "{words}");
    unlock(&core, PIN);
    let words = told("TABLET").expect("told");
    assert!(words.contains("TABLET"), "{words}");
}
