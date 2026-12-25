//! The parts of an H.264 picture, as an encoder writes them one after another (ITU-T H.264,
//! annex B).

/// What a decoder reads before the first picture: the sequence and the picture parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameters {
    pub sequence: Vec<u8>,
    pub picture: Vec<u8>,
}

const PICTURE_START: u8 = 5;
const SEQUENCE: u8 = 7;
const PICTURE: u8 = 8;
const DELIMITER: u8 = 9;

fn kind(unit: &[u8]) -> u8 {
    unit.first().map_or(0, |first| first & 0x1f)
}

/// The units of `data`, without the start codes between them.
pub fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = after_code(data);
    std::iter::from_fn(move || {
        let from = rest?;
        let code = from.windows(3).position(|three| three == [0, 0, 1]);
        let (unit, next) = match code {
            Some(at) => (from.get(..at)?, from.get(at..).and_then(after_code)),
            None => (from, None),
        };
        rest = next;
        // The zeros at the end belong to the next start code.
        let end = unit.iter().rposition(|byte| *byte != 0);
        Some(end.and_then(|last| unit.get(..=last)).unwrap_or_default())
    })
    .filter(|unit| !unit.is_empty())
}

/// What follows the first start code in `data`.
fn after_code(data: &[u8]) -> Option<&[u8]> {
    let at = data.windows(3).position(|three| three == [0, 0, 1])?;
    data.get(at.checked_add(3)?..)
}

impl Parameters {
    /// The parameters in `data`, when it is a picture that a decoder can start at.
    #[must_use]
    pub fn of(data: &[u8]) -> Option<Self> {
        let find = |wanted: u8| units(data).find(|unit| kind(unit) == wanted);
        find(PICTURE_START)?;
        Some(Self {
            sequence: find(SEQUENCE).filter(|unit| unit.len() >= 4)?.to_vec(),
            picture: find(PICTURE)?.to_vec(),
        })
    }
}

/// `data` as a file holds it: each unit after its length in four bytes, without the parameters,
/// which stand at the front of the file.
#[must_use]
pub fn with_lengths(data: &[u8]) -> Vec<u8> {
    let mut packed = Vec::with_capacity(data.len().saturating_add(16));
    for unit in units(data).filter(|unit| !matches!(kind(unit), SEQUENCE | PICTURE | DELIMITER)) {
        packed.extend_from_slice(&u32::try_from(unit.len()).unwrap_or(u32::MAX).to_be_bytes());
        packed.extend_from_slice(unit);
    }
    packed
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    const KEY: &[u8] = &[
        0, 0, 0, 1, 0x67, 66, 0xc0, 30, 5, 0, 0, 0, 1, 0x68, 1, 2, 0, 0, 1, 0x65, 9, 0, 3, 9,
    ];

    #[test]
    fn it_finds_each_unit_between_the_start_codes() {
        let found: Vec<&[u8]> = units(KEY).collect();
        let expected: [&[u8]; 3] = [&[0x67, 66, 0xc0, 30, 5], &[0x68, 1, 2], &[0x65, 9, 0, 3, 9]];
        assert_eq!(found, expected);
        assert_eq!(units(&[1, 2, 3]).count(), 0);
        assert_eq!(units(&[]).count(), 0);
    }

    #[test]
    fn a_key_picture_brings_its_parameters_and_another_does_not() {
        let parameters = Parameters::of(KEY).unwrap();
        assert_eq!(parameters.sequence, [0x67, 66, 0xc0, 30, 5]);
        assert_eq!(parameters.picture, [0x68, 1, 2]);
        assert_eq!(Parameters::of(&[0, 0, 1, 0x41, 9]), None);
    }

    #[test]
    fn a_file_holds_each_unit_after_its_length() {
        assert_eq!(with_lengths(KEY), [0, 0, 0, 5, 0x65, 9, 0, 3, 9]);
    }
}
