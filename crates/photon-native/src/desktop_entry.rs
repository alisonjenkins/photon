//! Desktop entries: the files that tell a Linux desktop how to start a program.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The program that is running, by a path that lasts. `None` when it is not known.
pub fn this_program() -> Option<PathBuf> {
    let running = std::env::current_exe().ok()?;
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    if let Some(image) = app_image(&running, var("APPIMAGE"), var("APPDIR")) {
        return Some(image);
    }
    let search = std::env::var_os("PATH").unwrap_or_default();
    Some(lasting(&running, std::env::split_paths(&search)))
}

/// The `AppImage` that `running` was started from. It runs from a folder that is gone once it
/// ends, and names itself in `APPIMAGE` and that folder in `APPDIR`. Every program started from
/// one gets both, so they only count when `running` is in that folder.
fn app_image(running: &Path, image: Option<PathBuf>, folder: Option<PathBuf>) -> Option<PathBuf> {
    let folder = folder.filter(|folder| folder.is_absolute())?;
    image.filter(|image| image.is_absolute() && running.starts_with(folder))
}

/// The path that should still start Photon after an update: the one the user's `PATH` finds
/// `running` by. Under Nix, `running` itself is in a folder that goes with the version.
fn lasting(running: &Path, mut search: impl Iterator<Item = PathBuf>) -> PathBuf {
    let Some(name) = running.file_name().and_then(|name| name.to_str()) else {
        return running.to_owned();
    };
    // Nix wraps a program in a script with its name, and renames the program so.
    let name = name
        .strip_prefix('.')
        .and_then(|name| name.strip_suffix("-wrapped"))
        .unwrap_or(name);
    let folder = running.parent();
    search
        .find_map(|dir| {
            let found = dir.join(name);
            let real = fs::canonicalize(&found).ok()?;
            // Another build with the same name is not this one.
            (dir.is_absolute() && real.parent() == folder).then_some(found)
        })
        .unwrap_or_else(|| {
            let script = running.with_file_name(name);
            if script.exists() {
                script
            } else {
                running.to_owned()
            }
        })
}

/// The desktop entry that starts `program` with `argument`, with the lines `more` at its end.
///
/// # Errors
/// When the path cannot stand in an entry.
pub fn entry(program: &Path, argument: &str, more: &str) -> io::Result<String> {
    let program = program
        .to_str()
        // `%%` should stand for a percent sign, but systemd and GNOME then find no program.
        .filter(|program| !program.contains(|letter: char| letter.is_control() || letter == '%'))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the path to Photon has characters a desktop file can't hold",
            )
        })?;
    // The value's own escape is undone first, then the quotes of the command line.
    let value = |text: &str| text.replace('\\', r"\\");
    let plain = |letter: char| letter.is_alphanumeric() || "/._-+@:,=".contains(letter);
    let command = if program.chars().all(plain) {
        // `xdg-open` takes quotes for part of the name, so they stay out where they can.
        program.to_owned()
    } else {
        let mut quoted = String::from('"');
        for letter in program.chars() {
            match letter {
                '"' | '`' | '$' | '\\' => quoted.extend(['\\', letter]),
                _ => quoted.push(letter),
            }
        }
        quoted.push('"');
        value(&quoted)
    };
    let space = if argument.is_empty() { "" } else { " " };
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Photon\nComment=Matrix chat and calls\n\
         TryExec={}\nExec={command}{space}{argument}\nTerminal=false\n{more}",
        value(program),
    ))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn odd_characters_in_the_path_are_escaped() {
        let entry = entry(Path::new(r#"/a b/$x/"q"/c\d"#), "", "").expect("an entry");
        assert!(entry.contains(r#"TryExec=/a b/$x/"q"/c\\d"#));
        assert!(entry.contains(r#"Exec="/a b/\\$x/\\"q\\"/c\\\\d""#));
        for path in ["/a\nExec=evil", "/100%/photon-iced"] {
            assert!(super::entry(Path::new(path), "", "").is_err(), "{path}");
        }
    }

    #[test]
    fn an_app_image_is_started_by_its_own_file() {
        let image = || Some(PathBuf::from("/home/ada/Photon.AppImage"));
        let folder = || Some(PathBuf::from("/tmp/.mount_PhotonAb"));
        let inside = Path::new("/tmp/.mount_PhotonAb/usr/bin/photon-iced");
        assert_eq!(app_image(inside, image(), folder()), image());
        // Another program's image, which started this one.
        let own = Path::new("/usr/bin/photon-iced");
        assert_eq!(app_image(own, image(), folder()), None);
        assert_eq!(app_image(inside, None, folder()), None);
        assert_eq!(app_image(inside, image(), None), None);
        assert_eq!(app_image(inside, image(), Some(PathBuf::new())), None);
    }

    #[test]
    fn the_path_that_outlives_an_update_is_used() {
        let root = tempfile::tempdir().expect("a folder");
        let root = root.path().canonicalize().expect("a real path");
        let version = root.join("store/photon-1/bin");
        let profile = root.join("profile/bin");
        fs::create_dir_all(&version).expect("made");
        fs::create_dir_all(profile.parent().expect("a parent")).expect("made");
        symlink(&version, &profile).expect("linked");
        for name in ["photon-iced", ".photon-iced-wrapped"] {
            fs::write(version.join(name), "").expect("written");
        }
        let search = || [root.join("other"), profile.clone()].into_iter();
        let script = profile.join("photon-iced");
        assert_eq!(lasting(&version.join("photon-iced"), search()), script);
        assert_eq!(
            lasting(&version.join(".photon-iced-wrapped"), search()),
            script
        );

        // A build that is not the installed one starts itself.
        let mine = root.join("target/photon-iced");
        assert_eq!(lasting(&mine, search()), mine);
        // Not installed, the wrapped program still needs its script.
        assert_eq!(
            lasting(&version.join(".photon-iced-wrapped"), std::iter::empty()),
            version.join("photon-iced")
        );
    }
}
