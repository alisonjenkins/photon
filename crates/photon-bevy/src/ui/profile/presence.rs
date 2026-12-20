//! One's own card's presence picker: a button per [`PresenceChoice`], the chosen one marked,
//! and the picker's note under them. A press asks the core for the choice
//! ([`SetPresenceRequested`]). Someone else's card has no picker.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use photon_api::profiles::PresenceChoice;

use crate::client_bridge::{MyPresenceShown, SetPresenceRequested};
use crate::frontend::ShownProfile;
use crate::ui::style::{MUTED_TEXT, PRIMARY_BUTTON, SECONDARY_BUTTON, rounded};

/// The node the picker is drawn into, between the card's lines and its buttons.
#[derive(Component, Debug, Clone, Copy)]
pub struct PresencePicker;

/// One choice's button on the picker.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresenceButton(pub PresenceChoice);

const HEADING: &str = "Your presence";

fn font(size: f32) -> TextFont {
    TextFont {
        font: FontSource::sans_serif(),
        font_size: FontSize::Px(size),
        ..default()
    }
}

fn picker_button(choice: PresenceChoice, chosen: bool) -> impl Bundle {
    (
        Button,
        PresenceButton(choice),
        rounded(
            Node {
                padding: UiRect::axes(px(22), px(12)),
                ..default()
            },
            14.0,
        ),
        BackgroundColor(if chosen {
            PRIMARY_BUTTON
        } else {
            SECONDARY_BUTTON
        }),
        children![(Text::new(choice.picker_label(chosen)), font(26.0))],
    )
}

/// Redraw the picker when the card or one's own presence changed: filled on one's own card,
/// empty on anyone else's.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn show_picker(
    mut commands: Commands,
    mut shown: ShownProfile,
    mine: Res<MyPresenceShown>,
    holders: Query<Entity, With<PresencePicker>>,
) {
    let card_changed = shown.changed();
    if !card_changed && !mine.is_changed() {
        return;
    }
    let is_me = shown.card().is_some_and(|card| card.is_me);
    let presence = &mine.presence;
    for holder in &holders {
        let mut holder = commands.entity(holder);
        holder.despawn_children();
        if !is_me {
            continue;
        }
        holder.with_children(|picker| {
            picker.spawn((Text::new(HEADING), font(26.0), TextColor(MUTED_TEXT)));
            picker
                .spawn(Node {
                    column_gap: px(12),
                    row_gap: px(12),
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::Center,
                    ..default()
                })
                .with_children(|row| {
                    for choice in PresenceChoice::ALL {
                        row.spawn(picker_button(choice, choice == presence.choice))
                            .observe(
                                move |_: On<Activate>,
                                      mut picks: MessageWriter<SetPresenceRequested>| {
                                    picks.write(SetPresenceRequested(choice));
                                },
                            );
                    }
                });
            if let Some(note) = presence.note() {
                picker.spawn((
                    Text::new(note),
                    font(24.0),
                    TextColor(MUTED_TEXT),
                    Node {
                        max_width: px(860),
                        ..default()
                    },
                ));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use photon_api::UserId;
    use photon_api::frontend::{Frontend, ProfileView};
    use photon_api::profiles::{MyPresenceVm, ProfileCardVm};

    use super::*;
    use crate::frontend::BevyFrontend;

    fn card(user: &str, is_me: bool) -> ProfileCardVm {
        ProfileCardVm {
            loading: false,
            ..ProfileCardVm::opening(UserId::new(user), None, is_me)
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_message::<SetPresenceRequested>()
            .init_resource::<BevyFrontend>()
            .init_resource::<MyPresenceShown>()
            .add_systems(Update, show_picker);
        app.world_mut().spawn(PresencePicker);
        app
    }

    fn show(app: &mut App, card: &ProfileCardVm) {
        app.world_mut()
            .resource_mut::<BevyFrontend>()
            .profile()
            .show_profile(Some(card));
        app.update();
    }

    fn buttons(app: &mut App) -> Vec<PresenceChoice> {
        let mut query = app.world_mut().query::<&PresenceButton>();
        query.iter(app.world()).map(|button| button.0).collect()
    }

    fn texts(app: &mut App) -> Vec<String> {
        let mut query = app.world_mut().query::<&Text>();
        query.iter(app.world()).map(|text| text.0.clone()).collect()
    }

    #[test]
    fn my_card_offers_each_choice_and_marks_mine() {
        let mut app = app();
        app.world_mut().resource_mut::<MyPresenceShown>().presence = MyPresenceVm {
            choice: PresenceChoice::Away,
            ..MyPresenceVm::default()
        };

        show(&mut app, &card("@me:example.org", true));

        assert_eq!(buttons(&mut app).len(), PresenceChoice::ALL.len());
        let texts = texts(&mut app);
        assert!(texts.iter().any(|text| text == "✓ Away"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Online"), "{texts:?}");
        assert!(texts.iter().any(|text| text == HEADING), "{texts:?}");
    }

    #[test]
    fn a_new_presence_redraws_the_picker_with_its_note() {
        let mut app = app();
        show(&mut app, &card("@me:example.org", true));

        app.world_mut().resource_mut::<MyPresenceShown>().presence = MyPresenceVm {
            choice: PresenceChoice::DoNotDisturb,
            busy_unsupported: true,
            ..MyPresenceVm::default()
        };
        app.update();

        let texts = texts(&mut app);
        assert!(
            texts.iter().any(|text| text == "✓ Do not disturb"),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|text| text.contains("no Do Not Disturb")),
            "{texts:?}"
        );
    }

    #[test]
    fn someone_elses_card_has_no_picker() {
        let mut app = app();
        show(&mut app, &card("@me:example.org", true));

        show(&mut app, &card("@bob:example.org", false));

        assert!(buttons(&mut app).is_empty());
        assert!(!texts(&mut app).iter().any(|text| text == HEADING));
    }
}
