//! VAAPI-decoded pictures lent to a GUI as DMA-BUF leases, on real hardware.
//!
//! Skips without a VAAPI H.264 encoder and decoder, or a driver that exports pictures.

#![cfg(all(target_os = "linux", feature = "vaapi"))]
#![allow(
    clippy::expect_used,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::panic
)]

use elementium_codec::vaapi::H264Encoder;
use elementium_codec::vaapi::h264_decode::{H264Decoder, LendError, MAX_LEASES};
use elementium_codec::vaapi::prime::NV12;
use elementium_codec::video::VideoEncoder;
use elementium_platform::SlotFrame;
use elementium_types::dmabuf::{DmaBufLease, LeaseKey};
use elementium_types::media::I420Frame;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

/// More pictures than the pool has surfaces, several times over.
const STEPS: usize = 40;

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

struct Stream {
    encoder: H264Encoder,
    decoder: H264Decoder,
    step: usize,
}

impl Stream {
    fn open() -> Option<Self> {
        Some(Self {
            encoder: H264Encoder::new(WIDTH, HEIGHT, 2_000).ok()?,
            decoder: H264Decoder::new().ok()?,
            step: 0,
        })
    }

    /// Encode and decode one picture, then hand each decoded picture to `each`.
    fn next(&mut self, mut each: impl FnMut(Result<DmaBufLease, LendError>)) -> usize {
        let packets =
            VideoEncoder::encode(&mut self.encoder, &moving_frame(self.step)).expect("encode");
        self.step += 1;
        let mut decoded = 0;
        for packet in packets {
            let mut pictures = self
                .decoder
                .decode_packet_on_gpu(packet.data.as_bytes())
                .expect("decoding goes on while pictures are lent");
            for index in 0..pictures.len() {
                decoded += 1;
                each(pictures.lease(index));
            }
        }
        decoded
    }

    /// The first picture's lease, or `None` when this driver does not export.
    fn first_lease(&mut self) -> Option<DmaBufLease> {
        let mut lease = None;
        self.next(|result| match result {
            Ok(l) => lease = Some(l),
            Err(e) => eprintln!("skipping: this driver does not lend pictures ({e})"),
        });
        lease
    }
}

#[test]
fn a_lent_surface_is_not_decoded_into_until_its_lease_comes_back() {
    let Some(mut stream) = Stream::open() else {
        eprintln!("skipping: no VAAPI H.264 on this machine");
        return;
    };
    let Some(held) = stream.first_lease() else {
        return;
    };
    let layout = *held.layout();
    assert_eq!(layout.fourcc, NV12);
    assert_eq!((layout.width, layout.height), (WIDTH, HEIGHT));
    assert!(
        held.fd(held.planes()[1].object).is_some(),
        "every plane has its fd"
    );

    let mut seen: Vec<LeaseKey> = Vec::new();
    for _ in 0..STEPS {
        let decoded =
            stream.next(|result| seen.push(result.expect("lend while one is held").key()));
        assert!(decoded > 0, "every packet still decodes to a picture");
    }
    assert!(
        !seen.contains(&held.key()),
        "a picture was decoded into a surface that is still lent: {seen:?}"
    );

    let key = held.key();
    drop(held);
    let mut after: Vec<LeaseKey> = Vec::new();
    for _ in 0..STEPS {
        stream.next(|result| after.push(result.expect("lend").key()));
    }
    assert!(
        after.contains(&key),
        "the returned surface never came back into use: {after:?}"
    );
}

#[test]
fn leases_beyond_the_limit_are_refused_until_one_comes_back() {
    let Some(mut stream) = Stream::open() else {
        eprintln!("skipping: no VAAPI H.264 on this machine");
        return;
    };
    let Some(first) = stream.first_lease() else {
        return;
    };
    let mut held = vec![first];
    while held.len() < MAX_LEASES {
        stream.next(|result| held.push(result.expect("lend within the limit")));
    }

    let mut refused = 0;
    for _ in 0..STEPS {
        let decoded = stream.next(|result| {
            assert!(
                matches!(result, Err(LendError::AllLent)),
                "lent past the limit"
            );
            refused += 1;
        });
        assert!(decoded > 0, "decoding goes on with every lease out");
    }
    assert!(refused > 0);

    held.pop();
    let mut lent = false;
    stream.next(|result| lent |= result.is_ok());
    assert!(lent, "a returned lease makes room for the next picture");
}

/// Encode one picture and decode it the way the call's decode loop does.
fn decode_for_slot(stream: &mut Stream) -> Option<SlotFrame> {
    let packets =
        VideoEncoder::encode(&mut stream.encoder, &moving_frame(stream.step)).expect("encode");
    stream.step += 1;
    let mut newest = None;
    for packet in packets {
        if let Some(frame) = stream
            .decoder
            .decode_packet_for_slot(packet.data.as_bytes())
            .expect("decode")
        {
            newest = Some(frame);
        }
    }
    newest
}

#[test]
fn a_slot_decode_lends_the_newest_picture() {
    let Some(mut stream) = Stream::open() else {
        eprintln!("skipping: no VAAPI H.264 on this machine");
        return;
    };
    if stream.first_lease().is_none() {
        return;
    }
    let frame = decode_for_slot(&mut stream).expect("every packet decodes to a picture");
    let SlotFrame::Gpu(lease) = frame else {
        panic!("a driver that lends gave a CPU picture with every lease free");
    };
    assert_eq!(
        (lease.layout().width, lease.layout().height),
        (WIDTH, HEIGHT)
    );
}

#[test]
fn a_slot_decode_reads_the_picture_back_when_every_lease_is_out() {
    let Some(mut stream) = Stream::open() else {
        eprintln!("skipping: no VAAPI H.264 on this machine");
        return;
    };
    let Some(first) = stream.first_lease() else {
        return;
    };
    let mut held = vec![first];
    while held.len() < MAX_LEASES {
        stream.next(|result| held.push(result.expect("lend within the limit")));
    }

    let frame = decode_for_slot(&mut stream).expect("decoding goes on with every lease out");
    let SlotFrame::Picture(picture) = frame else {
        panic!("lent past the limit");
    };
    assert_eq!((picture.width(), picture.height()), (WIDTH, HEIGHT));

    held.pop();
    assert!(
        matches!(decode_for_slot(&mut stream), Some(SlotFrame::Gpu(_))),
        "a returned lease puts the next picture back on the GPU"
    );
}
