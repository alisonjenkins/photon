//! Verification and recovery through `EncryptionApi`, with no Bevy and no network: the
//! contract suite over the fake port and what the failures say.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_client::fake::{FakeClient, Operation};
use photon_api::Observable;
use photon_api::UserId;
use photon_api::contract::encryption::{EncryptionSubject, encryption_contract};
use photon_api::encryption::{
    EncryptionApi, EncryptionFailure, EncryptionVm, RecoveryKey, VerificationCommand, VerifyWith,
};
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_core::client_port::ClientPortError;
use photon_core::client_port::RoomsPort as _;
use photon_core::{Core, FakeCore, FakePort};
use support::{block_on, signed_in_core};

const KEY: &str = "EsTj 1111 2222 3333 4444 5555 6666 7777 8888";
const ROOM: &str = "!dm:example.org";
const PORT_OPERATION: &str = "Checking the key backup on the server";

fn fake_client() -> FakeClient {
    FakeClient::new()
        .with_account(support::USER, support::SECRET)
        .with_recovery_key(KEY)
}

/// The core under the contract, with the signed-in session it handed out.
struct Fake {
    core: FakeCore,
    client: FakeClient,
    token: Session<SignedIn>,
}

impl Fake {
    fn over(client: &FakeClient) -> Self {
        let (core, token) = signed_in_core(client);
        Self {
            core,
            client: client.clone(),
            token,
        }
    }
}

impl EncryptionApi for Fake {
    fn encryption(&self) -> &Observable<EncryptionVm> {
        self.core.encryption()
    }

    fn refresh_encryption(&self, session: &Session<SignedIn>) -> BoxFuture<()> {
        self.core.refresh_encryption(session)
    }

    fn poll_encryption(&self, session: &Session<SignedIn>) {
        self.core.poll_encryption(session);
    }

    fn accept_identity(&self, session: &Session<SignedIn>, user: &UserId) -> BoxFuture<()> {
        self.core.accept_identity(session, user)
    }

    fn start_verification(&self, session: &Session<SignedIn>, with: VerifyWith) -> BoxFuture<()> {
        self.core.start_verification(session, with)
    }

    fn verification_step(
        &self,
        session: &Session<SignedIn>,
        command: VerificationCommand,
    ) -> BoxFuture<()> {
        self.core.verification_step(session, command)
    }

    fn setup_recovery(
        &self,
        session: &Session<SignedIn>,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<Result<RecoveryKey, EncryptionFailure>> {
        self.core.setup_recovery(session, passphrase)
    }

    fn restore_recovery(
        &self,
        session: &Session<SignedIn>,
        key: RecoveryKey,
    ) -> BoxFuture<Result<(), EncryptionFailure>> {
        self.core.restore_recovery(session, key)
    }

    fn forget_encryption(&self) {
        self.core.forget_encryption();
    }
}

impl EncryptionSubject for Fake {
    fn token(&self) -> &Session<SignedIn> {
        &self.token
    }

    fn block_on<T>(&self, future: BoxFuture<T>) -> T {
        block_on(future)
    }

    fn good_key(&self) -> RecoveryKey {
        RecoveryKey::new(KEY.to_owned())
    }

    fn wrong_key(&self) -> RecoveryKey {
        RecoveryKey::new("not the key".to_owned())
    }

