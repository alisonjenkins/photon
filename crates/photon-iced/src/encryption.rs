//! The encryption panel (spec 017, T047; rows 80, 82, 83).
//!
//! Verify this session with emoji, answer a request from another session or person, set up
//! key backup and see its recovery key once, and restore from a recovery key or passphrase.
//!
//! The core's `EncryptionVm` says where things stand. The area keeps that copy, what is typed
//! into the key field, and the new recovery key while it is on screen, which is never in the
//! view-model. Both secrets are `RecoveryKey`s, so they are wiped when dropped.
//!
//! The open panel is a card. It opens from Settings → Account, by itself once per sign-in
//! when this device lacks the keys its recovery holds, and whenever someone asks to verify.

use iced::Element;
use iced::widget::{Column, Row, column, text, text_input};
use photon_api::encryption::{
    BackupStatus, EncryptionStatus, EncryptionVm, OlderHistory, RecoveryBusy, RecoveryKey,
    RecoveryStatus, VerificationCommand, VerificationSession, VerificationState, VerifyWith,
};
use photon_api::frontend::EncryptionView;
use photon_api::strings::MessageId;

use crate::focusable_button::focusable_button;
use crate::shell::{Handoff, Message};

/// What the encryption panel reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncryptionMsg {
    /// Open the panel, or close it.
    Toggle,
    /// Text typed into the key field.
    KeyTyped(String),
    /// Turn on key backup; anything typed becomes its passphrase.
    SetUp,
    /// Restore from the key or passphrase typed.
    Restore,
    /// The new key is written down: stop showing it.
    KeyWrittenDown,
    /// Ask this account's other sessions to verify this one.
    StartVerification,
    /// A step in the running verification.
    Step(VerificationCommand),
    /// A set-up ended, with the only copy of the new key.
    SetUpFinished(Handoff<Option<RecoveryKey>>),
    /// A restore, a verification request or a step ended; the view-model says how.
    Finished,
}

/// A call the panel asks the core for. The shell holds the session it needs.
#[derive(Debug)]
pub enum EncryptionRequest {
    /// Read the status again.
    Refresh,
    SetUp(Option<RecoveryKey>),
    Restore(RecoveryKey),
    Verify(VerifyWith),
    Step(VerificationCommand),
}

/// The encryption panel as the iced GUI draws it.
#[derive(Debug)]
pub struct EncryptionArea {
    vm: EncryptionVm,
    open: bool,
    /// The key or passphrase being typed.
    typed: RecoveryKey,
    /// A key a set-up just made, shown until the user says it is written down.
    new_key: Option<RecoveryKey>,
    /// The panel has opened by itself for missing keys since the last sign-in.
    prompted: bool,
}

impl Default for EncryptionArea {
    fn default() -> Self {
        Self {
            vm: EncryptionVm::default(),
            open: false,
            typed: empty_key(),
            new_key: None,
            prompted: false,
        }
    }
}

fn empty_key() -> RecoveryKey {
    RecoveryKey::new(String::new())
}

impl EncryptionView for EncryptionArea {
    fn show_encryption(&mut self, encryption: &EncryptionVm) {
        self.vm.clone_from(encryption);
        if self.vm.status.is_none() {
            // Signed out, or not read yet: the next missing-keys finding may prompt again.
            self.prompted = false;
        }
        let keys_missing = self
            .vm
            .status
            .as_ref()
            .is_some_and(|status| status.recovery == RecoveryStatus::Incomplete);
        if keys_missing && !self.prompted {
            self.prompted = true;
            tracing::info!("recovery.prompt: this device lacks its keys; opening the panel");
            self.open = true;
        }
        if asked_to_verify(&self.vm) && !self.open {
            tracing::info!("verification requested; opening the panel");
            self.open = true;
        }
    }
}

/// Someone else asked to verify and is waiting for an answer.
fn asked_to_verify(vm: &EncryptionVm) -> bool {
    vm.verification.session.as_ref().is_some_and(|session| {
        !session.we_started && session.state == VerificationState::Requested
    })
}

