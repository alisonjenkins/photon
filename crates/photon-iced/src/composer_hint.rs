//! What the empty message box says: which room or person a message written there goes to.

use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomRow;
use photon_text::tr;

/// What it says while the room has no name to show.
pub const NO_NAME: &str = "Write a message";
/// What it says in a thread, whose room is named beside it.
pub const IN_THREAD: &str = "Reply in the thread";

/// The most characters of a name shown, so the hint stays on one line.
const NAME_LENGTH: usize = 40;

/// The room `draft` is written in.
#[must_use]
pub const fn room_of(draft: &DraftId) -> Option<&RoomId> {
    match draft {
        DraftId::Composer(room) | DraftId::Thread { room, .. } => Some(room),
        _ => None,
    }
}

/// The hint for `draft`, written in `room`.
#[must_use]
pub fn hint(draft: Option<&DraftId>, room: Option<&RoomRow>) -> String {
    if matches!(draft, Some(DraftId::Thread { .. })) {
        return tr(IN_THREAD).to_owned();
    }
    let Some(room) = room else {
        return tr(NO_NAME).to_owned();
    };
    // A name with a line break in it would make the box taller.
    let name = room.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || *room.name == *room.id.as_str() {
        return tr(NO_NAME).to_owned();
    }
    let mut shown: String = name.chars().take(NAME_LENGTH).collect();
    if shown.len() < name.len() {
        shown.truncate(shown.trim_end().len());
        shown.push('\u{2026}');
    }
    match room.kind {
        RoomKind::Direct => tr!("Message {shown}", shown = shown),
        RoomKind::Room | RoomKind::Space { .. } => {
            tr!("Message {shown}", shown = format!("#{}", shown.trim_start_matches('#')))
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_api::EventId;

    use super::*;

    fn said(name: &str, kind: RoomKind) -> String {
        let id = RoomId::new("!a:example.org");
        let mut room = RoomRow::new(id.clone(), name);
        room.kind = kind;
        hint(Some(&DraftId::Composer(id)), Some(&room))
    }

    #[test]
    fn the_hint_names_the_room_or_the_person() {
        assert_eq!(said("General", RoomKind::Room), "Message #General");
        assert_eq!(said("#rust", RoomKind::Room), "Message #rust");
        assert_eq!(said("Ada", RoomKind::Direct), "Message Ada");
    }

    #[test]
    fn a_thread_and_a_room_with_no_name_say_so_without_one() {
        let room = RoomId::new("!a:example.org");
        let thread = DraftId::Thread {
            room: room.clone(),
            root: EventId::new("$root"),
        };
        let row = RoomRow::new(room, "General");
        assert_eq!(hint(Some(&thread), Some(&row)), IN_THREAD);
        assert_eq!(hint(None, None), NO_NAME);
        assert_eq!(said("!a:example.org", RoomKind::Room), NO_NAME);
        assert_eq!(said(" \n ", RoomKind::Room), NO_NAME);
    }

    #[test]
    fn a_long_name_stays_on_one_line() {
        let long = said(&"é ".repeat(60), RoomKind::Direct);
        assert_eq!(long, format!("Message {}\u{2026}", "é ".repeat(20).trim()));
        assert_eq!(said("a\nb", RoomKind::Direct), "Message a b");
    }
}
