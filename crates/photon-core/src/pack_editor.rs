//! The packs of one room while they are changed, served through `PackEditorApi`
//! (spec 021 M21).
//!
//! What a pack holds beyond what Photon knows is kept as it was. Each open bumps a generation,
//! so an answer about a room that was closed is dropped.

use std::collections::BTreeSet;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::image_packs::PackUse;
use photon_api::pack_editor::PackDraftVm;
use photon_api::pack_editor::PackEdit;
use photon_api::pack_editor::PackFailure;
use photon_api::pack_editor::PackFile;
use photon_api::pack_editor::PackPictureVm;
use photon_api::pack_editor::RoomPackVm;
use photon_api::pack_editor::RoomPacksVm;
use photon_client::PackId;
use photon_client::RawPack;
use photon_client::RoomPacks;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

use crate::emoticon;
use crate::image_packs;
use crate::image_packs::LONGEST_NAME;
use crate::image_packs::MOST_PICTURES;
use crate::image_packs::Uses;
use crate::photo_details::without_details;
use crate::request_ui_wake;

/// The largest pack saved, in bytes. A homeserver takes no event over 64 KiB, of which the rest
/// around the pack needs a little.
const MOST_BYTES: usize = 60 * 1024;

/// What names a picture whose file has no letters that can be typed.
const UNNAMED: &str = "emoji";

#[derive(Debug)]
pub struct PackEditorShared {
    vm: Observable<Option<RoomPacksVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<Open>,
}

#[derive(Debug)]
struct Open {
    room: RoomId,
    packs: Vec<RawPack>,
    /// [`Self::packs`] as they are shown.
    list: Arc<[RoomPackVm]>,
    /// What the room is called, which a pack without a name goes by.
    name: Arc<str>,
    may_change: bool,
    draft: Option<Draft>,
    busy: bool,
    failure: Option<PackFailure>,
}

#[derive(Debug, Clone)]
struct Draft {
    id: PackId,
    /// What the room has, if it has the pack.
    was: Option<String>,
    /// The pack without its pictures.
    content: Map<String, Value>,
    name: String,
    pictures: Vec<Picture>,
    changed: bool,
}

#[derive(Debug, Clone)]
struct Picture {
    name: String,
    uses: Uses,
    may_be_emoji: bool,
    /// The picture as the pack has it.
    image: Map<String, Value>,
}

/// A picture that is fit for a pack, before it is uploaded.
#[derive(Debug)]
pub struct Fit {
    pub name: String,
    pub bytes: Vec<u8>,
    uses: Uses,
    info: Value,
}

/// A change to send.
#[derive(Debug)]
pub struct Change {
    pub generation: u64,
    pub id: PackId,
    pub was: Option<String>,
    /// `None` takes the pack away.
    pub content: Option<String>,
}

