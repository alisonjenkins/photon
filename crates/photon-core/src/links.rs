//! Links in messages and Matrix permalinks, shared by every GUI and by the client port (spec
//! 016 T022, spec 017 T017).
//!
//! [`link_spans`] finds the links in a message's text when the core formats its row.
//! [`classify`] says where a link goes: a message or room in Matrix, or a web page. Only
//! `http`, `https`, `mailto` and `matrix` links are ever found or opened, and two kinds of
//! `steam` ones that are written out; anything else stays plain text.

use std::fmt::Write as _;
use std::sync::LazyLock;

use photon_api::games::is_steam_link;
use photon_api::links::{LinkGo, LinkSpan};
use photon_api::{EventId, RoomId, UserId};
use regex::Regex;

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
    let link = format!(
        "{MATRIX_TO}{}/{}",
        percent_encode(room_id),
        percent_encode(event_id)
    );
    with_via(link, via)
}

/// A `matrix.to` link to the room `room_id`, routed through `via`.
#[must_use]
pub fn room_link(room_id: &str, via: &[String]) -> String {
    with_via(format!("{MATRIX_TO}{}", percent_encode(room_id)), via)
}

/// What marks a link to a room's call; its value is the room's id.
const CALL: &str = photon_types::extension_name!("call");

/// `link`, to the room `room_id`, as a link to the call there. Other clients skip a part they do
/// not know, so for them it stays a link to the room.
#[must_use]
pub fn call_link(link: &str, room_id: &str) -> String {
    let joint = if link.contains('?') { '&' } else { '?' };
    format!("{link}{joint}{CALL}={}", percent_encode(room_id))
}

/// The room whose call `href`, a link to `named`, is to. The mark says the id, as the link may
/// name the room by an address; where both say an id, they have to agree.
fn call_in(href: &str, named: &RoomRef) -> Option<String> {
    let (_, query) = href.split_once('?')?;
    let marked = query
        .split('&')
        .filter_map(|part| part.split_once('='))
        .find_map(|(key, value)| (key == CALL).then(|| percent_decode(value)))?;
    match named {
        RoomRef::Id(id) if *id != marked => None,
        _ => Some(marked),
    }
}

