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
use photon_client::PackId;
use photon_client::RawPack;
use serde::Deserialize;
use serde::Deserializer;
use serde::de::MapAccess;
use serde::de::Visitor;
use serde_json::Value;

use crate::emoticon;

/// How many pictures of a pack are read, and how many packs of a room.
const MOST_PICTURES: usize = 500;
const MOST_PACKS: usize = 50;

/// How many rooms are asked for their packs at once.
pub const MOST_ROOMS: usize = 50;

/// The longest name one can be sent under, in bytes.
const LONGEST_NAME: usize = 100;

/// The largest pack read, in bytes. A homeserver takes no event over 64 KiB.
const MOST_BYTES: usize = 256 * 1024;

/// How long what was read is good for, and how soon a failed read is tried again.
const FRESH_MS: u64 = 10 * 60 * 1000;
const RETRY_MS: u64 = 60 * 1000;

/// How many rooms' emoji are kept. The one read longest ago goes first.
const KEPT_ROOMS: usize = 16;

/// A custom emoji that can be typed by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub emoji: PickedEmoji,
    /// What its pack is called.
    pub pack: Arc<str>,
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

struct Image {
    emoji: PickedEmoji,
    /// Whether it is an emoji. `None` leaves that to the pack.
    is_emoji: Option<bool>,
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

fn read_image(name: &str, image: &Value) -> Option<Image> {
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
        is_emoji: is_emoji(image),
    })
}

/// Whether the `usage` of `of` names emoji. `None` when it says nothing.
fn is_emoji(of: &Value) -> Option<bool> {
    let usage = of.get("usage")?.as_array()?;
    (!usage.is_empty()).then(|| usage.iter().any(|usage| usage == "emoticon"))
}

/// The emoji of the pack `content` is. One with no name is called `fallback`.
fn read_pack(content: &str, fallback: &str) -> Vec<Offered> {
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
    let whole = is_emoji(&content.pack).unwrap_or(true);
    let images = content.images.0.into_values();
    images
        .filter(|image| image.is_emoji.unwrap_or(whole))
        .map(|image| Offered {
            emoji: image.emoji,
            pack: Arc::clone(&pack),
        })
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
        let emoji = read_pack(&pack.content, &name_of(&pack.id.room_id));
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
        }
    }

    fn names(content: &Value) -> Vec<String> {
        let read = read_pack(&content.to_string(), "Room");
        read.iter().map(|one| one.emoji.name.to_string()).collect()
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
        let read = read_pack(&content.to_string(), "Room");
        let cat = read.first().expect("one");
        assert_eq!(&*cat.pack, "Pets");
        assert_eq!(&*cat.emoji.says, "a  happy cat");
        assert_eq!(cat.emoji.picture.as_str(), "mxc://x.org/cat");
        let read = read_pack(&with("cat").to_string(), "Room");
        let cat = read.first().expect("one");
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
        assert!(read_pack("{", "Room").is_empty());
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
    fn stickers_are_not_offered_as_emoji() {
        let content = |of_pack: Value, of_image: Value| {
            json!({
                "images": { "a": { "url": "mxc://x.org/a", "usage": of_image } },
                "pack": { "usage": of_pack },
            })
        };
        let sticker = || json!(["sticker"]);
        assert!(names(&content(sticker(), json!([]))).is_empty());
        assert!(names(&content(json!([]), sticker())).is_empty());
        assert_eq!(names(&content(json!(["emoticon"]), json!([]))).len(), 1);
        assert_eq!(names(&content(sticker(), json!(["emoticon"]))).len(), 1);
        assert_eq!(names(&content(json!([]), json!([]))).len(), 1);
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
