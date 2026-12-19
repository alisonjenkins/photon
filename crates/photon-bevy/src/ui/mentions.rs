//! Mention autocomplete: typing `@` in the composer offers the room's members.
//!
//! The core finds the `@` being typed, reads the room's members and ranks them
//! ([`DraftsApi::mentions`]); picking replaces `@query` with the person's name and a space, and
//! the core remembers whom that name means until the draft is sent, so the sent message links
//! the name and lists them in `m.mentions`. A name the user edits afterwards no longer matches,
//! and is sent as plain text.
//!
//! What stays here is the list on screen: Up and Down move the highlight, Enter or Tab (or a
//! click) picks, Escape closes it until the next `@`; and putting the picked name into the text
//! field, caret after it.
//!
//! Nothing here runs per frame: the core's list changing, a key or a pick each drive one pass.

mod view;

use std::sync::Arc;

use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextSystems, FontCx, LayoutCx};
use elementium_client::Media;
use photon_api::DraftId;
use photon_api::drafts::{DraftsApi, MentionCandidate, MentionQuery};

use crate::client_bridge::{BridgeSet, ClientHandle, follow_mention_caret};
use crate::redraw::NextFrame;
use crate::ui::avatars::AvatarSystems;
use crate::ui::composer::ComposerInput;
use crate::ui::draft_sync::{DraftField, DraftSyncSet};
use crate::ui::focus::{FocusSet, FocusStop, UiFocus};

pub use photon_api::drafts::MENTION_ROWS as MAX_ROWS;
pub use view::MentionsViewPlugin;

/// The core's mention list as the composer shows it, and the highlight in it.
#[derive(Resource, Debug, Default)]
pub struct MentionPicker {
    /// The draft the list belongs to: the composer's.
    pub draft: Option<DraftId>,
    /// The `@` being typed, if any.
    pub query: Option<MentionQuery>,
    /// The members matching it, best first, at most [`MAX_ROWS`].
    pub results: Arc<[MentionCandidate]>,
    /// The highlighted result.
    pub selected: usize,
    /// Escape closed the list for the `@` at this byte index.
    dismissed: Option<usize>,
    /// An arrow key moved the highlight this frame, so the caret it also moved goes back.
    keep_caret: bool,
    /// The version of the core's list mirrored here.
    seen: u64,
}

impl MentionPicker {
    /// The list is on screen: an `@` is being typed, something matches, and Escape has not
    /// closed it.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.query
            .as_ref()
            .is_some_and(|query| self.dismissed != Some(query.start))
            && !self.results.is_empty()
    }

    /// The pictures of the people the open list shows, for the avatar cache to fetch.
    #[must_use]
    pub fn shown_avatars(&self) -> Vec<Media> {
        if !self.is_open() {
            return Vec::new();
        }
        self.results
            .iter()
            .filter_map(|candidate| candidate.avatar.as_deref())
            .map(Media::plain)
            .collect()
    }

    /// The highlighted member, while the list is open.
    #[must_use]
    pub fn highlighted(&self) -> Option<&MentionCandidate> {
        self.is_open()
            .then(|| self.results.get(self.selected))
            .flatten()
    }

    /// Move the highlight by `by`, wrapping round either end.
    fn step(&mut self, by: isize) {
        let len = self.results.len();
        let Some(shift) = by.unsigned_abs().checked_rem(len) else {
            return;
        };
        let from = self.selected.wrapping_add(len);
        let to = if by < 0 {
            from.wrapping_sub(shift)
        } else {
            from.wrapping_add(shift)
        };
        self.selected = to.checked_rem(len).unwrap_or_default();
    }
}

/// The systems that settle the list each frame; its view runs after them, so a change shows in
/// the same frame instead of waiting for the next one, which may be a minute away.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MentionsSet;

/// Pick the result at this index of [`MentionPicker::results`].
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickMention(pub usize);

/// The mention autocomplete's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct MentionsPlugin;

impl Plugin for MentionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PickMention>()
            .init_resource::<MentionPicker>()
            // The avatar cache fetches the pictures of whom the list shows.
            .configure_sets(Update, MentionsSet.before(AvatarSystems))
            .add_systems(
                Update,
                (
                    handle_keys.after(BridgeSet).before(FocusSet),
                    (follow_mention_caret, mirror_list)
                        .chain()
                        .after(FocusSet)
                        .after(DraftSyncSet)
                        .in_set(MentionsSet),
                ),
            )
            // A pick closes the core's list at once; mirror that in the same frame, so the
            // list is shut before the next key can reach it.
            .add_systems(
                PostUpdate,
                (keep_caret, insert_pick, mirror_list)
                    .chain()
                    .after(EditableTextSystems),
            );
    }
}

