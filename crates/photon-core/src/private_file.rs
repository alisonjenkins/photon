//! Files of the account and its settings, which other users of the computer have no business
//! reading.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Puts `bytes` in the file at `path`, making its folder if there is none. Only this user can
/// read the file, or a folder made here.
///
/// # Errors
/// The folder cannot be made, or the file cannot be written.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        create_dir(dir)?;
    }
    // Write beside the file and rename over it, so a crash never leaves half a file.
    let mut temporary = path.to_path_buf().into_os_string();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    // What a crash left behind may have been made with other permissions.
    match std::fs::remove_file(&temporary) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(bytes)?;
    drop(file);
    std::fs::rename(&temporary, path)
}

fn create_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path)
            .expect("it is there")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn only_this_user_can_read_the_file_and_a_new_folder() {
        let root = tempfile::tempdir().expect("a folder");
        let dir = root.path().join("photon");
        let path = dir.join("session.json");

        replace(&path, b"first").expect("written");

        assert_eq!(std::fs::read(&path).expect("read"), b"first");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn a_file_others_could_read_becomes_private_when_it_is_written() {
        let root = tempfile::tempdir().expect("a folder");
        let path = root.path().join("session.json");
        let left_over = root.path().join("session.json.tmp");
        for old in [&path, &left_over] {
            std::fs::write(old, b"old").expect("written");
            std::fs::set_permissions(old, std::fs::Permissions::from_mode(0o644)).expect("set");
        }

        replace(&path, b"new").expect("written");

        assert_eq!(std::fs::read(&path).expect("read"), b"new");
        assert_eq!(mode(&path), 0o600);
        assert!(!left_over.exists());
    }
}
