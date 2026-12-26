//! Packs of custom emoji (spec 021 M21): what is taken of one, and those kept for each room.
//!
//! Anyone with the power to write state in a room can make a pack, so all of it is hostile
//! input. The limits are those of `specs/021-element-parity/emoji-packs.md`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::RoomId;
use photon_api::emoji::PickedEmoji;
use photon_api::image_packs::PackRef;
use photon_api::image_packs::PackUse;
use photon_api::image_packs::PackVm;
use photon_client::PackId;
use photon_client::RawPack;
use photon_client::StickerInfo;
use serde::Deserialize;
use serde::Deserializer;
use serde::de::MapAccess;
use serde::de::Visitor;
use serde_json::Value;

use crate::emoticon;

/// How many pictures of a pack are read, and how many packs of a room.
pub const MOST_PICTURES: usize = 500;
const MOST_PACKS: usize = 50;

/// How many rooms are asked for their packs at once.
pub const MOST_ROOMS: usize = 50;

/// The longest name one can be sent under, in bytes.
pub const LONGEST_NAME: usize = 100;

/// The largest pack read, in bytes. A homeserver takes no event over 64 KiB.
const MOST_BYTES: usize = 256 * 1024;

/// How long what was read is good for, and how soon a failed read is tried again.
const FRESH_MS: u64 = 10 * 60 * 1000;
const RETRY_MS: u64 = 60 * 1000;

/// How many rooms' emoji are kept. The one read longest ago goes first.
const KEPT_ROOMS: usize = 16;

/// A picture of a pack that can be put in a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub emoji: PickedEmoji,
    /// Its pack, what that is called, and whether it is used in every room.
    pub from: PackId,
    pub pack: Arc<str>,
    pub everywhere: bool,
    pub uses: Uses,
    /// What its pack says of the picture.
    pub info: StickerInfo,
}

/// What a picture is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uses {
    pub emoji: bool,
    pub sticker: bool,
}

impl Uses {
    /// Whether it is for `kind`.
    pub const fn has(self, kind: PackUse) -> bool {
        match kind {
            PackUse::Emoji => self.emoji,
            PackUse::Sticker => self.sticker,
        }
    }
}

/// Pictures of packs whose name or words hold `query`, pack by pack in their order.
pub fn found(offered: &[Offered], kind: PackUse, query: &str) -> Vec<PackVm> {
    let query = query.trim().trim_matches(':').to_lowercase();
    let holds = |words: &str| words.to_lowercase().contains(&query);
    let mut packs: Vec<(&Offered, Vec<PickedEmoji>)> = Vec::new();
    for one in offered.iter().filter(|one| one.uses.has(kind)) {
        if !holds(&one.emoji.name) && !holds(&one.emoji.says) {
            continue;
        }
        match packs.last_mut() {
            Some((first, pictures)) if first.from == one.from => {
                pictures.push(one.emoji.clone());
            }
            _ => packs.push((one, vec![one.emoji.clone()])),
        }
    }
    packs
        .into_iter()
        .map(|(first, pictures)| PackVm {
            id: PackRef {
                room: RoomId::new(&*first.from.room_id),
                key: first.from.key.as_str().into(),
            },
            everywhere: first.everywhere,
            name: Arc::clone(&first.pack),
            pictures: pictures.into(),
        })
        .collect()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Content {
    images: Images,
    pack: Value,
}

/// The first pictures of a pack that can be used, by name.
#[derive(Default)]
struct Images(BTreeMap<String, Image>);

pub struct Image {
    emoji: PickedEmoji,
    /// What it is for. `None` leaves that to the pack.
    uses: Option<Uses>,
    info: StickerInfo,
}

impl<'de> Deserialize<'de> for Images {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Each;
        impl<'de> Visitor<'de> for Each {
            type Value = Images;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("the pictures of a pack")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Images, A::Error> {
                let mut found = BTreeMap::new();
                // One that cannot be used does not cost the pack its others.
                while let Some((name, image)) = map.next_entry::<String, Value>()? {
                    if found.len() < MOST_PICTURES
                        && let Some(image) = read_image(&name, &image)
                    {
                        found.insert(name, image);
                    }
                }
                Ok(Images(found))
            }
        }
        deserializer.deserialize_map(Each)
    }
}

