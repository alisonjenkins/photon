//! From the model's pieces to words as people write them.

use crate::model::{SpeechError, failed};

/// The mark in front of a piece that starts a word.
const WORD: char = '\u{2581}';

/// The pieces of words the model knows.
#[derive(Debug)]
pub struct Pieces {
    pieces: Vec<String>,
}

impl Pieces {
    /// Reads the file: a piece and its number on each line, in order, the last of them the
    /// one that stands for nothing.
    pub fn read(bytes: &[u8]) -> Result<Self, SpeechError> {
        let text = std::str::from_utf8(bytes).map_err(failed)?;
        let mut pieces = Vec::new();
        for line in text.lines() {
            let (piece, number) = line.rsplit_once(' ').unwrap_or(("", line));
            if number.parse() != Ok(pieces.len()) {
                return Err(failed("the pieces of the words are not in order"));
            }
            pieces.push(piece.to_owned());
        }
        if pieces.len() < 2 {
            return Err(failed("there are no pieces of words"));
        }
        Ok(Self { pieces })
    }

    /// The number that says no piece comes.
    pub const fn nothing(&self) -> usize {
        self.pieces.len().saturating_sub(1)
    }

    /// Whether `piece` starts a word.
    pub fn starts_word(&self, piece: usize) -> bool {
        self.pieces.get(piece).is_some_and(|p| p.starts_with(WORD))
    }

    /// Adds `piece` to `text`.
    pub fn add(&self, piece: usize, text: &mut String) {
        // `<unk>` is a sound that is no letter.
        let known = self.pieces.get(piece).filter(|p| !p.starts_with('<'));
        for letter in known.into_iter().flat_map(|p| p.chars()) {
            if letter == WORD {
                if !text.is_empty() {
                    text.push(' ');
                }
            } else {
                text.push(letter);
            }
        }
    }
}

/// `text` with a capital at its start and in "I"; the model writes small letters only.
pub fn written(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for (at, word) in text.split(' ').enumerate() {
        if at > 0 {
            written.push(' ');
        }
        let mut letters = word.chars();
        if at == 0 || word == "i" || word.starts_with("i'") {
            written.extend(letters.next().into_iter().flat_map(char::to_uppercase));
        }
        written.push_str(letters.as_str());
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(numbers: &[usize]) -> Option<String> {
        let pieces = pieces().ok()?;
        let mut text = String::new();
        for piece in numbers {
            pieces.add(*piece, &mut text);
        }
        Some(text)
    }

    fn pieces() -> Result<Pieces, SpeechError> {
        Pieces::read("<unk> 0\n\u{2581}hel 1\nlo 2\n\u{2581}you 3\n<blk> 4\n".as_bytes())
    }

    #[test]
    fn pieces_become_words() {
        assert_eq!(said(&[1, 2, 0, 3]).as_deref(), Some("hello you"));
        assert_eq!(said(&[4]).as_deref(), Some(""));
        let pieces = pieces();
        assert!(pieces.is_ok_and(|known| {
            known.nothing() == 4 && known.starts_word(3) && !known.starts_word(2)
        }));
    }

    #[test]
    fn a_file_of_other_lines_is_refused() {
        assert!(Pieces::read(b"a 0\nb 2\n").is_err());
        assert!(Pieces::read(b"").is_err());
        assert!(Pieces::read(&[0xff, 0xfe]).is_err());
    }

    #[test]
    fn sentences_and_i_get_capitals() {
        assert_eq!(
            written("so i think it's what i'm in"),
            "So I think it's what I'm in"
        );
        assert_eq!(written(""), "");
    }
}
