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

use iced::Widget as _;
use iced::widget::{Column, Row, column, text};
use iced::{Element, Fit};
use photon_api::UserId;
use photon_api::encryption::ChangedIdentities;
use photon_api::encryption::{
    DirectPerson, EncryptionStatus, EncryptionVm, OlderHistory, RecoveryBusy, RecoveryKey,
    RecoveryStatus, VerificationCommand, VerificationSession, VerificationState, VerifyWith,
};
use photon_api::frontend::EncryptionView;
use photon_api::streamer::HIDDEN;
use photon_api::strings::MessageId;
use photon_api::verification_ended::cancelled_words;
use photon_text::tr;

/// The core's table of on-screen text: `C::text` of `photon_api::strings::StringsApi`.
pub type Words = fn(MessageId) -> &'static str;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::identity_reset::OPEN;
use crate::identity_reset::START_OVER;
use crate::identity_reset::opener;
use crate::key_check::KeyCheckArea;
use crate::keys::KeysArea;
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
    /// Copy the new key.
    CopyKey,
    /// The new key is on the clipboard, or could not be put there.
    KeyCopied(bool),
    /// The new key is written down: stop showing it.
    KeyWrittenDown,
    /// Ask this account's other sessions to verify this one.
    StartVerification,
    /// Ask the other person in the open direct message to verify.
    VerifyPerson,
    /// Ask this person, whose identity changed, to verify.
    VerifyChanged(UserId),
    /// Accept this person's changed identity without verifying it.
    AcceptIdentity(UserId),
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
    /// Put this new key on the clipboard.
    Copy(RecoveryKey),
    Verify(VerifyWith),
    /// Verify the other person in a direct message.
    VerifyUser(DirectPerson),
    Step(VerificationCommand),
    /// Accept this person's changed identity.
    AcceptIdentity(UserId),
}

/// The encryption panel as the iced GUI draws it.
#[derive(Debug)]
pub struct EncryptionArea {
    /// The core's text for each word the panel shows.
    say: Words,
    vm: EncryptionVm,
    open: bool,
    /// The key or passphrase being typed.
    typed: RecoveryKey,
    /// A key a set-up just made, shown until the user says it is written down.
    new_key: Option<RecoveryKey>,
    /// Whether that key was copied, once the user asked for it.
    copied: Option<bool>,
    /// Streamer mode hides the new key.
    pub(crate) hidden: bool,
    /// The panel has opened by itself for missing keys since the last sign-in.
    prompted: bool,
    /// The other person in the open direct message, if one is open.
    person: Option<DirectPerson>,
}

impl EncryptionArea {
    /// A closed panel that shows the core's text from `say`.
    #[must_use]
    pub fn new(say: Words) -> Self {
        Self {
            say,
            vm: EncryptionVm::default(),
            open: false,
            typed: empty_key(),
            new_key: None,
            copied: None,
            hidden: false,
            prompted: false,
            person: None,
        }
    }
}

/// Under a new key that was copied.
pub const COPIED: &str = "Copied. Paste it somewhere safe, such as a password manager.";
/// Under a new key that the clipboard did not take.
pub const NOT_COPIED: &str = "It could not be copied. Write it down instead.";
/// What the card says of a session that the account's own identity vouches for.
pub const VERIFIED: &str = "This session is verified.";

fn empty_key() -> RecoveryKey {
    RecoveryKey::new(String::new())
}