/// Show the core's list when it changes, or when the composer moves to another draft. A list
/// for any draft but the composer's is not shown.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_list(
    client: Option<Res<ClientHandle>>,
    fields: Query<&DraftField, With<ComposerInput>>,
    mut picker: ResMut<MentionPicker>,
) {
    let Some(client) = client else {
        return;
    };
    let composer = fields.iter().next().and_then(DraftField::bound);
    let list = client.core().mentions();
    let version = list.version();
    let current = picker.bypass_change_detection();
    if current.seen == version && current.draft.as_ref() == composer {
        return;
    }
    current.seen = version;
    let vm = list.snapshot();
    let shown = composer.is_some() && vm.draft.as_ref() == composer;
    let query = vm.query.clone().filter(|_| shown);
    let results = if shown {
        Arc::clone(&vm.results)
    } else {
        Arc::default()
    };
    if current.draft.as_ref() == composer && current.query == query && current.results == results {
        return;
    }
    let picker = picker.into_inner();
    if picker.results != results {
        picker.selected = 0;
    }
    if query.as_ref().map(|query| query.start) != picker.dismissed {
        picker.dismissed = None;
    }
    picker.draft = composer.cloned();
    picker.query = query;
    picker.results = results;
    tracing::debug!(
        open = picker.is_open(),
        shown = picker.results.len(),
        "mention list mirrored"
    );
}

/// While the list is open in the focused composer, the arrows move the highlight, Enter or Tab
/// picks and Escape closes it. It takes those keys, so the composer does not send and the focus
/// model does not move.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_keys(
    keys: Option<ResMut<ButtonInput<KeyCode>>>,
    focus: Res<UiFocus>,
    mut picker: ResMut<MentionPicker>,
    mut picks: MessageWriter<PickMention>,
) {
    let Some(mut keys) = keys else {
        return;
    };
    if !picker.is_open() || focus.stop != FocusStop::Composer {
        return;
    }
    if keys.clear_just_pressed(KeyCode::Escape) {
        picker.dismissed = picker.query.as_ref().map(|query| query.start);
        return;
    }
    if keys.clear_just_pressed(KeyCode::ArrowUp) {
        picker.step(-1);
        picker.keep_caret = true;
    }
    if keys.clear_just_pressed(KeyCode::ArrowDown) {
        picker.step(1);
        picker.keep_caret = true;
    }
    let enter = keys.clear_just_pressed(KeyCode::Enter);
    let tab = keys.clear_just_pressed(KeyCode::Tab);
    if enter || tab {
        picks.write(PickMention(picker.selected));
    }
}

/// The text field also moved its caret on Up or Down; put it back at the end of the query, after
/// the field has applied its edits.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn keep_caret(
    mut picker: ResMut<MentionPicker>,
    mut inputs: Query<&mut EditableText, With<ComposerInput>>,
    font: Option<ResMut<FontCx>>,
    layout: Option<ResMut<LayoutCx>>,
    next: Option<ResMut<NextFrame>>,
) {
    if !picker.keep_caret {
        return;
    }
    picker.keep_caret = false;
    // The highlight moved after this frame's layout; draw one more to show it.
    if let Some(mut next) = next {
        next.asap();
    }
    let (Some(query), Some(mut font), Some(mut layout)) = (picker.query.clone(), font, layout)
    else {
        return;
    };
    for mut input in &mut inputs {
        input
            .editor_mut()
            .driver(&mut font, &mut layout.0)
            .move_to_byte(query.end);
    }
}

/// Have the core put the picked name in the draft, and the field show it with the caret after
/// it. The core remembers whom the name means.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "mentions.insert", skip_all)]
fn insert_pick(
    mut picks: MessageReader<PickMention>,
    picker: Res<MentionPicker>,
    client: Option<Res<ClientHandle>>,
    mut inputs: Query<&mut EditableText, With<ComposerInput>>,
    font: Option<ResMut<FontCx>>,
    layout: Option<ResMut<LayoutCx>>,
    next: Option<ResMut<NextFrame>>,
) {
    let Some(PickMention(index)) = picks.read().last().copied() else {
        return;
    };
    // The text changed after this frame's layout; draw one more so the list closes and the
    // name shows.
    if let Some(mut next) = next {
        next.asap();
    }
    let (Some(client), Some(draft), Some(query), Some(candidate)) = (
        client,
        picker.draft.as_ref(),
        picker.query.as_ref(),
        picker.results.get(index),
    ) else {
        return;
    };
    let Some(mut input) = inputs.iter_mut().next() else {
        return;
    };
    let text = input.value().to_string();
    if text.get(query.start..query.end) != Some(format!("@{}", query.text).as_str()) {
        tracing::warn!("composer changed under the mention list; pick dropped");
        return;
    }
    let Some(pick) = client.core().pick_mention(draft, &candidate.target) else {
        // The core logs why.
        return;
    };
    if let (Some(mut font), Some(mut layout)) = (font, layout) {
        let mut driver = input.editor_mut().driver(&mut font, &mut layout.0);
        driver.select_byte_range(pick.start, pick.end);
        driver.insert_or_replace_selection(&pick.text);
    } else {
        // No text layout (a headless app): put the text in directly; there is no caret to keep.
        let mut replaced = text;
        replaced.replace_range(pick.start..pick.end, &pick.text);
        input.editor_mut().set_text(&replaced);
    }
}
