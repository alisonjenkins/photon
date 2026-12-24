//! An Ogg Opus file (RFC 3533, RFC 7845), written as it goes: whatever is on disk when
//! Photon dies still plays.

use std::io::{self, Write};

/// Samples the decoder drops from the start: libopus's own look-ahead at 48 kHz.
const PRE_SKIP: u16 = 312;
const CHANNELS: u8 = 2;
/// A page is written once it holds this many packets, a second of 20 ms ones.
const PACKETS_A_PAGE: usize = 50;
/// The most a page's table of lengths holds.
const MOST_LACES: usize = 255;
const FIRST: u8 = 2;
const LAST: u8 = 4;

/// Writes one stereo stream at 48 kHz.
pub struct OggOpus<W> {
    out: W,
    serial: u32,
    sequence: u32,
    /// Samples up to the end of `body`, a channel.
    granule: u64,
    packets: usize,
    laces: Vec<u8>,
    body: Vec<u8>,
}

impl<W: Write> OggOpus<W> {
    /// Start a file on `out`; `serial` tells its stream from others.
    ///
    /// # Errors
    /// `out` could not be written.
    pub fn start(out: W, serial: u32) -> io::Result<Self> {
        let mut file = Self {
            out,
            serial,
            sequence: 0,
            granule: 0,
            packets: 0,
            laces: Vec::new(),
            body: Vec::new(),
        };
        let mut head = b"OpusHead\x01".to_vec();
        head.push(CHANNELS);
        head.extend(PRE_SKIP.to_le_bytes());
        head.extend(48_000_u32.to_le_bytes());
        // No gain, and channels in the usual order.
        head.extend([0, 0, 0]);
        file.add(&head);
        file.write_page(FIRST)?;
        let mut tags = b"OpusTags".to_vec();
        tags.extend(6_u32.to_le_bytes());
        tags.extend(b"Photon");
        tags.extend(0_u32.to_le_bytes());
        file.add(&tags);
        file.write_page(0)?;
        Ok(file)
    }

    /// Add one packet of `samples` samples a channel.
    ///
    /// # Errors
    /// The page it filled could not be written.
    pub fn packet(&mut self, packet: &[u8], samples: u32) -> io::Result<()> {
        let laces = packet.len().div_euclid(MOST_LACES).saturating_add(1);
        if self.laces.len().saturating_add(laces) > MOST_LACES {
            self.write_page(0)?;
        }
        self.add(packet);
        self.granule = self.granule.saturating_add(u64::from(samples));
        self.packets = self.packets.saturating_add(1);
        if self.packets >= PACKETS_A_PAGE {
            self.write_page(0)?;
        }
        Ok(())
    }

    /// Write what is left and mark the end.
    ///
    /// # Errors
    /// It could not be written.
    pub fn finish(mut self) -> io::Result<W> {
        self.write_page(LAST)?;
        Ok(self.out)
    }

    fn add(&mut self, packet: &[u8]) {
        for piece in packet.chunks(MOST_LACES) {
            self.laces
                .push(u8::try_from(piece.len()).unwrap_or(u8::MAX));
        }
        // A packet ends with a piece shorter than the most, which may be empty.
        if packet.len().is_multiple_of(MOST_LACES) {
            self.laces.push(0);
        }
        self.body.extend_from_slice(packet);
    }

    fn write_page(&mut self, flags: u8) -> io::Result<()> {
        let mut page = b"OggS\0".to_vec();
        page.push(flags);
        page.extend(self.granule.to_le_bytes());
        page.extend(self.serial.to_le_bytes());
        page.extend(self.sequence.to_le_bytes());
        let checksum_at = page.len();
        page.extend([0; 4]);
        page.push(u8::try_from(self.laces.len()).unwrap_or(u8::MAX));
        page.append(&mut self.laces);
        page.append(&mut self.body);
        let sum = checksum(&page).to_le_bytes();
        for (byte, sum) in page.iter_mut().skip(checksum_at).zip(sum) {
            *byte = sum;
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.packets = 0;
        self.out.write_all(&page)?;
        self.out.flush()
    }
}

/// Ogg's own CRC-32: not reflected, starting from and ending with nothing.
fn checksum(page: &[u8]) -> u32 {
    page.iter().fold(0, |sum: u32, byte| {
        (0..8).fold(sum ^ (u32::from(*byte) << 24), |sum, _| {
            let carry = sum & 0x8000_0000 != 0;
            (sum << 1) ^ if carry { 0x04c1_1db7 } else { 0 }
        })
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use std::io::Cursor;

    use symphonia::core::formats::{FormatOptions, FormatReader as _};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::default::formats::OggReader;

    use super::*;

    fn read_back(file: Vec<u8>) -> Vec<Vec<u8>> {
        let source = MediaSourceStream::new(
            Box::new(Cursor::new(file)),
            MediaSourceStreamOptions::default(),
        );
        let mut reader = OggReader::try_new(source, FormatOptions::default()).unwrap();
        let mut packets = Vec::new();
        while let Ok(Some(packet)) = reader.next_packet() {
            packets.push(packet.data.to_vec());
        }
        packets
    }

    #[test]
    fn another_reader_finds_every_packet_whole() {
        // Around the length where a packet needs another piece, and more than fit a page.
        let packets: Vec<Vec<u8>> = [1, 254, 255, 256, 510, 1_275]
            .into_iter()
            .cycle()
            .take(120)
            .enumerate()
            .map(|(index, length)| {
                // 20 ms of stereo Opus, one frame: what a reader looks at to time it.
                let mut packet = vec![u8::try_from(index).unwrap(); length];
                *packet.first_mut().unwrap() = 0xfc;
                packet
            })
            .collect();
        let mut file = OggOpus::start(Vec::new(), 7).unwrap();
        for packet in &packets {
            file.packet(packet, 960).unwrap();
        }
        assert_eq!(read_back(file.finish().unwrap()), packets);
    }

    #[test]
    fn the_checksum_is_oggs() {
        // The check value of CRC-32 with this polynomial, not reflected and from nothing.
        assert_eq!(checksum(b"123456789"), 0x89a1_897f);
    }
}