pub fn read_image(name: &str, image: &Value) -> Option<Image> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    if name.is_empty() || name.len() > LONGEST_NAME || !name.bytes().all(plain) {
        return None;
    }
    let picture = emoticon::address(image.get("url")?.as_str()?)?;
    let says = image.get("body").and_then(Value::as_str);
    let says = says.and_then(emoticon::cleaned);
    Some(Image {
        emoji: PickedEmoji {
            picture,
            name: name.into(),
            says: says.map_or_else(|| name.into(), Into::into),
        },
        uses: uses(image),
        info: info(image.get("info")),
    })
}

/// The `usage` of `of`. `None` when it says nothing.
pub fn uses(of: &Value) -> Option<Uses> {
    let usage = of.get("usage")?.as_array()?;
    let names = |name: &str| usage.iter().any(|usage| usage == name);
    (!usage.is_empty()).then(|| Uses {
        emoji: names("emoticon"),
        sticker: names("sticker"),
    })
}

/// What `info` says of a picture, as far as it can be passed on.
fn info(info: Option<&Value>) -> StickerInfo {
    let number = |name: &str| {
        let number = info.and_then(|info| info.get(name)).and_then(Value::as_u64);
        number.and_then(|number| u32::try_from(number).ok())
    };
    let kind = info.and_then(|info| info.get("mimetype"));
    let kind = kind.and_then(Value::as_str).filter(|kind| {
        matches!(
            *kind,
            "image/png" | "image/apng" | "image/jpeg" | "image/webp" | "image/gif"
        )
    });
    StickerInfo {
        width: number("w"),
        height: number("h"),
        bytes: number("size"),
        mimetype: kind.map(ToOwned::to_owned),
    }
}

/// The pictures of `raw`. One with no name is called `fallback`.
fn read_pack(raw: &RawPack, fallback: &str, everywhere: bool) -> Vec<Offered> {
    let content = &*raw.content;
    if content.len() > MOST_BYTES {
        tracing::debug!(bytes = content.len(), "a pack of emoji is too large");
        return Vec::new();
    }
    // The error could quote the pack, so only its kind is logged.
    let content: Content = serde_json::from_str(content).unwrap_or_else(|error| {
        tracing::debug!(kind = ?error.classify(), "a pack of emoji could not be read");
        Content::default()
    });
    let name = content.pack.get("display_name").and_then(Value::as_str);
    let name = name.and_then(emoticon::cleaned);
    let pack: Arc<str> = name.as_deref().unwrap_or(fallback).into();
    let whole = uses(&content.pack).unwrap_or(Uses {
        emoji: true,
        sticker: true,
    });
    let images = content.images.0.into_values();
    images
        .map(|image| Offered {
            emoji: image.emoji,
            from: raw.id.clone(),
            pack: Arc::clone(&pack),
            everywhere,
            uses: image.uses.unwrap_or(whole),
            info: image.info,
        })
        .filter(|one| one.uses.emoji || one.uses.sticker)
        .collect()
}

