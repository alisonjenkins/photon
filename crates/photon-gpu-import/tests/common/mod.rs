//! What the tests that import a decoded picture into a real GPU share.

use photon_gpu_import::{TARGET_FORMAT, decoder_gpu};
use photon_types::media::I420Frame;

pub const WIDTH: u32 = 320;
/// Not a whole number of macroblocks, so the decoder's surface is taller than the picture
/// and the chroma plane does not start straight after the visible luma.
pub const HEIGHT: u32 = 180;
/// sRGB encode after decode rounds once each way, and the GPU's arithmetic is not the
/// CPU's to the last bit.
pub const TOLERANCE: u8 = 2;

/// Checks in the luma; chroma that changes along both axes, so a wrong chroma stride, row
/// or offset shows up as the wrong colour.
pub fn fixture() -> I420Frame {
    let (cols, rows) = (WIDTH as usize, HEIGHT as usize);
    let mut luma = vec![0u8; cols * rows];
    for (i, px) in luma.iter_mut().enumerate() {
        let (col, row) = (i % cols, i / cols);
        *px = if (col / 16 + row / 16).is_multiple_of(2) {
            200
        } else {
            60
        };
    }
    let (half_cols, half_rows) = (cols / 2, rows / 2);
    let mut cb = vec![0u8; half_cols * half_rows];
    let mut cr = vec![0u8; half_cols * half_rows];
    for row in 0..half_rows {
        for col in 0..half_cols {
            cb[row * half_cols + col] = (48 + col * 160 / half_cols) as u8;
            cr[row * half_cols + col] = (48 + row * 160 / half_rows) as u8;
        }
    }
    I420Frame::from_planes(WIDTH, HEIGHT, &luma, &cb, &cr, 0).expect("fixture frame")
}

/// A Vulkan device on the decoder's GPU, with DMA-BUF import.
pub fn vulkan_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let gpu = decoder_gpu()?;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    let adapter = adapters.into_iter().find(|adapter| {
        let info = adapter.get_info();
        info.vendor == gpu.vendor && info.device == gpu.device
    })?;
    let import = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
    if !adapter.features().contains(import) {
        eprintln!("skipping: the decoder's GPU cannot import DMA-BUFs in Vulkan");
        return None;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("gpu_import test"),
        required_features: import,
        ..Default::default()
    }))
    .expect("request a device the adapter offers");
    assert!(device.features().contains(import));
    Some((device, queue))
}

/// BT.601 studio range to 8-bit sRGB, as the tile shader and `i420_to_rgba` do it.
pub fn expected_rgb(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let (y, cb, cr) = (
        (f32::from(y) - 16.0) / 219.0,
        (f32::from(cb) - 128.0) / 224.0,
        (f32::from(cr) - 128.0) / 224.0,
    );
    let to_byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_byte(1.402f32.mul_add(cr, y)),
        to_byte((-0.344_136f32).mul_add(cb, (-0.714_136f32).mul_add(cr, y))),
        to_byte(1.772f32.mul_add(cb, y)),
    ]
}

pub fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Vec<u8> {
    let row = WIDTH * 4;
    assert!(row.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gpu_import readback"),
        size: u64::from(row * HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |mapped| {
        mapped.expect("map the readback buffer");
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("readback finishes");
    buffer.get_mapped_range(..).expect("mapped").to_vec()
}

/// Where the importer draws the picture.
pub fn target(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gpu_import target"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// Panic unless `gpu`, as [`read_texture`] gives it, is `cpu` converted to RGBA.
pub fn assert_same(gpu: &[u8], cpu: &I420Frame) {
    let (y_stride, uv_stride) = (cpu.y_stride(), cpu.uv_stride());
    let mut worst = (0u8, 0usize, 0usize);
    for row in 0..HEIGHT as usize {
        for col in 0..WIDTH as usize {
            let y = cpu.y()[row * y_stride + col];
            let chroma = (row / 2) * uv_stride + col / 2;
            let want = expected_rgb(y, cpu.u()[chroma], cpu.v()[chroma]);
            let at = (row * WIDTH as usize + col) * 4;
            for (channel, &want) in want.iter().enumerate() {
                let diff = gpu[at + channel].abs_diff(want);
                if diff > worst.0 {
                    worst = (diff, col, row);
                }
            }
            assert_eq!(gpu[at + 3], 255, "alpha at ({col}, {row})");
        }
    }
    assert!(
        worst.0 <= TOLERANCE,
        "the GPU conversion is {} off the CPU's at ({}, {})",
        worst.0,
        worst.1,
        worst.2
    );
}
