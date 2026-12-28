//! What a call tile wears (spec 017, rows 63, 64 and 72).
//!
//! The name pill sits bottom left with its
//! mute badge and speaking dot, the edge and glow while the person speaks, the card for a person
//! with no camera (their picture once loaded, else their initial), and the notice for media that
//! cannot be shown.
//!
//! [`TileChrome`] implements [`TileParts`]: [`TileVm::draw`] fills it, and [`TileChrome::view`]
//! lays the pieces over the tile's picture.

use std::collections::HashMap;

use iced::Widget as _;
use iced::widget::{Space, column, container, row, stack, text};
use iced::{Background, Border, Color, Element, Fit, Length, Shadow, Vector};
use photon_api::calls::LinkQuality;
use photon_api::calls::PausedVm;
use photon_api::calls::SpeakingLook;
use photon_api::ids::UserId;
use photon_api::parts::{TileKind, TileParts, TileVm};
use photon_text::tr;

use crate::media::Shown;
use crate::media::round_picture;
use crate::mentions::{disc_style, initial};

/// Each person's picture, as far as it has loaded, for their avatar card.
pub type Faces = HashMap<UserId, Shown>;

/// The tile's height; the picture, the card and the chrome share it.
pub const TILE_HEIGHT: f32 = 180.0;
const PILL_BACKDROP: Color = Color::from_rgba(0.0, 0.0, 0.0, 0.55);
const CARD_BACKDROP: Color = Color::from_rgb(0.075, 0.09, 0.14);
/// The edge around a tile, which is lit while the person speaks.
pub const EDGE: f32 = 2.0;
/// A tile's corner radius, as a card's.
const TILE_RADIUS: f32 = crate::look::radius::CARD;
/// The corner radius of what is inside the edge.
pub const INNER_RADIUS: f32 = TILE_RADIUS - EDGE;
const GLOW_RADIUS: f32 = 12.0;
const AVATAR_DISC: f32 = 72.0;

const OFF: Color = Color::from_rgb(0.95, 0.5, 0.5);

/// The words on a mute badge.
pub const MUTED_LABEL: &str = "Muted";
/// The words on the badge of a person who hears nobody.
pub const DEAFENED_LABEL: &str = "Deafened";
/// The words on the badge of a person who sends music (spec 020 D6).
pub const MUSIC_LABEL: &str = "Music";
/// The badge of a person whose connection is poor.
pub const POOR_LABEL: &str = "Poor connection";
/// The badge of a person the call has lost touch with.
pub const LOST_LABEL: &str = "Connection lost";
const POOR: Color = Color::from_rgb(0.95, 0.75, 0.4);
const MUSIC: Color = Color::from_rgb(0.75, 0.6, 0.95);

/// One tile's pieces, as [`TileVm::draw`] hands them over.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent part of one tile's look"
)]
pub struct TileChrome {
    pub user: String,
    pub screen: bool,
    pub name: String,
    pub muted: bool,
    pub deafened: bool,
    pub music: bool,
    /// Why the person or their device needs a look.
    pub trust: Option<String>,
    pub connection: LinkQuality,
    pub speaking: bool,
    pub avatar: bool,
    pub notice: Option<String>,
    /// The person's paused tracks. The stage draws them, as only it can offer a retry.
    pub paused: Vec<PausedVm>,
    /// The person's place in the line of raised hands, while theirs is up.
    pub hand: Option<usize>,
    pub reaction: Option<String>,
}

impl TileChrome {
    /// The pieces of `tile`.
    #[must_use]
    pub fn of(tile: &TileVm) -> Self {
        let mut chrome = Self::default();
        tile.draw(&mut chrome);
        chrome
    }

    /// The words in the name pill: a shared screen says so.
    #[must_use]
    pub fn label(&self) -> String {
        if self.screen {
            tr!("{name} · screen", name = self.name)
        } else {
            self.name.clone()
        }
    }

