//! The text of a file in a message, read without saving the file.

use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::media::MediaKey;
use crate::session::BoxFuture;

/// The largest file read this way, in bytes. A larger one is saved instead.
pub const MOST_BYTES: u64 = 1024 * 1024;

/// The endings of files that hold text.
const ENDINGS: &[&str] = &[
    "adoc", "asm", "bash", "bat", "c", "cc", "cfg", "conf", "cpp", "cs", "css", "csv", "dart",
    "diff", "env", "fish", "glsl", "go", "gradle", "h", "hpp", "hs", "html", "ini", "java", "js",
    "json", "jsonl", "jsx", "kt", "lock", "log", "lua", "md", "nix", "patch", "php", "pl", "ps1",
    "py", "rb", "rs", "rst", "scala", "sh", "sql", "srt", "svelte", "swift", "tex", "toml", "ts",
    "tsv", "tsx", "txt", "vtt", "vue", "wgsl", "xml", "yaml", "yml", "zig", "zsh",
];

/// Files known by their whole name.
const NAMES: &[&str] = &[
    "changelog", "containerfile", "dockerfile", "justfile", "license", "makefile", "readme",
];

/// Whether a file called `name`, of `size` bytes as its sender says, can be read in the chat.
#[must_use]
pub fn can_read(name: &str, size: Option<u64>) -> bool {
    let fits = size.is_some_and(|size| size <= MOST_BYTES);
    let name = name.trim().to_ascii_lowercase();
    let text = name.rsplit_once('.').map_or_else(
        || NAMES.contains(&name.as_str()),
        |(_, ending)| ENDINGS.contains(&ending),
    );
    fits && text
}

/// What the card has to show.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum TextFileState {
    #[default]
    Loading,
    /// The start of the file. Characters that show as nothing, or turn the text around, are
    /// written out as `<U+202E>`.
    Ready {
        text: Arc<str>,
        /// The file goes on after `text`.
        more: bool,
    },
    /// What came is not text.
    NotText,
    /// It could not be fetched; the cause is in the core's log.
    Failed,
}

// What people write stays out of logs.
impl fmt::Debug for TextFileState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Loading => "Loading",
            Self::Ready { .. } => "Ready",
            Self::NotText => "NotText",
            Self::Failed => "Failed",
        })
    }
}

/// The open card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFileVm {
    pub key: MediaKey,
    pub name: Arc<str>,
    pub state: TextFileState,
}

/// Reading a text file in the chat.
pub trait TextFileApi: Sized {
    /// The open card; `None` while it is closed.
    fn text_file(&self) -> &Observable<Option<TextFileVm>>;

    /// Open the card on the file `key` of the open room. The GUI runs the future; what it finds
    /// is in [`Self::text_file`]. Offer it where [`can_read`] says so.
    fn open_text_file(&self, key: &MediaKey, name: &str) -> BoxFuture<()>;

    /// Close the card.
    fn close_text_file(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_code_can_be_read_and_other_files_cannot() {
        for name in ["notes.txt", "MAIN.RS", "Dockerfile", "archive.tar.log", ".env"] {
            assert!(can_read(name, Some(10)), "{name}");
        }
        for name in ["photo.png", "setup.exe", "notes.pdf", "txt", "", "makefile.zip"] {
            assert!(!can_read(name, Some(10)), "{name}");
        }
    }

    #[test]
    fn a_file_too_large_or_of_unknown_size_is_not_offered() {
        assert!(can_read("a.log", Some(MOST_BYTES)));
        assert!(!can_read("a.log", Some(MOST_BYTES + 1)));
        assert!(!can_read("a.log", None));
    }
}
