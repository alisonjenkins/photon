//! A VAAPI-decoded picture handed over as DMA-BUFs, on real hardware.
//!
//! Skips without a VAAPI H.264 encoder and decoder. It is its own test binary because it
//! counts the process's open file descriptors, which any test running beside it would move.

#![cfg(all(target_os = "linux", feature = "vaapi"))]
#![allow(
    clippy::expect_used,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::os::fd::AsRawFd;

use elementium_codec::vaapi::H264Encoder;
use elementium_codec::vaapi::h264_decode::H264Decoder;
use elementium_codec::vaapi::prime::NV12;
use elementium_codec::video::VideoEncoder;
use elementium_types::media::I420Frame;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

fn moving_frame(step: usize) -> I420Frame {
    let (cols, rows) = (WIDTH as usize, HEIGHT as usize);
    let mut luma = vec![0u8; cols * rows];
    for (i, px) in luma.iter_mut().enumerate() {
        let (col, row) = (i % cols, i / cols);
        *px = if ((col + step * 8) / 16 + row / 16).is_multiple_of(2) {
            210
        } else {
            30
        };
    }
    let chroma_b = vec![100u8; (cols / 2) * (rows / 2)];
    let chroma_r = vec![150u8; (cols / 2) * (rows / 2)];
    I420Frame::from_planes(WIDTH, HEIGHT, &luma, &chroma_b, &chroma_r, 0).expect("fixture frame")
}

/// Open DMA-BUF descriptors. Render-node descriptors are left out: the driver keeps some of
/// those past `vaTerminate`, with or without exports, which is not what this test is about.
fn open_dmabufs() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("/proc/self/fd")
        .filter_map(Result::ok)
        .filter(|entry| {
            std::fs::read_link(entry.path())
                .is_ok_and(|link| link.to_string_lossy().contains("dmabuf"))
        })
        .count()
}

/// Encode and decode `steps` pictures, exporting each. Returns how many were exported.
fn run(steps: usize) -> Option<usize> {
    let mut encoder = H264Encoder::new(WIDTH, HEIGHT, 2_000).ok()?;
    let mut decoder = H264Decoder::new().ok()?;
    let mut exported = 0;
    for step in 0..steps {
        for packet in VideoEncoder::encode(&mut encoder, &moving_frame(step)).expect("encode") {
            let mut pictures = decoder.decode_packet_on_gpu(packet.data.as_bytes()).ok()?;
            for index in 0..pictures.len() {
                let picture = match pictures.export(index) {
                    Ok(picture) => picture,
                    Err(e) => {
                        eprintln!("skipping: this driver does not export pictures ({e})");
                        return None;
                    }
                };
                let layout = *picture.layout();
                assert_eq!((layout.width, layout.height), (WIDTH, HEIGHT));
                assert_eq!(layout.drm_format, NV12);
                for plane in layout.planes {
                    let fd = picture
                        .fd(plane.object)
                        .expect("every plane's object has an fd");
                    let link = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd()))
                        .expect("fd is open");
                    assert!(
                        link.to_string_lossy().contains("dmabuf"),
                        "plane fd is not a DMA-BUF: {}",
                        link.display()
                    );
                }
                exported += 1;
                // The CPU path stays usable after an export, for a GUI that refuses the import.
                let copy = pictures.read_back(index).expect("read back after export");
                assert_eq!((copy.width(), copy.height()), (WIDTH, HEIGHT));
            }
        }
    }
    Some(exported)
}

#[test]
fn decoded_pictures_export_as_dmabufs_and_close_with_the_decoder() {
    // Once first, so the driver's own lasting fds are open before counting.
    if run(1).is_none() {
        eprintln!("skipping: no VAAPI H.264 on this machine");
        return;
    }
    let before = open_dmabufs();
    // More pictures than the pool has surfaces, so cached exports are reused.
    let exported = run(20).expect("VAAPI worked a moment ago");
    assert!(
        exported >= 20,
        "expected every picture exported, got {exported}"
    );
    assert_eq!(open_dmabufs(), before, "exporting leaked DMA-BUFs");
}