/// The emoji `packs` offer: first those of the packs in `used`, then those of `rooms`, in
/// their order. `name_of` says what a room is called. A picture shows once under each name.
pub fn offered(
    packs: &[RawPack],
    used: &BTreeSet<PackId>,
    rooms: &[RoomId],
    name_of: impl Fn(&str) -> Arc<str>,
) -> Vec<Offered> {
    let picked = packs.iter().filter(|pack| used.contains(&pack.id));
    let of_rooms = rooms.iter().flat_map(|room| {
        let here = packs
            .iter()
            .filter(move |pack| pack.id.room_id == room.as_str());
        here.take(MOST_PACKS)
    });
    let mut read = HashSet::new();
    let mut seen = HashSet::new();
    let mut offered = Vec::new();
    for pack in picked.take(MOST_PACKS).chain(of_rooms) {
        if !read.insert(&pack.id) {
            continue;
        }
        let emoji = read_pack(pack, &name_of(&pack.id.room_id), used.contains(&pack.id));
        offered.extend(emoji.into_iter().filter(|offered| {
            seen.insert((offered.emoji.name.clone(), offered.emoji.picture.clone()))
        }));
    }
    offered
}

/// The emoji of the rooms written in lately.
#[derive(Debug, Default)]
pub struct ImagePacksShared {
    rooms: Mutex<HashMap<RoomId, Kept>>,
}

#[derive(Default)]
struct Kept {
    offered: Arc<[Offered]>,
    /// When they were asked for, and when to ask again.
    asked: u64,
    again: u64,
}

// What a pack holds stays out of logs.
impl fmt::Debug for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kept")
            .field("offered", &self.offered.len())
            .finish_non_exhaustive()
    }
}

impl ImagePacksShared {
    fn rooms(&self) -> MutexGuard<'_, HashMap<RoomId, Kept>> {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What `room` offers, as last read.
    pub fn offered(&self, room: &RoomId) -> Arc<[Offered]> {
        let rooms = self.rooms();
        rooms
            .get(room)
            .map(|kept| Arc::clone(&kept.offered))
            .unwrap_or_default()
    }