impl PackEditorShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<RoomPacksVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Show no room. What is read from now on goes by the generation returned.
    pub fn close(&self) -> u64 {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        state.open = None;
        if self.vm.snapshot().is_some() {
            self.vm.publish(None);
        }
        state.generation
    }

    /// Show `room`, called `name`, whose packs are being read.
    pub fn open(&self, room: &RoomId, name: Arc<str>) -> u64 {
        let generation = self.close();
        self.state().open = Some(Open {
            room: room.clone(),
            packs: Vec::new(),
            list: Arc::default(),
            name,
            may_change: false,
            draft: None,
            busy: true,
            failure: None,
        });
        self.change(generation, |_| {});
        generation
    }

    /// Change what is open in `generation`, and show that.
    fn change(&self, generation: u64, change: impl FnOnce(&mut Open)) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        if let Some(open) = &mut state.open {
            change(open);
            self.vm.publish(Some(open.vm()));
        }
        drop(state);
    }

    /// As [`Self::change`], for what the user does: only while nothing is under way.
    fn act(&self, change: impl FnOnce(&mut Open)) {
        let generation = self.state().generation;
        self.change(generation, |open| {
            if !open.busy && open.may_change {
                change(open);
            }
        });
    }

    /// The room's packs came. A pack that was saved closes.
    pub fn read(&self, generation: u64, packs: RoomPacks) {
        self.change(generation, |open| {
            open.list = listed(&packs.packs, &open.name);
            open.packs = packs.packs;
            open.may_change = packs.may_change;
            open.draft = None;
            open.busy = false;
            open.failure = None;
        });
    }

    /// What was asked for was not done.
    pub fn failed(&self, generation: u64, failure: PackFailure) {
        self.change(generation, |open| {
            open.busy = false;
            open.failure = Some(failure);
        });
    }

    pub fn start(&self, key: String) {
        self.act(|open| {
            open.failure = None;
            open.draft = Some(Draft {
                id: PackId {
                    room_id: open.room.to_string(),
                    key,
                },
                was: None,
                content: Map::new(),
                name: String::new(),
                pictures: Vec::new(),
                changed: false,
            });
        });
    }

    pub fn edit(&self, key: &str) {
        self.act(|open| {
            open.failure = None;
            let pack = open.packs.iter().find(|pack| pack.id.key == key);
            open.draft = pack.map(Draft::of);
        });
    }

    pub fn leave(&self) {
        self.act(|open| {
            open.failure = None;
            open.draft = None;
        });
    }

    pub fn apply(&self, edit: PackEdit) {
        self.act(|open| {
            if let Some(draft) = &mut open.draft {
                draft.apply(edit);
                open.failure = None;
            }
        });
    }

    /// Pictures for the open pack are on their way. `None` when no pack can be changed now.
    pub fn adding(&self) -> Option<u64> {
        let mut adding = None;
        let generation = self.state().generation;
        self.act(|open| {
            if open.draft.is_some() {
                open.busy = true;
                open.failure = None;
                adding = Some(generation);
            }
        });
        adding
    }

    /// `added` are uploaded, each to its address. `failure` says why others are not.
    pub fn added(&self, generation: u64, added: Vec<(Fit, String)>, failure: Option<PackFailure>) {
        self.change(generation, |open| {
            open.busy = false;
            open.failure = failure;
            let Some(draft) = &mut open.draft else {
                return;
            };
            for (fit, address) in added {
                if draft.pictures.len() >= MOST_PICTURES {
                    open.failure = Some(PackFailure::Full);
                    break;
                }
                draft.add(fit, address);
            }
        });
    }

    /// The open pack as it is to be saved, which is now under way. `None` when it cannot be.
    pub fn saving(&self) -> Option<Change> {
        let generation = self.state().generation;
        let mut change = None;
        self.act(|open| {
            let Some(draft) = open.draft.as_ref().filter(|draft| draft.changed) else {
                return;
            };
            match draft.content() {
                Ok(content) => {
                    change = Some(Change {
                        generation,
                        id: draft.id.clone(),
                        was: draft.was.clone(),
                        content: Some(content),
                    });
                    open.busy = true;
                    open.failure = None;
                }
                Err(failure) => open.failure = Some(failure),
            }
        });
        change
    }

    /// The pack `key` is being taken away.
    pub fn deleting(&self, key: &str) -> Option<Change> {
        let generation = self.state().generation;
        let mut change = None;
        self.act(|open| {
            let Some(pack) = open.packs.iter().find(|pack| pack.id.key == key) else {
                return;
            };
            change = Some(Change {
                generation,
                id: pack.id.clone(),
                was: Some(pack.content.clone()),
                content: None,
            });
            open.busy = true;
            open.failure = None;
        });
        change
    }
}

impl Open {
    fn vm(&self) -> RoomPacksVm {
        RoomPacksVm {
            room: self.room.clone(),
            packs: Arc::clone(&self.list),
            may_change: self.may_change,
            draft: self.draft.as_ref().map(Draft::vm),
            busy: self.busy,
            failure: self.failure.clone(),
        }
    }
}

/// `packs` as they are shown. One without a name is called `fallback`.
fn listed(packs: &[RawPack], fallback: &Arc<str>) -> Arc<[RoomPackVm]> {
    let there = packs.iter().filter(|pack| !is_gone(pack));
    let shown = there.map(|pack| {
        let draft = Draft::of(pack);
        let name = emoticon::cleaned(&draft.name);
        RoomPackVm {
            key: pack.id.key.as_str().into(),
            name: name.map_or_else(|| Arc::clone(fallback), Into::into),
            pictures: draft.pictures.len(),
        }
    });
    shown.collect()
}

