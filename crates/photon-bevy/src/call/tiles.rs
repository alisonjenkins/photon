//! Video tiles: one per participant video track, local preview included (T109).
//!
//! The frame path is the one the T012 spike measured. The decoder, on its own thread, puts
//! each decoded picture (I420, as it decoded it) in the track's [`FrameSlot`], replacing a
//! picture nobody took. A system on the main thread has the core's [`FramePump`] take the
//! newest one, if any, check it and lend it to the call view's frame sink, which copies it
//! into the tile's `Image`; the renderer uploads that, and the tile's material converts it to RGB on the GPU
//! (see [`super::picture`]). Nothing queues, so a render thread that falls behind skips
//! frames, and the render thread only ever waits for a pointer swap.
//!
//! [`TileRoster`] says which tracks have a tile; [`sync_tiles`] spawns and despawns tile
//! entities to match, and [`upload_frames`] feeds them. The scene places a tile's mesh and
//! binds [`VideoTile::image`] to its material.

use bevy::prelude::*;
use elementium_platform::call_media::{FrameSlot, ParticipantId, TrackId, TrackKind};
use photon_api::Frontend;
use photon_api::frames::FrameTarget;
use photon_api::frontend::CallView;
use photon_core::call::pump::FramePump;

use super::picture::{self, PictureLayout};
use super::tile_frames::Staged;
use crate::frontend::BevyFrontend;

/// What a tile shows before its first frame arrives.
const PLACEHOLDER_RGBA: [u8; 4] = [0, 0, 0, 255];

pub use photon_core::call::tiles::{TileTrack, tracks_of};

/// The tracks that have a tile, local preview first.
#[derive(Resource, Debug, Default)]
pub struct TileRoster(Vec<TileTrack>);

/// The core's frame pump, following [`TileRoster`].
#[derive(Resource, Debug, Default)]
pub struct TilePump {
    pump: FramePump,
    /// Counts roster changes, for the pump's revision.
    roster_changes: u64,
}

impl TileRoster {
    /// Replace the roster. Bevy sees the resource as changed only when this runs, so call it
    /// when the session's tracks change, not every frame.
    pub fn set(&mut self, tracks: Vec<TileTrack>) {
        self.0 = tracks;
    }

    #[must_use]
    pub fn tracks(&self) -> &[TileTrack] {
        &self.0
    }

    /// Whether `tracks` is the roster already: same tracks, in order, on the same slots.
    #[must_use]
    pub fn matches(&self, tracks: &[TileTrack]) -> bool {
        self.0.len() == tracks.len()
            && self.0.iter().zip(tracks).all(|(a, b)| {
                a.track_id == b.track_id
                    && a.kind == b.kind
                    && a.participant == b.participant
                    && a.slot.is_same_slot(&b.slot)
            })
    }
}

/// One tile. The entity exists exactly as long as its track is in the roster.
#[derive(Component, Debug)]
pub struct VideoTile {
    pub track_id: TrackId,
    pub kind: TrackKind,
    pub participant: Option<ParticipantId>,
    /// Where the core lends this tile's pictures.
    pub target: FrameTarget,
    /// The picture's bytes, laid out as [`VideoTile::layout`] says. Draw it with
    /// [`super::picture::TileMaterial`]; it is not an RGB image.
    pub image: Handle<Image>,
    /// How the bytes in `image` are laid out, for the material.
    pub layout: PictureLayout,
    slot: FrameSlot,
    /// Frames put in the image so far.
    pub frames_shown: u64,
    /// The size of the converted GPU picture `image` is laid out for, while the tile shows
    /// GPU pictures.
    gpu_extent: Option<UVec2>,
}

impl VideoTile {
    /// The picture's size in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        UVec2::new(self.layout.width, self.layout.height)
    }

    /// Width over height, or 1 before the first picture.
    #[must_use]
    pub fn aspect(&self) -> f32 {
        let size = self.size().as_vec2();
        if size.x > 0.0 && size.y > 0.0 {
            size.x / size.y
        } else {
            1.0
        }
    }
}

/// Spawn a tile for each roster track without one and despawn tiles whose track left.
// Bevy system parameters are passed by value; the scheduler fixes that signature.
#[allow(clippy::needless_pass_by_value)]
pub fn sync_tiles(
    roster: Res<TileRoster>,
    mut tiles: Query<(Entity, &mut VideoTile)>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
) {
    if !roster.is_changed() {
        return;
    }
    for (entity, tile) in &tiles {
        if !roster.tracks().iter().any(|t| t.track_id == tile.track_id) {
            let counts = tile.slot.frame_counts();
            tracing::info!(
                track_id = ?tile.track_id,
                frames_shown = tile.frames_shown,
                frames_imported_gpu = counts.imported_gpu,
                frames_cpu_copied = counts.cpu_copied,
                "video tile removed"
            );
            commands.entity(entity).despawn();
        }
    }
    for track in roster.tracks() {
        // A reconnect can hand out the same track id with a new slot; the old one is dead.
        if let Some((_, mut tile)) = tiles
            .iter_mut()
            .find(|(_, tile)| tile.track_id == track.track_id)
        {
            if !tile.slot.is_same_slot(&track.slot) {
                tile.slot = track.slot.clone();
            }
            continue;
        }
        tracing::info!(
            track_id = ?track.track_id,
            kind = ?track.kind,
            local = track.participant.is_none(),
            "video tile added"
        );
        let shown = picture::solid(PLACEHOLDER_RGBA);
        let layout = shown.layout;
        commands.spawn(VideoTile {
            track_id: track.track_id.clone(),
            kind: track.kind,
            participant: track.participant.clone(),
            target: track.target.clone(),
            image: images.add(picture::image(shown)),
            layout,
            slot: track.slot.clone(),
            frames_shown: 0,
            gpu_extent: None,
        });
    }
}

