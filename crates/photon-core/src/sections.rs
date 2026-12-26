//! The room list's sections: which rooms are under which heading, and what is folded away.

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::navigation::RoomFilter;
use photon_api::navigation::RoomSection;
use photon_api::navigation::SectionVm;
use photon_api::rooms::RoomRow;
use photon_text::tr;

use crate::rail::Inside;
use crate::rail::unread_over;
use crate::rooms::Arrangement;

/// What the heading of `section` says.
fn title(rows: &[RoomRow], section: &RoomSection) -> Arc<str> {
    match section {
        RoomSection::Invites => "Invites".into(),
        RoomSection::Favourites => tr!("Favourites").into(),
        RoomSection::Own(name) => Arc::clone(name),
        RoomSection::Rooms => tr!("Rooms").into(),
        RoomSection::Space(space) => rows
            .iter()
            .find(|room| room.id == *space)
            .map_or_else(|| space.as_str().into(), |room| Arc::clone(&room.name)),
        RoomSection::LowPriority => tr!("Low priority").into(),
    }
}

/// The sections of `listed`, which are in order by section; none when no heading is to show.
/// The `open` room shows in a folded section too, so that the list says where the user is.
#[must_use]
pub fn sections_of(
    rows: &[RoomRow],
    listed: &[&RoomRow],
    inside: &Inside<'_>,
    how: &Arrangement,
    open: Option<&RoomId>,
) -> Vec<SectionVm> {
    if how.filter != RoomFilter::All {
        return Vec::new();
    }
    let parts: Vec<&[&RoomRow]> = listed
        .chunk_by(|one, next| inside.section(one) == inside.section(next))
        .collect();
    // One section needs no heading, and without one there is nothing to unfold it with.
    if parts.len() < 2 {
        return Vec::new();
    }
    parts
        .into_iter()
        .filter_map(|rooms| {
            let section = inside.section(rooms.first()?);
            let folded = how.folded.contains(&section);
            let (shown, away): (Vec<&RoomRow>, Vec<&RoomRow>) = rooms
                .iter()
                .partition(|room| !folded || open == Some(&room.id));
            Some(SectionVm {
                title: title(rows, &section),
                section,
                folded,
                rooms: shown.into_iter().map(|room| room.id.clone()).collect(),
                unread: unread_over(away),
            })
        })
        .collect()
}

/// The rooms of `visible` that are not folded away.
#[must_use]
pub fn unfolded(visible: &[RoomId], sections: &[SectionVm]) -> Vec<RoomId> {
    if sections.is_empty() {
        return visible.to_vec();
    }
    sections
        .iter()
        .flat_map(|section| section.rooms.iter().cloned())
        .collect()
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use photon_api::navigation::RailUnread;
    use photon_api::room_menu::RoomTag;
    use photon_api::rooms::UnreadBadge;

    use super::*;

    fn row(id: &str, tag: RoomTag, unread: u32) -> RoomRow {
        RoomRow {
            tag,
            unread: match unread {
                0 => UnreadBadge::None,
                some => UnreadBadge::Count(some),
            },
            ..RoomRow::new(RoomId::new(id), id)
        }
    }

    fn folding(section: RoomSection) -> Arrangement {
        Arrangement {
            folded: [section].into(),
            ..Arrangement::default()
        }
    }

    fn sections_of(
        listed: &[&RoomRow],
        how: &Arrangement,
        open: Option<&RoomId>,
    ) -> Vec<SectionVm> {
        super::sections_of(&[], listed, &Inside::default(), how, open)
    }

    /// Each section: its heading, its rooms, and the count on its heading.
    fn told(sections: &[SectionVm]) -> Vec<(&str, Vec<&str>, u32)> {
        sections
            .iter()
            .map(|section| {
                let rooms = section.rooms.iter().map(RoomId::as_str).collect();
                (&*section.title, rooms, section.unread.count)
            })
            .collect()
    }

    #[test]
    fn a_folded_section_keeps_the_open_room_and_tells_of_the_rest() {
        let star = row("!star", RoomTag::Favourite, 1);
        let old = row("!old", RoomTag::LowPriority, 2);
        let older = row("!older", RoomTag::LowPriority, 3);
        let listed = [&star, &old, &older];
        let how = folding(RoomSection::LowPriority);
        assert_eq!(
            told(&sections_of(&listed, &how, None)),
            [("Favourites", vec!["!star"], 0), ("Low priority", vec![], 5)]
        );
        let open = RoomId::new("!old");
        let sections = sections_of(&listed, &how, Some(&open));
        assert_eq!(
            told(&sections),
            [("Favourites", vec!["!star"], 0), ("Low priority", vec!["!old"], 3)]
        );
        let ids: Vec<RoomId> = listed.iter().map(|room| room.id.clone()).collect();
        assert_eq!(unfolded(&ids, &sections), &ids[..2]);
    }

    #[test]
    fn rooms_all_in_one_section_show_without_a_heading_even_if_it_is_folded() {
        let old = row("!old", RoomTag::LowPriority, 0);
        let sections = sections_of(&[&old], &folding(RoomSection::LowPriority), None);
        assert_eq!(sections, []);
        let ids = [RoomId::new("!old")];
        assert_eq!(unfolded(&ids, &sections), ids);
    }

    #[test]
    fn a_filter_shows_its_rooms_without_headings() {
        let star = row("!star", RoomTag::Favourite, 1);
        let plain = row("!plain", RoomTag::None, 1);
        let how = Arrangement {
            filter: RoomFilter::Unread,
            ..folding(RoomSection::Rooms)
        };
        assert_eq!(sections_of(&[&star, &plain], &how, None), []);
        let shown = sections_of(&[&star, &plain], &Arrangement::default(), None);
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].unread, RailUnread::default(), "its rooms say it");
    }
}