/// A pack that was taken away leaves an empty event.
fn is_gone(pack: &RawPack) -> bool {
    let content = serde_json::from_str::<Map<String, Value>>(&pack.content);
    content.map_or(true, |content| {
        !content.contains_key("images") && !content.contains_key("pack")
    })
}

impl Draft {
    /// `pack` as it is. A picture that cannot be used is not in it, and goes when it is saved.
    fn of(pack: &RawPack) -> Self {
        let mut content: Map<String, Value> =
            serde_json::from_str(&pack.content).unwrap_or_default();
        let images = content.remove("images");
        let whole = content.get("pack").and_then(image_packs::uses);
        let whole = whole.unwrap_or(Uses {
            emoji: true,
            sticker: true,
        });
        let name = content.get("pack").and_then(|pack| pack.get("display_name"));
        let name = name.and_then(Value::as_str).unwrap_or_default().to_owned();
        let images = images.as_ref().and_then(Value::as_object);
        let pictures = images.into_iter().flatten().filter_map(|(name, image)| {
            image_packs::read_image(name, image)?;
            Some(Picture {
                name: name.clone(),
                uses: image_packs::uses(image).unwrap_or(whole),
                may_be_emoji: fits_an_emoji(image.get("info")),
                image: image.as_object()?.clone(),
            })
        });
        Self {
            id: pack.id.clone(),
            was: Some(pack.content.clone()),
            pictures: pictures.take(MOST_PICTURES).collect(),
            content,
            name,
            changed: false,
        }
    }

    fn vm(&self) -> PackDraftVm {
        let pictures = self.pictures.iter().filter_map(|picture| {
            let url = picture.image.get("url")?.as_str()?;
            Some(PackPictureVm {
                picture: emoticon::address(url)?,
                name: picture.name.as_str().into(),
                emoji: picture.uses.emoji,
                sticker: picture.uses.sticker,
                may_be_emoji: picture.may_be_emoji,
            })
        });
        PackDraftVm {
            name: self.name.as_str().into(),
            pictures: pictures.collect(),
            new: self.was.is_none(),
            changed: self.changed,
        }
    }

    fn apply(&mut self, edit: PackEdit) {
        match edit {
            PackEdit::Name(name) => self.name = name,
            PackEdit::PictureName { at, name } => {
                if let Some(picture) = self.pictures.get_mut(at) {
                    picture.name = typed(&name);
                }
            }
            PackEdit::Use { at, kind, on } => {
                if let Some(picture) = self.pictures.get_mut(at) {
                    picture.make(kind, on);
                }
            }
            PackEdit::Remove { at } => {
                if at < self.pictures.len() {
                    self.pictures.remove(at);
                }
            }
        }
        self.changed = true;
    }

    /// Put `fit`, which is now at `address`, last in the pack, under a name no other has.
    fn add(&mut self, fit: Fit, address: String) {
        let taken: BTreeSet<&str> = self.pictures.iter().map(|one| &*one.name).collect();
        let mut name = fit.name;
        if taken.contains(&*name) {
            // Room for the number.
            name.truncate(LONGEST_NAME.saturating_sub(4));
            let numbers = 2..=MOST_PICTURES.saturating_add(1);
            let mut free = numbers.map(|at| format!("{name}_{at}"));
            let free = free.find(|name| !taken.contains(&**name));
            name = free.unwrap_or(name);
        }
        let mut image = Map::new();
        image.insert("url".to_owned(), Value::String(address));
        image.insert("info".to_owned(), fit.info);
        self.pictures.push(Picture {
            name,
            may_be_emoji: fit.uses.emoji,
            uses: fit.uses,
            image,
        });
        self.changed = true;
    }

