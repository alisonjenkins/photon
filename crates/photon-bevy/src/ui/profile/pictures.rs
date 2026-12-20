//! The open card's picture and banner.
//!
//! When the card changes, [`CardPictures`] asks the core for the person's picture (a small
//! square) and their banner (shrunk like a message's picture), and lets the old ones go. Once
//! the core has decoded one it becomes a texture, and the card's [`CardAvatar`] and
//! [`CardBanner`] nodes show it. A card without one, or whose picture could not be read,
//! leaves no space for it.

use bevy::prelude::*;
use photon_api::media::PictureSize;

use crate::client_bridge::{BridgeSet, ClientHandle};
use crate::frontend::ShownProfile;
use crate::runtime::AsyncBridge;
use crate::ui::media::{MediaState, Requested, request, settled};

/// One of the card's pictures: what it is, and how far it got.
struct Wanted {
    key: String,
    requested: Requested,
    state: MediaState,
}

/// The open card's picture and banner, by their `mxc://` URIs.
#[derive(Resource, Default)]
pub struct CardPictures {
    avatar: Option<Wanted>,
    banner: Option<Wanted>,
}

impl CardPictures {
    /// Where the card's picture is, or `None` when the card has none.
    #[must_use]
    pub fn avatar(&self) -> Option<&MediaState> {
        self.avatar.as_ref().map(|wanted| &wanted.state)
    }

    /// Where the card's banner is, or `None` when the card has none.
    #[must_use]
    pub fn banner(&self) -> Option<&MediaState> {
        self.banner.as_ref().map(|wanted| &wanted.state)
    }
}

/// The node the card's picture is drawn in.
#[derive(Component, Debug, Clone, Copy)]
pub struct CardAvatar;

/// The node the card's banner is drawn in.
#[derive(Component, Debug, Clone, Copy)]
pub struct CardBanner;

/// Fetching the open card's pictures. Needs `Assets<Image>` to finish them.
#[derive(Debug, Default, Clone, Copy)]
pub struct CardPicturesPlugin;

impl Plugin for CardPicturesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CardPictures>().add_systems(
            Update,
            (
                request_shown,
                finish_loading.run_if(resource_exists::<Assets<Image>>),
                show_ready,
            )
                .chain()
                .after(BridgeSet),
        );
    }
}

/// Keep `held` when it is still `key`; otherwise ask for `key` at `size`, or drop it.
fn follow(
    held: &mut Option<Wanted>,
    key: Option<&str>,
    size: PictureSize,
    client: &ClientHandle,
    bridge: &AsyncBridge,
) -> bool {
    if held.as_ref().map(|wanted| wanted.key.as_str()) == key {
        return false;
    }
    *held = key.map(|key| Wanted {
        key: key.to_owned(),
        requested: request(client, bridge, key, size),
        state: MediaState::Loading,
    });
    true
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn request_shown(
    mut shown: ShownProfile,
    mut pictures: ResMut<CardPictures>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    if !shown.changed() {
        return;
    }
    let card = shown.card();
    let avatar = card.and_then(|card| card.avatar.as_deref());
    let banner = card.and_then(|card| card.banner.as_deref());
    // Through `bypass_change_detection`, so an unchanged card does not redraw the pictures.
    let held = pictures.bypass_change_detection();
    let avatar_changed = follow(
        &mut held.avatar,
        avatar,
        PictureSize::Avatar,
        &client,
        &bridge,
    );
    let banner_changed = follow(
        &mut held.banner,
        banner,
        PictureSize::Thumbnail,
        &client,
        &bridge,
    );
    if avatar_changed || banner_changed {
        pictures.set_changed();
    }
}

/// Turn a settled request into its texture.
fn finish(wanted: Option<&mut Wanted>, images: &mut Assets<Image>) -> bool {
    let Some(wanted) = wanted else {
        return false;
    };
    if wanted.state != MediaState::Loading {
        return false;
    }
    let Some(state) = settled(&wanted.requested, images) else {
        return false;
    };
    wanted.state = state;
    true
}

fn finish_loading(mut pictures: ResMut<CardPictures>, mut images: ResMut<Assets<Image>>) {
    let held = pictures.bypass_change_detection();
    let avatar = finish(held.avatar.as_mut(), &mut images);
    let banner = finish(held.banner.as_mut(), &mut images);
    if avatar || banner {
        pictures.set_changed();
    }
}

const fn ready(state: Option<&MediaState>) -> Option<&Handle<Image>> {
    match state {
        Some(MediaState::Ready(handle)) => Some(handle),
        _ => None,
    }
}

/// Show `handle` in `node`, or take the node out of the layout when there is none.
fn draw(commands: &mut Commands, entity: Entity, node: &mut Node, handle: Option<&Handle<Image>>) {
    if let Some(handle) = handle {
        node.display = Display::Flex;
        commands
            .entity(entity)
            .insert(ImageNode::new(handle.clone()));
    } else {
        node.display = Display::None;
        commands.entity(entity).remove::<ImageNode>();
    }
}

/// A picture node: its entity and layout.
type PictureNode = (Entity, &'static mut Node);
type AvatarOnly = (With<CardAvatar>, Without<CardBanner>);
type BannerOnly = (With<CardBanner>, Without<CardAvatar>);

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_ready(
    mut commands: Commands,
    pictures: Res<CardPictures>,
    mut avatars: Query<PictureNode, AvatarOnly>,
    mut banners: Query<PictureNode, BannerOnly>,
) {
    if !pictures.is_changed() {
        return;
    }
    for (entity, mut node) in &mut avatars {
        draw(&mut commands, entity, &mut node, ready(pictures.avatar()));
    }
    for (entity, mut node) in &mut banners {
        draw(&mut commands, entity, &mut node, ready(pictures.banner()));
    }
}
