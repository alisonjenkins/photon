//! Changing one's own profile picture, from one's own profile card.
//!
//! The new picture is chosen with the desktop's file chooser and saved at once, as a room's
//! picture is.

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::row;
use iced::widget::text;
use photon_api::profiles::ProfileSaveFailure;
use photon_text::tr;

use crate::attach::Chosen;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// Something about one's own picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnPictureMsg {
    /// Choose a new picture.
    Choose,
    /// The file chooser answered.
    Chosen(Chosen),
    Remove,
    /// The save of a picture, or of its removal, ended.
    Saved(Result<(), ProfileSaveFailure>),
}

/// How a change of one's own picture is going.
#[derive(Debug, Default)]
pub struct OwnPictureArea {
    saving: bool,
    failure: Option<String>,
}

impl OwnPictureArea {
    /// A change is being saved.
    #[must_use]
    pub const fn is_saving(&self) -> bool {
        self.saving
    }

    /// A change is on its way to the homeserver.
    pub fn save_started(&mut self) {
        self.saving = true;
        self.failure = None;
    }

    /// The change ended; `failure` says why it was not made.
    pub fn save_ended(&mut self, failure: Option<String>) {
        self.saving = false;
        self.failure = failure;
    }

    /// The card closed: an old failure does not greet its next opening.
    pub fn forget_failure(&mut self) {
        self.failure = None;
    }

    /// The buttons under the picture, or how the change is going.
    #[must_use]
    pub fn view(&self, has_picture: bool) -> Element<'_, Message> {
        if self.saving {
            return text(tr!("Saving your picture…")).size(look::size::SMALL).boxed();
        }
        let mut buttons = row![small(tr!("Change picture"), OwnPictureMsg::Choose)].spacing(4);
        if has_picture {
            buttons = buttons.push(small(tr!("Remove picture"), OwnPictureMsg::Remove));
        }
        let failure = self.failure.as_deref();
        column![buttons]
            .extend(failure.map(|why| text(why).size(look::size::SMALL).boxed()))
            .spacing(4)
            .boxed()
    }
}

fn small(label: &'static str, message: OwnPictureMsg) -> Element<'static, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        Message::OwnPicture(message),
    )
    .style(look::ghost)
    .boxed()
}
