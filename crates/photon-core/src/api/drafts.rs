//! [`DraftsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::commands;
use crate::drafts;
use crate::mentions;
use crate::mentions::Caret;
use crate::replies;
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::drafts::DraftAttachment;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftError;
use photon_api::drafts::DraftVm;
use photon_api::drafts::DraftsApi;
use photon_api::drafts::MentionPick;
use photon_api::drafts::MentionSpan;
use photon_api::drafts::MentionTarget;
use photon_api::drafts::MentionsVm;
use photon_api::drafts::OutgoingDraft;
use photon_api::drafts::ReplyVm;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> DraftsApi for Core<P> {
    fn composer_draft_id(&self, room: &str, thread_root: Option<&str>) -> DraftId {
        let room = RoomId::new(room);
        match thread_root {
            Some(event) => DraftId::Thread {
                room,
                root: EventId::new(event),
            },
            None => DraftId::Composer(room),
        }
    }

    fn draft(&self, id: &DraftId) -> DraftVm {
        self.drafts.get(id)
    }

    #[tracing::instrument(name = "drafts.edit", skip_all)]
    fn edit_draft(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError> {
        let draft = self.drafts.edit(id, edit)?;
        if draft.text.is_empty() {
            self.mentions.forget_picks(id);
        }
        self.mark_drafted_rooms();
        Ok(draft)
    }

    #[tracing::instrument(name = "drafts.clear", skip_all)]
    fn clear_draft(&self, id: &DraftId) {
        self.drafts.clear(id);
        self.mentions.forget(id);
        self.mark_drafted_rooms();
    }

    #[tracing::instrument(name = "drafts.attach", skip_all, fields(bytes = attachment.bytes.len()))]
    fn attach(&self, id: &DraftId, attachment: DraftAttachment) -> DraftVm {
        let draft = self.drafts.set_attachment(id, Some(attachment));
        self.mark_drafted_rooms();
        draft
    }

    #[tracing::instrument(name = "drafts.discard_attachment", skip_all)]
    fn discard_attachment(&self, id: &DraftId) -> DraftVm {
        let draft = self.drafts.set_attachment(id, None);
        self.mark_drafted_rooms();
        draft
    }

    fn mentions(&self) -> &Observable<MentionsVm> {
        self.mentions.vm()
    }

    #[tracing::instrument(name = "mentions.caret", skip_all)]
    fn mention_caret(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        caret: usize,
    ) -> Option<photon_api::session::BoxFuture<()>> {
        let text = self.drafts.get(id).text;
        let notify_room =
            mentions::room_of(id).is_some_and(|room| self.rooms.notify_room_in(room.as_str()));
        let Caret::ReadMembers(room) = self
            .mentions
            .caret(id, text, caret, notify_room, || self.rooms.linkable()) else {
            return None;
        };
        let read = self.port.room_members(room.as_str().to_owned());
        let groups = self.port.room_groups(room.as_str().to_owned());
        let shared = Arc::clone(&self.mentions);
        let own = s.user().user_id.clone();
        Some(Box::pin(
            async move {
                let result = read.await;
                shared.members_read(&room, &own, result);
                // After the people, who are offered without waiting for the homeserver.
                match groups.await {
                    Ok(groups) => shared.groups_read(&room, groups.groups),
                    Err(error) => tracing::debug!(%error, "the room's groups were not read"),
                }
            }
            .instrument(tracing::info_span!("mentions.members")),
        ))
    }

    #[tracing::instrument(name = "mentions.pick", skip_all)]
    fn pick_mention(&self, id: &DraftId, target: &MentionTarget) -> Option<MentionPick> {
        let (query, candidate) = self.mentions.offered(id, target)?;
        let sign = match target {
            MentionTarget::User(_) | MentionTarget::Room | MentionTarget::Group(_) => '@',
            MentionTarget::OtherRoom(_) => '#',
            // The list of names offers none.
            MentionTarget::Emoji(_) => return None,
        };
        let typed = format!("{sign}{}", query.text);
        if self.drafts.get(id).text.get(query.start..query.end) != Some(typed.as_str()) {
            tracing::warn!("the draft changed under the mention list; pick dropped");
            return None;
        }
        let text = format!("{} ", candidate.name);
        let replaced = self
            .drafts
            .edit(
                id,
                DraftEdit::DeleteRange {
                    start: query.start,
                    end: query.end,
                },
            )
            .and_then(|_| {
                self.drafts.edit(
                    id,
                    DraftEdit::Insert {
                        at: query.start,
                        text: text.clone(),
                    },
                )
            });
        let draft = match replaced {
            Ok(draft) => draft,
            Err(error) => {
                tracing::warn!(%error, "mention not put into the draft");
                return None;
            }
        };
        let caret = query.start.saturating_add(text.len());
        self.mentions.picked(id, candidate, draft.text, caret);
        tracing::info!(query_len = query.text.len(), "mention picked");
        Some(MentionPick {
            start: query.start,
            end: query.end,
            text,
        })
    }

    fn outgoing_mentions(&self, id: &DraftId) -> Vec<MentionSpan> {
        self.mentions.outgoing(id, &self.drafts.get(id).text)
    }

    fn outgoing(&self, id: &DraftId) -> Option<OutgoingDraft> {
        let draft = self.drafts.get(id);
        let mut message =
            drafts::outgoing(id, &draft.text, self.mentions.outgoing(id, &draft.text))
                .map(commands::written);
        let mut file = draft
            .attachment
            .as_ref()
            .map(|attachment| drafts::outgoing_file(id, attachment));
        let answered = self.replies.get(id).map(|reply| reply.event);
        // The text answers the message; a file with no text does so itself.
        if let Some(message) = &mut message {
            message.in_reply_to = answered;
        } else if let Some(file) = &mut file {
            file.in_reply_to = answered;
        }
        (file.is_some() || message.is_some()).then_some(OutgoingDraft { file, message })
    }

    #[tracing::instrument(name = "drafts.reply_to", skip_all)]
    fn reply_to(&self, id: &DraftId, event: &EventId) -> Option<ReplyVm> {
        let shown = [&self.timeline, &self.kept_room];
        let reply = shown
            .into_iter()
            .find_map(|room| replies::reply_in(&room.vm().snapshot(), id, event));
        let Some(reply) = reply else {
            tracing::warn!(%event, "reply asked for a message not shown");
            return None;
        };
        self.replies.set(id, reply.clone());
        Some(reply)
    }

    fn reply(&self, id: &DraftId) -> Option<ReplyVm> {
        self.replies.get(id)
    }

    #[tracing::instrument(name = "drafts.cancel_reply", skip_all)]
    fn cancel_reply(&self, id: &DraftId) {
        self.replies.cancel(id);
    }

    fn reply_sent(&self, id: &DraftId, answered: &EventId) {
        self.replies.sent(id, answered);
    }
}
