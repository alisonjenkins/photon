//! The still night sky behind the floating islands (spec 017, T091).
//!
//! One full-size quad through iced's shader widget; `backdrop.wgsl` draws the sky from each
//! pixel's position, so there is no texture to keep and nothing to animate. iced draws it only
//! when the window redraws for some other reason, so an idle window costs nothing.

use iced::ContentFit;
use iced::Element;
use iced::Widget as _;
use iced::widget::Space;
use iced::widget::image;
use iced::widget::image::Handle;
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::widget::{Shader, shader as shader_widget};
use iced::{Fill, Rectangle, mouse, wgpu};

/// The sky's WGSL source.
pub const SHADER: &str = include_str!("backdrop.wgsl");

/// `Sky` in backdrop.wgsl: origin, size, `srgb_target`, scale, padding.
const UNIFORM_BYTES: u64 = 32;

/// The sky, filling whatever holds it.
#[must_use]
pub fn sky<Message>() -> Shader<Message, Sky> {
    shader_widget(Sky).width(Fill).height(Fill)
}

/// `picture` covering whatever holds it, or without one the sky, if `has_sky`. The
/// window's own colour shows otherwise.
#[must_use]
pub fn behind<'a, Message: 'a>(picture: Option<&Handle>, has_sky: bool) -> Element<'a, Message> {
    picture.map_or_else(
        || {
            if has_sky {
                sky().boxed()
            } else {
                Space::new().width(Fill).height(Fill).boxed()
            }
        },
        |picture| {
            image(picture.clone())
                .width(Fill)
                .height(Fill)
                .content_fit(ContentFit::Cover)
                .boxed()
        },
    )
}

/// The sky's program: it has no state of its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sky;

impl<Message> shader::Program<Message> for Sky {
    type State = ();
    type Primitive = SkyPrimitive;

    fn draw(&self, (): &(), _: mouse::Cursor, _: Rectangle) -> SkyPrimitive {
        SkyPrimitive
    }
}

/// One frame's sky.
#[derive(Debug)]
pub struct SkyPrimitive;

impl Primitive for SkyPrimitive {
    type Pipeline = SkyPipeline;

    fn prepare(
        &self,
        pipeline: &mut SkyPipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let bytes = uniform(*bounds, viewport.scale_factor(), pipeline.srgb_target);
        // The same window shows the same sky: write only when it moved or resized.
        if pipeline.written != Some(bytes) {
            queue.write_buffer(&pipeline.uniform, 0, &bytes);
            pipeline.written = Some(bytes);
        }
    }

    fn draw(&self, pipeline: &SkyPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.bind_group, &[]);
        pass.draw(0..4, 0..1);
        true
    }
}

/// The uniform for a sky over `bounds` (logical pixels) at `scale` physical pixels each.
fn uniform(bounds: Rectangle, scale: f32, srgb_target: bool) -> [u8; 32] {
    let mut bytes = [0; 32];
    for (slot, word) in bytes.chunks_exact_mut(4).zip([
        (bounds.x * scale).to_le_bytes(),
        (bounds.y * scale).to_le_bytes(),
        (bounds.width * scale).to_le_bytes(),
        (bounds.height * scale).to_le_bytes(),
        u32::from(srgb_target).to_le_bytes(),
        scale.to_le_bytes(),
        [0; 4],
        [0; 4],
    ]) {
        slot.copy_from_slice(&word);
    }
    bytes
}

/// The sky's shader and its one uniform.
pub struct SkyPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    srgb_target: bool,
    written: Option<[u8; 32]>,
}

impl Pipeline for SkyPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("photon sky"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("photon sky"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
                },
                count: None,
            }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("photon sky"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("photon sky"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("photon sky"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("photon sky"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            bind_group,
            uniform,
            srgb_target: format.is_srgb(),
            written: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The uniform's eight words as the shader reads them, each as a float.
    fn floats(bytes: &[u8; 32]) -> Vec<f32> {
        bytes
            .chunks_exact(4)
            .filter_map(|word| word.try_into().ok())
            .map(f32::from_le_bytes)
            .collect()
    }

    /// The `srgb_target` word, which the shader reads as a `u32`.
    fn srgb_word(bytes: &[u8; 32]) -> Option<u32> {
        bytes
            .chunks_exact(4)
            .nth(4)
            .and_then(|word| word.try_into().ok())
            .map(u32::from_le_bytes)
    }

    #[test]
    fn the_uniform_holds_the_bounds_in_physical_pixels() {
        let bytes = uniform(Rectangle::new((10.0, 20.0).into(), (300.0, 200.0).into()), 2.0, true);
        let words = floats(&bytes);
        assert_eq!(words.get(..4), Some(&[20.0, 40.0, 600.0, 400.0][..]));
        assert_eq!(words.get(5..), Some(&[2.0, 0.0, 0.0][..]));
        assert_eq!(srgb_word(&bytes), Some(1));
    }

    #[test]
    fn a_linear_target_says_so() {
        let bytes = uniform(Rectangle::new((0.0, 0.0).into(), (1.0, 1.0).into()), 1.0, false);
        assert_eq!(srgb_word(&bytes), Some(0));
    }
}
