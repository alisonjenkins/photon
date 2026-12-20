//! The view: a solid card in front of the chat while the member list is open, one button per
//! member under each group's heading. Needs the render plugins.

use bevy::prelude::*;
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button};
use photon_api::UserId;
use photon_api::members::MembersVm;
use photon_api::profiles::Presence;

use crate::client_bridge::CloseMembersRequested;
use crate::frontend::ShownMembers;
use crate::ui::fit::FitToView;
use crate::ui::focus::OpenPanels;
use crate::ui::layout::OVERLAY_Z;
use crate::ui::panel::{
    Panel, PanelLook, PanelQuad, PanelSpec, PanelSurface, panel_hit, spawn_panel_with,
};
use crate::ui::panel_pointer::CursorRay;
use crate::ui::profile::ProfileClicked;
use crate::ui::style::{MUTED_TEXT, SECONDARY_BUTTON, card, rounded};
use crate::ui::wheel_scroll::scroll_with_wheel;

/// Centred, just behind the profile card, which opens in front of it.
const PANEL: PanelSpec = PanelSpec {
    pixels: UVec2::new(720, 960),
    world: Vec2::new(0.675, 0.9),
    transform: Transform::from_xyz(0.0, 0.0, OVERLAY_Z + 0.07),
};

/// Before the profile card's camera, so the card draws over the list.
const CAMERA_ORDER: isize = 15;

const TITLE_FONT: f32 = 40.0;
const HEADING_FONT: f32 = 26.0;
const MEMBER_FONT: f32 = 28.0;
/// Size of the presence line beside a member's name.
const PRESENCE_FONT: f32 = 22.0;
const NOTE_FONT: f32 = 24.0;
/// Solid: the list sits over the busy chat, which would otherwise read through it.
const CARD_FILL: Color = Color::srgb(0.03, 0.05, 0.14);

/// The list's close button.
pub const CLOSE_LABEL: &str = "Close members";

/// The room header's button that shows or closes the list.
pub const TOGGLE_LABEL: &str = "Members";

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Title(String),
    /// Small and muted: loading, or why the list is short.
    Note(String),
    /// A group's heading with how many it holds.
    Heading(String),
    /// A member; a press opens their profile card.
    Member {
        user: UserId,
        label: String,
        /// Their presence, beside the name, once known.
        presence: Option<&'static str>,
    },
}

/// The list's lines, top to bottom.
#[must_use]
pub fn entries(list: &MembersVm) -> Vec<Entry> {
    let mut entries = vec![Entry::Title(format!("Members — {}", list.count))];
    if list.loading {
        entries.push(Entry::Note("Loading members…".to_owned()));
    }
    if list.failed {
        entries.push(Entry::Note("The members could not be loaded.".to_owned()));
    }
    for group in list.groups.iter() {
        entries.push(Entry::Heading(format!(
            "{} — {}",
            group.group.label(),
            group.members.len()
        )));
        entries.extend(group.members.iter().map(|member| Entry::Member {
            user: member.user.clone(),
            label: member.label(),
            presence: member.presence.map(Presence::line),
        }));
    }
    entries
}

#[derive(Component)]
struct MembersQuad;

/// Holds the list's lines, which are drawn again each time the list changes.
#[derive(Component)]
struct MembersLines;

/// The member list's view. Needs the render plugins.
#[derive(Debug, Default, Clone, Copy)]
pub struct MembersViewPlugin;

impl Plugin for MembersViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_view)
            .add_systems(Update, (click_away_closes, show_entries, show_when_open));
    }
}

