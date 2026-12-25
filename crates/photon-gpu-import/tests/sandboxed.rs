//! A picture decoded on the card in the sandboxed child (spec 010), lent to this process and
//! imported here, compared with the same picture decoded in software.
//!
//! This is a program of its own rather than a test harness, because the child is this very
//! executable. Skips where the pictures are not lent: no graphics card the sandbox knows, or
//! no Vulkan device on it. With `PHOTON_NEEDS_CARD` set that is a failure.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

#[cfg(target_os = "linux")]
mod common;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    if let Some(code) = photon_decoder::run_as_decoder_child(std::env::args_os().skip(1)) {
        return code;
    }
    if let Err(why) = linux::a_lent_picture_imports_like_the_software_path() {
        eprintln!("skipping: {why}");
        assert!(std::env::var_os("PHOTON_NEEDS_CARD").is_none(), "{why}");
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
mod linux {
    use photon_codec::h264_codec::{H264Decoder, H264Encoder};
    use photon_codec::{RemoteDecoders as _, VideoCodec};
    use photon_decoder::SandboxedDecoders;
    use photon_gpu_import::{GpuImporter, Nv12, Plane};
    use photon_platform::SlotFrame;

    use super::common::{HEIGHT, WIDTH, assert_same, fixture, read_texture, target, vulkan_device};

    pub fn a_lent_picture_imports_like_the_software_path() -> Result<(), &'static str> {
        let mut encoder = H264Encoder::new(WIDTH, HEIGHT, 2_000, 30).unwrap();
        let packet = encoder.encode(&fixture()).unwrap().remove(0).data;
        let in_software = H264Decoder::new()
            .unwrap()
            .decode(&packet)
            .unwrap()
            .remove(0);

        let decoders = SandboxedDecoders::for_this_system();
        let mut decoder = decoders.video(VideoCodec::H264, None).unwrap();
        let lease = match decoder.decode(&packet, true).expect("a keyframe decodes") {
            Some(SlotFrame::Gpu(lease)) => lease,
            Some(SlotFrame::Picture(_)) => return Err("the picture was decoded in software"),
            None => panic!("a keyframe is a picture"),
        };
        let (device, queue) = vulkan_device().ok_or("no Vulkan device on the decoder's GPU")?;

        let plane = |index: usize| {
            let plane = lease.planes()[index];
            Plane {
                fd: lease.fd(plane.object).expect("the plane's buffer"),
                offset: plane.offset,
                stride: plane.pitch,
            }
        };
        let picture = Nv12 {
            modifier: lease.layout().modifier,
            width: WIDTH,
            height: HEIGHT,
            luma: plane(0),
            chroma: plane(1),
        };
        let target = target(&device);
        GpuImporter::new(&device)
            .import(&device, &queue, &picture, &target)
            .expect("the picture imports");
        assert_same(&read_texture(&device, &queue, &target), &in_software);
        println!("a lent picture imports like the software path ... ok");
        Ok(())
    }
}
