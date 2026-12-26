//! [`ImagePacksApi`](photon_api) for [`Core`].

use std::collections::BTreeSet;
use std::sync::Arc;

use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::emoji::PickedEmoji;
use photon_api::image_packs::ImagePacksApi;
use photon_api::image_packs::PackNotKept;
use photon_api::image_packs::PackRef;
use photon_api::image_packs::PackUse;
use photon_api::image_packs::PacksVm;
use photon_api::image_packs::StickerNotSent;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::CustomEmoji;
use photon_client::OutgoingSticker;
use photon_client::PackId;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ImagePacksPort;
use crate::hidden_emoji::HiddenEmoji;
use crate::image_packs;
use crate::image_packs::Offered;
use crate::mentions;
use crate::runtime::unix_now_ms;
use crate::shortcodes;

impl<P: ImagePacksPort + Clone + Send + 'static> ImagePacksApi for Core<P> {
    fn hide_pack(&self, pack: &PackRef) {
        let mut hidden: HiddenEmoji = self.settings.value().unwrap_or_default();
        hidden.add_pack(pack.room.as_str(), &pack.key);
        self.keep_hidden_emoji(&hidden);
    }

    fn use_pack(
        &self,
        _: &Session<SignedIn>,
        pack: &PackRef,
        everywhere: bool,
    ) -> BoxFuture<Result<(), PackNotKept>> {
        let id = PackId {
            room_id: pack.room.to_string(),
            key: pack.key.to_string(),
        };
        let kept = self.port.use_pack(id, everywhere);
        let packs = Arc::clone(&self.image_packs);
        Box::pin(
            async move {
                kept.await.map_err(|error| {
                    tracing::warn!(%error, "the packs used everywhere were not kept");
                    PackNotKept
                })?;
                packs.read_anew();
                Ok(())
            }
            .instrument(tracing::info_span!("image_packs.use", everywhere)),
        )
    }

    fn read_image_packs(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        text: &str,
        caret: usize,
    ) -> Option<BoxFuture<()>> {
        shortcodes::is_typing(text, caret)
            .then(|| self.read_packs(s, id))
            .flatten()
    }

    fn read_packs(&self, _: &Session<SignedIn>, id: &DraftId) -> Option<BoxFuture<()>> {
        let room = mentions::room_of(id)?.clone();
        let now = unix_now_ms();
        if !self.image_packs.take(&room, now) {
            return None;
        }
        let port = self.port.clone();
        let packs = Arc::clone(&self.image_packs);
        let rooms = Arc::clone(&self.rooms);
        let lasts = self.session_lasts();
        Some(Box::pin(
            async move {
                let used = port.used_packs().await.unwrap_or_else(|error| {
                    tracing::warn!(%error, "the packs used everywhere were not read");
                    BTreeSet::default()
                });
                let near = rooms.with_spaces_over(&room);
                let far = used.iter().map(|pack| pack.room_id.as_str());
                let far = far.filter(|room| rooms.is_joined(room));
                let mut asked: Vec<String> = Vec::new();
                for room in near.iter().map(photon_api::RoomId::as_str).chain(far) {
                    if asked.len() < image_packs::MOST_ROOMS && !asked.iter().any(|at| at == room) {
                        asked.push(room.to_owned());
                    }
                }
                if !lasts() {
                    return;
                }
                match port.image_packs(asked).await {
                    Ok(read) if lasts() => {
                        let name_of = |room: &str| rooms.name_of(room).unwrap_or_default();
                        let offered = image_packs::offered(&read, &used, &near, name_of);
                        tracing::debug!(emoji = offered.len(), "custom emoji read");
                        packs.came(&room, now, offered);
                    }
                    Ok(_) => {}
                    Err(error) => tracing::warn!(%error, "the packs of emoji were not read"),
                }
            }
            .instrument(tracing::info_span!("image_packs.read")),
        ))
    }

    fn packs(&self, id: &DraftId, kind: PackUse, query: &str) -> PacksVm {
        let Some(room) = mentions::room_of(id) else {
            return PacksVm::default();
        };
        PacksVm {
            packs: image_packs::found(&self.offered_in(room), kind, query).into(),
            unencrypted: self.rooms.is_encrypted(room.as_str()),
        }
    }

    fn send_sticker(
        &self,
        _: &Session<SignedIn>,
        id: &DraftId,
        sticker: &PickedEmoji,
    ) -> BoxFuture<Result<(), StickerNotSent>> {
        let room = mentions::room_of(id).cloned();
        let known = room.and_then(|room| {
            let offered = self.image_packs.offered(&room);
            let known = offered.iter().find(|one| one.emoji == *sticker)?;
            Some((room, known.info.clone()))
        });
        let Some((room, info)) = known else {
            tracing::warn!("a sticker to send is in no pack of the room");
            return Box::pin(std::future::ready(Err(StickerNotSent)));
        };
        let answered = self.replies.get(id).map(|reply| reply.event);
        let sent = self.port.send_sticker(OutgoingSticker {
            room_id: room.to_string(),
            sticker: CustomEmoji {
                address: sticker.picture.as_str().to_owned(),
                name: sticker.name.to_string(),
                says: sticker.says.to_string(),
            },
            info,
            thread_root: match id {
                DraftId::Thread { root, .. } => Some(root.to_string()),
                _ => None,
            },
            in_reply_to: answered.as_ref().map(ToString::to_string),
        });
        let replies = Arc::clone(&self.replies);
        let id = id.clone();
        Box::pin(
            async move {
                sent.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, "sticker not sent");
                    StickerNotSent
                })?;
                if let Some(answered) = answered {
                    replies.sent(&id, &answered);
                }
                Ok(())
            }
            .instrument(tracing::info_span!("stickers.send")),
        )
    }
}

impl<P> Core<P> {
    /// What the packs offer in `room`, without what the user hid.
    pub(crate) fn offered_in(&self, room: &RoomId) -> Arc<[Offered]> {
        let offered = self.image_packs.offered(room);
        if offered.is_empty() {
            return offered;
        }
        let hidden: HiddenEmoji = self.settings.value().unwrap_or_default();
        if hidden.len() == 0 {
            return offered;
        }
        let shown = offered.iter().filter(|one| {
            let from = &one.from;
            !hidden.has(&one.emoji.picture) && !hidden.has_pack(&from.room_id, &from.key)
        });
        shown.cloned().collect()
    }
}
