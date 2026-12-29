//! The card that makes and changes a room's packs of custom emoji and stickers
//! (spec 021 M21).
//!
//! It lists the packs of the room, and opens one to name it, add pictures to it, name those and
//! say what each is for. The room gets nothing of that before Save is pressed.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::text::Wrapping;
use photon_api::RoomId;
use photon_api::image_packs::PackUse;
use photon_api::media::PictureSize;
use photon_api::pack_editor::PackDraftVm;
use photon_api::pack_editor::PackEdit;
use photon_api::pack_editor::PackFile;
use photon_api::pack_editor::PackPictureVm;
use photon_api::pack_editor::RoomPackVm;
use photon_api::pack_editor::RoomPacksVm;
use photon_text::tr;
use photon_text::trn;

use crate::attach::Found;
use crate::emoticon;
use crate::emoticon::Source;
use crate::field::text_input;
use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::panel_row::panel_row;
use crate::shell::Message;

/// The button in the room's panel that opens the card.
pub const OPEN: &str = "Emoji";
/// The card's title.
pub const TITLE: &str = "Emoji and stickers of this room";
pub const NEW: &str = "New pack";
pub const ADD: &str = "Add pictures";
pub const SAVE: &str = "Save";
/// The hint in the field for the pack's name.
pub const NAME: &str = "Name of the pack";
const HINT: &str = "Everybody in the room can write with these, and use a pack in their other rooms.";
const ADD_HINT: &str = "The pictures are uploaded when you add them, and are not encrypted.";
const NONE: &str = "This room has no packs yet.";
const WORKING: &str = "Asking the server…";
const READ_ONLY: &str = "You may not change the packs of this room.";

/// How high the packs, or the pictures of one, are shown, and how wide the card is.
const LIST: f32 = 320.0;
const WIDTH: f32 = 520.0;
/// How large a picture of the pack is drawn.
const SIDE: f32 = 36.0;

/// Something on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackEditorMsg {
    /// Open the card for this room.
    Open(RoomId),
    /// The core has read or changed the packs, and published them.
    Done,
    New,
    /// Open the pack with this key.
    Edit(Arc<str>),
    /// Change the open pack.
    Change(PackEdit),
    /// Choose pictures to add.
    Add,
    /// The file chooser answered.
    Chosen(Found),
    /// The files chosen were read.
    Read(Vec<PackFile>),
    /// Back to the list of packs.
    Back,
    Save,
    /// Ask before this pack is taken away, or do not take it away after all.
    Ask(Option<Arc<str>>),
    Delete(Arc<str>),
    Close,
}

/// The card, open while the core has a room for it.
#[derive(Debug, Default)]
pub struct PackEditorArea {
    vm: Option<RoomPacksVm>,
    /// The pack to take away once that is confirmed.
    asking: Option<Arc<str>>,
    /// Why no file was chosen.
    failed: Option<String>,
}

impl PackEditorArea {
    /// Take the core's packs.
    pub fn show(&mut self, vm: Option<&RoomPacksVm>) {
        self.vm = vm.cloned();
        self.asking = None;
        self.failed = None;
    }

    /// Ask before the pack `key` is taken away.
    pub fn ask(&mut self, key: Option<Arc<str>>) {
        self.asking = key;
    }

    /// No file was chosen, and `why`.
    pub fn choose_failed(&mut self, why: String) {
        self.failed = Some(why);
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.vm.is_some()
    }

    /// What Escape does: back from a pack to the list, then the card closes. Nothing while a
    /// pack has changes, which would be lost.
    #[must_use]
    pub fn escape(&self) -> Option<PackEditorMsg> {
        let draft = self.vm.as_ref()?.draft.as_ref();
        draft.map_or(Some(PackEditorMsg::Close), |draft| {
            (!draft.changed).then_some(PackEditorMsg::Back)
        })
    }

