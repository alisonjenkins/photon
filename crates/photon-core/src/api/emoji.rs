//! [`EmojiApi`](photon_api) for [`Core`].

use crate::Core;
use crate::emoji::toned;
use crate::hidden_emoji::HiddenEmoji;
use crate::settings::sections::appearance;
use crate::mentions;
use crate::shortcodes;
use photon_api::DraftId;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::MentionCandidate;
use photon_api::drafts::MentionPick;
use photon_api::drafts::MentionTarget;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::EmojiPick;
use photon_api::emoji::EmojiSuggestions;
use photon_api::emoji::EmojiVm;
use photon_api::emoji::QuickReactions;
use photon_api::emoji::Suggested;

impl<P> EmojiApi for Core<P> {
    fn emoji(&self, query: &str) -> EmojiVm {
        self.emoji.listed(query, appearance::skin_tone(&self.settings))
    }

    #[tracing::instrument(name = "emoji.used", skip_all)]
    fn emoji_used(&self, glyph: &str) {
        self.emoji.used(glyph);
    }

    fn finish_emoji(&self, text: &str, caret: usize) -> Option<EmojiPick> {
        shortcodes::finish(text, caret, appearance::skin_tone(&self.settings))
    }

    fn quick_reactions(&self) -> QuickReactions {
        let tone = appearance::skin_tone(&self.settings);
        appearance::own_reactions(&self.settings)
            .before(self.emoji.quick(tone), |emoji| toned(emoji, tone).as_str())
    }

    #[tracing::instrument(name = "emoji.pick_custom", skip_all)]
    fn pick_custom_emoji(&self, id: &DraftId, pick: &EmojiPick) -> Option<MentionPick> {
        let emoji = self.mentions.emoji_named(id, pick.custom.clone()?);
        let space = if pick.text.ends_with(' ') { " " } else { "" };
        let name = format!(":{}:", emoji.name);
        let text = format!("{name}{space}");
        let taken_out = DraftEdit::DeleteRange {
            start: pick.start,
            end: pick.end,
        };
        let put_in = DraftEdit::Insert {
            at: pick.start,
            text: text.clone(),
        };
        let edited = if pick.start == pick.end {
            self.drafts.edit(id, put_in)
        } else {
            let out = self.drafts.edit(id, taken_out);
            out.and_then(|_| self.drafts.edit(id, put_in))
        };
        let draft = match edited {
            Ok(draft) => draft,
            Err(error) => {
                tracing::warn!(%error, "custom emoji not put into the draft");
                return None;
            }
        };
        let candidate = MentionCandidate {
            target: MentionTarget::Emoji(emoji),
            name: name.into(),
            avatar: None,
        };
        let caret = pick.start.saturating_add(text.len());
        self.mentions.picked(id, candidate, draft.text, caret);
        self.mark_drafted_rooms();
        Some(MentionPick {
            start: pick.start,
            end: pick.end,
            text,
        })
    }

    fn suggest_emoji(&self, id: &DraftId, text: &str, caret: usize) -> Option<EmojiSuggestions> {
        let tone = appearance::skin_tone(&self.settings);
        let Some(room) = mentions::room_of(id) else {
            return shortcodes::suggest(text, caret, tone, &[]);
        };
        let mut offered = self.image_packs.offered(room);
        if !offered.is_empty() {
            let hidden: HiddenEmoji = self.settings.value().unwrap_or_default();
            if hidden.len() > 0 {
                let shown = offered.iter().filter(|one| !hidden.has(&one.emoji.picture));
                offered = shown.cloned().collect();
            }
        }
        let mut found = shortcodes::suggest(text, caret, tone, &offered)?;
        found.unencrypted = self.rooms.is_encrypted(room.as_str())
            && found
                .results
                .iter()
                .any(|one| matches!(one.shows, Suggested::Custom { .. }));
        Some(found)
    }
}
