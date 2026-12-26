//! Whoever may write state in a room can make a pack of custom emoji of any JSON. Reading it
//! must not crash, and what it offers must stay within the limits.
#![no_main]

use std::collections::{BTreeSet, HashSet};

use libfuzzer_sys::fuzz_target;
use photon_api::RoomId;
use photon_fuzz::image_packs::{LONGEST_NAME, MOST_PICTURES, offered};
use photon_fuzz::{PackId, RawPack};

const ROOM: &str = "!room:example.org";

fuzz_target!(|content: &str| {
    let id = PackId {
        room_id: ROOM.to_owned(),
        key: String::new(),
    };
    let pack = RawPack {
        id: id.clone(),
        content: content.to_owned(),
        old: false,
    };
    for used in [BTreeSet::new(), BTreeSet::from([id])] {
        let everywhere = !used.is_empty();
        let packs = [pack.clone()];
        let offers = offered(&packs, &used, &[RoomId::new(ROOM)], |_| "Room".into());
        assert!(offers.len() <= MOST_PICTURES);
        let mut names = HashSet::new();
        for offer in &offers {
            assert_eq!(offer.everywhere, everywhere);
            assert!(offer.uses.emoji || offer.uses.sticker);
            assert!(!offer.pack.is_empty());
            let name = &*offer.emoji.name;
            assert!((1..=LONGEST_NAME).contains(&name.len()));
            assert!(names.insert(name.to_owned()), "a name is offered once");
            assert!(!offer.emoji.says.chars().any(char::is_control));
            assert!(offer.emoji.picture.as_str().starts_with("mxc://"));
        }
    }
});
