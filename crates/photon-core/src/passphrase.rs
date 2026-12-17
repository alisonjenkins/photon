//! What the passphrase prompt asks, shows and answers, with no GUI in it.
//!
//! [`Gate`] is the state machine: it starts by asking the store whether one exists, asks for a
//! new passphrase (twice) or the saved one, and reports what each attempt did. [`VaultPort`] is
//! the store as the prompt sees it. The browser's implementation lives with the browser's
//! secret store; tests use a fake.
//!
//! Secrets: a passphrase lives in a [`Password`] from the moment [`Gate::submit`] receives it
//! until the port call that uses it ends. The gate never keeps one, and nothing here logs one.

use elementium_platform::BoxFuture;

use crate::client_port::Password;

/// Why the vault did not do what was asked. The messages are what the user reads, so they
/// say what to do; the cause behind a [`VaultError::Storage`] is logged by the port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    #[error("That passphrase does not open the saved sign-in. Try again.")]
    WrongPassphrase,
    #[error("A saved sign-in already exists. Enter its passphrase.")]
    AlreadyExists,
    #[error("There is no saved sign-in. Choose a passphrase to create one.")]
    Missing,
    #[error("The saved sign-in is damaged. Forget it to start again.")]
    Damaged,
    #[error("The browser would not let Photon reach its storage.")]
    Storage,
}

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

/// Which question the prompt asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// First run: choose a passphrase and repeat it.
    Create,
    /// A later run: enter the passphrase chosen before.
    Unlock,
}

/// What the user is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Opening(Mode),
    Forgetting,
}

/// Where the prompt stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Asking the store whether one exists.
    Checking,
    /// The store could not be asked; [`Gate::retry`] asks again.
    Unavailable,
    /// Waiting for the user's passphrase.
    Ask(Mode),
    /// A store call is running.
    Working(Work),
    /// The store is open; the app goes on to sign in.
    Open,
}

/// What is wrong with the latest attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GateError {
    #[error("Enter a passphrase.")]
    Empty,
    #[error("The two passphrases are not the same.")]
    Mismatch,
    #[error(transparent)]
    Vault(#[from] VaultError),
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
        let passphrase = Password::new(passphrase);
        let confirm = Password::new(confirm);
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

/// Which text fields the prompt shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptFields {
    None,
    /// The passphrase alone.
    Passphrase,
    /// The passphrase and its repeat.
    PassphraseAndConfirm,
}

/// What the prompt shows for a stage, as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptView {
    pub title: &'static str,
    pub body: &'static str,
    /// The latest problem, or empty.
    pub error: String,
    pub fields: PromptFields,
    /// The label of the main button, when there is one.
    pub submit: Option<&'static str>,
    pub offers_forget: bool,
    pub offers_retry: bool,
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
            title: "Looking for your saved sign-in",
            ..base
        },
        Stage::Unavailable => PromptView {
            title: "Photon cannot reach this browser's storage",
            body: "Allow this site to store data, then try again.",
            offers_retry: true,
            ..base
        },
        Stage::Ask(Mode::Create) => PromptView {
            title: "Choose a passphrase",
            body: "It protects your sign-in on this browser. Photon cannot recover it.",
            fields: PromptFields::PassphraseAndConfirm,
            submit: Some("Save passphrase"),
            ..base
        },
        Stage::Ask(Mode::Unlock) => PromptView {
            title: "Enter your passphrase",
            body: "It opens the sign-in saved in this browser.",
            fields: PromptFields::Passphrase,
            submit: Some("Unlock"),
            offers_forget: true,
            ..base
        },
        Stage::Working(Work::Opening(Mode::Create)) => PromptView {
            title: "Saving your passphrase",
            body: "This takes a moment.",
            ..base
        },
        Stage::Working(Work::Opening(Mode::Unlock)) => PromptView {
            title: "Unlocking",
            body: "This takes a moment.",
            ..base
        },
        Stage::Working(Work::Forgetting) => PromptView {
            title: "Forgetting the saved sign-in",
            ..base
        },
        Stage::Open => base,
    }
}
