//! What the passphrase prompt asks, shows and answers, with no GUI in it.
//!
//! [`Gate`] is the state machine: it starts by asking the store whether one exists, asks for a
//! new passphrase (twice) or the saved one, and reports what each attempt did. [`VaultPort`] is
//! the store as the prompt sees it. The browser's implementation lives with the browser's
//! secret store; tests use a fake.
//!
//! Secrets: a passphrase lives in a [`Password`] from the moment [`Gate::submit`] receives it
//! until the port call that uses it ends. The gate never keeps one, and nothing here logs one.

use photon_platform::BoxFuture;
use photon_text::tr;

use crate::client_port::Password;

// The prompt's plain data lives in `photon-api`, where a GUI can name it.
pub use photon_api::vault::{GateError, Mode, PromptFields, PromptView, Stage, VaultError, Work};

/// The store behind the prompt. Each call takes the passphrase by value and drops it when the
/// call is done.
pub trait VaultPort: Send + Sync {
    /// Whether a store has been created in this browser.
    fn exists(&self) -> BoxFuture<'static, Result<bool, VaultError>>;

    /// Create the store under `passphrase` and open it.
    fn create(&self, passphrase: Password) -> BoxFuture<'static, Result<(), VaultError>>;

    /// Open the existing store with `passphrase`.
    fn unlock(&self, passphrase: Password) -> BoxFuture<'static, Result<(), VaultError>>;

    /// Delete the store and everything in it.
    fn forget(&self) -> BoxFuture<'static, Result<(), VaultError>>;
}

/// A passphrase to hand to the store.
#[derive(Debug)]
pub struct Attempt {
    pub mode: Mode,
    pub passphrase: Password,
}

impl Attempt {
    /// Run the attempt against `port`, moving the passphrase into the call.
    pub fn run(self, port: &dyn VaultPort) -> BoxFuture<'static, Result<(), VaultError>> {
        match self.mode {
            Mode::Create => port.create(self.passphrase),
            Mode::Unlock => port.unlock(self.passphrase),
        }
    }
}

/// The prompt's state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    stage: Stage,
    error: Option<GateError>,
    restore_taken: bool,
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