    /// The button that opens the card for `room`.
    #[must_use]
    pub fn opener(room: RoomId) -> Element<'static, Message> {
        panel_row(Icon::Smile, tr(OPEN), Message::PackEditor(PackEditorMsg::Open(room)))
    }

    /// The card. `None` while it is closed.
    #[must_use]
    pub fn card(&self, source: Source<'_>) -> Option<Element<'_, Message>> {
        let vm = self.vm.as_ref()?;
        let mut card = column![text(tr(TITLE)).size(18)].spacing(8).width(WIDTH);
        card = match &vm.draft {
            Some(draft) => pack(card, draft, vm.busy, source),
            None => self.list(card, vm),
        };
        let failure = vm.failure.as_ref().map(ToString::to_string);
        card = card.extend(failure.or_else(|| self.failed.clone()).map(|why| {
            text(why)
                .size(look::size::SMALL)
                .style(look::alarm_text)
                .boxed()
        }));
        Some(
            container(card)
                .padding(16)
                .style(container::rounded_box)
                .boxed(),
        )
    }

    fn list<'a>(&'a self, card: Card<'a>, vm: &'a RoomPacksVm) -> Card<'a> {
        let may = vm.may_change && !vm.busy;
        let packs = vm.packs.iter().map(|pack| {
            let asked = self.asking.as_ref() == Some(&pack.key);
            pack_line(pack, may, asked)
        });
        let packs = Column::with_children(packs).spacing(4);
        let note = if vm.busy {
            Some(WORKING)
        } else if vm.failure.is_some() {
            None
        } else if !vm.may_change {
            Some(READ_ONLY)
        } else if vm.packs.is_empty() {
            Some(NONE)
        } else {
            None
        };
        let new = may.then(|| press(tr(NEW), PackEditorMsg::New).boxed());
        let close = press(tr!("Close"), PackEditorMsg::Close).boxed();
        card.push(quiet(tr(HINT)))
            .extend((!vm.packs.is_empty()).then(|| in_view(packs)))
            .extend(note.map(|note| quiet(tr(note))))
            .push(row![].extend(new).push(close).spacing(8).boxed())
    }
}

type Card<'a> = Column<Element<'a, Message>>;

/// A pack of the list. With `asked` it asks whether to take the pack away.
fn pack_line(pack: &RoomPackVm, may: bool, asked: bool) -> Element<'_, Message> {
    let key = || Arc::clone(&pack.key);
    if asked {
        let ask = tr!(
            "Take {pack} out of the room for everybody? Messages keep its pictures.",
            pack = pack.name
        );
        let delete = focusable_button(
            text(tr!("Take it out")).size(look::size::SMALL),
            Message::PackEditor(PackEditorMsg::Delete(key())),
        );
        let answers = row![
            delete.style(look::danger),
            press(tr!("Keep it"), PackEditorMsg::Ask(None)),
        ];
        return column![text(ask).size(look::size::SMALL), answers.spacing(8)]
            .spacing(4)
            .boxed();
    }
    let count = trn!(pack.pictures, "{n} picture", "{n} pictures");
    let name = column![
        text(&*pack.name).wrapping(Wrapping::None),
        text(count).size(look::size::SMALL).style(look::quiet_text),
    ];
    let name = container(name).width(Fill).clip(true);
    let change = press(tr!("Change"), PackEditorMsg::Edit(key()))
        .named(tr!("Change {pack}", pack = pack.name));
    let delete = press(tr!("Delete"), PackEditorMsg::Ask(Some(key())))
        .named(tr!("Delete {pack}", pack = pack.name));
    row![name]
        .extend(may.then(|| change.boxed()))
        .extend(may.then(|| delete.boxed()))
        .spacing(8)
        .align_y(Center)
        .boxed()
}