fn with_via(mut link: String, via: &[String]) -> String {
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

/// The schemes Photon opens. Everything else (`javascript:`, `file:`, `data:`...) is text.
const SAFE_SCHEMES: [&str; 4] = ["https", "http", "mailto", "matrix"];

/// A link candidate: a safe scheme and the rest up to white space, or a bare `www.` host.
static CANDIDATE: LazyLock<Regex> = LazyLock::new(|| {
    #[allow(clippy::expect_used, reason = "a fixed pattern, covered by the tests")]
    Regex::new(r#"(?i)\b(?:(?:https?://|mailto:|matrix:|steam://)|www\.)[^\s<>"]+"#)
        .expect("the link pattern compiles")
});

/// The links in `body`, in order: byte ranges and the address each opens. Punctuation that
/// ends a sentence, and a closing bracket with no opening one in the link, stay outside it.
#[must_use]
pub fn link_spans(body: &str) -> Vec<LinkSpan> {
    CANDIDATE
        .find_iter(body)
        .filter_map(|found| {
            let text = trim_link(found.as_str());
            let href = href_for(text)?;
            Some(LinkSpan {
                start: found.start(),
                end: found.start().saturating_add(text.len()),
                href: href.into(),
                name: None,
            })
        })
        .collect()
}

/// `link` without the punctuation a sentence puts after it.
fn trim_link(link: &str) -> &str {
    // Closing brackets with no opening one. Only closing ones are ever trimmed, so counting
    // once is enough.
    let surplus = |open: char, close: char| {
        let closing = link.matches(close).count();
        closing.saturating_sub(link.matches(open).count())
    };
    let mut round = surplus('(', ')');
    let mut square = surplus('[', ']');
    link.trim_end_matches(|last: char| match last {
        '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_' => true,
        ')' => take_one(&mut round),
        ']' => take_one(&mut square),
        _ => false,
    })
}

/// Takes one from `count`, or says there was none to take.
fn take_one(count: &mut usize) -> bool {
    let left = count.checked_sub(1);
    *count = left.unwrap_or_default();
    left.is_some()
}

/// The address a written link opens, or `None` when it is not one Photon opens.
fn href_for(text: &str) -> Option<String> {
    let href = if text
        .get(..4)
        .is_some_and(|start| start.eq_ignore_ascii_case("www."))
    {
        format!("https://{text}")
    } else {
        text.to_owned()
    };
    (is_safe(&href) || is_steam_link(&href)).then_some(href)
}

/// Whether `href` is a link Photon may open: a safe scheme, something after it, and no
/// control characters or white space anywhere.
#[must_use]
pub fn is_safe(href: &str) -> bool {
    let Some((scheme, rest)) = href.split_once(':') else {
        return false;
    };
    let rest = rest.trim_start_matches('/');
    SAFE_SCHEMES
        .iter()
        .any(|safe| scheme.eq_ignore_ascii_case(safe))
        && !rest.is_empty()
        && !href.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// A room as a link names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomRef {
    /// `!opaque:server`, or `!opaque` in room version 12.
    Id(String),
    /// `#name:server`.
    Alias(String),
}

/// Where a link goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// One message in a room, with the servers that can route to the room.
    Message {
        room: RoomRef,
        event_id: String,
        via: Vec<String>,
    },
    /// A room.
    Room { room: RoomRef, via: Vec<String> },
    /// Anything else safe, for the system browser, the mail app or Steam.
    Web(String),
}

/// Where `href` goes, or `None` when it is not a link Photon opens.
#[must_use]
pub fn classify(href: &str) -> Option<LinkTarget> {
    if is_steam_link(href) {
        return Some(LinkTarget::Web(href.to_owned()));
    }
    if !is_safe(href) {
        return None;
    }
    Some(matrix_target(href).unwrap_or_else(|| LinkTarget::Web(href.to_owned())))
}

/// The user id of the person a `matrix.to` or `matrix:` link names; `None` for anything else.
#[must_use]
pub fn person(href: &str) -> Option<String> {
    let id = if let Some(rest) = strip_prefix_ignore_case(href, "matrix:") {
        let path = rest.split_once('?').map_or(rest, |(path, _)| path);
        format!("@{}", percent_decode(path.strip_prefix("u/")?))
    } else {
        let rest = strip_prefix_ignore_case(href, MATRIX_TO)?;
        percent_decode(rest.split_once('?').map_or(rest, |(path, _)| path))
    };
    crate::timeline::parse_user_id(&id)
        .filter(|_| !id.contains('/') && !id.chars().any(|c| c.is_control() || c.is_whitespace()))
        .map(|id| id.to_string())
}

/// The room or message a `matrix.to` or `matrix:` link names; `None` for anything else, such
/// as a link to a person ([`person`]).
fn matrix_target(href: &str) -> Option<LinkTarget> {
    if let Some(rest) = strip_prefix_ignore_case(href, "matrix:") {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        return matrix_uri(path, query);
    }
    let rest = strip_prefix_ignore_case(href, MATRIX_TO)?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut parts = path.split('/').map(percent_decode);
    let room = match parts.next()? {
        id if id.starts_with('!') => RoomRef::Id(id),
        alias if alias.starts_with('#') => RoomRef::Alias(alias),
        _ => return None,
    };
    let via = via(query);
    match parts.next().filter(|part| !part.is_empty()) {
        None => Some(LinkTarget::Room { room, via }),
        Some(event_id) if event_id.starts_with('$') => Some(LinkTarget::Message {
            room,
            event_id,
            via,
        }),
        Some(_) => None,
    }
}

/// A `matrix:` URI (spec appendix "Matrix URI scheme"): `roomid/<id>` or `r/<alias>`,
/// optionally followed by `e/<event>`.
fn matrix_uri(path: &str, query: &str) -> Option<LinkTarget> {
    let parts: Vec<String> = path.split('/').map(percent_decode).collect();
    let room = match (parts.first()?.as_str(), parts.get(1)) {
        ("roomid", Some(id)) if !id.is_empty() => RoomRef::Id(format!("!{id}")),
        ("r", Some(alias)) if !alias.is_empty() => RoomRef::Alias(format!("#{alias}")),
        _ => return None,
    };
    let via = via(query);
    match (parts.get(2).map(String::as_str), parts.get(3)) {
        (None, _) => Some(LinkTarget::Room { room, via }),
        (Some("e"), Some(event)) if !event.is_empty() => Some(LinkTarget::Message {
            room,
            event_id: format!("${event}"),
            via,
        }),
        _ => None,
    }
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| text.get(prefix.len()..))
        .flatten()
}