impl EncryptionArea {
    /// Whether the panel is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Open the panel, as the core asks when it wants the recovery key, and the status
    /// read again.
    pub const fn open(&mut self) -> Option<EncryptionRequest> {
        self.open = true;
        Some(EncryptionRequest::Refresh)
    }

    /// Apply a panel message, and return the core call it asks for, if any.
    pub fn update(&mut self, message: EncryptionMsg) -> Option<EncryptionRequest> {
        match message {
            EncryptionMsg::Toggle => {
                if self.open {
                    self.open = false;
                    self.typed = empty_key();
                    None
                } else {
                    self.open()
                }
            }
            EncryptionMsg::KeyTyped(typed) => {
                self.typed = RecoveryKey::new(typed);
                None
            }
            EncryptionMsg::SetUp => {
                let typed = std::mem::replace(&mut self.typed, empty_key());
                let passphrase = (!typed.expose().trim().is_empty()).then_some(typed);
                tracing::info!(
                    passphrase = passphrase.is_some(),
                    "setting up key backup"
                );
                Some(EncryptionRequest::SetUp(passphrase))
            }
            EncryptionMsg::Restore => {
                let typed = std::mem::replace(&mut self.typed, empty_key());
                tracing::info!("restoring from the recovery key");
                Some(EncryptionRequest::Restore(RecoveryKey::new(
                    typed.expose().trim().to_owned(),
                )))
            }
            EncryptionMsg::KeyWrittenDown => {
                self.new_key = None;
                None
            }
            EncryptionMsg::StartVerification => {
                tracing::info!("verifying this session with the account's other sessions");
                Some(EncryptionRequest::Verify(VerifyWith::OwnSessions))
            }
            EncryptionMsg::Step(command) => {
                tracing::info!(?command, "verification step");
                Some(EncryptionRequest::Step(command))
            }
            EncryptionMsg::SetUpFinished(key) => {
                if let Some(Some(key)) = key.take() {
                    self.new_key = Some(key);
                }
                None
            }
            EncryptionMsg::Finished => None,
        }
    }

    /// The open panel, for the cards layer to show while [`Self::is_open`].
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        column![
            focusable_button(text(say(MessageId::Close)), encryption(EncryptionMsg::Toggle)),
            self.verification(),
            self.recovery(),
        ]
        .spacing(12)
        .max_width(520)
        .into()
    }

    fn verification(&self) -> Element<'_, Message> {
        let (lines, actions) = verification_view(&self.vm);
        let mut panel = Column::new().spacing(6).push(text("Verification").size(18));
        for line in lines {
            panel = panel.push(text(line));
        }
        if let Some(error) = &self.vm.verification.error {
            panel = panel.push(text(error.to_string()));
        }
        let buttons = actions
            .into_iter()
            .fold(Row::new().spacing(8), |buttons, action| {
                buttons.push(focusable_button(
                    text(action.label()),
                    encryption(action.message()),
                ))
            });
        panel.push(buttons).into()
    }

    fn recovery(&self) -> Element<'_, Message> {
        let view = recovery_view(&self.vm, self.new_key.is_some());
        let mut panel = Column::new().spacing(6).push(text(view.headline).size(18));
        for line in view.lines {
            panel = panel.push(text(line));
        }
        if let Some(key) = &self.new_key {
            panel = panel.push(text(key.expose()).size(18));
        }
        if let Some(error) = &self.vm.recovery.error {
            panel = panel.push(text(error.to_string()));
        }
        if view.input {
            let placeholder = if view.actions.contains(&RecoveryAction::Restore) {
                say(MessageId::KeyOrPassphrase)
            } else {
                say(MessageId::PassphraseOptional)
            };
            let mut field = text_input(placeholder, self.typed.expose())
                .secure(true)
                .on_input(|typed| encryption(EncryptionMsg::KeyTyped(typed)));
            if view.actions.contains(&RecoveryAction::Restore) {
                field = field.on_submit(encryption(EncryptionMsg::Restore));
            }
            panel = panel.push(field);
        }
        let buttons = view
            .actions
            .into_iter()
            .fold(Row::new().spacing(8), |buttons, action| {
                buttons.push(focusable_button(
                    text(action.label()),
                    encryption(action.message()),
                ))
            });
        panel.push(buttons).into()
    }
}