    /// Whether to read the packs of `room` at `now`, which then counts as asked for.
    pub fn take(&self, room: &RoomId, now: u64) -> bool {
        let mut rooms = self.rooms();
        let kept = rooms.entry(room.clone()).or_default();
        // A clock set back counts as time gone by.
        let fresh = kept.asked <= now && now < kept.again;
        if !fresh {
            kept.asked = now;
            kept.again = now.saturating_add(RETRY_MS);
        }
        if rooms.len() > KEPT_ROOMS {
            let oldest = rooms.iter().min_by_key(|(_, kept)| kept.asked);
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                rooms.remove(&oldest);
            }
        }
        drop(rooms);
        !fresh
    }

    /// `room` offers these, asked for at `asked`.
    pub fn came(&self, room: &RoomId, asked: u64, offered: Vec<Offered>) {
        if let Some(kept) = self.rooms().get_mut(room) {
            kept.offered = offered.into();
            kept.again = asked.saturating_add(FRESH_MS);
        }
    }

    /// Read every room anew the next time, as which packs are used has changed. Until then
    /// each offers what it did.
    pub fn read_anew(&self) {
        for kept in self.rooms().values_mut() {
            kept.again = 0;
        }
    }

    pub fn clear(&self) {
        self.rooms().clear();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::json;

    use super::*;

    fn pack(room: &str, key: &str, content: &Value) -> RawPack {
        RawPack {
            id: PackId {
                room_id: room.to_owned(),
                key: key.to_owned(),
            },
            content: content.to_string(),
            old: false,
        }
    }

    fn read(room: &str, content: &Value) -> Vec<Offered> {
        read_pack(&pack(room, "", content), "Room", false)
    }

    fn names(content: &Value) -> Vec<String> {
        let found = read("!r:x", content);
        found.iter().map(|one| one.emoji.name.to_string()).collect()
    }

    fn with(name: &str) -> Value {
        json!({ "images": { name: { "url": "mxc://x.org/a" } } })
    }

    #[test]
    fn a_pack_gives_its_pictures_and_their_words() {
        let content = json!({
            "images": { "cat": { "url": "mxc://x.org/cat", "body": "a  happy\u{202e}\ncat" } },
            "pack": { "display_name": "Pets" },
        });
        let found = read("!r:x", &content);
        let cat = found.first().expect("one");
        assert_eq!(&*cat.pack, "Pets");
        assert_eq!(&*cat.emoji.says, "a  happy cat");
        assert_eq!(cat.emoji.picture.as_str(), "mxc://x.org/cat");
        let found = read("!r:x", &with("cat"));
        let cat = found.first().expect("one");
        assert_eq!((&*cat.pack, &*cat.emoji.says), ("Room", "cat"));
    }

    #[test]
    fn one_bad_picture_costs_only_itself() {
        let content = json!({ "images": {
            "bad": 7, "file": { "url": "https://x.org/a.png" }, "none": {},
            "good": { "url": "mxc://x.org/a", "usage": "odd", "info": [1] },
        }});
        assert_eq!(names(&content), ["good"]);
        for odd in [
            json!(null),
            json!([]),
            json!({ "images": 3 }),
            json!({ "pack": 3 }),
        ] {
            assert!(names(&odd).is_empty());
        }
        let broken = RawPack {
            content: "{".to_owned(),
            ..pack("!r:x", "", &json!({}))
        };
        assert!(read_pack(&broken, "Room", false).is_empty());
    }

    #[test]
    fn a_name_is_one_that_can_be_typed() {
        assert_eq!(names(&with(&"a".repeat(100))).len(), 1);
        assert_eq!(names(&with("A-b_9")).len(), 1);
        for bad in ["", "a b", "a:b", "é", "<b>", &"a".repeat(101)] {
            assert!(names(&with(bad)).is_empty(), "{bad}");
        }
    }

    #[test]
    fn each_picture_is_for_what_it_or_its_pack_says() {
        let content = |of_pack: Value, of_image: Value| {
            json!({
                "images": { "a": { "url": "mxc://x.org/a", "usage": of_image } },
                "pack": { "usage": of_pack },
            })
        };
        let uses = |of_pack: Value, of_image: Value| {
            let found = read("!r:x", &content(of_pack, of_image));
            found.first().map(|one| (one.uses.emoji, one.uses.sticker))
        };
        let (none, sticker) = (|| json!([]), || json!(["sticker"]));
        assert_eq!(uses(sticker(), none()), Some((false, true)));
        assert_eq!(uses(none(), sticker()), Some((false, true)));
        assert_eq!(uses(json!(["emoticon"]), none()), Some((true, false)));
        assert_eq!(uses(sticker(), json!(["emoticon"])), Some((true, false)));
        assert_eq!(uses(none(), none()), Some((true, true)));
        assert_eq!(uses(none(), json!(["avatar"])), None);
    }

    #[test]
    fn what_a_pack_says_of_a_picture_is_passed_on_when_it_can_be() {
        let said = json!({ "w": 256, "h": -1, "size": 5_000_000_000_u64, "mimetype": "image/webp" });
        let expected = StickerInfo {
            width: Some(256),
            mimetype: Some("image/webp".to_owned()),
            ..StickerInfo::default()
        };
        assert_eq!(info(Some(&said)), expected);
        let odd = json!({ "w": "256", "mimetype": "text/html" });
        assert_eq!(info(Some(&odd)), StickerInfo::default());
        assert_eq!(info(None), StickerInfo::default());
    }

    #[test]
    fn a_search_keeps_the_packs_apart() {
        let packs = [
            pack("!a:x", "", &with("cat")),
            pack("!a:x", "b", &with("Cat_two")),
            pack("!a:x", "c", &with("dog")),
        ];
        let rooms = [RoomId::new("!a:x")];
        let offered = offered(&packs, &BTreeSet::new(), &rooms, |_| "Room".into());
        let names = |query: &str| -> Vec<Vec<String>> {
            let packs = found(&offered, PackUse::Sticker, query);
            let names = packs.iter().map(|pack| {
                let pictures = pack.pictures.iter();
                pictures.map(|picture| picture.name.to_string()).collect()
            });
            names.collect()
        };
        assert_eq!(names(" :CAT: "), [["cat"], ["Cat_two"]]);
        assert_eq!(names("").len(), 3);
        assert!(names("bird").is_empty());
    }

    #[test]
    fn a_pack_and_a_room_give_only_so_many() {
        let images = |count: usize| {
            let image = |at| {
                (
                    format!("e{at}"),
                    json!({ "url": format!("mxc://x.org/{at}") }),
                )
            };
            json!({ "images": (0..count).map(image).collect::<serde_json::Map<_, _>>() })
        };
        assert_eq!(names(&images(MOST_PICTURES)).len(), MOST_PICTURES);
        assert_eq!(names(&images(MOST_PICTURES + 1)).len(), MOST_PICTURES);
        let image = json!({ "url": "mxc://x.org/a" });
        let long = json!({ "images": { "cat": image }, "pad": "x".repeat(MOST_BYTES) });
        assert!(names(&long).is_empty());

        let packs = |count: usize| -> Vec<RawPack> {
            let of = |at| pack("!a:x", &format!("{at}"), &with(&format!("e{at}")));
            (0..count).map(of).collect()
        };
        let room = [RoomId::new("!a:x")];
        let count =
            |packs: &[RawPack]| offered(packs, &BTreeSet::new(), &room, |_| "Room".into()).len();
        assert_eq!(count(&packs(MOST_PACKS)), MOST_PACKS);
        assert_eq!(count(&packs(MOST_PACKS + 1)), MOST_PACKS);
    }

    #[test]
    fn used_packs_come_first_and_nothing_twice() {
        let packs = [
            pack("!a:x", "", &with("here")),
            pack("!space:x", "", &with("space")),
            pack("!far:x", "on", &with("used")),
            pack("!far:x", "off", &with("unused")),
            pack("!a:x", "again", &with("here")),
        ];
        let used = [&packs[0], &packs[2]].map(|pack| pack.id.clone()).into();
        let rooms = [RoomId::new("!a:x"), RoomId::new("!space:x")];
        let offered = offered(&packs, &used, &rooms, |room| room.into());
        let names: Vec<&str> = offered.iter().map(|one| &*one.emoji.name).collect();
        assert_eq!(names, ["here", "used", "space"]);
        let packs = found(&offered, PackUse::Emoji, "");
        let everywhere = packs.iter().map(|pack| (pack.id.room.as_str(), pack.everywhere));
        let everywhere: Vec<_> = everywhere.collect();
        assert_eq!(everywhere, [("!a:x", true), ("!far:x", true), ("!space:x", false)]);
    }

    #[test]
    fn a_room_is_read_again_only_after_a_while() {
        let shared = ImagePacksShared::default();
        let room = RoomId::new("!a:x");
        assert!(shared.take(&room, 1000));
        assert!(!shared.take(&room, 1000));
        assert!(!shared.take(&room, 1000 + RETRY_MS - 1));
        // It failed, as nothing came.
        assert!(shared.take(&room, 1000 + RETRY_MS));
        shared.came(&room, 1000 + RETRY_MS, Vec::new());
        assert!(!shared.take(&room, 1000 + RETRY_MS + FRESH_MS - 1));
        assert!(shared.take(&room, 1000 + RETRY_MS + FRESH_MS));
        assert!(!shared.take(&room, 1000 + RETRY_MS + FRESH_MS));
        shared.read_anew();
        assert!(shared.take(&room, 1000 + RETRY_MS + FRESH_MS));
        // The clock was set back.
        assert!(shared.take(&room, 10));
    }

    #[test]
    fn only_the_last_rooms_are_kept() {
        let shared = ImagePacksShared::default();
        for at in 0..100_u64 {
            assert!(shared.take(&RoomId::new(format!("!{at}:x")), at));
        }
        assert_eq!(shared.rooms().len(), KEPT_ROOMS);
        assert!(!shared.take(&RoomId::new("!99:x"), 99));
    }
}
