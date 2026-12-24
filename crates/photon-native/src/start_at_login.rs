//! Starts Photon at login through the desktop's autostart folder, which every desktop that
//! follows the XDG autostart specification reads: `~/.config/autostart`, one file a program.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use photon_platform::start_at_login::StartAtLogin;

/// Photon's file in the folder.
const FILE: &str = "com.alisonjenkins.photon.desktop";

/// The autostart folder of the user's desktop.
#[derive(Debug, Clone)]
pub struct Autostart {
    file: PathBuf,
    program: PathBuf,
}

impl Autostart {
    /// The user's folder, and the program that is running now. `None` when either is not known.
    #[must_use]
    pub fn new() -> Option<Self> {
        let folder = dirs::config_dir()?.join("autostart");
        let running = std::env::current_exe().ok()?;
        let search = std::env::var_os("PATH").unwrap_or_default();
        let program = lasting(&running, std::env::split_paths(&search));
        Some(Self {
            file: folder.join(FILE),
            program,
        })
    }
}

impl StartAtLogin for Autostart {
    fn is_on(&self) -> bool {
        // Desktops switch an entry off with one of these lines, as GNOME's and KDE's own
        // settings do.
        let off = ["Hidden=true", "X-GNOME-Autostart-enabled=false"];
        fs::read_to_string(&self.file)
            .is_ok_and(|entry| !entry.lines().any(|line| off.contains(&line.trim())))
    }

    fn set(&self, on: bool) -> io::Result<()> {
        if on {
            let entry = entry(&self.program)?;
            if let Some(folder) = self.file.parent() {
                fs::create_dir_all(folder)?;
            }
            return fs::write(&self.file, entry);
        }
        match fs::remove_file(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }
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

/// The desktop entry that starts `program`.
fn entry(program: &Path) -> io::Result<String> {
    let program = program
        .to_str()
        // `%%` should stand for a percent sign, but systemd and GNOME then find no program.
        .filter(|program| !program.contains(|letter: char| letter.is_control() || letter == '%'))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the path to Photon has characters an autostart file can't hold",
            )
        })?;
    // The value's own escape is undone first, then the quotes of the command line.
    let value = |text: &str| text.replace('\\', r"\\");
    let mut quoted = String::new();
    for letter in program.chars() {
        match letter {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', letter]),
            _ => quoted.push(letter),
        }
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Photon\nComment=Matrix chat and calls\n\
         TryExec={}\nExec=\"{}\"\nTerminal=false\n",
        value(program),
        value(&quoted),
    ))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn autostart(home: &Path) -> Autostart {
        Autostart {
            file: home.join("autostart").join(FILE),
            program: "/opt/photon/photon-iced".into(),
        }
    }

    #[test]
    fn switching_on_writes_the_entry_and_off_removes_it() {
        let home = tempfile::tempdir().expect("a folder");
        let login = autostart(home.path());
        assert!(!login.is_on());
        login.set(false).expect("already off");
        login.set(true).expect("on");
        assert!(login.is_on());
        let entry = fs::read_to_string(&login.file).expect("the entry");
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(entry.contains("\nExec=\"/opt/photon/photon-iced\"\n"));
        login.set(false).expect("off");
        assert!(!login.is_on() && !login.file.exists());
    }

    #[test]
    fn an_entry_the_desktop_switched_off_is_off_until_switched_on_here() {
        let home = tempfile::tempdir().expect("a folder");
        let login = autostart(home.path());
        for line in ["Hidden=true", "X-GNOME-Autostart-enabled=false"] {
            login.set(true).expect("on");
            let entry = fs::read_to_string(&login.file).expect("the entry");
            fs::write(&login.file, format!("{entry}{line}\n")).expect("written");
            assert!(!login.is_on(), "{line}");
            login.set(true).expect("on");
            assert!(login.is_on());
        }
    }

    #[test]
    fn odd_characters_in_the_path_are_escaped() {
        let entry = entry(Path::new(r#"/a b/$x/"q"/c\d"#)).expect("an entry");
        assert!(entry.contains(r#"TryExec=/a b/$x/"q"/c\\d"#));
        assert!(entry.contains(r#"Exec="/a b/\\$x/\\"q\\"/c\\\\d""#));
        for path in ["/a\nExec=evil", "/100%/photon-iced"] {
            assert!(super::entry(Path::new(path)).is_err(), "{path}");
        }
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
