//! The files of the models that run on this computer, as they are fetched and kept.

use std::fs;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;

use photon_platform::captions::PartWriter;
use sha2::Digest as _;
use sha2::Sha256;

/// Whether the file `name` of so many `bytes` is in `dir`. It was checked as it was fetched,
/// and only then given its name.
pub fn is_here(dir: &Path, name: &str, bytes: u64) -> bool {
    fs::metadata(dir.join(name)).is_ok_and(|kept| kept.len() == bytes)
}

/// A file of the model as it comes. It has another name until it is whole.
pub struct Part {
    sha256: &'static str,
    open: Option<File>,
    coming: PathBuf,
    place: PathBuf,
    left: u64,
    digest: Sha256,
}

impl Part {
    /// Room in `dir`, which is made if need be, for the file `name` of so many `bytes`.
    ///
    /// # Errors
    /// The reason, in words for the user, when there is none.
    pub fn new(dir: &Path, name: &str, bytes: u64, sha256: &'static str) -> Result<Self, String> {
        let words = |error: std::io::Error| error.to_string();
        fs::create_dir_all(dir).map_err(words)?;
        let coming = dir.join(format!("{name}.part"));
        Ok(Self {
            open: Some(File::create(&coming).map_err(words)?),
            coming,
            place: dir.join(name),
            left: bytes,
            digest: Sha256::new(),
            sha256,
        })
    }
}

impl PartWriter for Part {
    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.left = self
            .left
            .checked_sub(count)
            .ok_or_else(|| "the file is longer than it should be".to_owned())?;
        self.digest.update(bytes);
        let Some(open) = &mut self.open else {
            return Err("the file is closed".to_owned());
        };
        open.write_all(bytes).map_err(|error| error.to_string())
    }

    fn finish(mut self: Box<Self>) -> Result<(), String> {
        if self.left > 0 {
            return Err("the file is not whole".to_owned());
        }
        let digest = std::mem::take(&mut self.digest).finalize();
        let digits = |byte: &u8| [byte >> 4, byte & 15].map(u32::from);
        let digits = digest.iter().flat_map(digits);
        if !digits.eq(self.sha256.chars().filter_map(|c| c.to_digit(16))) {
            return Err("the file is not the one expected".to_owned());
        }
        if let Some(open) = self.open.take() {
            open.sync_all().map_err(|error| error.to_string())?;
        }
        fs::rename(&self.coming, &self.place).map_err(|error| error.to_string())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // It is gone once the file has its name; what is left of a stopped one goes here.
        let _ = fs::remove_file(&self.coming);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    /// Of the four bytes "test".
    const SUM: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn part(dir: &Path) -> Box<Part> {
        Box::new(Part::new(dir, "small", 4, SUM).unwrap())
    }

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_part_has_its_name_once_it_is_the_one_expected() {
        let dir = tempfile::tempdir().unwrap();
        let mut whole = part(dir.path());
        whole.write(b"te").unwrap();
        whole.write(b"st").unwrap();
        assert!(!is_here(dir.path(), "small", 4));
        whole.finish().unwrap();
        assert!(is_here(dir.path(), "small", 4));
        assert_eq!(names(dir.path()), ["small"]);
    }

    #[test]
    fn a_part_that_is_short_long_other_or_dropped_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut short = part(dir.path());
        short.write(b"tes").unwrap();
        assert!(short.finish().is_err());
        let mut long = part(dir.path());
        assert!(long.write(b"tests").is_err());
        drop(long);
        let mut other = part(dir.path());
        other.write(b"tost").unwrap();
        assert!(other.finish().is_err());
        drop(part(dir.path()));
        assert!(names(dir.path()).is_empty());
    }
}
