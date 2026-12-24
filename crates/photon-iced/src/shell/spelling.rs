//! The composer's spelling check: mark what is misspelled, and put a correction in the draft.

use iced::Point;
use iced::Task;
use iced::advanced::mouse::click::Kind;
use iced::widget::text_editor::Action;
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::spelling::SpellingFixes;

use super::Message;
use super::Shell;
use crate::composer;
use crate::spelling::Picked;
use crate::spelling::SpellingMsg;

impl<C: PhotonCore> Shell<C> {
    /// Mark the misspelled words again if the composer's text changed, next to `done`. The
    /// dictionary is loaded once there is something written.
    pub(super) fn check_spelling(&mut self, done: Task<Message>) -> Task<Message> {
        let composer = self.gui.composer_area();
        let Some((text, typing)) = composer.to_check() else {
            return done;
        };
        let Some(draft) = composer.draft() else {
            return done;
        };
        let misspelled = self.core.misspelled(draft, &text, typing);
        composer.show_misspelled(&text, &misspelled);
        let load = (!text.is_empty()).then(|| self.core.load_spelling());
        let Some(load) = load.flatten() else {
            return done;
        };
        let load = Task::perform(load, |()| Message::Spelling(SpellingMsg::Loaded));
        Task::batch([done, load])
    }

    pub(super) fn spelling(&mut self, message: SpellingMsg) -> Task<Message> {
        match message {
            SpellingMsg::Ask(place) => return self.ask_spelling(place),
            SpellingMsg::Dismiss => self.gui.spelling.close(),
            SpellingMsg::Down => self.gui.spelling.step(true),
            SpellingMsg::Up => self.gui.spelling.step(false),
            SpellingMsg::Found(draft, fixes) => self.show_fixes(draft, fixes),
            SpellingMsg::Loaded => self.gui.composer_area().spelling_changed(),
            SpellingMsg::Pick(index) => return self.fix_spelling(Some(index)),
            SpellingMsg::PickHighlighted => return self.fix_spelling(None),
        }
        Task::none()
    }

    /// Look for what can be done about the word at `place`, where the caret then goes, or at
    /// the caret.
    fn ask_spelling(&mut self, place: Option<Point>) -> Task<Message> {
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        self.gui.spelling.close();
        let moved = place.map(|place| {
            Task::batch([
                iced::widget::operation::focus(composer::FIELD_ID),
                self.edit_composer(Action::Click(place, Kind::Single)),
            ])
        });
        let composer = self.gui.composer_area();
        let fixes = self
            .core
            .fix_spelling(&draft, &composer.text(), composer.caret());
        let fixes = fixes.map(|fixes| {
            Task::perform(fixes, move |fixes| {
                Message::Spelling(SpellingMsg::Found(draft, fixes))
            })
        });
        Task::batch(moved.into_iter().chain(fixes))
    }

    /// Open the list, unless the word was changed or left while its corrections were looked for.
    fn show_fixes(&mut self, draft: DraftId, fixes: SpellingFixes) {
        let composer = self.gui.composer_area();
        let caret = composer.caret();
        if composer.draft() == Some(&draft)
            && composer.text().get(fixes.at.clone()) == Some(&*fixes.word)
            && (fixes.at.start..=fixes.at.end).contains(&caret)
        {
            self.gui.spelling.show(draft, fixes);
        }
    }

    fn fix_spelling(&mut self, index: Option<usize>) -> Task<Message> {
        let Some((draft, picked)) = self.gui.spelling.pick(index) else {
            return Task::none();
        };
        // A click on a row took the focus; writing goes on in the field.
        let focus = iced::widget::operation::focus(composer::FIELD_ID);
        match picked {
            Picked::Fix(at, word) => {
                let composer = self.gui.composer_area();
                if composer.draft() != Some(&draft) {
                    tracing::warn!("correction dropped: the composer shows another draft");
                    return Task::none();
                }
                let edits = composer.replace(at.start, at.end, &word);
                self.apply_draft_edits(edits);
                tracing::info!("spelling corrected");
                Task::batch([focus, self.typing()])
            }
            Picked::Learn(word) => {
                self.core.learn_word(&word);
                self.gui.composer_area().spelling_changed();
                focus
            }
        }
    }
}