/// Put each tile's newest picture in its image.
///
/// The core's [`FramePump`] lends each roster track's waiting frame to the call view's sink.
/// A picture the core rejects (malformed, too large, still compressed) is dropped and logged;
/// the tile keeps its last picture. A GPU frame the GUI refuses turns its track to pictures,
/// through the slot. A track that left the roster has its waiting frame dropped, so it cannot
/// flash on the tile if the track comes back.
// Bevy system parameters are passed by value; the scheduler fixes that signature.
#[allow(clippy::needless_pass_by_value)]
pub fn upload_frames(
    roster: Res<TileRoster>,
    mut pump: ResMut<TilePump>,
    mut tiles: Query<&mut VideoTile>,
    mut frontend: ResMut<BevyFrontend>,
    mut images: ResMut<Assets<Image>>,
    #[cfg(target_os = "linux")] mut copies: ResMut<gpu_copy::GpuTileCopies>,
) {
    let call = frontend.call();
    let pump = &mut *pump;
    if roster.is_changed() {
        pump.roster_changes = pump.roster_changes.wrapping_add(1);
        pump.pump
            .follow(pump.roster_changes, roster.tracks().to_vec(), call.frames());
    }
    pump.pump.show(call.frames());
    for mut tile in &mut tiles {
        let Some(staged) = call.tile_frames().take(&tile.target) else {
            continue;
        };
        let layout = match staged {
            Staged::Pixels(upload) => {
                let Some(mut image) = images.get_mut(&tile.image) else {
                    continue;
                };
                let layout = upload.layout;
                picture::replace(&mut image, upload);
                tile.gpu_extent = None;
                layout
            }
            #[cfg(target_os = "linux")]
            Staged::Gpu(gpu) => {
                // Touch the image only when its size changes: a changed image is extracted
                // again, and the copy below would land in a texture about to be replaced.
                let extent = UVec2::new(gpu.width, gpu.height);
                if tile.gpu_extent != Some(extent) {
                    let Some(mut image) = images.get_mut(&tile.image) else {
                        continue;
                    };
                    *image = picture::gpu_image(extent);
                    tile.gpu_extent = Some(extent);
                }
                let layout = picture::rgba_layout(gpu.width, gpu.height);
                copies.push(tile.image.id(), gpu);
                layout
            }
        };
        if tile.layout != layout {
            tile.layout = layout;
        }
        tile.frames_shown = tile.frames_shown.saturating_add(1);
    }
}

/// Tell each tile's decoder whether its pictures can be seen.
///
/// A decoder that only feeds a tile (the sharer's own OBS preview) can then rest while the
/// window is hidden or the tile is not shown. Runs every update; a hidden window still updates now and then, and each picture a
/// resting decoder still puts wakes one.
pub fn report_watched(tiles: Query<(&VideoTile, Option<&InheritedVisibility>)>) {
    let window_shown = bevy::winit::any_window_shown();
    for (tile, visibility) in &tiles {
        tile.slot.set_watched(watched(window_shown, visibility));
    }
}

/// A tile's pictures can be seen when the window is shown and the tile is not hidden. A tile
/// not yet placed in the scene has no visibility of its own and counts as seen.
fn watched(window_shown: bool, visibility: Option<&InheritedVisibility>) -> bool {
    window_shown && visibility.is_none_or(|visibility| visibility.get())
}

/// Keeps tiles in step with [`TileRoster`] and feeds them frames. Needs `Assets<Image>`, so
/// the app adds the asset plugins first.
pub struct TilesPlugin;

impl Plugin for TilesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TileRoster>()
            .init_resource::<TilePump>()
            .init_resource::<BevyFrontend>();
        #[cfg(target_os = "linux")]
        app.init_resource::<gpu_copy::GpuTileCopies>()
            .add_systems(Update, gpu_copy::connect_tile_gpu.before(upload_frames));
        app.add_systems(Update, (sync_tiles, upload_frames, report_watched).chain());
    }

    #[cfg(target_os = "linux")]
    fn finish(&self, app: &mut App) {
        gpu_copy::add_render_copy(app);
    }
}