    /// The tile: `face` (the picture) or a plain backdrop, the avatar card when this is one
    /// (showing `picture`, the person's own, once it has loaded), and the pill and notice over
    /// it, inside the speaking edge.
    #[must_use]
    pub fn into_view<'a, M: 'a>(
        self,
        look: SpeakingLook,
        face: Option<Element<'a, M>>,
        picture: Option<&Shown>,
        height: f32,
    ) -> Element<'a, M> {
        let base: Element<'a, M> = if self.avatar {
            self.card(picture)
        } else {
            face.unwrap_or_else(|| backdrop().boxed())
        };
        let mut layers = stack![base].width(Length::Fill).height(height);
        if let Some(notice) = self.notice.clone() {
            layers = layers.push(container(notice_view(notice)).center(Length::Fill).boxed());
        }
        layers = layers.push(
            container(self.pill())
                .align_bottom(Length::Fill)
                .padding(8)
                .boxed(),
        );
        if let Some(badge) = crate::call_reactions::badge(self.hand, self.reaction.as_deref()) {
            layers = layers.push(container(badge).padding(8).boxed());
        }
        let lit = self.speaking && look.lights_edge();
        let glow = self.speaking && look.glows();
        container(layers)
            .padding(EDGE)
            .width(Length::Fill)
            .style(move |theme| edge_style(theme, lit, glow))
            .boxed()
    }

    fn pill<'a, M: 'a>(&self) -> Element<'a, M> {
        let mut pill = row![dot(self.speaking), text(self.label()).size(crate::look::size::SMALL)]
            .spacing(6)
            .align_y(iced::Alignment::Center);
        let off = [(self.muted, tr(MUTED_LABEL)), (self.deafened, tr(DEAFENED_LABEL))];
        for (_, label) in off.into_iter().filter(|(shown, _)| *shown) {
            pill = pill.push(text(label).size(crate::look::size::CAPTION).color(OFF).boxed());
        }
        if self.music {
            pill = pill.push(text(tr(MUSIC_LABEL)).size(crate::look::size::CAPTION).color(MUSIC).boxed());
        }
        if let Some(badge) = self.trust.clone() {
            pill = pill.push(text(badge).size(crate::look::size::CAPTION).color(OFF).boxed());
        }
        let connection = match self.connection {
            LinkQuality::Fine => None,
            LinkQuality::Poor => Some((tr(POOR_LABEL), POOR)),
            LinkQuality::Lost => Some((tr(LOST_LABEL), OFF)),
        };
        if let Some((label, color)) = connection {
            pill = pill.push(text(label).size(crate::look::size::CAPTION).color(color).boxed());
        }
        container(pill)
            .padding([3, 9])
            .style(|_| container::Style {
                background: Some(Background::Color(PILL_BACKDROP)),
                text_color: Some(Color::WHITE),
                border: Border::default().rounded(14),
                ..container::Style::default()
            })
            .boxed()
    }

    /// The card of a person with no camera: their picture, or their initial on their colour
    /// until it has loaded.
    fn card<'a, M: 'a>(&self, picture: Option<&Shown>) -> Element<'a, M> {
        let style = disc_style(&self.user);
        let letter = container(
            text(initial(&self.name))
                .size(AVATAR_DISC / 2.0)
                .color(Color::WHITE),
        )
        .center(AVATAR_DISC)
        .style(move |_| container::Style {
            border: style.border.rounded(AVATAR_DISC / 2.0),
            ..style
        });
        let face = round_picture(picture, AVATAR_DISC, letter.boxed());
        container(column![face].align_x(iced::Alignment::Center))
            .center(Length::Fill)
            .style(card_style)
            .boxed()
    }
}

impl TileParts for TileChrome {
    fn tile(&mut self, user: &UserId, kind: TileKind) {
        user.as_str().clone_into(&mut self.user);
        self.screen = kind == TileKind::Screen;
    }

    fn name(&mut self, name: &str) {
        name.clone_into(&mut self.name);
    }

    fn mute_badge(&mut self) {
        self.muted = true;
    }

    fn deafened_badge(&mut self) {
        self.deafened = true;
    }