const fn encryption(message: EncryptionMsg) -> Message {
    Message::Encryption(message)
}

/// A button of the verification part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationAction {
    Start,
    Accept,
    CompareEmoji,
    NoMatch,
    Match,
    Cancel,
}

impl VerificationAction {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Start => "Start verification",
            Self::Accept => "Accept",
            Self::CompareEmoji => "Compare emoji",
            Self::NoMatch => "They don't match",
            Self::Match => "They match",
            Self::Cancel => "Cancel verification",
        }
    }

    const fn message(self) -> EncryptionMsg {
        match self {
            Self::Start => EncryptionMsg::StartVerification,
            Self::Accept => EncryptionMsg::Step(VerificationCommand::Accept),
            Self::CompareEmoji => EncryptionMsg::Step(VerificationCommand::StartSas),
            Self::NoMatch => EncryptionMsg::Step(VerificationCommand::Mismatch),
            Self::Match => EncryptionMsg::Step(VerificationCommand::Confirm),
            Self::Cancel => EncryptionMsg::Step(VerificationCommand::Cancel),
        }
    }
}

fn who(session: &VerificationSession) -> String {
    if session.is_self {
        "your other session".to_owned()
    } else {
        session.other_user_id.clone()
    }
}

/// The verification part's lines and buttons, in Tab order. A step that cannot be undone is
/// never the first button.
#[must_use]
pub fn verification_view(vm: &EncryptionVm) -> (Vec<String>, Vec<VerificationAction>) {
    use VerificationAction::{Accept, Cancel, CompareEmoji, Match, NoMatch, Start};
    let verification = &vm.verification;
    let Some(session) = &verification.session else {
        if verification.starting {
            return (
                vec!["Waiting for your other sessions to answer...".to_owned()],
                Vec::new(),
            );
        }
        return (
            vec![
                "Verify this session so your other sessions trust it.".to_owned(),
                "Accept the request in one of your other signed-in sessions.".to_owned(),
            ],
            vec![Start],
        );
    };
    let who = who(session);
    let (lines, actions) = match &session.state {
        VerificationState::Requested if session.we_started => {
            (vec![format!("Waiting for {who} to accept.")], vec![Cancel])
        }
        VerificationState::Requested => (
            vec![format!("{who} wants to verify with you.")],
            vec![Accept, Cancel],
        ),
        VerificationState::Ready { sas: true, .. } => (
            vec![format!("Both sides are ready. Compare emoji with {who}.")],
            vec![CompareEmoji, Cancel],
        ),
        VerificationState::Ready { .. } => (
            vec!["Neither side offers a comparison this build can do.".to_owned()],
            vec![Cancel],
        ),
        VerificationState::Waiting => (
            vec!["Setting up the comparison...".to_owned()],
            vec![Cancel],
        ),
        VerificationState::ShowingEmoji(pairs) => {
            let mut lines = vec![format!(
                "Check that {who} shows the same seven emoji, in this order."
            )];
            lines.extend(pairs.iter().enumerate().map(|(n, (symbol, name))| {
                format!("{}   {symbol}   {name}", n.saturating_add(1))
            }));
            (lines, vec![NoMatch, Match, Cancel])
        }
        VerificationState::ShowingDecimals(numbers) => (
            vec![
                format!("Check that {who} shows the same three numbers."),
                numbers
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("   "),
            ],
            vec![NoMatch, Match, Cancel],
        ),
        VerificationState::ShowingQr(_) => (
            vec![format!(
                "A QR code is ready for {who} to scan, but this build cannot draw it. \
                 Cancel and compare emoji instead."
            )],
            vec![Cancel],
        ),
        VerificationState::QrScanned => (
            vec![format!("{who} scanned the code. Confirm to finish.")],
            vec![Cancel, Match],
        ),
        VerificationState::Confirmed => {
            (vec![format!("Waiting for {who} to confirm.")], vec![Cancel])
        }
        VerificationState::Done if session.is_self => {
            (vec!["This session is verified.".to_owned()], vec![Start])
        }
        VerificationState::Done => (vec![format!("{who} is verified.")], vec![Start]),
        VerificationState::Cancelled { reason, by_us } => {
            let by = if *by_us {
                "You cancelled".to_owned()
            } else {
                format!("{who} cancelled")
            };
            (
                vec![format!("{by} the verification: {reason}")],
                vec![Start],
            )
        }
    };
    // A step in flight takes no further step until it ends.
    if verification.busy {
        return (lines, Vec::new());
    }
    (lines, actions)
}