impl EncryptionView for EncryptionArea {
    fn show_encryption(&mut self, encryption: &EncryptionVm) {
        self.vm.clone_from(encryption);
        if self.vm.status.is_none() {
            // Signed out, or not read yet: the next missing-keys finding may prompt again.
            self.prompted = false;
            // A key of the account that left is not for the next one to see.
            self.new_key = None;
            self.copied = None;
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
    vm.verification
        .session
        .as_ref()
        .is_some_and(|session| !session.we_started && session.state == VerificationState::Requested)
}

impl EncryptionArea {
    /// Offer to verify `person`, the other person in the open direct message, or nobody.
    pub fn show_person(&mut self, person: Option<DirectPerson>) {
        self.person = person;
    }

    /// The people in the open room whose identity changed.
    #[must_use]
    pub const fn changed_identities(&self) -> &ChangedIdentities {
        &self.vm.identities
    }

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
                tracing::info!(passphrase = passphrase.is_some(), "setting up key backup");
                Some(EncryptionRequest::SetUp(passphrase))
            }
            EncryptionMsg::Restore => {
                let typed = std::mem::replace(&mut self.typed, empty_key());
                tracing::info!("restoring from the recovery key");
                Some(EncryptionRequest::Restore(RecoveryKey::new(
                    typed.expose().trim().to_owned(),
                )))
            }
            EncryptionMsg::CopyKey => {
                let key = self.new_key.as_ref()?;
                Some(EncryptionRequest::Copy(RecoveryKey::new(
                    key.expose().to_owned(),
                )))
            }
            EncryptionMsg::KeyCopied(copied) => {
                self.copied = Some(copied);
                None
            }
            EncryptionMsg::KeyWrittenDown => {
                self.new_key = None;
                self.copied = None;
                None
            }
            EncryptionMsg::VerifyPerson => {
                let person = self.person.clone()?;
                tracing::info!("verifying the other person in the open direct message");
                Some(EncryptionRequest::VerifyUser(person))
            }
            EncryptionMsg::StartVerification => {
                tracing::info!("verifying this session with the account's other sessions");
                Some(EncryptionRequest::Verify(VerifyWith::OwnSessions))
            }
            EncryptionMsg::VerifyChanged(user) => {
                tracing::info!("verifying someone from a notice or the call");
                self.open = true;
                Some(EncryptionRequest::Verify(VerifyWith::Person(user)))
            }
            EncryptionMsg::AcceptIdentity(user) => {
                tracing::info!("accepting a changed identity");
                Some(EncryptionRequest::AcceptIdentity(user))
            }
            EncryptionMsg::Step(command) => {
                tracing::info!(?command, "verification step");
                Some(EncryptionRequest::Step(command))
            }
            EncryptionMsg::SetUpFinished(key) => {
                if let Some(Some(key)) = key.take() {
                    self.new_key = Some(key);
                    self.copied = None;
                }
                None
            }
            EncryptionMsg::Finished => None,
        }
    }

    /// The open panel, for the cards layer to show while [`Self::is_open`].
    #[must_use]
    pub fn view<'a>(
        &'a self,
        keys: &'a KeysArea,
        key_check: &'a KeyCheckArea,
    ) -> Element<'a, Message> {
        let panel = column![
            focusable_button(
                text((self.say)(MessageId::Close)),
                encryption(EncryptionMsg::Toggle)
            ),
            self.verification(),
            self.recovery(),
        ]
        .spacing(12)
        .width(Fit.max(520));
        // While a new key shows, writing it down is the only thing to do.
        let status = self.vm.status.as_ref().filter(|_| self.new_key.is_none());
        let panel = match status {
            Some(status) if status.recovery == RecoveryStatus::Enabled => {
                panel.push(keys.view(true)).push(key_check.view())
            }
            Some(_) => panel.push(keys.view(false)),
            None => panel,
        };
        panel.extend(self.reset_opener()).boxed()
    }

    /// The way out for someone who cannot restore: only then is it any use.
    fn reset_opener(&self) -> Option<Element<'_, Message>> {
        if self.new_key.is_some() || self.vm.recovery.busy.is_some() {
            return None;
        }
        let recovery = self.vm.status.as_ref().map(|status| status.recovery);
        if recovery == Some(RecoveryStatus::Incomplete) {
            Some(opener(tr(OPEN)))
        } else {
            let alone = self.vm.needs_another_session();
            alone.then(|| opener(tr(START_OVER)))
        }
    }

    fn verification(&self) -> Element<'_, Message> {
        let (lines, actions) = verification_view(&self.vm, self.person.as_ref());
        let mut panel = Column::new()
            .spacing(6)
            .push(text(tr!("Verification")).size(18).boxed());
        for line in lines {
            panel = panel.push(text(line).boxed());
        }
        if let Some(error) = &self.vm.verification.error {
            panel = panel.push(text(error.to_string()).boxed());
        }
        let buttons = actions
            .into_iter()
            .fold(Row::new().spacing(8), |buttons, action| {
                buttons.push(focusable_button(
                    text(action.label()),
                    encryption(action.message()),
                ))
            });
        panel.push(buttons.boxed()).boxed()
    }

    fn recovery(&self) -> Element<'_, Message> {
        let say = self.say;
        let view = recovery_view(say, &self.vm, self.new_key.is_some());
        let mut panel = Column::new()
            .spacing(6)
            .push(text(view.headline).size(18).boxed());
        for line in view.lines {
            panel = panel.push(text(line).boxed());
        }
        if let Some(key) = &self.new_key {
            let shown = if self.hidden { tr(HIDDEN) } else { key.expose() };
            panel = panel.push(text(shown).size(18).boxed());
        }
        if let Some(copied) = self.copied {
            panel = panel.push(text(if copied { tr(COPIED) } else { tr(NOT_COPIED) }).boxed());
        }
        if let Some(error) = &self.vm.recovery.error {
            panel = panel.push(text(error.to_string()).boxed());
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
            panel = panel.push(field.boxed());
        }
        let buttons = view
            .actions
            .into_iter()
            .fold(Row::new().spacing(8), |buttons, action| {
                buttons.push(focusable_button(
                    text(action.label(say)),
                    encryption(action.message()),
                ))
            });
        panel.push(buttons.boxed()).boxed()
    }
}