    fn music_badge(&mut self) {
        self.music = true;
    }

    fn trust_badge(&mut self, badge: &str) {
        self.trust = Some(badge.to_owned());
    }

    fn connection_badge(&mut self, connection: LinkQuality) {
        self.connection = connection;
    }

    fn speaking(&mut self) {
        self.speaking = true;
    }

    fn avatar_card(&mut self) {
        self.avatar = true;
    }

    fn unsupported(&mut self, notice: &str) {
        self.notice = Some(notice.to_owned());
    }

    fn paused(&mut self, paused: &PausedVm) {
        self.paused.push(paused.clone());
    }

    fn raised_hand(&mut self, place: usize) {
        self.hand = Some(place);
    }

    fn reaction(&mut self, emoji: &str) {
        self.reaction = Some(emoji.to_owned());
    }
}

/// The name a pill shows for `user` when the call gives none: the id's local part.
#[must_use]
pub fn fallback_name(user: &UserId) -> String {
    let id = user.as_str().trim_start_matches('@');
    id.split_once(':').map_or(id, |(local, _)| local).to_owned()
}

fn backdrop<'a>() -> container::Container<'a, Space> {
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(card_style)
}

fn card_style(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(CARD_BACKDROP)),
        border: Border::default().rounded(TILE_RADIUS),
        ..container::Style::default()
    }
}

fn dot<'a, M: 'a>(speaking: bool) -> Element<'a, M> {
    container(Space::new())
        .width(7)
        .height(7)
        .style(move |theme: &iced::Theme| container::Style {
            background: Some(Background::Color(if speaking {
                crate::look::live(theme)
            } else {
                Color::from_rgb(0.5, 0.5, 0.5)
            })),
            border: Border::default().rounded(4),
            ..container::Style::default()
        })
        .boxed()
}

fn notice_view<'a, M: 'a>(notice: String) -> Element<'a, M> {
    container(text(notice).size(13))
        .padding(10)
        .width(Fit.max(320))
        .style(|_| container::Style {
            background: Some(Background::Color(PILL_BACKDROP)),
            text_color: Some(Color::WHITE),
            border: Border::default().rounded(8),
            ..container::Style::default()
        })
        .boxed()
}

