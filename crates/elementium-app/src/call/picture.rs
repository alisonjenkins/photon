//! How a video tile's picture reaches the GPU: as the decoder made it.
//!
//! An I420 picture is uploaded as its own buffer, untouched, in one single-channel texture,
//! and [`TileMaterial`]'s shader converts it to RGB while drawing. That replaces a CPU
//! colour conversion per frame and uploads 1.5 bytes per pixel instead of 4. RGBA pictures
//! (from sources that only have RGBA) are uploaded as an ordinary sRGB texture, and the same
//! material draws both.
//!
//! The core checks everything a remote sender controls (size, strides, buffer length) before
//! it lends a picture; [`pack`] lays the checked planes out for the shader.

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use photon_api::frames::{LentPicture, PixelFormat};

/// The material a tile's quad is drawn with.
pub type TileMaterial = ExtendedMaterial<StandardMaterial, TilePicture>;

/// Where the shader is embedded.
const SHADER: &str = "embedded://elementium_app/call/picture.wesl";

/// The widest or tallest texture a tile asks for. Every desktop GPU wgpu supports takes
/// 8192; a picture that would need more is dropped rather than allowed to fail texture
/// creation on the render thread.
pub const MAX_TEXTURE_SIDE: u32 = 8192;

/// How the uploaded bytes are laid out, as the shader reads them.
#[derive(ShaderType, Debug, Clone, Copy, PartialEq, Eq, Default, Reflect)]
pub struct PictureLayout {
    pub width: u32,
    pub height: u32,
    /// Bytes per Y row, which is also the texture's width.
    pub y_stride: u32,
    pub uv_stride: u32,
    /// Offset of the U plane in the buffer.
    pub u_offset: u32,
    pub v_offset: u32,
    /// The texture's height.
    pub rows: u32,
    /// 0 for RGBA, 1 for I420.
    pub format: u32,
    /// 1 to draw the picture flipped left to right (the local camera preview).
    pub mirror: u32,
    // Uniforms are 16-byte aligned on WebGL2.
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

impl PictureLayout {
    const RGBA: u32 = 0;
    const I420: u32 = 1;

    #[must_use]
    pub const fn is_i420(&self) -> bool {
        self.format == Self::I420
    }

    /// The same layout, drawn mirrored or not.
    #[must_use]
    pub const fn mirrored(mut self, mirror: bool) -> Self {
        self.mirror = if mirror { 1 } else { 0 };
        self
    }
}

/// The part of [`TileMaterial`] that carries the picture.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TilePicture {
    #[uniform(100)]
    pub layout: PictureLayout,
    #[texture(101)]
    #[sampler(102)]
    pub pixels: Handle<Image>,
    /// The part of the picture the quad shows: its left, top, width and height, from 0 to 1
    /// across the picture. [`WHOLE_PICTURE`] unless a share is zoomed in.
    #[uniform(103)]
    pub view: Vec4,
}

/// A [`TilePicture::view`] of all of the picture.
pub const WHOLE_PICTURE: Vec4 = Vec4::new(0.0, 0.0, 1.0, 1.0);

impl Default for TilePicture {
    fn default() -> Self {
        Self {
            layout: PictureLayout::default(),
            pixels: Handle::default(),
            view: WHOLE_PICTURE,
        }
    }
}

/// A [`TilePicture::view`] of the part of the picture in `rect`, from 0 to 1 across it.
#[must_use]
pub fn view_of(rect: Rect) -> Vec4 {
    rect.min.extend(rect.width()).extend(rect.height())
}

impl MaterialExtension for TilePicture {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
}

/// Registers the material. Where the render plugins are present it gets its pipeline and
/// shader; in a headless app it is only an asset type, so tiles still work in tests.
pub fn add_material(app: &mut App) {
    if app.is_plugin_added::<MaterialPlugin<StandardMaterial>>() {
        bevy::asset::embedded_asset!(app, "picture.wesl");
        app.add_plugins(MaterialPlugin::<TileMaterial>::default());
    } else if !app.world().contains_resource::<Assets<TileMaterial>>() {
        app.init_asset::<TileMaterial>();
    }
}

/// A picture ready to go into a tile's image.
#[derive(Debug)]
pub struct Upload {
    pub layout: PictureLayout,
    pub format: TextureFormat,
    /// Texture size.
    pub extent: UVec2,
    pub data: Vec<u8>,
}

/// Where an I420 buffer's planes sit, and the texture that holds it.
struct I420Geometry {
    u_offset: u32,
    v_offset: u32,
    /// Texture height in rows of `stride`.
    rows: u32,
    texture_bytes: u32,
}

