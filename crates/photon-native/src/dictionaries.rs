//! The Hunspell dictionaries installed on this computer, where every Linux program looks for them.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::{env, fs, io};

use photon_platform::dictionaries::{Dictionaries, DictionaryFiles};

/// The dictionaries in the system's and the user's folders.
#[derive(Debug)]
pub struct Hunspell {
    /// The folders looked in; the first with a language has it.
    folders: Vec<PathBuf>,
}

impl Default for Hunspell {
    fn default() -> Self {
        Self::new()
    }
}

impl Hunspell {
    #[must_use]
    pub fn new() -> Self {
        let split = |paths: OsString| env::split_paths(&paths).collect::<Vec<_>>();
        let own = env::var_os("DICPATH").map(split).unwrap_or_default();
        let system = env::var_os("XDG_DATA_DIRS")
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let shared = dirs::data_dir().into_iter().chain(split(system));
        let folders = own
            .into_iter()
            .chain(shared.flat_map(|dir| [dir.join("hunspell"), dir.join("myspell")]))
            .collect();
        Self { folders }
    }

    /// Each language with the path of its files, without their ending.
    fn found(&self) -> BTreeMap<String, PathBuf> {
        let mut found = BTreeMap::new();
        let files = self
            .folders
            .iter()
            .filter_map(|folder| fs::read_dir(folder).ok())
            .flatten()
            .flatten()
            .map(|entry| entry.path());
        for words in files {
            let is_words = words.extension().is_some_and(|ending| ending == "dic");
            let Some(language) = words.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            if is_words && words.with_extension("aff").is_file() {
                found
                    .entry(language.to_owned())
                    .or_insert_with(|| words.with_extension(""));
            }
        }
        found
    }
}

impl Dictionaries for Hunspell {
    fn languages(&self) -> Vec<String> {
        self.found().into_keys().collect()
    }

    fn own_language(&self) -> Option<String> {
        desktop_language()
    }

    fn read(&self, language: &str) -> io::Result<DictionaryFiles> {
        let path = self
            .found()
            .remove(language)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let affixes = fs::read(path.with_extension("aff"))?;
        let encoding = encoding_of(&affixes);
        Ok(DictionaryFiles {
            affixes: decode(affixes, &encoding)?,
            words: decode(fs::read(path.with_extension("dic"))?, &encoding)?,
        })
    }
}

/// The language the desktop is set to, such as `en_GB`.
#[must_use]
pub fn desktop_language() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|locale| language_of(&locale))
}

/// The language of `locale`, such as `en_GB` of `en_GB.UTF-8`.
fn language_of(locale: &str) -> Option<String> {
    let language = locale.split(['.', '@']).next()?;
    (!matches!(language, "" | "C" | "POSIX")).then(|| language.to_owned())
}

/// What an affix file's `SET` line says its dictionary is written in.
fn encoding_of(affixes: &[u8]) -> String {
    affixes
        .split(|byte| *byte == b'\n')
        .find_map(|line| line.strip_prefix(b"SET "))
        .map(|name| String::from_utf8_lossy(name).trim().to_uppercase())
        .unwrap_or_default()
}

/// `bytes` as text. Older dictionaries are not in UTF-8: Latin-1, where each byte is the
/// character of that number, is the one read here.
fn decode(bytes: Vec<u8>, encoding: &str) -> io::Result<String> {
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text
            .strip_prefix('\u{feff}')
            .map(str::to_owned)
            .unwrap_or(text)),
        Err(error) if matches!(encoding, "ISO8859-1" | "ISO-8859-1" | "") => {
            Ok(error.into_bytes().into_iter().map(char::from).collect())
        }
        Err(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the dictionary is in {encoding}, which Photon can't read"),
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (name, bytes) in files {
            fs::write(folder.path().join(name), bytes).unwrap();
        }
        folder
    }

    #[test]
    fn a_language_needs_both_files_and_the_first_folder_wins() {
        let own = folder(&[("en_GB.aff", b""), ("en_GB.dic", b"1\nmine")]);
        let system = folder(&[
            ("en_GB.aff", b""),
            ("en_GB.dic", b"1\ntheirs"),
            ("de_DE.aff", b""),
            ("de_DE.dic", b"0"),
            ("fr_FR.dic", b"0"),
            ("hyph_en_GB.dic", b"0"),
        ]);
        let hunspell = Hunspell {
            folders: vec!["/nowhere".into(), own.path().into(), system.path().into()],
        };
        assert_eq!(hunspell.languages(), ["de_DE", "en_GB"]);
        assert_eq!(hunspell.read("en_GB").unwrap().words, "1\nmine");
        assert_eq!(
            hunspell.read("fr_FR").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn latin_1_is_read_and_what_is_not_known_is_refused() {
        let folder = folder(&[
            ("sv.aff", b"SET ISO8859-1\r\n"),
            ("sv.dic", b"1\n\xe5r"),
            ("ru.aff", b"SET KOI8-R\n"),
            ("ru.dic", b"1\n\xe5r"),
            ("en.aff", b"\xef\xbb\xbfSET UTF-8\n"),
            ("en.dic", b"\xef\xbb\xbf1\nword"),
        ]);
        let hunspell = Hunspell {
            folders: vec![folder.path().into()],
        };
        assert_eq!(hunspell.read("sv").unwrap().words, "1\når");
        assert_eq!(
            hunspell.read("ru").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(hunspell.read("en").unwrap().words, "1\nword");
    }

    #[test]
    fn the_locale_names_the_language() {
        assert_eq!(language_of("en_GB.UTF-8").as_deref(), Some("en_GB"));
        assert_eq!(language_of("de_DE@euro").as_deref(), Some("de_DE"));
        assert_eq!(language_of("C.UTF-8"), None);
        assert_eq!(language_of("POSIX"), None);
    }
}
