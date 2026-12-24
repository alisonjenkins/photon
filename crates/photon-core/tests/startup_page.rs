//! Starting at login and opening `matrix:` links, through the settings page (spec 021, D4, D5).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use photon_api::settings::{Control, Edit, SettingsApi, SettingsEditError};
use photon_core::Core;
use photon_platform::matrix_links::MatrixLinks;
use photon_platform::start_at_login::StartAtLogin;

#[derive(Default)]
struct Desktop {
    on: AtomicBool,
    full: AtomicBool,
}

impl StartAtLogin for Desktop {
    fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    fn set(&self, on: bool) -> io::Result<()> {
        if self.full.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.on.store(on, Ordering::SeqCst);
        Ok(())
    }
}

/// The switch as shown; `None` without a page.
fn shown(core: &Core<()>) -> Option<bool> {
    let vm = core.settings().snapshot();
    let page = vm.pages.iter().find(|page| page.info.id == "startup")?;
    match page.rows.first()?.control {
        Control::Toggle(on) => Some(on),
        _ => None,
    }
}

fn switch(core: &Core<()>, on: bool) -> Result<(), SettingsEditError> {
    core.edit_setting("startup", "at-login", Edit::Toggle(on))
}

#[test]
fn there_is_no_page_where_the_platform_has_no_list() {
    let core = Core::new(()).0;
    core.settings_opened();
    assert_eq!(shown(&core), None);
    assert!(switch(&core, true).is_err());
}

#[test]
fn the_switch_changes_the_desktops_list_and_follows_it() {
    let desktop = Arc::new(Desktop::default());
    let core = Core::new(()).0;
    core.use_start_at_login(desktop.clone());
    assert_eq!(shown(&core), Some(false));
    switch(&core, true).unwrap();
    assert!(StartAtLogin::is_on(&*desktop));
    assert_eq!(shown(&core), Some(true));

    // Another program took Photon off the list.
    StartAtLogin::set(&*desktop, false).unwrap();
    core.settings_opened();
    assert_eq!(shown(&core), Some(false));
}

#[test]
fn a_change_that_fails_is_said_and_the_switch_stays() {
    let desktop = Arc::new(Desktop::default());
    desktop.full.store(true, Ordering::SeqCst);
    let core = Core::new(()).0;
    core.use_start_at_login(desktop);
    assert!(matches!(
        switch(&core, true),
        Err(SettingsEditError::Save { .. })
    ));
    assert_eq!(shown(&core), Some(false));
}

impl MatrixLinks for Desktop {
    fn is_on(&self) -> bool {
        StartAtLogin::is_on(self)
    }

    fn set(&self, on: bool) -> io::Result<()> {
        StartAtLogin::set(self, on)
    }
}

#[test]
fn links_open_in_photon_once_switched_on() {
    let desktop = Arc::new(Desktop::default());
    let core = Core::new(()).0;
    let switch = |on| core.edit_setting("startup", "matrix-links", Edit::Toggle(on));
    assert!(switch(true).is_err(), "there is no desktop to ask");
    core.use_matrix_links(desktop.clone());
    assert_eq!(shown(&core), Some(false));
    switch(true).unwrap();
    assert!(MatrixLinks::is_on(&*desktop));
    assert_eq!(shown(&core), Some(true));

    desktop.full.store(true, Ordering::SeqCst);
    assert!(matches!(switch(false), Err(SettingsEditError::Save { .. })));
    assert_eq!(shown(&core), Some(true));
}
