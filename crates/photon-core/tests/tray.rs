//! The tray icon: its switch, what it says, and closing the window (spec 021, D4).
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::settings::{Edit, SettingsApi};
use photon_core::Core;
use photon_core::settings::{FsStorage, SettingsService};
use photon_platform::tray::{OnTrayPress, Tray, TrayPress, TrayState};

#[derive(Default)]
struct Bar {
    icon: Mutex<Option<TrayState>>,
    pressed: Mutex<Option<OnTrayPress>>,
    gone: AtomicBool,
}

impl Bar {
    fn press(&self, press: TrayPress) {
        let pressed = self.pressed.lock().unwrap().clone().expect("a listener");
        pressed(press);
    }

    fn label(&self) -> Option<String> {
        self.icon
            .lock()
            .unwrap()
            .as_ref()
            .map(|icon| icon.label.clone())
    }
}

impl Tray for Bar {
    fn listen(&self, pressed: OnTrayPress) {
        *self.pressed.lock().unwrap() = Some(pressed);
    }

    fn show(&self, state: TrayState) {
        *self.icon.lock().unwrap() = Some(state);
    }

    fn hide(&self) {
        *self.icon.lock().unwrap() = None;
    }

    fn is_visible(&self) -> bool {
        !self.gone.load(Ordering::SeqCst) && self.icon.lock().unwrap().is_some()
    }
}

#[derive(Default)]
struct Pushed(Mutex<Vec<Event>>);

impl EventSink for Pushed {
    fn push(&self, event: Event) {
        self.0.lock().unwrap().push(event);
    }
}

fn core(dir: &std::path::Path) -> Core<()> {
    let settings = SettingsService::new(
        Arc::new(FsStorage),
        Some(dir.to_owned()),
        photon_core::request_ui_wake,
    );
    Core::new(()).0.with_settings(settings)
}

fn switch(core: &Core<()>, on: bool) {
    core.edit_setting("startup", "tray", Edit::Toggle(on))
        .unwrap();
}

#[test]
fn the_icon_shows_only_when_asked_for_and_comes_back_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let bar = Arc::new(Bar::default());
    let first = core(dir.path());
    first.use_tray(bar.clone());
    assert_eq!(bar.label(), None);
    assert!(!first.stays_when_closed());
    switch(&first, true);
    assert_eq!(bar.label().as_deref(), Some("Photon"));
    assert!(first.stays_when_closed());

    let bar = Arc::new(Bar::default());
    let second = core(dir.path());
    second.use_tray(bar.clone());
    assert_eq!(bar.label().as_deref(), Some("Photon"));
    switch(&second, false);
    assert_eq!(bar.label(), None);
    assert!(!second.stays_when_closed());
}

#[test]
fn closing_the_window_ends_the_app_when_no_tray_holds_the_icon() {
    let dir = tempfile::tempdir().unwrap();
    let bar = Arc::new(Bar::default());
    let core = core(dir.path());
    core.use_tray(bar.clone());
    switch(&core, true);
    bar.gone.store(true, Ordering::SeqCst);
    assert!(!core.stays_when_closed());
}

#[test]
fn the_icon_asks_for_the_window_and_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let bar = Arc::new(Bar::default());
    let core = core(dir.path());
    let pushed = Arc::new(Pushed::default());
    core.attach_events(pushed.clone());
    core.use_tray(bar.clone());
    bar.press(TrayPress::Show);
    bar.press(TrayPress::Quit);
    assert_eq!(*pushed.0.lock().unwrap(), [Event::ShowWindow, Event::Quit]);
}
