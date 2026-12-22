//! The message search page: how much of this device's disk the index takes, how far back it
//! reaches, and clearing it.

use photon_api::settings::PageInfo;
use photon_api::settings::Row;

use crate::client_port::ClientPortError;
use crate::client_port::IndexState;

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "search",
    title: "Message search",
    order: 70,
};

/// The row about the index.
pub const INDEX_ROW: &str = "index";
/// The button that deletes it.
pub const CLEAR_ACTION: &str = "clear";

/// The rows for the index as read, or for why it was not.
#[must_use]
pub fn rows(index: Result<&IndexState, &ClientPortError>) -> Vec<Row> {
    match index {
        Ok(state) => {
            let reach = if state.history_read {
                "Finds what was said in about the last three months, and anything older you \
                 have scrolled back to."
            } else {
                "Finds what you have read on this device. Older messages, back to about three \
                 months, are added while Photon runs."
            };
            vec![
                Row::value(INDEX_ROW, "Kept on this device", size(state.bytes))
                    .hint(format!(
                        "{reach} It is encrypted, never leaves this device, and goes when you \
                         sign out."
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
        0 => "Nothing yet".to_owned(),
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