impl Gate {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stage: Stage::Checking,
            error: None,
            restore_taken: false,
        }
    }

    /// A gate with nothing to ask: the store is open already, as where there is no gate.
    #[must_use]
    pub const fn passed() -> Self {
        Self {
            stage: Stage::Open,
            error: None,
            restore_taken: false,
        }
    }

    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    #[must_use]
    pub const fn error(&self) -> Option<GateError> {
        self.error
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open)
    }

    /// The sign-in form may act only once the store is open: its session could not be saved
    /// before then.
    #[must_use]
    pub const fn allows_sign_in(&self) -> bool {
        self.is_open()
    }

    /// True exactly once, when the store is open: the saved session is restored then and not
    /// at start-up, because it is sealed under the passphrase.
    pub const fn take_restore(&mut self) -> bool {
        if self.is_open() && !self.restore_taken {
            self.restore_taken = true;
            return true;
        }
        false
    }

    /// The store answered whether it exists.
    pub fn probed(&mut self, answer: Result<bool, VaultError>) {
        if self.stage != Stage::Checking {
            return;
        }
        match answer {
            Ok(exists) => {
                self.stage = Stage::Ask(if exists { Mode::Unlock } else { Mode::Create });
                self.error = None;
            }
            Err(error) => {
                self.stage = Stage::Unavailable;
                self.error = Some(error.into());
            }
        }
    }

    /// Ask the store again after it could not be reached. True when a new probe is due.
    pub fn retry(&mut self) -> bool {
        if self.stage != Stage::Unavailable {
            return false;
        }
        *self = Self::new();
        true
    }

    /// The user submitted what they typed. Returns the attempt to run, or `None` when the
    /// form is not ready (the reason is in [`Gate::error`]) or no question is open.
    ///
    /// Both texts go into [`Password`]s first, so every early return wipes them.
    pub fn submit(&mut self, passphrase: String, confirm: String) -> Option<Attempt> {
        self.submit_secret(Password::new(passphrase), &Password::new(confirm))
    }

    /// [`Gate::submit`] for texts that already are [`Password`]s, so no plain copy is made.
    pub fn submit_secret(&mut self, passphrase: Password, confirm: &Password) -> Option<Attempt> {
        let Stage::Ask(mode) = self.stage else {
            return None;
        };
        if passphrase.is_empty() {
            self.error = Some(GateError::Empty);
            return None;
        }
        if mode == Mode::Create && passphrase.expose() != confirm.expose() {
            self.error = Some(GateError::Mismatch);
            return None;
        }
        self.stage = Stage::Working(Work::Opening(mode));
        self.error = None;
        Some(Attempt { mode, passphrase })
    }

    /// The store finished the attempt [`Gate::submit`] returned.
    pub fn opened(&mut self, result: Result<(), VaultError>) {
        let Stage::Working(Work::Opening(mode)) = self.stage else {
            return;
        };
        match result {
            Ok(()) => {
                self.stage = Stage::Open;
                self.error = None;
            }
            // Another tab got there first: the passphrase now has to match the saved one.
            Err(error @ VaultError::AlreadyExists) => {
                self.stage = Stage::Ask(Mode::Unlock);
                self.error = Some(error.into());
            }
            // The saved sign-in is gone (forgotten in another tab): start afresh.
            Err(error @ VaultError::Missing) => {
                self.stage = Stage::Ask(Mode::Create);
                self.error = Some(error.into());
            }
            Err(error) => {
                self.stage = Stage::Ask(mode);
                self.error = Some(error.into());
            }
        }
    }

    /// The user asked to forget the saved sign-in. True when the store should delete it.
    pub fn forget(&mut self) -> bool {
        if self.stage != Stage::Ask(Mode::Unlock) {
            return false;
        }
        self.stage = Stage::Working(Work::Forgetting);
        self.error = None;
        true
    }

    /// The store finished the delete [`Gate::forget`] asked for.
    pub fn forgot(&mut self, result: Result<(), VaultError>) {
        if self.stage != Stage::Working(Work::Forgetting) {
            return;
        }
        match result {
            Ok(()) => {
                self.stage = Stage::Ask(Mode::Create);
                self.error = None;
            }
            Err(error) => {
                self.stage = Stage::Ask(Mode::Unlock);
                self.error = Some(error.into());
            }
        }
    }
}

/// What to show for `gate`.
#[must_use]
pub fn view_model(gate: &Gate) -> PromptView {
    let error = gate
        .error()
        .map(|error| error.to_string())
        .unwrap_or_default();
    let base = PromptView {
        title: "",
        body: "",
        error,
        fields: PromptFields::None,
        submit: None,
        offers_forget: false,
        offers_retry: false,
    };
    match gate.stage() {
        Stage::Checking => PromptView {
            title: tr!("Looking for your saved sign-in"),
            ..base
        },
        Stage::Unavailable => PromptView {
            title: tr!("Photon cannot reach this browser's storage"),
            body: tr!("Allow this site to store data, then try again."),
            offers_retry: true,
            ..base
        },
        Stage::Ask(Mode::Create) => PromptView {
            title: tr!("Choose a passphrase"),
            body: tr!("It protects your sign-in on this browser. Photon cannot recover it."),
            fields: PromptFields::PassphraseAndConfirm,
            submit: Some(tr!("Save passphrase")),
            ..base
        },
        Stage::Ask(Mode::Unlock) => PromptView {
            title: tr!("Enter your passphrase"),
            body: tr!("It opens the sign-in saved in this browser."),
            fields: PromptFields::Passphrase,
            submit: Some(tr!("Unlock")),
            offers_forget: true,
            ..base
        },
        Stage::Working(Work::Opening(Mode::Create)) => PromptView {
            title: tr!("Saving your passphrase"),
            body: tr!("This takes a moment."),
            ..base
        },
        Stage::Working(Work::Opening(Mode::Unlock)) => PromptView {
            title: tr!("Unlocking"),
            body: tr!("This takes a moment."),
            ..base
        },
        Stage::Working(Work::Forgetting) => PromptView {
            title: tr!("Forgetting the saved sign-in"),
            ..base
        },
        Stage::Open => base,
    }
}
