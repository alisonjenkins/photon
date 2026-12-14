//! Matrix permalinks, shared by every GUI and by the client port (spec 016 T022).

use std::fmt::Write as _;

/// The host of the Matrix permalinks every client understands.
pub const MATRIX_TO: &str = "https://matrix.to/#/";

/// `text` with every character a `matrix.to` path or query part must escape escaped.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$:@=+,;".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// A `matrix.to` permalink to `event_id` in `room_id`, routed through `via`.
#[must_use]
pub fn permalink(room_id: &str, event_id: &str, via: &[String]) -> String {
    let mut link = format!(
        "{MATRIX_TO}{}/{}",
        percent_encode(room_id),
        percent_encode(event_id)
    );
    for (n, server) in via.iter().enumerate() {
        link.push(if n == 0 { '?' } else { '&' });
        link.push_str("via=");
        link.push_str(&percent_encode(server));
    }
    link
}

/// The server part of a room id such as `!abc:example.org`; `None` for a room version 12 id,
/// which names no server.
#[must_use]
pub fn server_of(id: &str) -> Option<&str> {
    id.split_once(':')
        .map(|(_, server)| server)
        .filter(|server| !server.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permalink_escapes_the_event_id_and_lists_the_servers() {
        let link = permalink(
            "!abc:b.org",
            "$ev/1+x",
            &["b.org".to_owned(), "c.org".to_owned()],
        );
        assert_eq!(
            link,
            "https://matrix.to/#/!abc:b.org/$ev%2F1+x?via=b.org&via=c.org"
        );
    }

    #[test]
    fn a_room_id_names_its_server_unless_it_is_version_12() {
        assert_eq!(server_of("!abc:b.org"), Some("b.org"));
        assert_eq!(server_of("!abcdef"), None);
        assert_eq!(server_of("!abc:"), None);
    }
}
