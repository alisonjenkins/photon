//! The emoji picker card: open it for a message, list what a search finds, react with a pick.

use std::iter;

use iced::Task;
use iced::widget::operation;
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::emoji::EmojiPick;
use photon_api::emoji::PickedEmoji;
use photon_api::image_packs::PackNotKept;
use photon_api::image_packs::StickerNotSent;

use super::Held;
use super::Message;
use super::Shell;
use crate::composer;
use crate::emoji_picker;
use crate::emoji_picker::EmojiPickerArea;
use crate::emoji_picker::EmojiPickerMsg;
use crate::emoji_picker::PickerRequest;
use crate::send_files::At;
use crate::thread_window::OwnWindow;
use crate::timeline::TimelineMsg;

impl<C: PhotonCore> Shell<C> {
    /// Open the picker of window `at` to react to `event`, listing every emoji, with the search
    /// focused.
    pub(super) fn open_emoji_picker(&mut self, at: At, event: EventId) -> Task<Message> {
        tracing::info!("opening the emoji picker");
        let listed = self.core.emoji("");
        self.picker_at(at).open(event, listed);
        operation::focus(emoji_picker::SEARCH_ID)
    }

    /// Open the card of emoji and stickers to write with in window `at`.
    pub(super) fn open_emoji_card(&mut self, at: At) -> Task<Message> {
        let Some(draft) = self.composer_at(at).draft().cloned() else {
            return Task::none();
        };
        tracing::info!("opening the card of emoji and stickers");
        let listed = self.core.emoji("");
        self.picker_at(at).open_to_write(draft.clone(), listed);
        let read = self.read_packs(draft);
        Task::batch([read, operation::focus(emoji_picker::SEARCH_ID)])
    }

    fn read_packs(&self, draft: DraftId) -> Task<Message> {
        let read = match &self.session {
            Held::SignedIn(session) => self.core.read_packs(session, &draft),
            _ => None,
        };
        read.map_or_else(Task::none, |read| {
            Task::perform(read, move |()| Message::ImagePacksRead(draft))
        })
    }

    /// Whether a pack is used in every room was kept, or was not.
    pub(super) fn pack_kept(
        &mut self,
        at: At,
        draft: DraftId,
        kept: Result<(), PackNotKept>,
    ) -> Task<Message> {
        let failed = kept.err().map(|why| why.to_string());
        let read = failed.is_none();
        self.picker_at(at).pack_kept(failed);
        if read {
            self.read_packs(draft)
        } else {
            Task::none()
        }
    }

    /// The packs for `draft` were read: show them on the cards that list them.
    pub(super) fn show_packs_read(&mut self, draft: &DraftId) -> Task<Message> {
        let windows = [OwnWindow::Room, OwnWindow::Thread].map(At::Window);
        let mut tasks = Vec::new();
        for at in iter::once(At::Main).chain(windows) {
            if let Some(request) = self.picker_at(at).packs_read(draft) {
                tasks.push(self.picker_request(at, request));
            }
        }
        Task::batch(tasks)
    }

    const fn picker_at(&mut self, at: At) -> &mut EmojiPickerArea {
        match at {
            At::Main => &mut self.gui.emoji,
            At::Window(which) => &mut self.gui.own_window(which).reactions,
        }
    }

    /// Offer the reactions the core says are used most lately in the messages' action bars.
    pub(super) fn offer_quick_reactions(&mut self) {
        self.gui.timeline_area().quick = Some(self.core.quick_reactions());
    }

    /// Act on the emoji picker card of window `at`: list what a search finds, or react with
    /// the pick.
    pub(super) fn pick_emoji(&mut self, at: At, message: EmojiPickerMsg) -> Task<Message> {
        let request = self.picker_at(at).update(message);
        request.map_or_else(Task::none, |request| self.picker_request(at, request))
    }

    fn picker_request(&mut self, at: At, request: PickerRequest) -> Task<Message> {
        match request {
            PickerRequest::Search(query) => {
                let listed = self.core.emoji(&query);
                self.picker_at(at).show(listed);
                Task::none()
            }
            PickerRequest::SearchPacks { draft, kind, query } => {
                let packs = self.core.packs(&draft, kind, &query);
                self.picker_at(at).show_packs(packs);
                Task::none()
            }
            PickerRequest::Insert { draft, glyph } => {
                self.core.emoji_used(&glyph);
                self.insert_emoji(at, &draft, |caret| EmojiPick {
                    start: caret,
                    end: caret,
                    text: glyph.to_string(),
                    custom: None,
                })
            }
            PickerRequest::InsertCustom { draft, emoji } => {
                self.insert_emoji(at, &draft, |caret| EmojiPick {
                    start: caret,
                    end: caret,
                    text: format!(":{}: ", emoji.name),
                    custom: Some(emoji),
                })
            }
            PickerRequest::HidePack { draft, pack } => {
                tracing::info!("hiding a pack of emoji");
                self.core.hide_pack(&pack);
                self.show_packs_read(&draft)
            }
            PickerRequest::UsePack {
                draft,
                pack,
                everywhere,
            } => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let kept = self.core.use_pack(session, &pack, everywhere);
                Task::perform(kept, move |kept| Message::PackKept(at, draft, kept))
            }
            PickerRequest::Send { draft, sticker } => self.send_sticker(at, &draft, &sticker),
            PickerRequest::React { event, glyph } => {
                self.timeline_message(TimelineMsg::React {
                    event,
                    key: glyph,
                })
            }
        }
    }

    /// Put the emoji `pick` makes for the place of the caret in the field of window `at`.
    fn insert_emoji(
        &mut self,
        at: At,
        draft: &DraftId,
        pick: impl FnOnce(usize) -> EmojiPick,
    ) -> Task<Message> {
        if self.composer_at(at).draft() != Some(draft) {
            tracing::warn!("emoji dropped: the field shows another draft");
            return Task::none();
        }
        let pick = pick(self.composer_at(at).caret());
        self.put_pick(at, draft, &pick);
        Task::batch([operation::focus(field_id(at)), self.follow_writing(at)])
    }

    fn send_sticker(&self, at: At, draft: &DraftId, sticker: &PickedEmoji) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        tracing::info!("sending a sticker");
        let sent = self.core.send_sticker(session, draft, sticker);
        let draft = draft.clone();
        let sent = Task::perform(sent, move |sent| Message::StickerSent(at, draft, sent));
        Task::batch([sent, operation::focus(field_id(at))])
    }

    /// A sticker sent from window `at` is on its way, or is not.
    pub(super) fn sticker_sent(
        &mut self,
        at: At,
        draft: &DraftId,
        sent: Result<(), StickerNotSent>,
    ) -> Task<Message> {
        if let Err(why) = sent {
            self.composer_at(at).fail(why.to_string());
        }
        // It may have answered a message, which the field then no longer does.
        self.drafts_changed = true;
        self.show_reply_of(draft);
        self.refresh();
        Task::none()
    }
}

/// The id of the field of window `at`.
const fn field_id(at: At) -> &'static str {
    match at {
        At::Main => composer::FIELD_ID,
        At::Window(which) => which.field_id(),
    }
}