const fn encryption(message: EncryptionMsg) -> Message {
    Message::Encryption(message)
}

/// A button of the verification part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationAction {
    /// Verify the other person in the open direct message.
    VerifyPerson,
    Start,
    Accept,
    CompareEmoji,
    NoMatch,
    Match,
    Cancel,
}

impl VerificationAction {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::VerifyPerson => tr!("Verify this person"),
            Self::Start => tr!("Start verification"),
            Self::Accept => tr!("Accept"),
            Self::CompareEmoji => "Compare emoji",
            Self::NoMatch => tr!("They don't match"),
            Self::Match => tr!("They match"),
            Self::Cancel => tr!("Cancel verification"),
        }
    }

    const fn message(self) -> EncryptionMsg {
        match self {
            Self::VerifyPerson => EncryptionMsg::VerifyPerson,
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
        tr!("your other session").to_owned()
    } else {
        session.other_user_id.clone()
    }
}

/// The verification part's lines and buttons, in Tab order, offering to verify `person` when
/// the open room is a direct message. A step that cannot be undone is never the first button.
#[must_use]
pub fn verification_view(
    vm: &EncryptionVm,
    person: Option<&DirectPerson>,
) -> (Vec<String>, Vec<VerificationAction>) {
    let verification = &vm.verification;
    if verification.session.is_none() && verification.starting {
        let asked = person.filter(|person| {
            verification.starting_room.as_deref() == Some(person.room_id.as_str())
        });
        let line = match (&verification.starting_room, asked) {
            (Some(_), Some(person)) => tr!("Waiting for {name} to answer...", name = person.name),
            (Some(_), None) => tr!("Waiting for them to answer...").to_owned(),
            (None, _) => tr!("Waiting for your other sessions to answer...").to_owned(),
        };
        return (vec![line], Vec::new());
    }
    let (mut lines, mut actions) = flow_view(vm);
    if let Some(person) = person
        && actions.contains(&VerificationAction::Start)
    {
        if verification.session.is_none() {
            lines.insert(
                0,
                tr!("Verify {name} to be sure who you are talking to.", name = person.name),
            );
        }
        actions.insert(0, VerificationAction::VerifyPerson);
    }
    (lines, actions)
}

