//! Makes Photon the app for `matrix:` links on desktops that follow the XDG rules.
//!
//! An entry in the user's applications folder says that Photon opens them, and `mimeapps.list`
//! that it is the one to use.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use photon_platform::matrix_links::MatrixLinks;

use crate::desktop_entry;

/// Photon's entry for links. It has a name of its own, so that it does not hide the entry of an
/// installed Photon from the menu.
const FILE: &str = "com.alisonjenkins.photon.links.desktop";

/// What `matrix:` links are called where apps are chosen.
const KIND: &str = "x-scheme-handler/matrix";

/// The part of `mimeapps.list` that says which app is used, first choice first.
const DEFAULT: &str = "[Default Applications]";

/// The part that says which apps can be used, besides what their entries say.
const ADDED: &str = "[Added Associations]";

/// The user's choice of app for `matrix:` links.
#[derive(Debug, Clone)]
pub struct LinkApps {
    entry: PathBuf,
    /// The lists of choices, the one that counts most first.
    lists: Vec<PathBuf>,
    program: PathBuf,
}

impl LinkApps {
    /// The user's folders, and the program that is running now. `None` when one is not known.
    #[must_use]
    pub fn new() -> Option<Self> {
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        Some(Self {
            entry: dirs::data_dir()?.join("applications").join(FILE),
            lists: lists(&dirs::config_dir()?, &desktops),
            program: desktop_entry::this_program()?,
        })
    }

    /// The app that links open in, and the list that says so.
    fn chosen(&self) -> Option<(&Path, String)> {
        self.lists.iter().find_map(|list| {
            let text = fs::read_to_string(list).ok()?;
            let app = apps(&text, DEFAULT).into_iter().next()?.to_owned();
            Some((list.as_path(), app))
        })
    }

    fn choose(&self) -> io::Result<()> {
        let more = format!("NoDisplay=true\nMimeType={KIND};\n");
        let entry = desktop_entry::entry(&self.program, "%u", &more)?;
        if let Some(folder) = self.entry.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.entry, entry)?;
        // The list that decides now has to be the one to change.
        let list = self.chosen().map(|(list, _)| list.to_owned());
        let Some(list) = list.or_else(|| self.lists.last().cloned()) else {
            return Ok(());
        };
        change(&list, |text| {
            let first = |apps: Vec<&str>| -> Vec<String> {
                let others = apps.into_iter().filter(|app| *app != FILE);
                std::iter::once(FILE)
                    .chain(others)
                    .map(str::to_owned)
                    .collect()
            };
            with_apps(&with_apps(text, DEFAULT, first), ADDED, first)
        })
    }

    fn leave(&self) -> io::Result<()> {
        for list in &self.lists {
            change(list, |text| {
                let others = |apps: Vec<&str>| -> Vec<String> {
                    let others = apps.into_iter().filter(|app| *app != FILE);
                    others.map(str::to_owned).collect()
                };
                with_apps(&with_apps(text, DEFAULT, others), ADDED, others)
            })?;
        }
        match fs::remove_file(&self.entry) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }
}

impl MatrixLinks for LinkApps {
    fn is_on(&self) -> bool {
        self.entry.exists() && self.chosen().is_some_and(|(_, app)| app == FILE)
    }

    fn set(&self, on: bool) -> io::Result<()> {
        if on { self.choose() } else { self.leave() }
    }
}

/// The lists in `folder`: one for each of `desktops`, as in `GNOME-Classic:GNOME`, then the one
/// for all.
fn lists(folder: &Path, desktops: &str) -> Vec<PathBuf> {
    desktops
        .split(':')
        .filter(|desktop| !desktop.is_empty() && !desktop.contains('/'))
        .map(|desktop| folder.join(format!("{}-mimeapps.list", desktop.to_lowercase())))
        .chain([folder.join("mimeapps.list")])
        .collect()
}

/// Replace what `list` says by what `changed` makes of it, all at once, so that a full disk
/// cannot leave half of the user's choices.
fn change(list: &Path, changed: impl Fn(&str) -> String) -> io::Result<()> {
    let before = match fs::read_to_string(list) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        read => read?,
    };
    let after = changed(&before);
    if after == before {
        return Ok(());
    }
    // A link to a list kept elsewhere stays one.
    let list = fs::canonicalize(list).unwrap_or_else(|_| list.to_owned());
    if let Some(folder) = list.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = list.with_extension("list.photon-new");
    let written = fs::write(&new, after).and_then(|()| {
        if let Ok(about) = fs::metadata(&list) {
            fs::set_permissions(&new, about.permissions())?;
        }
        fs::rename(&new, &list)
    });
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

/// The apps for `matrix:` links that `line` lists, if it is about those.
fn apps_on(line: &str) -> Option<Vec<&str>> {
    let (kind, apps) = line.split_once('=')?;
    let apps = apps.split(';').map(str::trim).filter(|app| !app.is_empty());
    (kind.trim() == KIND).then(|| apps.collect())
}

/// The apps that `part` of `text` lists for `matrix:` links.
fn apps<'a>(text: &'a str, part: &str) -> Vec<&'a str> {
    text.lines()
        .skip_while(|line| line.trim() != part)
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .find_map(apps_on)
        .unwrap_or_default()
}

