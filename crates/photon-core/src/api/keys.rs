//! [`KeysApi`](photon_api) for [`Core`].

use std::error::Error as _;
use std::path::PathBuf;
use std::sync::Arc;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::encryption::RecoveryKey;
use photon_api::encryption::RecoveryStatus;
use photon_api::keys::KeysApi;
use photon_api::keys::KeysBusy;
use photon_api::keys::KeysNotice;
use photon_api::keys::KeysVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::EncryptionPort;
use crate::client_port::ImportedKeys;
use crate::keys::name_of;
use crate::keys::reserve;
use crate::media::off_thread;

impl<P: EncryptionPort + Clone + Send + 'static> KeysApi for Core<P> {
    fn keys(&self) -> &Observable<KeysVm> {
        self.keys.vm()
    }

    fn change_recovery_key(
        &self,
        session: &Session<SignedIn>,
        passphrase: Option<RecoveryKey>,
    ) -> Option<BoxFuture<Option<RecoveryKey>>> {
        let status = self.encryption.vm().snapshot().status.clone();
        if status.is_none_or(|status| status.recovery != RecoveryStatus::Enabled) {
            tracing::info!("recovery key not changed: recovery is not on for this session");
            self.keys.refuse(KeysNotice::NoRecovery);
            return None;
        }
        let account = self.keys.begin(KeysBusy::ChangingRecoveryKey)?;
        let shared = Arc::clone(&self.keys);
        let change = self.port.change_recovery_key(passphrase);
        let key_check = Arc::clone(&self.key_check);
        let user = session.user().user_id.clone();
        let work = async move {
            match change.await {
                Ok(key) => {
                    tracing::info!("recovery key changed");
                    key_check.new_key(&user);
                    shared.finish(account, None);
                    Some(key)
                }
                Err(error) => {
                    tracing::warn!(%error, cause = ?error.source(), "recovery key not changed");
                    let notice = match error {
                        ClientPortError::NoRecovery => KeysNotice::NoRecovery,
                        _ => KeysNotice::ChangeFailed,
                    };
                    shared.finish(account, Some(notice));
                    None
                }
            }
        };
        Some(Box::pin(
            work.instrument(tracing::info_span!("keys.change_recovery_key")),
        ))
    }

    fn export_room_keys(
        &self,
        _: &Session<SignedIn>,
        passphrase: RecoveryKey,
        again: &RecoveryKey,
        room: Option<&RoomId>,
    ) -> Option<BoxFuture<()>> {
        if passphrase.is_empty() {
            self.keys.refuse(KeysNotice::PassphraseMissing);
            return None;
        }
        if passphrase.expose() != again.expose() {
            self.keys.refuse(KeysNotice::PassphrasesDiffer);
            return None;
        }
        let Some(dir) = self.media.downloads() else {
            self.keys.refuse(KeysNotice::NoFolder);
            return None;
        };
        let account = self.keys.begin(KeysBusy::Exporting)?;
        let shared = Arc::clone(&self.keys);
        let port = self.port.clone();
        let room = room.cloned();
        let work = async move {
            let path = match off_thread(move || reserve(&dir)).await {
                Some(Ok(path)) => path,
                failed => {
                    tracing::warn!(?failed, "no file for the room keys");
                    shared.finish(account, Some(KeysNotice::ExportFailed));
                    return;
                }
            };
            let exported = port.export_room_keys(path.clone(), passphrase, room).await;
            let notice = match exported {
                Ok(0) => {
                    tracing::info!("no room keys to export");
                    let _ = off_thread(move || std::fs::remove_file(path)).await;
                    KeysNotice::NothingToExport
                }
                Ok(keys) => {
                    tracing::info!(keys, "room keys exported");
                    KeysNotice::Exported {
                        name: name_of(&path),
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, cause = ?error.source(), "room keys not exported");
                    // Only the file made above goes; it holds no usable export.
                    let _ = off_thread(move || std::fs::remove_file(path)).await;
                    KeysNotice::ExportFailed
                }
            };
            shared.finish(account, Some(notice));
        };
        Some(Box::pin(
            work.instrument(tracing::info_span!("keys.export_room_keys")),
        ))
    }

    fn import_room_keys(
        &self,
        _: &Session<SignedIn>,
        file: PathBuf,
        passphrase: RecoveryKey,
    ) -> Option<BoxFuture<()>> {
        if passphrase.is_empty() {
            self.keys.refuse(KeysNotice::FilePassphraseMissing);
            return None;
        }
        let account = self.keys.begin(KeysBusy::Importing)?;
        let shared = Arc::clone(&self.keys);
        let import = self.port.import_room_keys(file, passphrase);
        let work = async move {
            let notice = match import.await {
                Ok(ImportedKeys { new, total }) => {
                    tracing::info!(new, total, "room keys imported");
                    KeysNotice::Imported { new, total }
                }
                Err(error) => {
                    tracing::warn!(%error, cause = ?error.source(), "room keys not imported");
                    match error {
                        ClientPortError::NotAKeyExport => KeysNotice::NotAnExport,
                        ClientPortError::WrongExportPassphrase => KeysNotice::WrongPassphrase,
                        _ => KeysNotice::ImportFailed,
                    }
                }
            };
            shared.finish(account, Some(notice));
        };
        Some(Box::pin(
            work.instrument(tracing::info_span!("keys.import_room_keys")),
        ))
    }

    fn clear_keys_notice(&self) {
        self.keys.clear_notice();
    }
}