/// Plane offsets and texture size, or `None` when any of them would not fit in 32 bits.
fn i420_geometry(stride: u32, uv_stride: u32, height: u32) -> Option<I420Geometry> {
    let chroma = uv_stride.checked_mul(height.div_ceil(2))?;
    let u_offset = stride.checked_mul(height)?;
    let v_offset = u_offset.checked_add(chroma)?;
    let end = v_offset.checked_add(chroma)?;
    if stride == 0 {
        return None;
    }
    let rows = end.div_ceil(stride);
    let texture_bytes = rows.checked_mul(stride)?;
    Some(I420Geometry {
        u_offset,
        v_offset,
        rows,
        texture_bytes,
    })
}

/// Why a lent picture could not be packed for its tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unpackable {
    #[error("the tile shader does not draw {0:?} pictures")]
    Format(PixelFormat),
    #[error("the picture's planes need a texture taller than {MAX_TEXTURE_SIDE} rows")]
    TooTall,
    #[error("the picture lends {0} planes where its format has a different number")]
    Planes(usize),
}

/// Copy a lent picture into the bytes and layout its tile uploads.
///
/// The core has checked the picture's geometry; this only lays it out. An I420 picture keeps
/// its strides and its planes back to back, in one single-channel texture of luma-stride rows,
/// as the shader reads it.
///
/// # Errors
///
/// [`Unpackable`] for a format the shader does not draw, or planes that stacked in rows of the
/// luma stride would need a texture taller than [`MAX_TEXTURE_SIDE`].
pub fn pack(picture: &LentPicture<'_>) -> Result<Upload, Unpackable> {
    let (width, height) = (picture.width(), picture.height());
    match (picture.format(), picture.planes()) {
        (PixelFormat::Rgba, [pixels]) => Ok(Upload {
            layout: rgba_layout(width, height),
            format: RGBA_FORMAT,
            extent: UVec2::new(width, height),
            data: pixels.data.to_vec(),
        }),
        (PixelFormat::I420, [y, u, v]) => {
            let stride = u32::try_from(y.stride).map_err(|_| Unpackable::TooTall)?;
            let uv_stride = u32::try_from(u.stride).map_err(|_| Unpackable::TooTall)?;
            let geometry = i420_geometry(stride, uv_stride, height).ok_or(Unpackable::TooTall)?;
            if geometry.rows > MAX_TEXTURE_SIDE {
                return Err(Unpackable::TooTall);
            }
            let texture_bytes =
                usize::try_from(geometry.texture_bytes).map_err(|_| Unpackable::TooTall)?;
            let mut data = Vec::with_capacity(texture_bytes);
            for plane in [y, u, v] {
                data.extend_from_slice(plane.data);
            }
            // The texture is whole rows of the stride: a buffer that ends mid-row grows by
            // less than one row.
            data.resize(texture_bytes, 0);
            Ok(Upload {
                layout: PictureLayout {
                    width,
                    height,
                    y_stride: stride,
                    uv_stride,
                    u_offset: geometry.u_offset,
                    v_offset: geometry.v_offset,
                    rows: geometry.rows,
                    format: PictureLayout::I420,
                    ..default()
                },
                format: TextureFormat::R8Unorm,
                extent: UVec2::new(stride, geometry.rows),
                data,
            })
        }
        (PixelFormat::Nv12, _) => Err(Unpackable::Format(PixelFormat::Nv12)),
        (_, planes) => Err(Unpackable::Planes(planes.len())),
    }
}

/// The texture format of an RGBA picture: what the GPU path converts to as well.
pub const RGBA_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// The layout of a `width` x `height` RGBA picture filling its texture.
#[must_use]
pub fn rgba_layout(width: u32, height: u32) -> PictureLayout {
    PictureLayout {
        width,
        height,
        y_stride: width,
        rows: height,
        format: PictureLayout::RGBA,
        ..default()
    }
}

/// A new black image for a converted GPU picture of `extent` to be copied into.
///
/// It carries bytes, unlike an uninitialised image: Bevy skips re-extracting an image with
/// none that last had some, so a tile switching from pictures would keep its old texture.
/// The bytes are sent once per size; the pictures arrive by GPU copy.
#[must_use]
pub fn gpu_image(extent: UVec2) -> Image {
    // The importer caps each side at the device's texture limit, so this cannot overflow.
    let bytes = u64::from(extent.x)
        .checked_mul(u64::from(extent.y))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .unwrap_or(0);
    image(Upload {
        layout: rgba_layout(extent.x, extent.y),
        format: RGBA_FORMAT,
        extent,
        data: vec![0; bytes],
    })
}

/// A one-pixel picture of one colour, for a tile with nothing to show yet.
#[must_use]
pub fn solid(rgba: [u8; 4]) -> Upload {
    Upload {
        layout: rgba_layout(1, 1),
        format: RGBA_FORMAT,
        extent: UVec2::ONE,
        data: rgba.to_vec(),
    }
}

/// A new image holding `upload`.
#[must_use]
pub fn image(upload: Upload) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: upload.extent.x,
            height: upload.extent.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        upload.data,
        upload.format,
        // Render world only: Bevy then moves each frame's bytes into the texture it
        // already has. With the default (main world too) it clones the whole frame on every
        // extract, and keeps a second copy resident. Nothing reads a tile's pixels on the CPU.
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image
}