/// Tiles fed GPU pictures: the renderer's device handed to [`super::tile_frames::TileFrames`],
/// and each converted picture copied into its tile's image on the render world.
#[cfg(target_os = "linux")]
pub mod gpu_copy {
    use bevy::prelude::*;
    use bevy::render::render_asset::RenderAssets;
    use bevy::render::renderer::{RenderAdapterInfo, RenderDevice, RenderQueue};
    use bevy::render::texture::GpuImage;
    use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems};

    use photon_api::Frontend;

    use crate::frontend::BevyFrontend;
    use photon_gpu_import::{GpuPicture, decoder_gpu};

    /// Converted pictures waiting to be copied into tile images, newest per image.
    #[derive(Resource, Debug, Default)]
    pub struct GpuTileCopies(Vec<(AssetId<Image>, GpuPicture)>);

    impl GpuTileCopies {
        pub fn push(&mut self, image: AssetId<Image>, picture: GpuPicture) {
            match self.0.iter_mut().find(|(kept, _)| *kept == image) {
                Some((_, waiting)) => *waiting = picture,
                None => self.0.push((image, picture)),
            }
        }
    }

    /// Hand the renderer's device to the call's frame sink, once. Without a renderer
    /// (headless) the sink stays unconnected and drops GPU frames as not ready.
    // Bevy system parameters are passed by value; the scheduler fixes that signature.
    #[allow(clippy::needless_pass_by_value)]
    pub fn connect_tile_gpu(
        mut frontend: ResMut<BevyFrontend>,
        device: Option<Res<RenderDevice>>,
        queue: Option<Res<RenderQueue>>,
        adapter: Option<Res<RenderAdapterInfo>>,
    ) {
        let (Some(device), Some(queue), Some(adapter)) = (device, queue, adapter) else {
            return;
        };
        let frames = frontend.call().tile_frames();
        if frames.gpu_connected() {
            return;
        }
        frames.connect_gpu(
            device.wgpu_device().clone(),
            wgpu::Queue::clone(&queue),
            &adapter,
            decoder_gpu(),
        );
    }

    pub(super) fn add_render_copy(app: &mut App) {
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render
            .init_resource::<GpuTileCopies>()
            .add_systems(ExtractSchedule, extract_copies)
            .add_systems(
                Render,
                copy_into_images.in_set(RenderSystems::PrepareResources),
            );
    }

    fn extract_copies(mut main: ResMut<MainWorld>, mut copies: ResMut<GpuTileCopies>) {
        if let Some(mut waiting) = main.get_resource_mut::<GpuTileCopies>() {
            for (image, picture) in waiting.0.drain(..) {
                copies.push(image, picture);
            }
        }
    }

    /// Copy each waiting picture into its tile's texture. The image was resized on the same
    /// update the picture was staged, so its texture is ready; one that is not (the tile
    /// went back to pictures) gets nothing.
    // Bevy system parameters are passed by value; the scheduler fixes that signature.
    #[allow(clippy::needless_pass_by_value)]
    fn copy_into_images(
        mut copies: ResMut<GpuTileCopies>,
        images: Res<RenderAssets<GpuImage>>,
        device: Res<RenderDevice>,
        queue: Res<RenderQueue>,
        mut warned: Local<Vec<AssetId<Image>>>,
    ) {
        if copies.0.is_empty() {
            return;
        }
        let _span = tracing::trace_span!("call_tile_copy", pictures = copies.0.len()).entered();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("call tile copy"),
        });
        let mut count = 0usize;
        for (id, picture) in copies.0.drain(..) {
            let Some(image) = images.get(id) else {
                continue;
            };
            let size = picture.texture.size();
            if image.texture.size() != size || image.texture.format() != picture.texture.format() {
                // Once per image: a tile left showing black would otherwise go unexplained.
                if !warned.contains(&id) {
                    warned.push(id);
                    tracing::warn!(
                        ?id,
                        picture = ?(size, picture.texture.format()),
                        image = ?(image.texture.size(), image.texture.format()),
                        "dropped a converted picture that does not fit its tile image"
                    );
                }
                continue;
            }
            encoder.copy_texture_to_texture(
                picture.texture.as_image_copy(),
                image.texture.as_image_copy(),
                size,
            );
            count = count.saturating_add(1);
        }
        if count > 0 {
            queue.submit([encoder.finish()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::InheritedVisibility;

    use super::watched;

    #[test]
    fn a_tile_is_watched_only_while_the_window_is_shown_and_the_tile_is_visible() {
        assert!(
            watched(true, None),
            "a tile not yet in the scene counts as seen"
        );
        assert!(watched(true, Some(&InheritedVisibility::VISIBLE)));
        assert!(!watched(true, Some(&InheritedVisibility::HIDDEN)));
        assert!(!watched(false, None), "a hidden window shows nothing");
        assert!(!watched(false, Some(&InheritedVisibility::VISIBLE)));
    }
}
