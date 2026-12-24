//! What a downloaded file is called, and whether Photon opens it.
//!
//! A sender picks the name, so it is cleaned before it names a file on disk. Every frontend
//! saves files under the same names and opens the same kinds.

/// What a file is called when its sender gave no usable name.
pub const FALLBACK_NAME: &str = "file";

/// File kinds Photon opens with the desktop's default app: documents, pictures, sound and
/// video. Everything else, scripts and programs above all, is only saved. So is a kind that
/// opens in a browser and can carry a script, such as SVG.
const OPENABLE: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "heic", "pdf", "txt", "md", "csv",
    "odt", "ods", "odp", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "rtf", "epub", "mp3", "ogg",
    "oga", "opus", "flac", "wav", "m4a", "aac", "mp4", "m4v", "mkv", "webm", "mov", "avi",
];

/// A remote file name made safe to create in the Downloads folder.
///
/// Only its last path part is kept, without control characters and those that show nothing but
/// change how the rest reads: a name must not look like another kind of file than it is.
/// Empty, `.` and `..` become [`FALLBACK_NAME`].
#[must_use]
pub fn safe_name(remote: &str) -> String {
    let last = remote.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = last.chars().filter(|c| !c.is_control() && !is_unseen(*c)).collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        FALLBACK_NAME.to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// Whether `c` shows nothing itself: it turns the direction of the text around it, or is
/// invisible. The joiners U+200C and U+200D stay, as some scripts and emoji need them.
const fn is_unseen(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

/// The `n`th name to try for `name`: the name itself, then "stem (1).ext", "stem (2).ext"...
#[must_use]
pub fn variant(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} ({n}).{ext}"),
        _ => format!("{name} ({n})"),
    }
}

/// Whether Photon opens a file called `name`, by its extension. See [`OPENABLE`].
#[must_use]
pub fn may_open(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && OPENABLE.contains(&ext.to_ascii_lowercase().as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_name_keeps_only_the_last_part() {
        assert_eq!(safe_name("../../.bashrc"), ".bashrc");
        assert_eq!(safe_name("C:\\Users\\a\\notes.pdf"), "notes.pdf");
        assert_eq!(safe_name("a/b/"), FALLBACK_NAME);
        assert_eq!(safe_name(".."), FALLBACK_NAME);
        assert_eq!(safe_name("  "), FALLBACK_NAME);
        assert_eq!(safe_name("bad\u{7}\nname.txt"), "badname.txt");
    }

    #[test]
    fn safe_name_drops_what_would_disguise_the_kind_of_file() {
        assert_eq!(safe_name("photo\u{202e}gpj.sh"), "photogpj.sh");
        assert_eq!(safe_name("a\u{2066}b\u{200b}c\u{feff}.txt"), "abc.txt");
        assert_eq!(safe_name("\u{200f}\u{2069}"), FALLBACK_NAME);
        // Persian needs the non-joiner, and this emoji is two joined by a joiner.
        assert_eq!(safe_name("می\u{200c}روم.txt"), "می\u{200c}روم.txt");
        assert_eq!(safe_name("👩\u{200d}💻.png"), "👩\u{200d}💻.png");
    }

    #[test]
    fn variants_number_before_the_extension() {
        assert_eq!(variant("notes.pdf", 0), "notes.pdf");
        assert_eq!(variant("notes.pdf", 2), "notes (2).pdf");
        assert_eq!(variant("README", 1), "README (1)");
        assert_eq!(variant(".bashrc", 1), ".bashrc (1)");
    }

    #[test]
    fn only_harmless_kinds_open() {
        assert!(may_open("photo.JPG"));
        assert!(may_open("notes.pdf"));
        assert!(!may_open("run.sh"));
        assert!(!may_open("app.desktop"));
        assert!(!may_open("tool.AppImage"));
        assert!(!may_open("setup.exe"));
        assert!(!may_open("drawing.svg"));
        assert!(!may_open("pdf"));
        assert!(!may_open(".pdf"));
    }
}