/// The lines and buttons for the flow alone, with nobody to offer and no request going out.
fn flow_view(vm: &EncryptionVm) -> (Vec<String>, Vec<VerificationAction>) {
    use VerificationAction::{Accept, Cancel, CompareEmoji, Match, NoMatch, Start};
    let verification = &vm.verification;
    let Some(session) = &verification.session else {
        if vm.session_verified == Some(true) {
            return (
                vec![
                    tr(VERIFIED).to_owned(),
                    tr!("To verify another of your sessions, start here and accept there.").to_owned(),
                ],
                vec![Start],
            );
        }
        return (
            vec![
                tr!("Verify this session so your other sessions trust it.").to_owned(),
                tr!("Accept the request in one of your other signed-in sessions.").to_owned(),
            ],
            vec![Start],
        );
    };
    let who = who(session);
    let (lines, actions) =
        match &session.state {
            VerificationState::Requested if session.we_started => {
                (vec![tr!("Waiting for {who} to accept.", who = who)], vec![Cancel])
            }
            VerificationState::Requested => (
                vec![if session.is_self {
                    tr!("Your other session wants to verify with you.").to_owned()
                } else {
                    tr!("{who} wants to verify with you.", who = who)
                }],
                vec![Accept, Cancel],
            ),
            VerificationState::Ready { sas: true, .. } => (
                vec![tr!("Both sides are ready. Compare emoji with {who}.", who = who)],
                vec![CompareEmoji, Cancel],
            ),
            VerificationState::Ready { .. } => (
                vec![
                    tr!("{who} cannot compare emoji, the one way Photon can verify.", who = who),
                    tr!("Cancel, update the app there or use another one, and start again.").to_owned(),
                ],
                vec![Cancel],
            ),
            VerificationState::Waiting => (
                vec![tr!("Setting up the comparison...").to_owned()],
                vec![Cancel],
            ),
            VerificationState::ShowingEmoji(pairs) => {
                let mut lines = vec![tr!(
                    "Check that {who} shows the same seven emoji, in this order.",
                    who = who
                )];
                lines.extend(pairs.iter().enumerate().map(|(n, (symbol, name))| {
                    format!("{}   {symbol}   {name}", n.saturating_add(1))
                }));
                (lines, vec![NoMatch, Match, Cancel])
            }
            VerificationState::ShowingDecimals(numbers) => (
                vec![
                    tr!("Check that {who} shows the same three numbers.", who = who),
                    numbers
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("   "),
                ],
                vec![NoMatch, Match, Cancel],
            ),
            VerificationState::ShowingQr(_) => (
                vec![tr!(
                    "A QR code is ready for {who} to scan, but this build cannot draw it. Cancel and compare emoji instead.",
                    who = who
                )],
                vec![Cancel],
            ),
            VerificationState::QrScanned => (
                vec![tr!("{who} scanned the code. Confirm to finish.", who = who)],
                vec![Cancel, Match],
            ),
            VerificationState::Confirmed => {
                (vec![tr!("Waiting for {who} to confirm.", who = who)], vec![Cancel])
            }
            VerificationState::Done if session.is_self => {
                (vec![tr(VERIFIED).to_owned()], vec![Start])
            }
            VerificationState::Done => (vec![tr!("{who} is verified.", who = who)], vec![Start]),
            VerificationState::Cancelled { reason, by_us } => (
                cancelled_words(session, *reason, *by_us).to_vec(),
                vec![Start],
            ),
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
    CopyKey,
    KeyWrittenDown,
}

impl RecoveryAction {
    #[must_use]
    pub fn label(self, say: Words) -> &'static str {
        match self {
            Self::SetUp => say(MessageId::SetUpBackup),
            Self::Restore => say(MessageId::RestoreFromKey),
            Self::CopyKey => say(MessageId::CopyKey),
            Self::KeyWrittenDown => say(MessageId::KeyWrittenDown),
        }
    }

    const fn message(self) -> EncryptionMsg {
        match self {
            Self::SetUp => EncryptionMsg::SetUp,
            Self::Restore => EncryptionMsg::Restore,
            Self::CopyKey => EncryptionMsg::CopyKey,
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

/// The recovery part in `say`'s words, with `showing_key` when a new key is on screen.
#[must_use]
pub fn recovery_view(say: Words, vm: &EncryptionVm, showing_key: bool) -> RecoveryView {
    let mut lines = vm.status.as_ref().map_or_else(
        || vec![say(MessageId::CheckingStatus).to_owned()],
        |status| status_lines(say, status),
    );
    match vm.recovery.busy {
        Some(RecoveryBusy::SettingUp) => lines.push(say(MessageId::SettingUpBackup).to_owned()),
        Some(RecoveryBusy::Restoring) => lines.push(say(MessageId::RestoringKeys).to_owned()),
        None => {}
    }
    if vm.recovery.restored > 0 {
        lines.push(say(MessageId::KeysRestored).to_owned());
    }
    let headline = headline(say, vm, showing_key);
    if showing_key {
        lines.push(say(MessageId::NewKeyBelow).to_owned());
        return RecoveryView {
            headline,
            lines,
            input: false,
            actions: vec![RecoveryAction::CopyKey, RecoveryAction::KeyWrittenDown],
        };
    }
    let verify_first = vm.needs_another_session();
    if verify_first {
        lines.push(say(MessageId::VerifyBeforeSetUp).to_owned());
    }
    let actions = if vm.recovery.busy.is_some() || verify_first {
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

fn headline(say: Words, vm: &EncryptionVm, showing_key: bool) -> &'static str {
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

fn status_lines(say: Words, status: &EncryptionStatus) -> Vec<String> {
    let recovery = match status.recovery {
        RecoveryStatus::Unknown => say(MessageId::RecoveryChecking),
        RecoveryStatus::Disabled => say(MessageId::RecoveryNotSetUp),
        RecoveryStatus::Incomplete => say(MessageId::RecoveryIncomplete),
        RecoveryStatus::Enabled => say(MessageId::RecoveryEnabled),
    }
    .to_owned();
    let backup = status.backup.words();
    let history = match status.older_history {
        OlderHistory::Unknown => say(MessageId::OlderChecking),
        OlderHistory::Available => say(MessageId::OlderReadable),
        OlderHistory::NeedsKey => say(MessageId::OlderNeedKey),
        OlderHistory::Unavailable => say(MessageId::OlderUnavailable),
    }
    .to_owned();
    vec![recovery, backup, history]
}
