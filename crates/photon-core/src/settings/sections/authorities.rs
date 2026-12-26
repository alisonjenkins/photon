//! The network page's rows about whose certificates Photon trusts.

use jiff::Timestamp;
use photon_api::settings::Edit;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_client::Authority;
use photon_text::tr;

use crate::authorities::AuthorityError;
use crate::authorities::AuthoritySettings;
use crate::authorities::FileError;
use crate::settings::sections::network::PAGE;

const FILE: &str = "authority";
const TRUSTED: &str = "trusted";
const FORGET: &str = "forget_authority";

/// Whether `row` is one of these.
pub(super) fn owns(row: &str) -> bool {
    matches!(row, FILE | TRUSTED)
}

pub(super) fn rows(settings: &AuthoritySettings) -> Vec<Row> {
    let mut rows = vec![
        Row::text(
            FILE,
            "Trust a certificate authority",
            "",
            "/home/me/my-authority.pem",
        )
        .hint(
            "For a homeserver whose certificate comes from an authority of your own. Type the \
             path of the authority's certificate file and press Enter. Whoever runs that \
             authority could pose as any server to Photon, so add only one you trust. Photon \
             already trusts what this computer does.",
        ),
    ];
    match settings.read() {
        Ok(authorities) if authorities.is_empty() => {}
        Ok(authorities) => {
            let list = authorities.list();
            let names: Vec<_> = list
                .iter()
                .map(|authority| authority.name.as_str())
                .collect();
            let details: Vec<_> = list.iter().map(details).collect();
            rows.push(
                Row::value(TRUSTED, "Also trusted", names.join(", "))
                    .hint(details.join("\n"))
                    .action(FORGET, "Stop trusting"),
            );
        }
        Err(error) => rows.push(
            Row::note(TRUSTED, "Photon cannot connect")
                .hint(format!("Because {error}."))
                .action(FORGET, "Forget it"),
        ),
    }
    rows
}

pub(super) fn details(authority: &Authority) -> String {
    let validity = authority.valid_until.map_or_else(
        || tr!("No readable end date").to_owned(),
        |until| {
            let day = until.strftime("%Y-%m-%d");
            if until < Timestamp::now() {
                tr!("Expired on {day}", day = day)
            } else {
                tr!("Valid until {day}", day = day)
            }
        },
    );
    // Broken in the middle: a line without a space does not wrap and runs into the button.
    let half = authority.fingerprint.len().div_ceil(2);
    let (first, second) = authority
        .fingerprint
        .split_at_checked(half)
        .unwrap_or((&authority.fingerprint, ""));
    let heading = tr!("{validity}. SHA-256 fingerprint:", validity = validity);
    format!("{heading}\n{first}\n{second}")
}

/// Apply `edit` to `row`, one of these.
pub(super) fn edit(
    settings: &AuthoritySettings,
    row: &str,
    edit: &Edit,
) -> Result<(), SettingsEditError> {
    match (row, edit) {
        // Clearing the field changes nothing: it is always empty at first.
        (FILE, Edit::Text(path)) if path.trim().is_empty() => Ok(()),
        (FILE, Edit::Text(path)) => settings
            .trust_file(path)
            .map(|trusted| {
                tracing::info!(
                    certificates = trusted.der().len(),
                    "certificate authority added"
                );
            })
            .map_err(|error| refused(&error)),
        (TRUSTED, Edit::Action(FORGET)) => settings
            .forget()
            .map(|()| tracing::info!("added certificate authorities removed"))
            .map_err(|error| refused(&error)),
        _ => Err(SettingsEditError::UnknownRow {
            page: PAGE.id.to_owned(),
            row: row.to_owned(),
        }),
    }
}

fn refused(error: &AuthorityError) -> SettingsEditError {
    tracing::warn!(%error, cause = ?std::error::Error::source(error), "certificate authority not changed");
    let page = PAGE.id.to_owned();
    let reason = error.to_string();
    if matches!(
        error,
        AuthorityError::Settings(_) | AuthorityError::File(FileError::NoPlace)
    ) {
        SettingsEditError::Save { page, reason }
    } else {
        SettingsEditError::Refused { page, reason }
    }
}
