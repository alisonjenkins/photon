//! Starts Photon at login through the desktop's autostart folder, which every desktop that
//! follows the XDG autostart specification reads: `~/.config/autostart`, one file a program.

use std::fs;
use std::io;
use std::path::PathBuf;

use photon_platform::start_at_login::StartAtLogin;

use crate::desktop_entry;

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
        Some(Self {
            file: folder.join(FILE),
            program: desktop_entry::this_program()?,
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
            let entry = desktop_entry::entry(&self.program, "", "")?;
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

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::path::Path;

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
        assert!(entry.contains("\nExec=/opt/photon/photon-iced\n"));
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
}
