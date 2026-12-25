//! The view: a solid card in front of the chat while a profile is open. Needs the render
//! plugins.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};
use photon_api::profiles::ProfileCardVm;

use super::pictures::{CardAvatar, CardBanner};
use super::presence::{PresencePicker, show_picker};
use crate::client_bridge::CloseProfileRequested;
use crate::frontend::ShownProfile;
use crate::ui::fit::FitToView;
use crate::ui::focus::OpenPanels;
use crate::ui::layout::OVERLAY_Z;
use crate::ui::panel::{
    Panel, PanelLook, PanelQuad, PanelSpec, PanelSurface, panel_hit, spawn_panel_with,
};
use crate::ui::panel_pointer::CursorRay;
use crate::ui::profile_editor::OpenProfileEditorRequested;
use crate::ui::style::{MUTED_TEXT, SECONDARY_BUTTON, card, rounded};

/// Centred, at the delete card's depth: the two never show together.
const PANEL: PanelSpec = PanelSpec {
    pixels: UVec2::new(960, 720),
    world: Vec2::new(1.2, 0.9),
    transform: Transform::from_xyz(0.0, 0.0, OVERLAY_Z + 0.08),
};

/// After the other dialogs' cameras, so its texture is drawn last.
const CAMERA_ORDER: isize = 16;

const TITLE_FONT: f32 = 44.0;
const HEADING_FONT: f32 = 30.0;
const BODY_FONT: f32 = 28.0;
const NOTE_FONT: f32 = 24.0;
/// The side of the person's picture on the card.
const AVATAR_SIDE: f32 = 160.0;
/// The tallest a banner is drawn; its width is the card's.
const BANNER_HEIGHT: f32 = 280.0;
/// Solid: the card sits over the busy chat, which would otherwise read through it.
const CARD_FILL: Color = Color::srgb(0.03, 0.05, 0.14);
/// How many rooms in common the card names before it sums up the rest; more would not fit.
const MAX_ROOMS: usize = 6;

/// The card's close button.
pub const CLOSE_LABEL: &str = "Close profile";

/// The button on one's own card that opens the editor.
pub const EDIT_LABEL: &str = "Edit profile";

/// How a line of the card is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    Title,
    /// Small and muted, such as the user id.
    Note,
    Heading,
    Body,
}

/// One line of the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub style: LineStyle,
}

fn line(style: LineStyle, text: impl Into<String>) -> Line {
    Line {
        text: text.into(),
        style,
    }
}

/// The card's lines, top to bottom. A field the person has not set has no line.
#[must_use]
pub fn lines(card: &ProfileCardVm) -> Vec<Line> {
    let mut lines = vec![line(LineStyle::Title, &*card.title)];
    if card.user.as_str() != &*card.title {
        lines.push(line(LineStyle::Note, card.user.as_str()));
    }
    if let Some(pronouns) = &card.pronouns {
        lines.push(line(LineStyle::Note, &**pronouns));
    }
    if let Some(presence) = card.presence {
        lines.push(line(LineStyle::Note, presence.line()));
    }
    if let Some(other) = &card.also_known_as {
        lines.push(line(LineStyle::Note, format!("Also known as {other}")));
    }
    if card.is_me {
        lines.push(line(LineStyle::Note, "This is you"));
    }
    if let Some(status) = &card.status {
        let text = [status.emoji.as_deref(), status.text.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        if !text.is_empty() {
            lines.push(line(LineStyle::Body, text));
        }
    }
    if let Some(about) = &card.about {
        lines.push(line(LineStyle::Heading, "About me"));
        lines.push(line(LineStyle::Body, &**about));
    }
    if !card.game_accounts.is_empty() {
        lines.push(line(LineStyle::Heading, "Game accounts"));
        let accounts = card.game_accounts.iter();
        lines.extend(accounts.map(|account| line(LineStyle::Body, account.line())));
    }
    if let Some(time) = card.time_line() {
        lines.push(line(LineStyle::Body, time));
    }
    if !card.mutual_rooms.is_empty() {
        lines.push(line(LineStyle::Heading, "Rooms in common"));
        lines.extend(
            card.mutual_rooms
                .iter()
                .take(MAX_ROOMS)
                .map(|room| line(LineStyle::Body, &*room.name)),
        );
        let rest = card.mutual_rooms.len().saturating_sub(MAX_ROOMS);
        if rest > 0 {
            lines.push(line(LineStyle::Note, format!("and {rest} more")));
        }
    }
    if card.loading {
        lines.push(line(LineStyle::Note, "Loading profile…"));
    }
    lines
}

#[derive(Component)]
struct ProfileQuad;

/// Shown only on one's own card.
#[derive(Component)]
struct EditProfileButton;

/// Holds the card's lines, which are drawn again each time the card changes.
#[derive(Component)]
struct ProfileLines;

/// The profile card's view. Needs the render plugins.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProfileViewPlugin;

impl Plugin for ProfileViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_view).add_systems(
            Update,
            (click_away_closes, show_lines, show_picker, show_when_open),
        );
    }
}