    fn incoming_request(&self, from: &str) {
        self.client.receive_verification_request(from);
    }
}

#[test]
fn the_fake_core_passes_the_encryption_contract() {
    let result = encryption_contract(|| Fake::over(&fake_client()));
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}

#[test]
fn a_failure_shows_the_text_a_user_reads() {
    let fake = Fake::over(&fake_client());
    let refused = block_on(
        fake.core
            .restore_recovery(&fake.token, RecoveryKey::new("nope".to_owned())),
    )
    .expect_err("a wrong key is refused");
    assert_eq!(
        refused.to_string(),
        ClientPortError::InvalidRecoveryKey.to_string()
    );
    assert_eq!(
        EncryptionFailure::EmptyRecoveryKey.to_string(),
        ClientPortError::EmptyRecoveryKey.to_string()
    );
    assert_eq!(
        EncryptionFailure::BackupExists.to_string(),
        ClientPortError::BackupExists.to_string()
    );
}

#[test]
fn a_failing_client_is_shown_as_text_without_its_internals() {
    let client = fake_client();
    client.fail_next(Operation::SetupRecovery, "secret-internal-detail");
    let fake = Fake::over(&client);
    let failure = block_on(fake.core.setup_recovery(&fake.token, None))
        .expect_err("a scripted failure fails");
    assert_eq!(
        failure,
        EncryptionFailure::Failed {
            operation: "Setting up the key backup"
        }
    );
    assert!(!format!("{failure} {failure:?}").contains("secret-internal-detail"));
    assert_eq!(
        fake.core.encryption().snapshot().recovery.error,
        Some(failure)
    );
}

#[test]
fn a_second_recovery_operation_waits_for_the_first() {
    let fake = Fake::over(&fake_client());
    let first = fake.core.setup_recovery(&fake.token, None);
    let second = block_on(fake.core.restore_recovery(&fake.token, fake.good_key()));
    assert_eq!(second, Err(EncryptionFailure::Busy));
    block_on(first).expect("the first setup finishes");
    assert_eq!(fake.core.encryption().snapshot().recovery.busy, None);
}

#[test]
fn a_verification_that_could_not_start_says_why() {
    let fake = Fake::over(&fake_client());
    block_on(fake.core.start_verification(
        &fake.token,
        VerifyWith::DirectMessage {
            room_id: "!nowhere:example.org".to_owned(),
        },
    ));
    let vm = fake.core.encryption().snapshot();
    assert!(!vm.verification.starting);
    assert_eq!(vm.verification.starting_room, None);
    assert_eq!(
        vm.verification.error,
        Some(EncryptionFailure::NotDirect {
            room_id: "!nowhere:example.org".to_owned()
        })
    );
}

#[test]
fn whether_this_session_is_verified_is_followed() {
    let client = fake_client();
    let fake = Fake::over(&client);
    fake.core.poll_encryption(&fake.token);
    assert_eq!(fake.core.encryption().snapshot().session_verified, None);

    client.set_session_verified(false);
    block_on(fake.core.refresh_encryption(&fake.token));
    assert_eq!(
        fake.core.encryption().snapshot().session_verified,
        Some(false)
    );

    client.set_session_verified(true);
    fake.core.poll_encryption(&fake.token);
    let vm = fake.core.encryption().snapshot();
    assert_eq!(vm.session_verified, Some(true));
}

#[test]
fn a_running_flow_is_not_replaced_by_a_new_request() {
    let fake = Fake::over(&fake_client());
    block_on(
        fake.core
            .start_verification(&fake.token, VerifyWith::OwnSessions),
    );
    fake.core.poll_encryption(&fake.token);
    let before = fake.core.encryption().snapshot();
    block_on(
        fake.core
            .start_verification(&fake.token, VerifyWith::OwnSessions),
    );
    assert_eq!(fake.core.encryption().snapshot(), before);
}

/// A core over `client` that the test keeps the port of, signed in, with its session token.
fn signed_in_with_port(client: &FakeClient) -> (FakeCore, FakePort, Session<SignedIn>) {
    let port = FakePort::new(client.clone());
    let (core, entry) = Core::new(port.clone());
    let token = support::signed_in(&core, entry, support::USER, support::SECRET);
    (core, port, token)
}

/// Each port error, the name the GUI must get for it, and the port's own operation names.
fn port_errors() -> Vec<(&'static str, ClientPortError, EncryptionFailure)> {
    vec![
        (
            "invalid key",
            ClientPortError::InvalidRecoveryKey,
            EncryptionFailure::InvalidRecoveryKey,
        ),
        (
            "empty key",
            ClientPortError::EmptyRecoveryKey,
            EncryptionFailure::EmptyRecoveryKey,
        ),
        (
            "no recovery",
            ClientPortError::NoRecovery,
            EncryptionFailure::NoRecovery,
        ),
        (
            "backup exists",
            ClientPortError::BackupExists,
            EncryptionFailure::BackupExists,
        ),
        (
            "no verification",
            ClientPortError::NoVerification,
            EncryptionFailure::NoVerification,
        ),
        (
            "not a direct message",
            ClientPortError::NotDirect {
                room_id: ROOM.to_owned(),
            },
            EncryptionFailure::NotDirect {
                room_id: ROOM.to_owned(),
            },
        ),
        (
            "invalid user id",
            ClientPortError::InvalidUserId {
                user_id: "not-a-user".to_owned(),
            },
            EncryptionFailure::InvalidUserId {
                user_id: "not-a-user".to_owned(),
            },
        ),
        (
            "own user id",
            ClientPortError::OwnUserId,
            EncryptionFailure::OwnUserId,
        ),
        (
            "unknown room",
            ClientPortError::UnknownRoom {
                room_id: ROOM.to_owned(),
            },
            EncryptionFailure::UnknownRoom {
                room_id: ROOM.to_owned(),
            },
        ),
        (
            "not signed in",
            ClientPortError::NotSignedIn,
            EncryptionFailure::NotSignedIn,
        ),
        (
            "session ended",
            ClientPortError::SessionEnded,
            EncryptionFailure::SessionEnded,
        ),
        (
            "failed keeps the port's operation",
            ClientPortError::Failed {
                operation: PORT_OPERATION,
                source: Box::new(std::io::Error::other("server said no")),
            },
            EncryptionFailure::Failed {
                operation: PORT_OPERATION,
            },
        ),
        (
            "unsupported keeps the port's operation",
            ClientPortError::Unsupported {
                operation: PORT_OPERATION,
            },
            EncryptionFailure::Failed {
                operation: PORT_OPERATION,
            },
        ),
    ]
}

#[test]
fn every_port_error_reaches_the_gui_under_its_own_name() {
    for (name, error, expected) in port_errors() {
        let client = fake_client();
        let (core, port, token) = signed_in_with_port(&client);
        port.fail_next_recovery(error);
        let Err(failure) = block_on(core.setup_recovery(&token, None)) else {
            panic!("{name}: the scripted failure was not returned");
        };
        assert_eq!(failure, expected, "{name}: the failure the caller gets");
        assert_eq!(
            core.encryption().snapshot().recovery.error,
            Some(expected),
            "{name}: the failure the view model shows"
        );
    }
}

const GENERAL: &str = "!general:example.org";

fn changed(name: &str, was_verified: bool) -> photon_client::ChangedIdentity {
    photon_client::ChangedIdentity {
        user_id: format!("@{}:example.org", name.to_lowercase()),
        name: name.to_owned(),
        was_verified,
    }
}

/// General open, with Bob's and Carol's identities changed; only Carol had been verified.
fn with_changed_identities() -> (FakeClient, FakeCore, Session<SignedIn>) {
    let client = fake_client().with_room(support::room_summary(GENERAL), Vec::new());
    let (core, port, token) = signed_in_with_port(&client);
    block_on(port.open_room(GENERAL.to_owned())).expect("open");
    let people = vec![changed("Bob", false), changed("Carol", true)];
    client.set_changed_identities(GENERAL, people);
    core.poll_encryption(&token);
    (client, core, token)
}

fn listed(core: &FakeCore) -> Vec<String> {
    let identities = core.encryption().snapshot().identities.clone();
    identities
        .people
        .iter()
        .map(|person| person.name.to_string())
        .collect()
}

#[test]
fn changed_identities_are_listed_with_the_verified_first() {
    let (_, core, _) = with_changed_identities();
    let identities = core.encryption().snapshot().identities.clone();
    assert_eq!(identities.room.as_ref().map(photon_api::RoomId::as_str), Some(GENERAL));
    assert_eq!(listed(&core), ["Carol", "Bob"]);
}

#[test]
fn an_accepted_identity_leaves_the_list() {
    let (_, core, token) = with_changed_identities();
    let carol = UserId::new("@carol:example.org");
    let accepting = core.accept_identity(&token, &carol);
    let identities = core.encryption().snapshot().identities.clone();
    assert_eq!(identities.accepting, Some(carol));
    block_on(accepting);
    core.poll_encryption(&token);
    assert_eq!(listed(&core), ["Bob"]);
    assert_eq!(core.encryption().snapshot().identities.accepting, None);
}

#[test]
fn a_refused_accept_says_so_and_keeps_the_person() {
    let (client, core, token) = with_changed_identities();
    client.fail_next(Operation::AcceptIdentity, "store closed");
    block_on(core.accept_identity(&token, &UserId::new("@bob:example.org")));
    core.poll_encryption(&token);
    let error = core.encryption().snapshot().identities.error.clone();
    assert_eq!(
        error,
        Some(EncryptionFailure::Failed {
            operation: "Accepting the new identity"
        })
    );
    assert_eq!(listed(&core), ["Carol", "Bob"]);
}

#[test]
fn someone_not_listed_is_not_accepted() {
    let (client, core, token) = with_changed_identities();
    client.fail_next(Operation::AcceptIdentity, "must not be asked");
    block_on(core.accept_identity(&token, &UserId::new("@dave:example.org")));
    assert_eq!(core.encryption().snapshot().identities.error, None);
}

#[test]
fn someone_whose_identity_changed_can_be_verified() {
    let (_, core, token) = with_changed_identities();
    let carol = VerifyWith::Person(UserId::new("@carol:example.org"));
    block_on(core.start_verification(&token, carol));
    core.poll_encryption(&token);
    let vm = core.encryption().snapshot();
    let session = vm.verification.session.as_ref().expect("a flow");
    assert_eq!(session.other_user_id, "@carol:example.org");
    assert!(!session.is_self);
}
