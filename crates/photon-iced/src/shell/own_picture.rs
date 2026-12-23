//! One's own profile picture: choosing a new one, taking it away, and saving either.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::profiles::ProfileEdit;

use super::Held;
use super::Message;
use super::Shell;
use crate::own_picture::OwnPictureMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn own_picture(&mut self, message: OwnPictureMsg) -> Task<Message> {
        match message {
            OwnPictureMsg::Choose => self.attachments.choose().map_or_else(Task::none, |choose| {
                tracing::info!("choosing a profile picture");
                Task::perform(choose, |chosen| {
                    Message::OwnPicture(OwnPictureMsg::Chosen(chosen))
                })
            }),
            OwnPictureMsg::Chosen(chosen) => {
                self.attachments.choose_ended();
                match chosen {
                    Ok(Some(file)) => self.save_own_picture(ProfileEdit::Picture(file.bytes)),
                    Ok(None) => Task::none(),
                    Err(why) => {
                        tracing::warn!(%why, "no profile picture chosen");
                        self.gui.profile.own_picture.save_ended(Some(why));
                        Task::none()
                    }
                }
            }
            OwnPictureMsg::Remove => self.save_own_picture(ProfileEdit::NoPicture),
            OwnPictureMsg::Saved(saved) => {
                let failure = saved.err().map(|failure| failure.to_string());
                if let Some(why) = &failure {
                    tracing::warn!(%why, "profile picture not changed");
                }
                self.gui.profile.own_picture.save_ended(failure);
                self.refresh();
                Task::none()
            }
        }
    }

    fn save_own_picture(&mut self, edit: ProfileEdit) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("profile picture ignored: nobody is signed in");
            return Task::none();
        };
        if self.gui.profile.own_picture.is_saving() {
            return Task::none();
        }
        tracing::info!(?edit, "saving profile picture");
        self.gui.profile.own_picture.save_started();
        Task::perform(self.core.save_profile(session, edit), |saved| {
            Message::OwnPicture(OwnPictureMsg::Saved(saved))
        })
    }
}