fn font(size: f32) -> TextFont {
    TextFont {
        font: FontSource::sans_serif(),
        font_size: FontSize::Px(size),
        ..default()
    }
}

fn text(line: &Line) -> impl Bundle {
    let (size, colour) = match line.style {
        LineStyle::Title => (TITLE_FONT, Color::WHITE),
        LineStyle::Note => (NOTE_FONT, MUTED_TEXT),
        LineStyle::Heading => (HEADING_FONT, Color::WHITE),
        LineStyle::Body => (BODY_FONT, Color::WHITE),
    };
    let gap = if line.style == LineStyle::Heading {
        px(14)
    } else {
        px(0)
    };
    (
        Text::new(line.text.clone()),
        font(size),
        TextColor(colour),
        Node {
            max_width: px(860),
            margin: gap.top(),
            ..default()
        },
    )
}

fn spawn_view(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Panel { ui_camera, quad } = spawn_panel_with(
        &mut commands,
        &mut images,
        &mut meshes,
        &mut materials,
        PANEL,
        CAMERA_ORDER,
        PanelLook::Glass,
    );
    commands
        .entity(quad)
        .insert((ProfileQuad, FitToView(PANEL), Visibility::Hidden));
    let root = commands
        .spawn((
            card(Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                padding: px(36).all(),
                row_gap: px(18),
                ..default()
            }),
            UiTargetCamera(ui_camera),
        ))
        .insert(BackgroundColor(CARD_FILL))
        .id();
    commands.entity(root).with_children(|root| {
        // Both hidden until their picture is ready; see `pictures::show_ready`.
        root.spawn((
            rounded(
                Node {
                    display: Display::None,
                    width: percent(100),
                    max_height: px(BANNER_HEIGHT),
                    ..default()
                },
                18.0,
            ),
            CardBanner,
        ));
        root.spawn((
            rounded(
                Node {
                    display: Display::None,
                    width: px(AVATAR_SIDE),
                    height: px(AVATAR_SIDE),
                    ..default()
                },
                AVATAR_SIDE / 2.0,
            ),
            CardAvatar,
        ));
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(8),
                ..default()
            },
            ProfileLines,
        ));
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(10),
                ..default()
            },
            PresencePicker,
        ));
        root.spawn(Node {
            column_gap: px(16),
            margin: px(10).top(),
            ..default()
        })
        .with_children(|row| {
            // Hidden until a card is shown; `show_lines` shows it on one's own card.
            row.spawn((card_button(EDIT_LABEL), EditProfileButton))
                .observe(
                    |_: On<Activate>, mut edits: MessageWriter<OpenProfileEditorRequested>| {
                        edits.write(OpenProfileEditorRequested);
                    },
                );
            row.spawn(card_button(CLOSE_LABEL)).observe(
                |_: On<Activate>, mut closes: MessageWriter<CloseProfileRequested>| {
                    closes.write(CloseProfileRequested);
                },
            );
        });
    });
}

fn card_button(label: &'static str) -> impl Bundle {
    (
        Button,
        rounded(
            Node {
                padding: UiRect::axes(px(28), px(14)),
                ..default()
            },
            14.0,
        ),
        BackgroundColor(SECONDARY_BUTTON),
        children![(Text::new(label), font(30.0))],
    )
}

