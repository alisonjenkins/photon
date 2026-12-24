//! One short hardware decode session, for `just vaapi-syscall-trace` to run under `strace`
//! (spec 010): what a graphics driver asks of the system is what the decoder child has to
//! allow. A line starting with `@@` goes to standard error at the start of each stage, so the
//! trace shows which calls belong to which.
//!
//! The stream is encoded in software first, so the card is used for decoding only. The whole
//! run is a few seconds of 720p, decoded as fast as asked and then left alone.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_possible_truncation
)]

use std::error::Error;
use std::io::Write as _;

use photon_codec::h264_codec::H264Encoder;
use photon_codec::vaapi::h264_decode::H264Decoder;
use photon_types::I420Frame;

const PICTURES: usize = 60;

fn picture(width: u32, height: u32, step: usize) -> Option<I420Frame> {
    let (cols, rows) = (width as usize, height as usize);
    let luma: Vec<u8> = (0..cols * rows)
        .map(|at| (at % cols + at / cols + step * 4) as u8)
        .collect();
    let chroma = vec![128; cols.div_ceil(2) * rows.div_ceil(2)];
    I420Frame::from_planes(width, height, &luma, &chroma, &chroma, 0)
}

fn stream(width: u32, height: u32) -> Result<Vec<Vec<u8>>, Box<dyn Error>> {
    let mut encoder = H264Encoder::new(width, height, 2_000, 30)?;
    let mut packets = Vec::new();
    for step in 0..PICTURES {
        let picture = picture(width, height, step).ok_or("the planes do not fit")?;
        for packet in encoder.encode(&picture)? {
            packets.push(packet.data.into_bytes());
        }
    }
    Ok(packets)
}

/// In one write, as the trace is read line by line.
fn stage(name: &str) -> std::io::Result<()> {
    std::io::stderr().write_all(format!("@@ {name}\n").as_bytes())
}

fn main() -> Result<(), Box<dyn Error>> {
    let large = stream(1280, 720)?;
    let small = stream(640, 360)?;

    stage("open")?;
    let mut decoder = H264Decoder::new()?;
    for (name, packets) in [("720p", &large), ("360p", &small)] {
        stage(&format!("{name}: first picture, in memory"))?;
        let mut packets = packets.iter();
        let first = packets.next().ok_or("an empty stream")?;
        let mut shown = decoder.decode_packet(first)?.len();
        stage(&format!("{name}: lent from the card"))?;
        let mut lent = 0;
        for packet in packets.by_ref().take(PICTURES / 2) {
            let mut pictures = decoder.decode_packet_on_gpu(packet)?;
            shown += pictures.len();
            for index in 0..pictures.len() {
                lent += usize::from(pictures.lease(index).is_ok());
            }
        }
        stage(&format!("{name}: read back"))?;
        for packet in packets {
            shown += decoder.decode_packet(packet)?.len();
        }
        stage(&format!("{name}: {shown} pictures, {lent} of them lent"))?;
    }
    stage("close")?;
    drop(decoder);
    stage("done")?;
    Ok(())
}