/// `text` with what `chosen` makes of the apps that its `part` lists for `matrix:` links. All
/// other lines stay as they are.
fn with_apps(text: &str, part: &str, chosen: impl Fn(Vec<&str>) -> Vec<String>) -> String {
    let chosen = chosen(apps(text, part));
    let line = (!chosen.is_empty()).then(|| format!("{KIND}={};\n", chosen.join(";")));
    let mut changed = String::with_capacity(text.len());
    let mut inside = false;
    let mut line = line;
    for old in text.split_inclusive('\n') {
        if old.trim_start().starts_with('[') {
            inside = old.trim() == part;
            changed.push_str(old);
            if inside && let Some(line) = line.take() {
                if !old.ends_with('\n') {
                    changed.push('\n');
                }
                changed.push_str(&line);
            }
        } else if !(inside && apps_on(old).is_some()) {
            changed.push_str(old);
        }
    }
    if let Some(line) = line {
        if !changed.is_empty() && !changed.ends_with('\n') {
            changed.push('\n');
        }
        if !changed.is_empty() {
            changed.push('\n');
        }
        changed.push_str(part);
        changed.push('\n');
        changed.push_str(&line);
    }
    changed
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    const THEIRS: &str = "# mine\n[Added Associations]\nimage/png=gimp.desktop;\n\n\
        [Default Applications]\ntext/html=firefox.desktop\n\
        x-scheme-handler/matrix=element.desktop\n";

    fn link_apps(home: &Path) -> LinkApps {
        LinkApps {
            entry: home.join("share/applications").join(FILE),
            lists: lists(&home.join("config"), "niri"),
            program: "/opt/photon/photon-iced".into(),
        }
    }

    fn list(home: &Path, name: &str, text: &str) -> PathBuf {
        let list = home.join("config").join(name);
        fs::create_dir_all(home.join("config")).expect("made");
        fs::write(&list, text).expect("written");
        list
    }

    #[test]
    fn switching_on_and_off_leaves_nothing_behind() {
        let home = tempfile::tempdir().expect("a folder");
        let apps = link_apps(home.path());
        assert!(!apps.is_on());
        apps.set(false).expect("already off");
        assert!(!home.path().join("config").exists());
        apps.set(true).expect("on");
        assert!(apps.is_on());
        let entry = fs::read_to_string(&apps.entry).expect("the entry");
        assert!(entry.contains("\nExec=/opt/photon/photon-iced %u\n"));
        assert!(entry.contains("\nMimeType=x-scheme-handler/matrix;\n"));
        apps.set(false).expect("off");
        assert!(!apps.is_on() && !apps.entry.exists());
    }

    #[test]
    fn the_app_before_is_used_again_and_other_choices_stay() {
        let home = tempfile::tempdir().expect("a folder");
        let list = list(home.path(), "mimeapps.list", THEIRS);
        let link_apps = link_apps(home.path());
        assert!(!link_apps.is_on());
        for _ in 0..2 {
            link_apps.set(true).expect("on");
            assert!(link_apps.is_on());
        }
        let on = fs::read_to_string(&list).expect("the list");
        assert_eq!(apps(&on, DEFAULT), [FILE, "element.desktop"]);
        assert_eq!(apps(&on, ADDED), [FILE]);
        for kept in [
            "# mine",
            "image/png=gimp.desktop;",
            "text/html=firefox.desktop",
        ] {
            assert!(on.contains(&format!("{kept}\n")), "{kept}");
        }
        link_apps.set(false).expect("off");
        let off = fs::read_to_string(&list).expect("the list");
        let sorted = |text: &str| {
            let mut lines: Vec<_> = text
                .lines()
                .map(|line| line.trim_end_matches(';').to_owned())
                .collect();
            lines.sort();
            lines
        };
        assert_eq!(sorted(&off), sorted(THEIRS));
    }

    #[test]
    fn the_list_of_the_desktop_in_use_counts_most() {
        let home = tempfile::tempdir().expect("a folder");
        list(home.path(), "mimeapps.list", THEIRS);
        let niri = list(home.path(), "niri-mimeapps.list", THEIRS);
        let link_apps = link_apps(home.path());
        link_apps.set(true).expect("on");
        assert!(link_apps.is_on());
        assert!(fs::read_to_string(&niri).expect("the list").contains(FILE));
        link_apps.set(false).expect("off");
        assert!(!fs::read_to_string(&niri).expect("the list").contains(FILE));
    }

    #[test]
    fn another_app_chosen_since_or_a_lost_entry_is_off() {
        let home = tempfile::tempdir().expect("a folder");
        let link_apps = link_apps(home.path());
        link_apps.set(true).expect("on");
        fs::remove_file(&link_apps.entry).expect("removed");
        assert!(!link_apps.is_on());
        link_apps.set(true).expect("on");
        list(home.path(), "mimeapps.list", THEIRS);
        assert!(!link_apps.is_on());
    }

    #[test]
    fn a_list_kept_elsewhere_stays_a_link_to_it() {
        let home = tempfile::tempdir().expect("a folder");
        let kept = home.path().join("dotfiles.list");
        fs::write(&kept, THEIRS).expect("written");
        fs::create_dir_all(home.path().join("config")).expect("made");
        let link = home.path().join("config/mimeapps.list");
        symlink(&kept, &link).expect("linked");
        link_apps(home.path()).set(true).expect("on");
        assert!(fs::symlink_metadata(&link).expect("there").is_symlink());
        assert!(fs::read_to_string(&kept).expect("the list").contains(FILE));
    }

    #[test]
    fn a_list_without_a_last_line_end_or_the_part_is_added_to() {
        let first = |_: Vec<&str>| vec![FILE.to_owned()];
        let line = format!("{KIND}={FILE};\n");
        assert_eq!(with_apps("", DEFAULT, first), format!("{DEFAULT}\n{line}"));
        assert_eq!(
            with_apps(DEFAULT, DEFAULT, first),
            format!("{DEFAULT}\n{line}")
        );
        assert_eq!(
            with_apps("[Other]\na=b", DEFAULT, first),
            format!("[Other]\na=b\n\n{DEFAULT}\n{line}")
        );
    }
}
