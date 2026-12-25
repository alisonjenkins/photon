//! Translating messages.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::translations::TranslationMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn translation(&mut self, message: TranslationMsg) -> Task<Message> {
        let mut asked = None;
        match message {
            TranslationMsg::Ask(event, ask) => {
                self.gui.close_actions();
                self.gui.timeline_area().translations.close();
                asked = Some(self.core.translate(&event, ask));
            }
            TranslationMsg::Asked => {}
            TranslationMsg::Hide(event) => {
                self.gui.close_actions();
                self.gui.timeline_area().translations.close();
                self.core.hide_translation(&event);
            }
            TranslationMsg::Languages(event, side) => {
                self.gui.timeline_area().translations.languages(event, side);
            }
            TranslationMsg::CloseLanguages => self.gui.timeline_area().translations.close(),
        }
        self.refresh();
        asked.map_or_else(Task::none, |asked| {
            Task::perform(asked, |()| Message::Translation(TranslationMsg::Asked))
        })
    }
}