    /// The pack as the room is to keep it.
    fn content(&self) -> Result<String, PackFailure> {
        let mut images = Map::new();
        for picture in &self.pictures {
            let mut image = picture.image.clone();
            image.insert("usage".to_owned(), picture.uses.usage());
            let twice = images.insert(picture.name.clone(), Value::Object(image));
            if picture.name.is_empty() || twice.is_some() {
                return Err(PackFailure::Names);
            }
        }
        let mut content = self.content.clone();
        content.insert("images".to_owned(), Value::Object(images));
        let pack = content.remove("pack");
        let mut pack = match pack {
            Some(Value::Object(pack)) => pack,
            _ => Map::new(),
        };
        // Each picture says what it is for, so the pack no longer needs to.
        pack.remove("usage");
        if let Some(name) = emoticon::cleaned(&self.name) {
            pack.insert("display_name".to_owned(), Value::String(name));
        } else {
            pack.remove("display_name");
        }
        content.insert("pack".to_owned(), Value::Object(pack));
        let content = Value::Object(content).to_string();
        if content.len() > MOST_BYTES {
            return Err(PackFailure::Full);
        }
        Ok(content)
    }
}

impl Picture {
    /// Use it as `kind` or not. The last use it has stays.
    const fn make(&mut self, kind: PackUse, on: bool) {
        let mut uses = self.uses;
        match kind {
            PackUse::Emoji => uses.emoji = on && self.may_be_emoji,
            PackUse::Sticker => uses.sticker = on,
        }
        if uses.emoji || uses.sticker {
            self.uses = uses;
        }
    }
}

impl Uses {
    /// How a pack writes it.
    fn usage(self) -> Value {
        let emoji = self.emoji.then_some("emoticon");
        let sticker = self.sticker.then_some("sticker");
        emoji.into_iter().chain(sticker).collect()
    }
}

/// What of `name` can be typed between colons.
fn typed(name: &str) -> String {
    let plain = |c: char| {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
            Some(c)
        } else {
            (c.is_whitespace() || c == '.').then_some('_')
        }
    };
    name.trim()
        .chars()
        .filter_map(plain)
        .take(LONGEST_NAME)
        .collect()
}

/// Whether a picture that is as large as `info` says shows as an emoji. One that does not say
/// may.
fn fits_an_emoji(info: Option<&Value>) -> bool {
    let within = |name: &str, most: u64| {
        let number = info.and_then(|info| info.get(name)).and_then(Value::as_u64);
        number.is_none_or(|number| number <= most)
    };
    let limits = &emoticon::EMOJI;
    let side = u64::from(limits.side);
    within("w", side) && within("h", side) && within("size", limits.file_bytes)
}