fn show_lines(
    mut commands: Commands,
    mut shown: ShownProfile,
    holders: Query<Entity, With<ProfileLines>>,
    mut edit_buttons: Query<&mut Node, With<EditProfileButton>>,
) {
    if !shown.changed() {
        return;
    }
    let Some(card) = shown.card() else {
        return;
    };
    let display = if card.is_me {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut edit_buttons {
        node.display = display;
    }
    let lines = lines(card);
    for holder in &holders {
        commands
            .entity(holder)
            .despawn_children()
            .with_children(|holder| {
                for line in &lines {
                    holder.spawn(text(line));
                }
            });
    }
}

/// A press anywhere off the card closes it, as Escape does.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn click_away_closes(
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    ray: Option<Res<CursorRay>>,
    panels: Res<OpenPanels>,
    quads: Query<&PanelSurface, With<ProfileQuad>>,
    mut closes: MessageWriter<CloseProfileRequested>,
) {
    let (Some(buttons), Some(ray)) = (buttons, ray) else {
        return;
    };
    // A press while the editor is open is the editor's to answer.
    if !panels.profile || panels.profile_editor || buttons.get_just_pressed().next().is_none() {
        return;
    }
    let on_card = ray.0.is_some_and(|ray| {
        quads
            .iter()
            .any(|surface| panel_hit(&surface.spec, ray).is_some())
    });
    if !on_card {
        tracing::debug!("press outside the profile card closes it");
        closes.write(CloseProfileRequested);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_when_open(
    panels: Res<OpenPanels>,
    mut quads: Query<&mut Visibility, (With<ProfileQuad>, With<PanelQuad>)>,
) {
    let wanted = if panels.profile {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut quads {
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy::asset::uuid::Uuid;
    use bevy::camera::NormalizedRenderTarget;
    use photon_api::profiles::{MutualRoom, Presence, StatusVm};
    use photon_api::{RoomId, UserId};

    use super::*;

    fn bob() -> ProfileCardVm {
        ProfileCardVm {
            title: "Bob".into(),
            loading: false,
            ..ProfileCardVm::opening(UserId::new("@bob:example.org"), None, false)
        }
    }

    fn texts(card: &ProfileCardVm) -> Vec<String> {
        lines(card).into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn a_bare_card_shows_the_name_and_the_user_id() {
        assert_eq!(texts(&bob()), ["Bob", "@bob:example.org"]);
    }

    #[test]
    fn the_user_id_is_not_repeated_when_it_is_the_title() {
        let card = ProfileCardVm {
            title: "@bob:example.org".into(),
            ..bob()
        };
        assert_eq!(texts(&card), ["@bob:example.org"]);
    }

    #[test]
    fn every_set_field_has_its_line_in_order() {
        let card = ProfileCardVm {
            also_known_as: Some("Robert".into()),
            is_me: true,
            pronouns: Some("he/him".into()),
            presence: Some(Presence::DoNotDisturb),
            status: Some(StatusVm {
                emoji: Some("🌴".into()),
                text: Some("Away".into()),
            }),
            about: Some("Plays chess".into()),
            time_zone: Some("Europe/London".into()),
            mutual_rooms: Arc::from([MutualRoom {
                id: RoomId::new("!games:example.org"),
                name: "Games".into(),
            }]),
            loading: true,
            ..bob()
        };
        assert_eq!(
            texts(&card),
            [
                "Bob",
                "@bob:example.org",
                "he/him",
                "● Do not disturb",
                "Also known as Robert",
                "This is you",
                "🌴 Away",
                "About me",
                "Plays chess",
                "Time zone: Europe/London",
                "Rooms in common",
                "Games",
                "Loading profile…",
            ]
        );
    }

    #[test]
    fn a_status_with_only_text_has_no_leading_space() {
        let card = ProfileCardVm {
            status: Some(StatusVm {
                emoji: None,
                text: Some("Away".into()),
            }),
            ..bob()
        };
        assert_eq!(texts(&card).last().map(String::as_str), Some("Away"));
    }

    #[test]
    fn many_rooms_in_common_are_summed_up() {
        let rooms: Vec<MutualRoom> = (0..MAX_ROOMS + 2)
            .map(|n| MutualRoom {
                id: RoomId::new(format!("!r{n}:example.org").as_str()),
                name: format!("Room {n}").into(),
            })
            .collect();
        let card = ProfileCardVm {
            mutual_rooms: rooms.into(),
            ..bob()
        };
        let texts = texts(&card);
        assert_eq!(texts.last().map(String::as_str), Some("and 2 more"));
        assert_eq!(
            texts.iter().filter(|t| t.starts_with("Room ")).count(),
            MAX_ROOMS
        );
    }

    fn app(cursor: Vec3) -> App {
        let mut app = App::new();
        app.add_message::<CloseProfileRequested>()
            .init_resource::<ButtonInput<MouseButton>>()
            .insert_resource(CursorRay(Some(Ray3d::new(cursor, Dir3::NEG_Z))))
            .insert_resource(OpenPanels {
                profile: true,
                ..OpenPanels::default()
            })
            .add_systems(Update, click_away_closes);
        app.world_mut().spawn((
            ProfileQuad,
            PanelSurface {
                spec: PANEL,
                target: NormalizedRenderTarget::Image(
                    Handle::<Image>::Uuid(Uuid::from_u128(7), default()).into(),
                ),
            },
        ));
        app
    }

    fn closed_after_press(app: &mut App) -> bool {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.update();
        app.world()
            .resource::<Messages<CloseProfileRequested>>()
            .iter_current_update_messages()
            .count()
            > 0
    }

    #[test]
    fn a_press_off_the_card_closes_it() {
        let mut app = app(Vec3::new(2.0, 0.0, 5.0));
        assert!(closed_after_press(&mut app));
    }

    #[test]
    fn a_press_on_the_card_leaves_it_open() {
        let mut app = app(Vec3::new(0.1, 0.1, 5.0));
        assert!(!closed_after_press(&mut app));
    }
}
