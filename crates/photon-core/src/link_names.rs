//! What links to rooms and messages read as in place of their address, which is made of ids.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use photon_api::RoomId;
use photon_api::formatted::Block;
use photon_api::formatted::FormattedBody;
use photon_api::formatted::RunLink;
use photon_api::formatted::Table;
use photon_api::formatted::TextRun;
use photon_api::links::LinkSpan;
use photon_api::observable::ObservableList;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomRow;
use photon_api::timeline::RowKind;
use photon_api::timeline::TimelineRow;
use photon_text::tr;

use crate::links::LinkTarget;
use crate::links::RoomRef;
use crate::links::classify;
use crate::links::person;

/// The names of the rooms this account is in, as links to them are written.
#[derive(Default)]
pub struct LinkNames {
    rooms: BTreeMap<RoomId, Arc<str>>,
    /// The version of the room list they are from.
    version: Option<u64>,
}

// Room names stay out of logs.
impl fmt::Debug for LinkNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkNames")
            .field("rooms", &self.rooms.len())
            .finish_non_exhaustive()
    }
}

impl LinkNames {
    /// Take the names from `list`, and say whether any is new or gone.
    pub fn update(&mut self, list: &ObservableList<RoomRow>) -> bool {
        let version = Some(list.version());
        if self.version == version {
            return false;
        }
        self.version = version;
        let rooms = list
            .snapshot()
            .iter()
            .filter(|row| row.membership == Membership::Joined)
            .map(|row| (row.id.clone(), written(row)))
            .collect();
        let changed = self.rooms != rooms;
        self.rooms = rooms;
        changed
    }

    /// What a link to `href` reads as. `None` for one to anywhere but Matrix, or to a room this
    /// account is not in and only an id names.
    fn name(&self, href: &str) -> Option<Arc<str>> {
        let (room, is_message) = match classify(href)? {
            LinkTarget::Message { room, .. } => (room, true),
            LinkTarget::Room { room, .. } => (room, false),
            LinkTarget::Web(_) => return person(href).map(Arc::from),
        };
        let name = match room {
            RoomRef::Id(id) => Arc::clone(self.rooms.get(&RoomId::new(id))?),
            RoomRef::Alias(alias) => Arc::from(alias),
        };
        Some(if is_message {
            tr!("Message in {name}", name = name).into()
        } else {
            name
        })
    }

    /// Name the links of `rows` that are written as the address they open.
    pub fn tell(&self, rows: &mut [TimelineRow]) {
        for row in rows.iter_mut().filter(|row| row.kind == RowKind::Message) {
            if row.links.iter().any(|link| self.name(&link.href).is_some()) {
                row.links = row
                    .links
                    .iter()
                    .map(|link| LinkSpan {
                        name: self.name(&link.href),
                        ..link.clone()
                    })
                    .collect();
            }
            if let Some(body) = &mut row.formatted
                && self.names_any(body)
            {
                body.blocks = self.blocks(&body.blocks);
            }
        }
    }

    fn names_any(&self, body: &FormattedBody) -> bool {
        let mut any = false;
        body.for_each_run(&mut |run| any |= self.run(run).is_some());
        any
    }

    /// What `run` reads as, when it is an address written out.
    fn run(&self, run: &TextRun) -> Option<Arc<str>> {
        match &run.link {
            Some(RunLink::Address(href)) if *href == run.text => self.name(href),
            _ => None,
        }
    }

    fn runs(&self, runs: &[TextRun]) -> Arc<[TextRun]> {
        runs.iter()
            .map(|run| TextRun {
                text: self.run(run).unwrap_or_else(|| Arc::clone(&run.text)),
                ..run.clone()
            })
            .collect()
    }

    /// The core nests blocks at most [`FormattedBody::MAX_DEPTH`] deep, which bounds this.
    fn blocks(&self, blocks: &[Block]) -> Arc<[Block]> {
        blocks
            .iter()
            .map(|block| match block {
                Block::Paragraph(runs) => Block::Paragraph(self.runs(runs)),
                Block::Heading { level, text } => Block::Heading {
                    level: *level,
                    text: self.runs(text),
                },
                Block::Quote(quoted) => Block::Quote(self.blocks(quoted)),
                Block::List { start, items } => Block::List {
                    start: *start,
                    items: items.iter().map(|item| self.blocks(item)).collect(),
                },
                Block::Table(table) => Block::Table(Table {
                    rows: table
                        .rows
                        .iter()
                        .map(|row| row.iter().map(|cell| self.runs(cell)).collect())
                        .collect(),
                }),
                Block::Code(_) | Block::Rule => block.clone(),
            })
            .collect()
    }
}

/// `row`'s name in a link: a chat with one person by theirs, any other room with a `#`.
fn written(row: &RoomRow) -> Arc<str> {
    if row.kind == RoomKind::Direct || row.name.starts_with('#') {
        Arc::clone(&row.name)
    } else {
        format!("#{}", row.name).into()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn names() -> LinkNames {
        LinkNames {
            rooms: [("!a:example.org", "#General"), ("!b:example.org", "Bob")]
                .map(|(id, name)| (RoomId::new(id), Arc::from(name)))
                .into(),
            version: None,
        }
    }

    fn name(href: &str) -> Option<String> {
        names().name(href).map(|name| name.to_string())
    }

    #[test]
    fn links_to_rooms_and_messages_read_as_the_room() {
        let says = |href: &str| name(href).expect("a name");
        assert_eq!(says("https://matrix.to/#/!a:example.org?via=example.org"), "#General");
        assert_eq!(says("https://matrix.to/#/!a:example.org/$1"), "Message in #General");
        assert_eq!(says("matrix:roomid/b:example.org/e/1"), "Message in Bob");
        assert_eq!(says("https://matrix.to/#/%23lounge%3Aexample.org"), "#lounge:example.org");
        assert_eq!(says("https://matrix.to/#/@bob:example.org"), "@bob:example.org");
    }

    #[test]
    fn other_links_keep_their_address() {
        assert_eq!(name("https://example.org/"), None);
        assert_eq!(name("https://matrix.to/#/!unknown:example.org"), None);
        assert_eq!(name("javascript:alert(1)"), None);
    }

    #[test]
    fn only_an_address_written_out_is_named_in_formatted_text() {
        let link = "https://matrix.to/#/!a:example.org";
        let html = format!("<b>see</b> {link} or <a href=\"{link}\">here</a>");
        let body = crate::formatted::parse(&html, false, "").expect("formatted");
        assert!(names().names_any(&body));
        let blocks = names().blocks(&body.blocks);
        let mut text = String::new();
        FormattedBody { blocks }.for_each_run(&mut |run| text.push_str(&run.text));
        assert_eq!(text, "see #General or here");
    }
}