fn edge_style(theme: &iced::Theme, lit: bool, glow: bool) -> container::Style {
    // A quiet tile keeps a hairline edge, as a card does; a speaker's is the accent.
    let mut style = container::Style {
        border: Border {
            color: crate::look::edge(theme),
            width: 1.0,
            radius: TILE_RADIUS.into(),
        },
        ..container::Style::default()
    };
    let accent = crate::look::accent(theme);
    if lit {
        style.border = Border {
            color: accent,
            width: EDGE,
            radius: TILE_RADIUS.into(),
        };
    }
    if glow {
        style.shadow = Shadow {
            color: Color { a: 0.5, ..accent },
            offset: Vector::ZERO,
            blur_radius: GLOW_RADIUS,
        };
    }
    style
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::media::PictureSize;

    use super::*;

    fn vm(kind: TileKind) -> TileVm {
        TileVm {
            user: UserId::new("@alice:example.org"),
            name: Arc::from("alice"),
            kind,
            speaking: false,
            microphone_muted: false,
            deafened: false,
            music: false,
            trust: None,
            connection: LinkQuality::Fine,
            unsupported: None,
            paused: Arc::default(),
            hand: None,
            reaction: None,
        }
    }

    #[test]
    fn a_quiet_camera_tile_has_a_name_and_nothing_else() {
        let chrome = TileChrome::of(&vm(TileKind::Camera));
        assert_eq!(chrome.label(), "alice");
        assert!(!chrome.muted && !chrome.music && !chrome.speaking && !chrome.avatar);
        assert_eq!(chrome.notice, None);
    }

    #[test]
    fn each_piece_appears_for_its_flag() {
        let chrome = TileChrome::of(&TileVm {
            speaking: true,
            microphone_muted: true,
            music: true,
            unsupported: Some(Arc::from("no codec")),
            ..vm(TileKind::Avatar)
        });
        assert!(chrome.muted && chrome.music && chrome.speaking && chrome.avatar);
        assert_eq!(chrome.notice.as_deref(), Some("no codec"));
        assert_eq!(chrome.user, "@alice:example.org");
    }

    #[test]
    fn a_person_sending_music_wears_the_music_badge_and_others_do_not() {
        let pill = |music: bool| {
            TileChrome::of(&TileVm {
                music,
                ..vm(TileKind::Camera)
            })
            .into_view::<()>(SpeakingLook::Off, None, None, TILE_HEIGHT)
        };
        assert!(iced_test::simulator(pill(true)).find(MUSIC_LABEL).is_ok());
        assert!(iced_test::simulator(pill(false)).find(MUSIC_LABEL).is_err());
    }

    #[test]
    fn the_pill_says_when_a_connection_is_poor_or_lost_and_nothing_when_it_is_fine() {
        let says = |connection: LinkQuality, label: &str| {
            let tile = TileVm {
                connection,
                ..vm(TileKind::Camera)
            };
            let view = TileChrome::of(&tile).into_view::<()>(SpeakingLook::Off, None, None, TILE_HEIGHT);
            iced_test::simulator(view).find(label).is_ok()
        };
        assert!(says(LinkQuality::Poor, POOR_LABEL) && !says(LinkQuality::Poor, LOST_LABEL));
        assert!(says(LinkQuality::Lost, LOST_LABEL) && !says(LinkQuality::Lost, POOR_LABEL));
        assert!(!says(LinkQuality::Fine, POOR_LABEL) && !says(LinkQuality::Fine, LOST_LABEL));
    }

    #[test]
    fn an_avatar_card_shows_the_persons_picture_once_loaded() {
        let card = |picture: Option<&Shown>| {
            TileChrome::of(&vm(TileKind::Avatar)).into_view::<()>(SpeakingLook::Off, None, picture, TILE_HEIGHT)
        };
        assert!(iced_test::simulator(card(None)).find("A").is_ok());
        let mut pictures = crate::media::Pictures::default();
        pictures.hold_ready("mxc://example.org/alice", PictureSize::Avatar);
        let picture = pictures.get(
            &photon_api::media::MediaKey::new("mxc://example.org/alice"),
            PictureSize::Avatar,
        );
        assert!(matches!(picture, Some(Shown::Ready { .. })));
        let mut ui = iced_test::simulator(card(picture));
        assert!(
            ui.find("A").is_err(),
            "the initial shows over a loaded picture"
        );
        assert!(ui.find("alice").is_ok(), "the name pill stays");
    }

    #[test]
    fn a_shared_screen_says_so_in_its_pill() {
        let chrome = TileChrome::of(&vm(TileKind::Screen));
        assert_eq!(chrome.label(), "alice \u{b7} screen");
        assert!(!chrome.avatar);
    }

    #[test]
    fn the_name_falls_back_to_the_local_part_of_the_id() {
        assert_eq!(fallback_name(&UserId::new("@alice:example.org")), "alice");
        assert_eq!(fallback_name(&UserId::new("alice")), "alice");
    }

    #[test]
    fn the_edge_lights_by_look_and_the_glow_only_for_glow() {
        let theme = crate::look::theme();
        let style = |look: SpeakingLook| edge_style(&theme, look.lights_edge(), look.glows());
        assert!(style(SpeakingLook::Glow).shadow.blur_radius > 0.0);
        assert!(style(SpeakingLook::Glow).border.width > 0.0);
        assert!(style(SpeakingLook::Edge).border.width > 0.0);
        assert_eq!(style(SpeakingLook::Edge).shadow, Shadow::default());
        // Off, the tile keeps only its hairline edge.
        let quiet = style(SpeakingLook::Off);
        assert!((quiet.border.width - 1.0).abs() < f32::EPSILON);
        assert_ne!(quiet.border.color, crate::look::accent(&theme));
        assert_eq!(quiet.shadow, Shadow::default());
    }
}