fn font(size: f32) -> TextFont {
    TextFont {
        font: FontSource::sans_serif(),
        font_size: FontSize::Px(size),
        ..default()
    }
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
        .insert((MembersQuad, FitToView(PANEL), Visibility::Hidden));
    let root = commands
        .spawn((
            card(Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Stretch,
                padding: px(32).all(),
                row_gap: px(14),
                ..default()
            }),
            UiTargetCamera(ui_camera),
        ))
        .insert(BackgroundColor(CARD_FILL))
        .id();
    commands.entity(root).with_children(|root| {
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_height: px(0),
                row_gap: px(6),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ScrollPosition::default(),
            MembersLines,
        ))
        .observe(scroll_with_wheel);
        root.spawn((
            Button,
            rounded(
                Node {
                    padding: UiRect::axes(px(28), px(14)),
                    align_self: AlignSelf::Center,
                    ..default()
                },
                14.0,
            ),
            BackgroundColor(SECONDARY_BUTTON),
            children![(Text::new(CLOSE_LABEL), font(30.0))],
        ))
        .observe(
            |_: On<Activate>, mut closes: MessageWriter<CloseMembersRequested>| {
                closes.write(CloseMembersRequested);
            },
        );
    });
}

fn spawn_entry(holder: &mut ChildSpawnerCommands, entry: &Entry) {
    match entry {
        Entry::Title(text) => {
            holder.spawn((Text::new(text.clone()), font(TITLE_FONT)));
        }
        Entry::Note(text) => {
            holder.spawn((
                Text::new(text.clone()),
                font(NOTE_FONT),
                TextColor(MUTED_TEXT),
            ));
        }
        Entry::Heading(text) => {
            holder.spawn((
                Text::new(text.clone()),
                font(HEADING_FONT),
                TextColor(MUTED_TEXT),
                Node {
                    margin: px(12).top(),
                    ..default()
                },
            ));
        }
        Entry::Member {
            user,
            label,
            presence,
        } => {
            let user = user.clone();
            holder
                .spawn((
                    Button,
                    rounded(
                        Node {
                            padding: UiRect::axes(px(12), px(8)),
                            ..default()
                        },
                        8.0,
                    ),
                    BackgroundColor(Color::NONE),
                ))
                .with_children(|button| {
                    button.spawn((Text::new(label.clone()), font(MEMBER_FONT)));
                    if let Some(presence) = presence {
                        button.spawn((
                            Text::new(format!("  {presence}")),
                            font(PRESENCE_FONT),
                            TextColor(MUTED_TEXT),
                        ));
                    }
                })
                .observe(
                    move |_: On<Activate>, mut clicks: MessageWriter<ProfileClicked>| {
                        clicks.write(ProfileClicked {
                            user_id: user.clone(),
                        });
                    },
                );
        }
    }
}

fn show_entries(
    mut commands: Commands,
    mut shown: ShownMembers,
    holders: Query<Entity, With<MembersLines>>,
) {
    if !shown.changed() {
        return;
    }
    let Some(list) = shown.list() else {
        return;
    };
    let entries = entries(list);
    for holder in &holders {
        commands
            .entity(holder)
            .despawn_children()
            .with_children(|holder| {
                for entry in &entries {
                    spawn_entry(holder, entry);
                }
            });
    }
}

