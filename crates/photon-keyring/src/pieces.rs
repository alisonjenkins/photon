//! Values too long for one credential, kept in several.
//!
//! A Windows credential holds 2560 bytes, 1280 UTF-16 units. A saved sign-in with long tokens
//! is longer. Such a value goes into numbered pieces, and the entry itself holds a [`Head`]
//! that says where they are.

/// Room to spare under Windows' 1280 units.
const PIECE_UTF16_UNITS: usize = 1200;

/// What a head starts with. A value that starts the same way is always split, so no stored
/// value can be mistaken for a head.
const HEAD_PREFIX: &str = "photon-pieces:";

/// Whether `value` would read back as a head.
pub fn looks_like_head(value: &str) -> bool {
    value.starts_with(HEAD_PREFIX)
}

/// Which pieces make up a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head {
    /// Different for every write, so a new value never overwrites the pieces of the one it
    /// replaces before it is complete.
    generation: u64,
    count: usize,
}

impl Head {
    pub const fn new(generation: u64, count: usize) -> Self {
        Self { generation, count }
    }

    pub fn parse(stored: &str) -> Option<Self> {
        let (generation, count) = stored.strip_prefix(HEAD_PREFIX)?.split_once(':')?;
        Some(Self {
            generation: u64::from_str_radix(generation, 16).ok()?,
            count: count.parse().ok()?,
        })
    }

    pub fn encode(self) -> String {
        format!("{HEAD_PREFIX}{:016x}:{}", self.generation, self.count)
    }

    /// The entry names of the pieces of `key`, in order.
    pub fn piece_keys(self, key: &str) -> impl Iterator<Item = String> {
        (0..self.count).map(move |index| format!("{key}#{:016x}.{index}", self.generation))
    }
}

/// Cuts `value` into pieces that each fit one credential.
pub fn split(value: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let mut units: usize = 0;
    for character in value.chars() {
        let next = units.saturating_add(character.len_utf16());
        if next > PIECE_UTF16_UNITS {
            pieces.push(std::mem::take(&mut piece));
            units = character.len_utf16();
        } else {
            units = next;
        }
        piece.push(character);
    }
    pieces.push(piece);
    pieces
}
