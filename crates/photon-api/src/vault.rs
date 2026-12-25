//! The browser's passphrase gate, as a typestate in front of session restore (spec 017 T013).
//!
//! In the browser the signed-in session is sealed under a passphrase, so the saved session can
//! be restored only once the store is open. A GUI holds a [`Vault`] in the state the gate is
//! in. Each step takes the token by value and hands back a [`VaultSlot`], so a GUI cannot
//! submit while the store is being checked, or restore before it is open: only a
//! `Vault<Open>` reaches [`VaultApi::opened`]. The core publishes a [`VaultVm`]: what the
//! prompt says and asks for. Where there is no gate (native), [`VaultApi::probe`] answers
//! `Open` at once.
//!
//! Secrets: a passphrase crosses as a [`Password`], which is move-only, wiped on drop and
//! redacted in `Debug`. Nothing here keeps or logs one.

use photon_text::tr;
use std::fmt;

use crate::Observable;
use crate::session::{BoxFuture, Password, Session, SessionApi, SessionSlot, SignedOut};

/// Why the store did not do what was asked. The messages are what the user reads, so they
/// say what to do; the cause behind a [`VaultError::Storage`] is in the core's log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultError {
    WrongPassphrase,
    AlreadyExists,
    Missing,
    Damaged,
    Storage,
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WrongPassphrase => tr!("That passphrase does not open the saved sign-in. Try again."),
            Self::AlreadyExists => tr!("A saved sign-in already exists. Enter its passphrase."),
            Self::Missing => tr!("There is no saved sign-in. Choose a passphrase to create one."),
            Self::Damaged => tr!("The saved sign-in is damaged. Forget it to start again."),
            Self::Storage => tr!("The browser would not let Photon reach its storage."),
        })
    }
}

impl std::error::Error for VaultError {}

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
    /// The store could not be asked; [`VaultApi::retry`] asks again.
    Unavailable,
    /// Waiting for the user's passphrase.
    Ask(Mode),
    /// A store call is running.
    Working(Work),
    /// The store is open; the app goes on to restore the session.
    Open,
}

/// What is wrong with the latest attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateError {
    Empty,
    Mismatch,
    Vault(VaultError),
}

impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str(tr!("Enter a passphrase.")),
            Self::Mismatch => f.write_str(tr!("The two passphrases are not the same.")),
            Self::Vault(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for GateError {}

impl From<VaultError> for GateError {
    fn from(error: VaultError) -> Self {
        Self::Vault(error)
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

/// What the core publishes about the gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultVm {
    pub stage: Stage,
    pub prompt: PromptView,
}

/// Typestate: the store is being asked whether it exists.
#[derive(Debug)]
pub struct Checking(());
/// Typestate: the store could not be reached.
#[derive(Debug)]
pub struct Unavailable(());
/// Typestate: waiting for a passphrase, to create or to unlock.
#[derive(Debug)]
pub struct Asking(Mode);
/// Typestate: the store is open.
#[derive(Debug)]
pub struct Open(());

/// The gate in state `S`. Not `Clone`: it has one owner. Only the core builds one; the
/// constructors are behind feature `implementor`.
#[derive(Debug)]
pub struct Vault<S>(S);

impl Vault<Asking> {
    /// Which question to ask.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.0.0
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Vault<Checking> {
    #[must_use]
    pub const fn checking() -> Self {
        Self(Checking(()))
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Vault<Unavailable> {
    #[must_use]
    pub const fn unavailable() -> Self {
        Self(Unavailable(()))
    }

    /// Ask again.
    #[must_use]
    pub const fn retrying(self) -> Vault<Checking> {
        Vault::checking()
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Vault<Asking> {
    #[must_use]
    pub const fn asking(mode: Mode) -> Self {
        Self(Asking(mode))
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Vault<Open> {
    #[must_use]
    pub const fn open() -> Self {
        Self(Open(()))
    }
}

/// The gate in whichever resting state a step left it in. A GUI holds one.
#[derive(Debug)]
pub enum VaultSlot {
    Unavailable(Vault<Unavailable>),
    Asking(Vault<Asking>),
    Open(Vault<Open>),
}

/// The passphrase gate, in front of restoring the saved session.
pub trait VaultApi: SessionApi {
    fn vault(&self) -> &Observable<VaultVm>;

    /// The gate before the first check. Calling it again starts the gate over.
    fn gate(&self) -> Vault<Checking>;

    /// Ask the store whether one exists. With no gate in this build the answer is `Open`.
    fn probe(&self, gate: Vault<Checking>) -> BoxFuture<VaultSlot>;

    /// Ask again after the store could not be reached.
    fn retry(&self, gate: Vault<Unavailable>) -> Vault<Checking>;

    /// Create the store under `passphrase` (repeated in `confirm`), or open it with
    /// `passphrase`. A refused attempt comes back as `Asking` with the cause in
    /// [`VaultVm::prompt`]. Both secrets are wiped when the call ends.
    fn submit(
        &self,
        gate: Vault<Asking>,
        passphrase: Password,
        confirm: Password,
    ) -> BoxFuture<VaultSlot>;

    /// Delete the saved sign-in and start with a new passphrase. Only an unlock prompt offers
    /// it; from a create prompt the gate comes back unchanged.
    fn forget_saved(&self, gate: Vault<Asking>) -> BoxFuture<VaultSlot>;

    /// The store is open: restore the saved session, which is sealed under the passphrase.
    fn opened(&self, _: Vault<Open>, session: Session<SignedOut>) -> BoxFuture<SessionSlot> {
        self.restore(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_asking_gate_knows_its_mode() {
        assert_eq!(Vault::asking(Mode::Unlock).mode(), Mode::Unlock);
    }

    #[test]
    fn a_retry_goes_back_to_checking() {
        let _: Vault<Checking> = Vault::unavailable().retrying();
    }

    #[test]
    fn errors_say_what_to_do() {
        assert_eq!(
            GateError::from(VaultError::WrongPassphrase).to_string(),
            "That passphrase does not open the saved sign-in. Try again."
        );
        assert_eq!(GateError::Empty.to_string(), "Enter a passphrase.");
    }
}
