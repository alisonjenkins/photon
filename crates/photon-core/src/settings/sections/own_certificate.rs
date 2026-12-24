//! The network page's rows about the person's own certificate.

use photon_api::settings::Edit;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_client::OwnCertificate;

use crate::authorities::FileError;
use crate::own_certificate::OwnCertificateSettings;
use crate::own_certificate::OwnCertificateSettingsError;
use crate::settings::sections::authorities::details;
use crate::settings::sections::network::PAGE;

const FILE: &str = "own_certificate";
const SHOWN: &str = "own_certificate_shown";
const FORGET: &str = "forget_own_certificate";

/// What the secret store still has to be told.
pub(super) enum Key {
    Keep(OwnCertificate),
    Forget,
}

/// Whether `row` is one of these.
pub(super) fn owns(row: &str) -> bool {
    matches!(row, FILE | SHOWN)
}

pub(super) fn rows(settings: &OwnCertificateSettings) -> Vec<Row> {
    let mut rows = vec![
        Row::text(FILE, "Show your own certificate", "", "/home/me/me.pem").hint(
            "For a homeserver that lets in only those who have a certificate. Type the path of a \
             PEM file with your certificate and its private key and press Enter. The key goes to \
             your keyring. Any server Photon connects to can ask to see the certificate. Calls do \
             not show it.",
        ),
    ];
    match settings.read() {
        Ok(chain) => {
            // The first is the person's; the rest vouch for it.
            if let Some(own) = chain.list().first() {
                rows.push(
                    Row::value(SHOWN, "Your certificate", own.name.as_str())
                        .hint(details(own))
                        .action(FORGET, "Forget"),
                );
            }
        }
        Err(error) => rows.push(
            Row::note(SHOWN, "Your certificate")
                .hint(format!("Photon cannot connect, because {error}."))
                .action(FORGET, "Forget"),
        ),
    }
    rows
}

/// Apply `edit` to `row`, one of these, and say what becomes of the key.
pub(super) fn edit(
    settings: &OwnCertificateSettings,
    row: &str,
    edit: &Edit,
) -> Result<Option<Key>, SettingsEditError> {
    let key = match (row, edit) {
        // Clearing the field changes nothing: it is always empty at first.
        (FILE, Edit::Text(path)) if path.trim().is_empty() => return Ok(None),
        (FILE, Edit::Text(path)) => {
            Key::Keep(settings.from_file(path).map_err(|error| refused(&error))?)
        }
        (SHOWN, Edit::Action(FORGET)) => Key::Forget,
        _ => {
            return Err(SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: row.to_owned(),
            });
        }
    };
    let own = match &key {
        Key::Keep(own) => Some(own),
        Key::Forget => None,
    };
    settings.write(own).map_err(|error| refused(&error))?;
    tracing::info!(kept = own.is_some(), "own certificate changed");
    Ok(Some(key))
}

fn refused(error: &OwnCertificateSettingsError) -> SettingsEditError {
    tracing::warn!(%error, cause = ?std::error::Error::source(error), "own certificate not changed");
    let page = PAGE.id.to_owned();
    let reason = error.to_string();
    if matches!(
        error,
        OwnCertificateSettingsError::Settings(_)
            | OwnCertificateSettingsError::File(FileError::NoPlace)
    ) {
        SettingsEditError::Save { page, reason }
    } else {
        SettingsEditError::Refused { page, reason }
    }
}