/// A button of the recovery part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    SetUp,
    Restore,
    KeyWrittenDown,
}

impl RecoveryAction {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SetUp => say(MessageId::SetUpBackup),
            Self::Restore => say(MessageId::RestoreFromKey),
            Self::KeyWrittenDown => say(MessageId::KeyWrittenDown),
        }
    }

    const fn message(self) -> EncryptionMsg {
        match self {
            Self::SetUp => EncryptionMsg::SetUp,
            Self::Restore => EncryptionMsg::Restore,
            Self::KeyWrittenDown => EncryptionMsg::KeyWrittenDown,
        }
    }
}

/// What the recovery part shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryView {
    pub headline: &'static str,
    pub lines: Vec<String>,
    /// Whether the key or passphrase field shows.
    pub input: bool,
    pub actions: Vec<RecoveryAction>,
}

/// The recovery part, with `showing_key` when a new key is on screen.
#[must_use]
pub fn recovery_view(vm: &EncryptionVm, showing_key: bool) -> RecoveryView {
    let mut lines = vm.status.as_ref().map_or_else(
        || vec![say(MessageId::CheckingStatus).to_owned()],
        status_lines,
    );
    match vm.recovery.busy {
        Some(RecoveryBusy::SettingUp) => lines.push(say(MessageId::SettingUpBackup).to_owned()),
        Some(RecoveryBusy::Restoring) => lines.push(say(MessageId::RestoringKeys).to_owned()),
        None => {}
    }
    if vm.recovery.restored > 0 {
        lines.push(say(MessageId::KeysRestored).to_owned());
    }
    let headline = headline(vm, showing_key);
    if showing_key {
        lines.push(say(MessageId::NewKeyBelow).to_owned());
        return RecoveryView {
            headline,
            lines,
            input: false,
            actions: vec![RecoveryAction::KeyWrittenDown],
        };
    }
    let actions = if vm.recovery.busy.is_some() {
        Vec::new()
    } else {
        match vm.status.as_ref().map(|status| status.recovery) {
            Some(RecoveryStatus::Disabled) => vec![RecoveryAction::SetUp],
            Some(RecoveryStatus::Incomplete) => vec![RecoveryAction::Restore],
            Some(RecoveryStatus::Unknown) => vec![RecoveryAction::Restore, RecoveryAction::SetUp],
            Some(RecoveryStatus::Enabled) | None => Vec::new(),
        }
    };
    RecoveryView {
        headline,
        lines,
        input: !actions.is_empty(),
        actions,
    }
}

const fn headline(vm: &EncryptionVm, showing_key: bool) -> &'static str {
    if showing_key {
        return say(MessageId::SaveNewKeyHeadline);
    }
    match vm.recovery.busy {
        Some(RecoveryBusy::SettingUp) => return say(MessageId::SettingUpHeadline),
        Some(RecoveryBusy::Restoring) => return say(MessageId::RestoringHeadline),
        None => {}
    }
    let Some(status) = &vm.status else {
        return say(MessageId::CheckingHeadline);
    };
    match status.recovery {
        RecoveryStatus::Unknown => say(MessageId::RecoveryKeyHeadline),
        RecoveryStatus::Disabled => say(MessageId::ProtectHistoryHeadline),
        RecoveryStatus::Incomplete => say(MessageId::UnlockHistoryHeadline),
        RecoveryStatus::Enabled => say(MessageId::BackedUpHeadline),
    }
}