/// The `via` servers in a link's query string.
fn via(query: &str) -> Vec<String> {
    query
        .split('&')
        .filter_map(|pair| pair.strip_prefix("via="))
        .map(percent_decode)
        .filter(|server| !server.is_empty())
        .collect()
}

/// `%XX` escapes decoded. A broken escape, or bytes that are not UTF-8, are kept as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        let escaped = (byte == b'%')
            .then(|| bytes.get(i.saturating_add(1)..i.saturating_add(3)))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(decoded) = escaped {
            out.push(decoded);
            i = i.saturating_add(3);
        } else {
            out.push(byte);
            i = i.saturating_add(1);
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Where a press on a link to `target`, written `href`, goes.
///
/// A person's shows who they are. A room's opens in Photon when `joined` says this account is in the room the link names by id. A
/// link to any other room is looked up; the room list does not know aliases, so that includes
/// a room this account is in, linked by its alias, which the lookup then says.
#[must_use]
pub fn go(target: LinkTarget, href: &str, joined: impl Fn(&str) -> bool) -> LinkGo {
    let (room, event) = match target {
        LinkTarget::Message { room, event_id, .. } => (room, Some(event_id)),
        LinkTarget::Room { room, .. } => (room, None),
        LinkTarget::Web(_) => {
            return person(href).map_or_else(
                || LinkGo::Outside(href.into()),
                |person| LinkGo::Person(UserId::new(person)),
            );
        }
    };
    if event.is_none()
        && let Some(room) = call_in(href, &room).filter(|room| joined(room))
    {
        return LinkGo::Call(RoomId::new(room));
    }
    match room {
        RoomRef::Id(room) if joined(&room) => LinkGo::Room {
            room: RoomId::new(room),
            event: event.map(EventId::new),
        },
        _ => LinkGo::Join(href.into()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, clippy::expect_used, clippy::string_slice)]

    use super::*;

    #[test]
    fn a_link_with_a_control_character_or_a_space_is_not_safe() {
        assert!(!is_safe("https://a.org/\u{7}"));
        assert!(!is_safe("https://a .org"));
        assert!(is_safe("https://a.org/"));
    }

    #[test]
    fn a_matrix_to_link_naming_something_other_than_an_event_goes_to_the_browser() {
        let href = "https://matrix.to/#/!abc:b.org/notanevent";
        assert_eq!(classify(href), Some(LinkTarget::Web(href.to_owned())));
    }

    #[test]
    fn a_matrix_uri_with_an_empty_room_or_event_goes_to_the_browser() {
        for href in ["matrix:roomid/", "matrix:r/", "matrix:roomid/abc:b.org/e/"] {
            assert_eq!(classify(href), Some(LinkTarget::Web(href.to_owned())), "{href}");
        }
    }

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

    /// One run of a message's text, as a GUI draws it from the spans.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Segment {
        Text(String),
        Link { text: String, href: String },
    }

    /// `body` cut by [`link_spans`] into plain runs and links.
    fn linkify(body: &str) -> Vec<Segment> {
        let mut segments = Vec::new();
        let mut at = 0;
        for span in link_spans(body) {
            if let Some(before) = body.get(at..span.start).filter(|t| !t.is_empty()) {
                segments.push(Segment::Text(before.to_owned()));
            }
            segments.push(Segment::Link {
                text: body[span.start..span.end].to_owned(),
                href: span.href.to_string(),
            });
            at = span.end;
        }
        if let Some(after) = body.get(at..).filter(|t| !t.is_empty()) {
            segments.push(Segment::Text(after.to_owned()));
        }
        segments
    }

    fn text(t: &str) -> Segment {
        Segment::Text(t.to_owned())
    }

    fn link(t: &str, href: &str) -> Segment {
        Segment::Link {
            text: t.to_owned(),
            href: href.to_owned(),
        }
    }

    #[test]
    fn closing_brackets_leave_a_link_only_while_none_opened_them() {
        for (written, kept) in [
            ("https://a.org/x)).", "https://a.org/x"),
            ("https://a.org/(x))].", "https://a.org/(x)"),
            ("https://a.org/[(x)])!]", "https://a.org/[(x)]"),
            ("https://a.org/)(x)", "https://a.org/)(x"),
        ] {
            let spans = link_spans(written);
            assert_eq!(spans.len(), 1, "{written}");
            assert_eq!(&*spans[0].href, kept, "{written}");
        }
    }

    #[test]
    fn plain_text_is_one_run() {
        assert_eq!(linkify("lunch at noon?"), vec![text("lunch at noon?")]);
        assert_eq!(linkify(""), Vec::<Segment>::new());
    }

    #[test]
    fn a_web_link_is_split_out_of_the_text() {
        assert_eq!(
            linkify("see https://example.org/a?b=c#d for more"),
            vec![
                text("see "),
                link("https://example.org/a?b=c#d", "https://example.org/a?b=c#d"),
                text(" for more"),
            ]
        );
    }

    #[test]
    fn the_segments_join_back_into_the_body() {
        let body = "a http://x.org, (b https://y.org/c_(d)) www.z.org. mailto:me@z.org!";
        let joined: String = linkify(body)
            .into_iter()
            .map(|segment| match segment {
                Segment::Text(t) | Segment::Link { text: t, .. } => t,
            })
            .collect();
        assert_eq!(joined, body);
    }

    #[test]
    fn sentence_punctuation_stays_outside_the_link() {
        assert_eq!(
            linkify("go to https://example.org."),
            vec![
                text("go to "),
                link("https://example.org", "https://example.org"),
                text(".")
            ]
        );
        assert_eq!(
            linkify("(https://example.org)"),
            vec![
                text("("),
                link("https://example.org", "https://example.org"),
                text(")")
            ]
        );
        assert_eq!(
            linkify("https://en.wikipedia.org/wiki/Rust_(language)"),
            vec![link(
                "https://en.wikipedia.org/wiki/Rust_(language)",
                "https://en.wikipedia.org/wiki/Rust_(language)"
            )]
        );
    }

    #[test]
    fn a_bare_www_host_opens_over_https() {
        assert_eq!(
            linkify("www.example.org"),
            vec![link("www.example.org", "https://www.example.org")]
        );
    }

    #[test]
    fn mail_and_matrix_links_are_links() {
        assert_eq!(
            linkify("mailto:a@b.org"),
            vec![link("mailto:a@b.org", "mailto:a@b.org")]
        );
        assert_eq!(
            linkify("matrix:roomid/abc:b.org"),
            vec![link("matrix:roomid/abc:b.org", "matrix:roomid/abc:b.org")]
        );
    }

    #[test]
    fn unsafe_schemes_stay_text() {
        for body in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,hi",
            "https://",
        ] {
            assert!(
                linkify(body)
                    .iter()
                    .all(|segment| matches!(segment, Segment::Text(_))),
                "{body} became a link"
            );
            assert_eq!(classify(body), None, "{body} classified");
        }
    }

    #[test]
    fn a_web_link_goes_to_the_browser() {
        assert_eq!(
            classify("https://example.org"),
            Some(LinkTarget::Web("https://example.org".to_owned()))
        );
        // A link to a person: the browser's matrix.to page offers the clients.
        assert_eq!(
            classify("https://matrix.to/#/@a:b.org"),
            Some(LinkTarget::Web("https://matrix.to/#/@a:b.org".to_owned()))
        );
    }

    #[test]
    fn a_matrix_to_message_link_names_its_room_event_and_servers() {
        assert_eq!(
            classify("https://matrix.to/#/!abc:b.org/$ev1?via=b.org&via=c.org"),
            Some(LinkTarget::Message {
                room: RoomRef::Id("!abc:b.org".to_owned()),
                event_id: "$ev1".to_owned(),
                via: vec!["b.org".to_owned(), "c.org".to_owned()],
            })
        );
        assert_eq!(
            classify("https://matrix.to/#/%21abc%3Ab.org/%24ev1"),
            Some(LinkTarget::Message {
                room: RoomRef::Id("!abc:b.org".to_owned()),
                event_id: "$ev1".to_owned(),
                via: vec![],
            })
        );
        assert_eq!(
            classify("https://matrix.to/#/#lounge:b.org"),
            Some(LinkTarget::Room {
                room: RoomRef::Alias("#lounge:b.org".to_owned()),
                via: vec![],
            })
        );
    }

    #[test]
    fn a_matrix_uri_names_its_room_and_event() {
        assert_eq!(
            classify("matrix:roomid/abc:b.org/e/ev1?via=b.org"),
            Some(LinkTarget::Message {
                room: RoomRef::Id("!abc:b.org".to_owned()),
                event_id: "$ev1".to_owned(),
                via: vec!["b.org".to_owned()],
            })
        );
        assert_eq!(
            classify("matrix:r/lounge:b.org"),
            Some(LinkTarget::Room {
                room: RoomRef::Alias("#lounge:b.org".to_owned()),
                via: vec![],
            })
        );
        // A person, or a shape Photon does not know, is no room.
        assert_eq!(
            classify("matrix:u/a:b.org"),
            Some(LinkTarget::Web("matrix:u/a:b.org".to_owned()))
        );
    }

    #[test]
    fn a_permalink_reads_back_as_the_same_message() {
        let link = permalink("!abc:b.org", "$ev/1+x", &["b.org".to_owned()]);
        assert_eq!(link, "https://matrix.to/#/!abc:b.org/$ev%2F1+x?via=b.org");
        assert_eq!(
            classify(&link),
            Some(LinkTarget::Message {
                room: RoomRef::Id("!abc:b.org".to_owned()),
                event_id: "$ev/1+x".to_owned(),
                via: vec!["b.org".to_owned()],
            })
        );
    }

    fn joined_a(room: &str) -> bool {
        room == "!abc:b.org"
    }

    #[test]
    fn a_link_to_a_room_this_account_is_in_opens_in_photon() {
        let href = "https://matrix.to/#/!abc:b.org/$ev1?via=b.org";
        let target = classify(href).expect("a safe link");
        assert_eq!(
            go(target, href, joined_a),
            LinkGo::Room {
                room: RoomId::new("!abc:b.org"),
                event: Some(EventId::new("$ev1")),
            }
        );
        let href = "matrix:roomid/abc:b.org";
        let target = classify(href).expect("a safe link");
        assert_eq!(
            go(target, href, joined_a),
            LinkGo::Room {
                room: RoomId::new("!abc:b.org"),
                event: None,
            }
        );
    }

    #[test]
    fn a_link_to_a_call_goes_there_from_a_room_this_account_is_in() {
        let to = |link: &str, room: &str| {
            let href = call_link(link, room);
            go(classify(&href).expect("a matrix link"), &href, joined_a)
        };
        let by_id = room_link("!abc:b.org", &["b.org".to_owned()]);
        let by_address = "https://matrix.to/#/#lounge:b.org";
        let call = LinkGo::Call(RoomId::new("!abc:b.org"));
        assert_eq!(to(&by_id, "!abc:b.org"), call);
        assert_eq!(to(by_address, "!abc:b.org"), call);
        assert!(matches!(to(by_address, "!other:b.org"), LinkGo::Join(_)));
        let other = room_link("!other:b.org", &[]);
        assert!(
            matches!(to(&other, "!abc:b.org"), LinkGo::Join(_)),
            "a link cannot name one room and lead to another"
        );
    }

    #[test]
    fn a_link_to_another_room_or_an_alias_is_looked_up_and_the_web_goes_outside() {
        for href in [
            "https://matrix.to/#/!other:b.org",
            "https://matrix.to/#/!other:b.org/$ev",
            "https://matrix.to/#/#lounge:b.org",
        ] {
            let target = classify(href).expect("a safe link");
            assert_eq!(go(target, href, joined_a), LinkGo::Join(href.into()), "{href}");
        }
        let href = "https://example.org";
        let target = classify(href).expect("a safe link");
        assert_eq!(go(target, href, joined_a), LinkGo::Outside(href.into()));
    }

    #[test]
    fn a_steam_lobby_is_a_link_and_other_steam_addresses_are_text() {
        let lobby = "steam://joinlobby/504230/109775240917178912/76561197960287930";
        let body = format!("join {lobby}, or steam://run/504230//-x");
        let found: Vec<_> = link_spans(&body).into_iter().map(|link| link.href).collect();
        assert_eq!(found, [lobby.into()]);
        assert_eq!(classify(lobby), Some(LinkTarget::Web(lobby.to_owned())));
        assert_eq!(classify("steam://run/504230"), None);
        assert!(!is_safe(lobby), "a link with other words over it would hide where it goes");
    }
}