/// `file` made ready for a pack: without the place and device it was made with, and named by
/// what can be typed of its name. `None` for one that would not show as a sticker.
pub fn fit(file: PackFile) -> Option<Fit> {
    let bytes = without_details(file.bytes).ok()?;
    // As it will be read by those who see it.
    emoticon::decode(&bytes, &emoticon::STICKER).ok()?;
    let kind = photon_client::picture_type(&bytes)?;
    let reader = image::ImageReader::new(Cursor::new(&bytes));
    let (width, height) = reader.with_guessed_format().ok()?.into_dimensions().ok()?;
    let info = json!({ "w": width, "h": height, "size": bytes.len(), "mimetype": kind });
    let stem = file.name.rsplit_once('.').map_or(&*file.name, |(stem, _)| stem);
    let name = typed(stem);
    Some(Fit {
        name: if name.is_empty() {
            UNNAMED.to_owned()
        } else {
            name
        },
        uses: Uses {
            emoji: fits_an_emoji(Some(&info)),
            sticker: true,
        },
        info,
        bytes,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn png(side: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(side, side)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("a png");
        bytes.into_inner()
    }

    fn file(name: &str, side: u32) -> PackFile {
        PackFile {
            name: name.to_owned(),
            bytes: png(side),
        }
    }

    fn raw(content: &Value) -> RawPack {
        RawPack {
            id: PackId {
                room_id: "!a:x.org".to_owned(),
                key: "cats".to_owned(),
            },
            content: content.to_string(),
            old: false,
        }
    }

    fn written(draft: &Draft) -> Value {
        let content = draft.content().expect("a pack");
        serde_json::from_str(&content).expect("json")
    }

    #[test]
    fn what_photon_does_not_know_stays_in_the_pack() {
        let mut draft = Draft::of(&raw(&json!({
            "images": {
                "cat": { "url": "mxc://x.org/cat", "body": "a cat", "later": 1 },
                "bad": { "url": "https://x.org/cat" },
            },
            "pack": { "display_name": "Cats", "attribution": "Ada", "usage": ["sticker"] },
            "later": 2,
        })));
        draft.apply(PackEdit::PictureName {
            at: 0,
            name: "my cat.!".to_owned(),
        });
        draft.apply(PackEdit::Name(" Pets\n".to_owned()));
        assert_eq!(
            written(&draft),
            json!({
                "images": { "my_cat_": {
                    "url": "mxc://x.org/cat", "body": "a cat", "later": 1, "usage": ["sticker"],
                } },
                "pack": { "display_name": "Pets", "attribution": "Ada" },
                "later": 2,
            })
        );
    }

    #[test]
    fn a_picture_keeps_one_use() {
        let mut draft = Draft::of(&raw(&json!({
            "images": { "cat": { "url": "mxc://x.org/cat" } },
        })));
        let uses = |draft: &Draft| draft.vm().pictures.first().map(|one| (one.emoji, one.sticker));
        let set = |draft: &mut Draft, kind, on| draft.apply(PackEdit::Use { at: 0, kind, on });
        assert_eq!(uses(&draft), Some((true, true)));
        set(&mut draft, PackUse::Emoji, false);
        assert_eq!(uses(&draft), Some((false, true)));
        set(&mut draft, PackUse::Sticker, false);
        assert_eq!(uses(&draft), Some((false, true)));
        set(&mut draft, PackUse::Emoji, true);
        assert_eq!(uses(&draft), Some((true, true)));
    }

    #[test]
    fn a_name_is_kept_apart_and_never_empty() {
        let mut draft = Draft::of(&raw(&json!({})));
        for name in ["Party Cat.png", "party_cat.png", "Party_Cat.gif", "日本.png"] {
            let fit = fit(file(name, 8)).expect("a picture");
            draft.add(fit, "mxc://x.org/a".to_owned());
        }
        let names: Vec<_> = draft.pictures.iter().map(|one| &*one.name).collect();
        assert_eq!(names, ["Party_Cat", "party_cat", "Party_Cat_2", "emoji"]);
        let name = |name: &str| PackEdit::PictureName {
            at: 0,
            name: name.to_owned(),
        };
        draft.apply(name("emoji"));
        assert_eq!(draft.content(), Err(PackFailure::Names));
        draft.apply(name("é"));
        assert_eq!(draft.content(), Err(PackFailure::Names));
        draft.apply(name("fine"));
        assert!(draft.content().is_ok());
    }

    #[test]
    fn a_large_picture_is_only_a_sticker_and_a_larger_one_is_none() {
        let uses = |side| fit(file("a.png", side)).map(|fit| (fit.uses.emoji, fit.uses.sticker));
        assert_eq!(uses(emoticon::EMOJI.side), Some((true, true)));
        assert_eq!(uses(emoticon::EMOJI.side + 1), Some((false, true)));
        assert_eq!(uses(emoticon::STICKER.side + 1), None);
        let words = PackFile {
            name: "a.png".to_owned(),
            bytes: b"words".to_vec(),
        };
        assert!(fit(words).is_none());
    }

    #[test]
    fn a_pack_too_large_for_an_event_is_not_sent() {
        let mut draft = Draft::of(&raw(&json!({})));
        let long = "a".repeat(200);
        for at in 0..400 {
            let fit = Fit {
                name: format!("picture_{at}"),
                bytes: Vec::new(),
                uses: Uses {
                    emoji: true,
                    sticker: true,
                },
                info: json!({}),
            };
            draft.add(fit, format!("mxc://x.org/{long}"));
        }
        assert_eq!(draft.content(), Err(PackFailure::Full));
    }

    #[test]
    fn a_pack_that_was_taken_away_is_not_listed() {
        assert!(is_gone(&raw(&json!({}))));
        assert!(!is_gone(&raw(&json!({ "images": {} }))));
    }
}
