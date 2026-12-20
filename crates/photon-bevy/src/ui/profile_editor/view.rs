//! The view: a solid card in front of one's own profile card while the editor is open. Needs
//! the render plugins.

use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::UiTargetCamera;
use bevy::ui_widgets::{Activate, Button, TextInput};
use photon_api::profiles::ProfileDraftField;

use super::{CancelProfileEditor, ProfileEditor, ProfileEditorField, SubmitProfileEditor};
use crate::ui::fit::FitToView;
use crate::ui::focus::{FocusStop, OpenPanels, UiFocus};
use crate::ui::focus_ring::{focus_on, ring};
use crate::ui::layout::OVERLAY_Z;
use crate::ui::panel::{Panel, PanelLook, PanelQuad, PanelSpec, spawn_panel_with};
use crate::ui::style::{
    FIELD_BACKGROUND, MUTED_TEXT, PRIMARY_BUTTON, SECONDARY_BUTTON, card, rounded,
};

/// Centred, just in front of the profile card it edits.
const PANEL: PanelSpec = PanelSpec {
    pixels: UVec2::new(960, 900),
    world: Vec2::new(1.2, 1.125),
    transform: Transform::from_xyz(0.0, 0.0, OVERLAY_Z + 0.09),
};

/// After the profile card's camera, so its texture is drawn over the card's.
const CAMERA_ORDER: isize = 17;

const TITLE_FONT: f32 = 40.0;
const FIELD_FONT: f32 = 28.0;
const LABEL_FONT: f32 = 22.0;
const ERROR_COLOR: Color = Color::srgb(1.0, 0.55, 0.5);
/// Solid: the editor sits over the card, which would otherwise read through it.
const DIALOG_BACKGROUND: Color = Color::srgb(0.03, 0.05, 0.14);

#[derive(Component)]
struct ProfileEditorQuad;

#[derive(Component)]
struct StatusText;

/// The profile editor's view. Needs the render plugins.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProfileEditorViewPlugin;

impl Plugin for ProfileEditorViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_view)
            .add_systems(Update, (show_status, show_when_open));
    }
}

fn font(size: f32) -> TextFont {
    TextFont {
        font: FontSource::sans_serif(),
        font_size: FontSize::Px(size),
        ..default()
    }
}

fn text_field(field: ProfileDraftField) -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(4),
            ..default()
        },
        children![
            (
                Text::new(field.label()),
                font(LABEL_FONT),
                TextColor(MUTED_TEXT)
            ),
            (
                rounded(
                    Node {
                        width: px(840),
                        padding: px(10).all(),
                        ..default()
                    },
                    10.0,
                ),
                BackgroundColor(FIELD_BACKGROUND),
                children![(
                    Node {
                        width: percent(100),
                        ..default()
                    },
                    TextInput,
                    TabIndex(0),
                    EditableText::new(""),
                    TextLayout::no_wrap(),
                    font(FIELD_FONT),
                    TextColor(Color::WHITE),
                    TextCursorStyle::default(),
                    ProfileEditorField(field),
                )],
            ),
        ],
    )
}

fn button(label: &str, color: Color) -> impl Bundle {
    (
        Button,
        rounded(
            Node {
                padding: UiRect::axes(px(28), px(14)),
                ..default()
            },
            14.0,
        ),
        BackgroundColor(color),
        children![(Text::new(label), font(30.0))],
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
        .insert((ProfileEditorQuad, FitToView(PANEL), Visibility::Hidden));
    let root = commands
        .spawn((
            card(Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: px(14),
                ..default()
            }),
            UiTargetCamera(ui_camera),
        ))
        .insert(BackgroundColor(DIALOG_BACKGROUND))
        .id();
    commands.entity(root).with_children(|root| {
        root.spawn((Text::new("Edit profile"), font(TITLE_FONT)));
        for field in ProfileDraftField::ALL {
            root.spawn(text_field(field));
        }
        spawn_buttons(root);
        root.spawn((
            Text::new(""),
            font(LABEL_FONT),
            TextColor(ERROR_COLOR),
            StatusText,
        ));
        root.spawn((
            Text::new("Tab moves, Enter saves, Escape cancels. Clear a field to remove it."),
            font(LABEL_FONT),
            TextColor(MUTED_TEXT),
        ));
    });
}

fn spawn_buttons(root: &mut ChildSpawnerCommands) {
    root.spawn(Node {
        column_gap: px(16),
        margin: px(6).top(),
        ..default()
    })
    .with_children(|row| {
        row.spawn((button("Save", PRIMARY_BUTTON), ring(FocusStop::ProfileSave)))
            .observe(
                |_: On<Activate>,
                 mut submit: MessageWriter<SubmitProfileEditor>,
                 mut focus: ResMut<UiFocus>,
                 mut input: ResMut<InputFocus>| {
                    focus_on(&mut focus, &mut input, FocusStop::ProfileSave);
                    submit.write(SubmitProfileEditor);
                },
            );
        row.spawn((
            button("Cancel", SECONDARY_BUTTON),
            ring(FocusStop::ProfileCancel),
        ))
        .observe(
            |_: On<Activate>, mut cancel: MessageWriter<CancelProfileEditor>| {
                cancel.write(CancelProfileEditor);
            },
        );
    });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_status(editor: Res<ProfileEditor>, mut texts: Query<&mut Text, With<StatusText>>) {
    let wanted = editor.status_line();
    for mut text in &mut texts {
        if text.0 != wanted {
            text.0.clone_from(&wanted);
        }
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_when_open(
    panels: Res<OpenPanels>,
    mut quads: Query<&mut Visibility, (With<ProfileEditorQuad>, With<PanelQuad>)>,
) {
    let wanted = if panels.profile_editor {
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
