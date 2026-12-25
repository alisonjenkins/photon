//! Signing in and out, and the session's life.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use photon_api::accounts::AccountChoice;
use photon_client::PhoneSignInError;
use photon_client::PhoneStep;
use photon_platform::BoxFuture;

use super::*;
use crate::places::OtherNews;
use crate::places::SavedAccount;

/// What the port says of a sign-in with a phone that failed with `error`.
pub(super) fn phone_failed(error: &PhoneSignInError) -> ClientPortError {
    match error {
        PhoneSignInError::NotOffered => ClientPortError::Phone(PhoneSignInFailure::NotOffered),
        PhoneSignInError::WrongDigits => ClientPortError::Phone(PhoneSignInFailure::WrongDigits),
        PhoneSignInError::Expired => ClientPortError::Phone(PhoneSignInFailure::Expired),
        PhoneSignInError::Refused => ClientPortError::Phone(PhoneSignInFailure::Refused),
        PhoneSignInError::Cancelled => ClientPortError::SsoCancelled,
        PhoneSignInError::Client { homeserver, .. } => ClientPortError::Homeserver {
            homeserver: homeserver.clone(),
            source: cause(error),
        },
        PhoneSignInError::Save { .. } => ClientPortError::SecretStore {
            source: cause(error),
        },
        _ => ClientPortError::Failed {
            operation: "Signing in with a phone",
            source: cause(error),
        },
    }
}

/// Signing in and out, and the session's life.
/// Part of [`ClientPort`].
pub trait SessionPort {
    /// Find the homeserver of `server`, a server's name or address, and how one signs in there.
    /// Ports that cannot say so.
    fn find_server(
        &self,
        server: String,
    ) -> BoxFuture<'static, Result<photon_client::FoundServer, ClientPortError>> {
        let _ = server;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Finding your server",
            })
        })
    }

    /// The address of the homeserver that somebody last signed in to here, kept after a
    /// sign-out. `None` when there is none.
    fn last_homeserver(&self) -> Option<String> {
        None
    }

    /// Sign in with a password. The caller owns the password and drops it after this call.
    fn sign_in_password(
        &self,
        request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>>;

    /// Sign in with the homeserver's single sign-on (OIDC): the user's browser opens, and
    /// this resolves once they finish there or the wait runs out.
    fn sign_in_sso(
        &self,
        request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>>;

    /// Sign in with a QR code of `homeserver` that a phone scans: each step goes to `steps`, and
    /// the digits the phone shows come from `digits`. It is given up when the sender of
    /// `digits` is dropped.
    fn sign_in_with_phone(
        &self,
        homeserver: String,
        steps: UnboundedSender<PhoneStep>,
        digits: UnboundedReceiver<u8>,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        drop((homeserver, steps, digits));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Signing in with a phone",
            })
        })
    }

    /// Sign in again from the saved session, without a password.
    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>>;

    /// Set once the homeserver has ended the signed-in session, as when its token expired and a
    /// refresh was refused. The port has dropped the account; the returned future stops syncing
    /// and wipes what was saved, and the caller runs it. Never blocks.
    fn poll_session_ended(&self) -> Option<BoxFuture<'static, ()>> {
        None
    }

    /// The sync status, once each time it changes; `None` when it has not changed since the
    /// last call or nobody is signed in. Never blocks.
    fn poll_sync_status(&self) -> Option<SyncStatus> {
        None
    }

    /// Start sync again from scratch: a stopped or failed one, or a running one whose requests
    /// may sit on a connection the network took away. Does nothing when nobody is signed in.
    fn restart_sync(&self) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    /// Sign out: log this device out of the homeserver, forget the saved session and wipe the
    /// local store. The account is dropped as soon as this is called, so a failure still
    /// leaves nobody signed in; the error says what could not be cleared.
    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Signing out",
            })
        })
    }

    /// Whether more than one account can be signed in on this device.
    fn keeps_several_accounts(&self) -> bool {
        false
    }

    /// The accounts signed in on this device.
    fn saved_accounts(&self) -> Vec<SavedAccount> {
        Vec::new()
    }

    /// While nobody is signed in, have the next restore or sign-in be of `next`. `false`, with
    /// nothing changed, when there is no such account.
    fn choose_account(&self, next: AccountChoice) -> bool {
        let _ = next;
        false
    }

    /// Stop syncing the signed-in account and keep it signed in, so that another can be used.
    /// The account is dropped as soon as this is called.
    fn set_account_aside(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Switching accounts",
            })
        })
    }

    /// Have the accounts that are not in use sync, for [`Self::poll_other_account`]. One that
    /// does already goes on.
    fn follow_other_accounts(&self) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    /// Stop what [`Self::follow_other_accounts`] started.
    fn leave_other_accounts(&self) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    /// Something new for an account that is not in use; `None` when nothing is waiting. Never
    /// blocks.
    fn poll_other_account(&self) -> Option<OtherNews> {
        None
    }
}

impl<T: SessionPort + ?Sized> SessionPort for std::sync::Arc<T> {
    fn find_server(
        &self,
        server: String,
    ) -> BoxFuture<'static, Result<photon_client::FoundServer, ClientPortError>> {
        (**self).find_server(server)
    }

    fn last_homeserver(&self) -> Option<String> {
        (**self).last_homeserver()
    }

    fn sign_in_password(
        &self,
        request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        (**self).sign_in_password(request)
    }

    fn sign_in_sso(
        &self,
        request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        (**self).sign_in_sso(request)
    }

    fn sign_in_with_phone(
        &self,
        homeserver: String,
        steps: UnboundedSender<PhoneStep>,
        digits: UnboundedReceiver<u8>,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        (**self).sign_in_with_phone(homeserver, steps, digits)
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        (**self).restore_session()
    }

    fn poll_session_ended(&self) -> Option<BoxFuture<'static, ()>> {
        (**self).poll_session_ended()
    }

    fn poll_sync_status(&self) -> Option<SyncStatus> {
        (**self).poll_sync_status()
    }

    fn restart_sync(&self) -> BoxFuture<'static, ()> {
        (**self).restart_sync()
    }

    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).sign_out()
    }

    fn keeps_several_accounts(&self) -> bool {
        (**self).keeps_several_accounts()
    }

    fn saved_accounts(&self) -> Vec<SavedAccount> {
        (**self).saved_accounts()
    }

    fn choose_account(&self, next: AccountChoice) -> bool {
        (**self).choose_account(next)
    }

    fn set_account_aside(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_account_aside()
    }

    fn follow_other_accounts(&self) -> BoxFuture<'static, ()> {
        (**self).follow_other_accounts()
    }

    fn leave_other_accounts(&self) -> BoxFuture<'static, ()> {
        (**self).leave_other_accounts()
    }

    fn poll_other_account(&self) -> Option<OtherNews> {
        (**self).poll_other_account()
    }
}
