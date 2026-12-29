//! The message search page: how much of this device's disk the index takes, how far back it
//! reaches, and clearing it.

use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_client::KeepBack;
use photon_text::tr;
use serde::Deserialize;
use serde::Serialize;

use crate::client_port::ClientPortError;
use crate::client_port::IndexState;
use crate::settings::Setting;

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "search",
    title: "Message search",
    group: PageGroup::Computer,
    order: 70,
};

/// The row about the index.
pub const INDEX_ROW: &str = "index";
/// The button that deletes it.
pub const CLEAR_ACTION: &str = "clear";

/// The row that says how far back to read messages onto this device.
pub const KEEP_ROW: &str = "keep";

/// How far back this computer keeps messages. It is not in the settings file, as another
/// computer may have less room.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeepHistory {
    pub keep: KeepBack,
}

impl Setting for KeepHistory {
    const KEY: &'static str = "history";
}

/// The choice of how far back to keep messages.
#[must_use]
pub fn keep_row(keep: KeepBack) -> Row {
    let labels = KeepBack::ALL.map(|keep| match keep {
        KeepBack::Quarter => "Three months",
        KeepBack::Year => "A year",
        KeepBack::Everything => "Everything",
    });
    let chosen = KeepBack::ALL.iter().position(|one| *one == keep);
    Row::choice(
        KEEP_ROW,
        "Keep messages on this device",
        labels,
        chosen.unwrap_or_default(),
    )
    .hint(match keep {
        KeepBack::Quarter => {
            "About the last three months can be read and searched without a connection. Messages \
             that are already here stay when you choose less."
        }
        KeepBack::Year | KeepBack::Everything => {
            "Older messages are added slowly while Photon runs, which can take hours and use more \
             disk. A very busy room stops at about its last 20,000 messages. Pictures and files \
             are not included."
        }
    })
}

/// The rows for the index as read, or for why it was not.
#[must_use]
pub fn rows(index: Result<&IndexState, &ClientPortError>) -> Vec<Row> {
    match index {
        Ok(state) => {
            let reach = if state.history_read {
                tr!("Finds what was said in about the last three months, and anything older that is on this device.")
            } else {
                tr!("Finds what you have read on this device. Older messages, back to about three months, are added while Photon runs.")
            };
            vec![
                Row::value(INDEX_ROW, "Search index", size(state.bytes))
                    .hint(tr!(
                        "{reach} It is encrypted, never leaves this device, and goes when you sign out.",
                        reach = reach
                    ))
                    .action(CLEAR_ACTION, "Clear"),
            ]
        }
        Err(error) => vec![Row::note(INDEX_ROW, "Message search").hint(error.to_string())],
    }
}

/// `bytes` to read at a glance: "820 KB", "12.3 MB".
fn size(bytes: u64) -> String {
    match bytes {
        0 => tr!("Nothing yet").to_owned(),
        1..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        _ => {
            let tenths = bytes / 100_000;
            format!("{}.{} MB", tenths / 10, tenths % 10)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_at_a_glance() {
        assert_eq!(size(0), "Nothing yet");
        assert_eq!(size(1), "1 KB");
        assert_eq!(size(820_000), "820 KB");
        assert_eq!(size(12_345_678), "12.3 MB");
    }

    #[test]
    fn the_page_says_how_far_back_the_search_reaches() {
        let hint = |history_read| {
            let state = IndexState {
                bytes: 1,
                history_read,
            };
            rows(Ok(&state))
                .first()
                .and_then(|row| row.hint.clone())
                .unwrap_or_default()
        };
        assert!(hint(true).contains("last three months"));
        assert!(hint(false).contains("are added"));
        assert!(hint(true).contains("encrypted"));
    }

    #[test]
    fn a_file_with_nothing_in_it_keeps_three_months() {
        let kept = crate::settings::parse::<KeepHistory>(b"{}").ok();
        assert_eq!(kept, Some(KeepHistory::default()));
        assert_eq!(KeepHistory::default().keep, KeepBack::Quarter);
    }

    #[test]
    fn an_index_that_cannot_be_read_says_why() {
        let error = ClientPortError::NotSignedIn;
        let rows = rows(Err(&error));
        assert_eq!(
            rows.first().and_then(|row| row.hint.as_deref()),
            Some("Sign in first.")
        );
        assert!(rows.iter().all(|row| row.actions.is_empty()));
    }
}