/// Put `upload` in `image`, reusing its texture when the shape is unchanged.
pub fn replace(image: &mut Image, upload: Upload) {
    let same = image.texture_descriptor.format == upload.format
        && image.width() == upload.extent.x
        && image.height() == upload.extent.y;
    if same {
        image.data = Some(upload.data);
    } else {
        *image = self::image(upload);
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "tests build small fixed pictures"
)]
mod tests {
    use elementium_types::{I420Frame, VideoFrame, VideoPicture};
    use photon_api::frames::{FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal, VideoTrack};
    use photon_api::ids::{DeviceId, UserId};

    use super::*;

    /// Packs what the core lends it, as a tile would.
    #[derive(Default)]
    struct Packer(Option<Result<Upload, Unpackable>>);

    impl FrameSink for Packer {
        type Gpu = ();

        fn show_picture(&mut self, _: &FrameTarget, picture: LentPicture<'_>) {
            self.0 = Some(pack(&picture));
        }

        fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
            GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
        }

        fn clear(&mut self, _: &FrameTarget) {}
    }

    fn packed(picture: &VideoPicture) -> Result<Upload, Unpackable> {
        let target = FrameTarget {
            user: UserId::new("@a:example.org"),
            device: DeviceId::new("DEVICE"),
            track: VideoTrack::Camera,
        };
        let mut packer = Packer::default();
        photon_core::call::frames::show(&mut packer, &target, picture).unwrap();
        packer.0.unwrap()
    }

    fn i420_frame(width: u32, height: u32, y_stride: usize, uv_stride: usize) -> I420Frame {
        let h = usize::try_from(height).unwrap();
        let len = y_stride * h + uv_stride * h.div_ceil(2) * 2;
        let data = (0..len).map(|i| u8::try_from(i % 251).unwrap()).collect();
        I420Frame::from_padded(width, height, data, y_stride, uv_stride, 7).unwrap()
    }

    #[test]
    fn an_i420_picture_keeps_its_planes_back_to_back() {
        let frame = i420_frame(64, 48, 64, 32);
        let planes = [frame.y(), frame.u(), frame.v()].concat();
        let upload = packed(&VideoPicture::I420(frame)).unwrap();
        assert_eq!(
            upload.data, planes,
            "the shader reads the decoder's own layout"
        );
        assert_eq!(upload.format, TextureFormat::R8Unorm);
        assert_eq!(upload.extent, UVec2::new(64, 72));
        assert_eq!(upload.layout.u_offset, 64 * 48);
        assert_eq!(upload.layout.v_offset, 64 * 48 + 32 * 24);
        assert!(upload.layout.is_i420());
    }

    #[test]
    fn padded_strides_are_kept_for_the_shader() {
        let upload = packed(&VideoPicture::I420(i420_frame(60, 30, 64, 40))).unwrap();
        assert_eq!(upload.layout.y_stride, 64);
        assert_eq!(upload.layout.uv_stride, 40);
        assert_eq!(upload.extent.x, 64);
        assert_eq!(
            upload.data.len(),
            64 * usize::try_from(upload.extent.y).unwrap()
        );
    }

    #[test]
    fn an_odd_sized_picture_fills_whole_texture_rows() {
        let upload = packed(&VideoPicture::I420(i420_frame(33, 17, 33, 17))).unwrap();
        // 33*17 luma + 2 * 17*9 chroma = 867 bytes, so 27 rows of 33.
        assert_eq!(upload.extent, UVec2::new(33, 27));
        assert_eq!(upload.data.len(), 33 * 27);
    }

    #[test]
    fn an_rgba_picture_is_one_srgb_texture() {
        let pixels: Vec<u8> = (0..64).collect();
        let frame = VideoFrame {
            width: 4,
            height: 4,
            data: pixels.clone(),
            timestamp_us: 0,
        };
        let upload = packed(&VideoPicture::Rgba(frame)).unwrap();
        assert_eq!(upload.data, pixels);
        assert_eq!(upload.format, TextureFormat::Rgba8UnormSrgb);
        assert_eq!(upload.extent, UVec2::new(4, 4));
        assert!(!upload.layout.is_i420());
    }

    #[test]
    fn a_same_shaped_picture_reuses_the_texture() {
        let mut shown = image(packed(&VideoPicture::I420(i420_frame(64, 48, 64, 32))).unwrap());
        let next = packed(&VideoPicture::I420(i420_frame(64, 48, 64, 32))).unwrap();
        let bytes = next.data.as_ptr();
        replace(&mut shown, next);
        assert_eq!(shown.data.as_ref().unwrap().as_ptr(), bytes);
        let bigger = packed(&VideoPicture::I420(i420_frame(128, 96, 128, 64))).unwrap();
        replace(&mut shown, bigger);
        assert_eq!(shown.width(), 128);
    }
}