/// A press anywhere off the list closes it, as Escape does. While a profile card is open in
/// front of it, the press is the card's to answer.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn click_away_closes(
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    ray: Option<Res<CursorRay>>,
    panels: Res<OpenPanels>,
    quads: Query<&PanelSurface, With<MembersQuad>>,
    mut closes: MessageWriter<CloseMembersRequested>,
) {
    let (Some(buttons), Some(ray)) = (buttons, ray) else {
        return;
    };
    if !panels.members || panels.profile || buttons.get_just_pressed().next().is_none() {
        return;
    }
    let on_list = ray.0.is_some_and(|ray| {
        quads
            .iter()
            .any(|surface| panel_hit(&surface.spec, ray).is_some())
    });
    if !on_list {
        tracing::debug!("press outside the member list closes it");
        closes.write(CloseMembersRequested);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_when_open(
    panels: Res<OpenPanels>,
    mut quads: Query<&mut Visibility, (With<MembersQuad>, With<PanelQuad>)>,
) {
    let wanted = if panels.members {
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
    use photon_api::RoomId;
    use photon_api::members::{MemberGroup, MemberGroupVm, MemberRow};

    use super::*;

    fn row(user: &str, name: &str, is_me: bool) -> MemberRow {
        MemberRow {
            user: UserId::new(user),
            name: name.into(),
            avatar: None,
            is_me,
            presence: None,
        }
    }

    fn list() -> MembersVm {
        MembersVm {
            groups: Arc::from([
                MemberGroupVm {
                    group: MemberGroup::Admins,
                    members: Arc::from([row("@ali:example.org", "Ali", true)]),
                },
                MemberGroupVm {
                    group: MemberGroup::Members,
                    members: Arc::from([
                        MemberRow {
                            presence: Some(Presence::Away),
                            ..row("@bob:example.org", "Bob", false)
                        },
                        row("@cat:example.org", "Cat", false),
                    ]),
                },
            ]),
            count: 3,
            loading: false,
            ..MembersVm::opening(RoomId::new("!a:example.org"))
        }
    }

    #[test]
    fn groups_head_their_members_and_you_are_marked() {
        let entries = entries(&list());
        assert_eq!(
            entries,
            [
                Entry::Title("Members — 3".to_owned()),
                Entry::Heading("Admins — 1".to_owned()),
                Entry::Member {
                    user: UserId::new("@ali:example.org"),
                    label: "Ali (you)".to_owned(),
                    presence: None,
                },
                Entry::Heading("Members — 2".to_owned()),
                Entry::Member {
                    user: UserId::new("@bob:example.org"),
                    label: "Bob".to_owned(),
                    presence: Some("● Away"),
                },
                Entry::Member {
                    user: UserId::new("@cat:example.org"),
                    label: "Cat".to_owned(),
                    presence: None,
                },
            ]
        );
    }

    #[test]
    fn a_list_on_its_way_says_so() {
        let opening = MembersVm::opening(RoomId::new("!a:example.org"));
        assert_eq!(
            entries(&opening),
            [
                Entry::Title("Members — 0".to_owned()),
                Entry::Note("Loading members…".to_owned()),
            ]
        );
    }

    #[test]
    fn a_failed_list_says_so_and_keeps_what_it_had() {
        let failed = MembersVm {
            failed: true,
            ..list()
        };
        let entries = entries(&failed);
        assert_eq!(
            entries.get(1),
            Some(&Entry::Note("The members could not be loaded.".to_owned()))
        );
        assert_eq!(entries.len(), 7);
    }

    fn app(cursor: Vec3, profile: bool) -> App {
        let mut app = App::new();
        app.add_message::<CloseMembersRequested>()
            .init_resource::<ButtonInput<MouseButton>>()
            .insert_resource(CursorRay(Some(Ray3d::new(cursor, Dir3::NEG_Z))))
            .insert_resource(OpenPanels {
                members: true,
                profile,
                ..OpenPanels::default()
            })
            .add_systems(Update, click_away_closes);
        app.world_mut().spawn((
            MembersQuad,
            PanelSurface {
                spec: PANEL,
                target: NormalizedRenderTarget::Image(
                    Handle::<Image>::Uuid(Uuid::from_u128(8), default()).into(),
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
            .resource::<Messages<CloseMembersRequested>>()
            .iter_current_update_messages()
            .count()
            > 0
    }

    #[test]
    fn a_press_off_the_list_closes_it() {
        let mut app = app(Vec3::new(2.0, 0.0, 5.0), false);
        assert!(closed_after_press(&mut app));
    }

    #[test]
    fn a_press_on_the_list_leaves_it_open() {
        let mut app = app(Vec3::new(0.1, 0.1, 5.0), false);
        assert!(!closed_after_press(&mut app));
    }

    #[test]
    fn a_press_while_a_profile_card_is_open_is_the_cards() {
        let mut app = app(Vec3::new(2.0, 0.0, 5.0), true);
        assert!(!closed_after_press(&mut app));
    }
}
