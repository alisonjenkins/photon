//! The user's own picture at the foot of the spaces rail, with the menu it opens: their status,
//! their profile, their other accounts and the settings.

use std::sync::Arc;

use iced::Element;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::popover::Position;
use iced::widget::rule;
use iced::widget::text;
use iced::widget::text::Wrapping;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::profiles::MeVm;
use photon_api::profiles::MyPresenceVm;
use photon_api::profiles::Presence;
use photon_api::profiles::PresenceChoice;
use photon_text::tr;

use crate::accounts::AccountsMsg;
use crate::icons::Icon;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::menu;
use crate::menu::Menu;
use crate::presence_dot;
use crate::room_list::avatar;
use crate::room_list::disc;
use crate::settings::SettingsMsg;
use crate::shell::Message;

/// The picture across.
const PICTURE: f32 = 32.0;

/// Who the user is, and what they say they are.
#[derive(Debug, Default)]
pub struct OwnArea {
    me: Arc<MeVm>,
    presence: Arc<MyPresenceVm>,
}

impl OwnArea {
    pub fn show_me(&mut self, me: Arc<MeVm>) {
        self.me = me;
    }

    pub fn show_presence(&mut self, presence: Arc<MyPresenceVm>) {
        self.presence = presence;
    }

    /// The user's picture, at avatar size.
    #[must_use]
    pub fn wanted_picture(&self) -> Option<Wanted> {
        let key = self.me.avatar.as_ref()?;
        Some((MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
    }

    /// The picture, and its menu while it is the one that is `open`. Nothing while nobody is
    /// signed in.
    #[must_use]
    pub fn view<'a>(&self, pictures: &Pictures, open: Option<Menu>) -> Option<Element<'a, Message>> {
        let user = self.me.user.clone()?;
        let picture = self
            .me
            .avatar
            .as_ref()
            .and_then(|key| avatar(pictures, &MediaKey::new(Arc::clone(key))));
        let face = disc(user.as_str(), &self.me.name, picture, PICTURE);
        let face = presence_dot::on(face, PICTURE, Some(self.shown()));
        let lines = || {
            let name = text(self.me.name.to_string())
                .size(look::size::BODY)
                .wrapping(Wrapping::None);
            let statuses = PresenceChoice::ALL.into_iter().map(|choice| {
                let dot = presence_dot::dot(seen_as(choice));
                let picked = choice == self.presence.choice;
                menu::choice(dot, choice.label(), picked, Message::SetPresence(choice))
            });
            let note = self.presence.note().map(|note| {
                container(text(note).size(look::size::SMALL).style(look::faint_text))
                    .padding([4, 10])
                    .boxed()
            });
            std::iter::once(container(name).padding([6, 10]).clip(true).boxed())
                .chain(statuses)
                .chain(note)
                .chain([
                    rule::horizontal(1).boxed(),
                    menu::line(Icon::User, tr!("Your profile"), Message::OpenProfile(user)),
                    menu::line(
                        Icon::Users,
                        tr!("Switch account"),
                        Message::Accounts(AccountsMsg::Open),
                    ),
                    menu::line(
                        Icon::Settings,
                        tr!("Settings"),
                        Message::Settings(SettingsMsg::Toggle),
                    ),
                ])
                .collect()
        };
        let name = tr!("You: {name}", name = self.me.name);
        Some(menu::under_face(Menu::Own, open, (face, PICTURE), &name, Position::Right, lines))
    }

    /// What others see: away while idle, unless they picked something else.
    fn shown(&self) -> Presence {
        match self.presence.choice {
            PresenceChoice::Online if self.presence.idle => Presence::Away,
            choice => seen_as(choice),
        }
    }
}

/// What others see of `choice`.
const fn seen_as(choice: PresenceChoice) -> Presence {
    match choice {
        PresenceChoice::Online => Presence::Online,
        PresenceChoice::Away => Presence::Away,
        PresenceChoice::DoNotDisturb => Presence::DoNotDisturb,
        PresenceChoice::Invisible => Presence::Offline,
    }
}