/// The open pack under `card`'s title.
fn pack<'a>(card: Card<'a>, draft: &'a PackDraftVm, busy: bool, source: Source<'_>) -> Card<'a> {
    let name = text_input(tr(NAME), &*draft.name).on_input(|name| change(PackEdit::Name(name)));
    let pictures = draft.pictures.iter().enumerate();
    let pictures = pictures.map(|(at, picture)| picture_line(at, picture, busy, source));
    let pictures = Column::with_children(pictures).spacing(4);
    let save = focusable_button(
        text(tr(SAVE)).size(look::size::SMALL),
        Message::PackEditor(PackEditorMsg::Save),
    );
    let save = (draft.changed && !busy).then(|| save.style(look::primary).boxed());
    let add = (!busy).then(|| press(tr(ADD), PackEditorMsg::Add).boxed());
    let back = if draft.changed {
        tr!("Back without saving")
    } else {
        tr!("Back")
    };
    let back = (!busy).then(|| press(back, PackEditorMsg::Back).boxed());
    card.push(name.boxed())
        .extend((!draft.pictures.is_empty()).then(|| in_view(pictures)))
        .push(quiet(tr(if busy { WORKING } else { ADD_HINT })))
        .push(
            row![]
                .extend(add)
                .extend(save)
                .extend(back)
                .spacing(8)
                .boxed(),
        )
}

/// One picture of the open pack: itself, its name, what it is for, and the way out.
fn picture_line<'a>(
    at: usize,
    picture: &'a PackPictureVm,
    busy: bool,
    source: Source<'_>,
) -> Element<'a, Message> {
    let wanted = (picture.picture.clone(), PictureSize::Sticker);
    let size = SIDE / emoticon::HEIGHT;
    let drawn = emoticon::picture(&wanted, source, size, 1.0).map(|(picture, _)| picture);
    let drawn = container(row![].extend(drawn))
        .center_x(SIDE)
        .center_y(SIDE)
        .clip(true);
    let name = text_input(tr!("Name"), &*picture.name)
        .on_input(move |name| change(PackEdit::PictureName { at, name }))
        .named(tr!("Name of picture {number}", number = at.saturating_add(1)));
    let used = |words: &'static str, on: bool, kind| {
        let named = if on {
            tr!("{name} is used as {kind}", name = picture.name, kind = words)
        } else {
            tr!("Use {name} as {kind}", name = picture.name, kind = words)
        };
        let style = if on { look::selected_row } else { look::plain_row };
        let words = if on { format!("✓ {words}") } else { words.to_owned() };
        focusable_button(
            text(words).size(look::size::SMALL),
            change(PackEdit::Use { at, kind, on: !on }),
        )
        .named(named)
        .style(style)
        .boxed()
    };
    let emoji = picture
        .may_be_emoji
        .then(|| used(tr!("Emoji"), picture.emoji, PackUse::Emoji));
    let sticker = used(tr!("Sticker"), picture.sticker, PackUse::Sticker);
    let remove = focusable_button(
        text(tr!("Remove")).size(look::size::SMALL),
        change(PackEdit::Remove { at }),
    )
    .named(tr!("Remove {name}", name = picture.name))
    .style(look::ghost);
    let mut line = row![drawn, name].spacing(6).align_y(Center);
    if !busy {
        line = line.extend(emoji).push(sticker).push(remove.boxed());
    }
    emoticon::asking(line.boxed(), std::iter::once(wanted).collect())
}

fn in_view(lines: Column<Element<'_, Message>>) -> Element<'_, Message> {
    container(scrollable(lines).spacing(4).width(Fill))
        .height(Fit.max(LIST))
        .boxed()
}

const fn change(edit: PackEdit) -> Message {
    Message::PackEditor(PackEditorMsg::Change(edit))
}

fn quiet(words: &'static str) -> Element<'static, Message> {
    text(words)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

fn press(label: &'static str, message: PackEditorMsg) -> FocusableButton<'static, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        Message::PackEditor(message),
    )
    .style(look::secondary)
}
