//! Reading a text file in the chat, served through `TextFileApi`.

use std::fmt::Write as _;

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::text_file::MOST_BYTES;
use photon_api::text_file::TextFileState;
use photon_api::text_file::TextFileVm;

use crate::request_ui_wake;

/// How much of a file is shown. The window lays all of it out at once.
const SHOWN_BYTES: usize = 48 * 1024;
const SHOWN_LINES: usize = 1000;

/// The open card.
#[derive(Debug)]
pub struct TextFileShared {
    vm: Observable<Option<TextFileVm>>,
}

impl TextFileShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<TextFileVm>> {
        &self.vm
    }

    pub fn open(&self, key: MediaKey, name: &str) {
        self.vm.publish(Some(TextFileVm {
            key,
            name: name.into(),
            state: TextFileState::Loading,
        }));
    }

    /// Whether the card still waits for `key`.
    pub fn waits(&self, key: &MediaKey) -> bool {
        self.vm
            .snapshot()
            .as_ref()
            .as_ref()
            .is_some_and(|card| card.key == *key && card.state == TextFileState::Loading)
    }

    /// `key` was read: nothing to show when the card was closed, or opened on another file,
    /// since.
    pub fn read(&self, key: &MediaKey, state: TextFileState) {
        if !self.waits(key) {
            return;
        }
        if let Some(card) = self.vm.snapshot().as_ref() {
            self.vm.publish(Some(TextFileVm {
                state,
                ..card.clone()
            }));
        }
    }

    pub fn close(&self) {
        if self.vm.snapshot().is_some() {
            self.vm.publish(None);
        }
    }
}

/// The start of the file `bytes`, ready to show.
pub fn read(bytes: &[u8]) -> TextFileState {
    // The sender's word for the size is not trusted.
    if u64::try_from(bytes.len()).map_or(true, |size| size > MOST_BYTES) {
        return TextFileState::NotText;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return TextFileState::NotText;
    };
    if text.contains('\0') {
        return TextFileState::NotText;
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut start = text.floor_char_boundary(SHOWN_BYTES);
    if let Some((end, _)) = text.match_indices('\n').nth(SHOWN_LINES - 1) {
        start = start.min(end.saturating_add(1));
    }
    let (shown, rest) = text.split_at(start);
    TextFileState::Ready {
        text: spelled_out(shown).into(),
        more: !rest.trim().is_empty(),
    }
}

/// `text` with the characters that show as nothing, or turn the text around, written as
/// `<U+202E>`: code can hide in them.
fn spelled_out(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        // Windows ends its lines with both.
        if letter == '\r' && letters.peek() == Some(&'\n') {
            continue;
        }
        if is_unseen(letter) {
            // Writing to a `String` cannot fail.
            let _ = write!(shown, "<U+{:04X}>", u32::from(letter));
        } else {
            shown.push(letter);
        }
    }
    shown
}

const fn is_unseen(letter: char) -> bool {
    matches!(
        letter,
        '\0'..='\u{8}'
            | '\u{b}'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200c}'
            | '\u{200e}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(text: &str, more: bool) -> TextFileState {
        TextFileState::Ready {
            text: text.into(),
            more,
        }
    }

    #[test]
    fn text_is_shown_as_written() {
        let text = "fn main() {\n\tprintln!(\"é 日本 👍🏽 👩‍💻\");\n}\n";
        assert_eq!(read(text.as_bytes()), ready(text, false));
        assert_eq!(read(b"\xef\xbb\xbfa\r\nb\r\n"), ready("a\nb\n", false));
        assert_eq!(read(b""), ready("", false));
    }

    #[test]
    fn hidden_characters_are_written_out() {
        assert_eq!(
            read("if ok {\u{202e} // }\u{200b}\x1b[0m\r".as_bytes()),
            ready("if ok {<U+202E> // }<U+200B><U+001B>[0m<U+000D>", false)
        );
    }

    #[test]
    fn what_is_not_text_is_said_to_be_so() {
        assert_eq!(read(b"\x89PNG\r\n"), TextFileState::NotText);
        assert_eq!(read(b"a\0b"), TextFileState::NotText);
        let large = vec![b'a'; usize::try_from(MOST_BYTES).unwrap_or_default() + 1];
        assert_eq!(read(&large), TextFileState::NotText);
    }

    #[test]
    fn a_long_file_is_cut_and_says_so() {
        let lines = "x\n".repeat(SHOWN_LINES);
        assert_eq!(read(lines.as_bytes()), ready(&lines, false));
        assert_eq!(read(format!("{lines}y").as_bytes()), ready(&lines, true));

        // One long line, cut between letters.
        let wide = "é".repeat(SHOWN_BYTES);
        assert_eq!(
            read(wide.as_bytes()),
            ready(&"é".repeat(SHOWN_BYTES / 2), true)
        );
    }
}