fn status_lines(status: &EncryptionStatus) -> Vec<String> {
    let recovery = match status.recovery {
        RecoveryStatus::Unknown => say(MessageId::RecoveryChecking),
        RecoveryStatus::Disabled => say(MessageId::RecoveryNotSetUp),
        RecoveryStatus::Incomplete => say(MessageId::RecoveryIncomplete),
        RecoveryStatus::Enabled => say(MessageId::RecoveryEnabled),
    }
    .to_owned();
    let backup = match &status.backup {
        BackupStatus::Disabled => say(MessageId::BackupOff).to_owned(),
        BackupStatus::Enabled {
            version: Some(version),
        } => format!("Key backup: on (version {version})."),
        BackupStatus::Enabled { version: None } => say(MessageId::BackupOn).to_owned(),
        BackupStatus::Restoring { .. } => say(MessageId::BackupDownloading).to_owned(),
    };
    let history = match status.older_history {
        OlderHistory::Unknown => say(MessageId::OlderChecking),
        OlderHistory::Available => say(MessageId::OlderReadable),
        OlderHistory::NeedsKey => say(MessageId::OlderNeedKey),
        OlderHistory::Unavailable => say(MessageId::OlderUnavailable),
    }
    .to_owned();
    vec![recovery, backup, history]
}

/// The English text for `id`.
///
/// A temporary copy of the core's table for the words this panel shows: iced reaches the
/// core only through photon-api, which cannot turn a `MessageId` into text yet. When it can,
/// this becomes that one call.
#[must_use]
pub const fn say(id: MessageId) -> &'static str {
    match id {
        MessageId::SetUpBackup => "Set up key backup",
        MessageId::RestoreFromKey => "Restore from recovery key",
        MessageId::KeyWrittenDown => "I have written the key down",
        MessageId::Close => "Close",
        MessageId::SaveNewKeyHeadline => "Save your new recovery key",
        MessageId::SettingUpHeadline => "Setting up key backup",
        MessageId::RestoringHeadline => "Restoring your keys",
        MessageId::CheckingHeadline => "Checking your encryption",
        MessageId::RecoveryKeyHeadline => "Recovery key",
        MessageId::ProtectHistoryHeadline => "Protect your message history",
        MessageId::UnlockHistoryHeadline => "Unlock your message history",
        MessageId::BackedUpHeadline => "Your keys are backed up",
        MessageId::RecoveryChecking => "Recovery key: checking.",
        MessageId::RecoveryNotSetUp => "Recovery key: not set up.",
        MessageId::RecoveryIncomplete => {
            "Recovery key: set up, but this device lacks the keys. Type your recovery key or \
             passphrase to restore them."
        }
        MessageId::RecoveryEnabled => "Recovery key: set up, and this device has the keys.",
        MessageId::BackupOff => "Key backup: off.",
        MessageId::BackupOn => "Key backup: on.",
        MessageId::BackupDownloading => "Key backup: downloading keys...",
        MessageId::OlderChecking => "Older messages: checking.",
        MessageId::OlderReadable => "Older messages can be read.",
        MessageId::OlderNeedKey => "Older messages need your recovery key.",
        MessageId::OlderUnavailable => {
            "Older messages are unavailable: there is no recovery key or backup for them. New \
             messages are not affected."
        }
        MessageId::CheckingStatus => "Checking your encryption status...",
        MessageId::SettingUpBackup => "Setting up the key backup...",
        MessageId::RestoringKeys => "Restoring keys...",
        MessageId::KeysRestored => "Keys restored.",
        MessageId::NewKeyBelow => {
            "Your new recovery key is below. Write it down now: it is shown only once."
        }
        MessageId::KeyOrPassphrase => "Recovery key or passphrase",
        MessageId::PassphraseOptional => "Passphrase (optional)",
        _ => "",
    }
}
