//! The sessions that are new to the account, served through `SessionsApi`.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::DeviceId;
use photon_api::Observable;
use photon_api::new_sessions::NewSession;
use photon_client::AccountDevice;
use photon_client::DeviceTrust;
use photon_client::NewDevice;

use crate::request_ui_wake;

/// How much of a session's name is shown. Whoever signed in chose it, and a long one could
/// push the question out of sight.
const NAME_CHARS: usize = 40;

/// The new sessions, and which of them the user was told about.
#[derive(Debug)]
pub struct NewSessionsShared {
    vm: Observable<Arc<[NewSession]>>,
    told: Mutex<HashSet<DeviceId>>,
}

impl NewSessionsShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(Arc::default(), request_ui_wake),
            told: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<Arc<[NewSession]>> {
        &self.vm
    }

    /// The account's new sessions are `devices` now. Returns the ones never shown before.
    pub fn found(&self, devices: Vec<NewDevice>) -> Vec<NewSession> {
        let sessions: Arc<[NewSession]> = devices
            .into_iter()
            .map(|device| NewSession {
                name: Arc::from(shown_name(&device)),
                device: DeviceId::new(device.device_id),
            })
            .collect();
        let untold = {
            let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
            sessions
                .iter()
                .filter(|session| told.insert(session.device.clone()))
                .cloned()
                .collect()
        };
        self.vm.publish(sessions);
        untold
    }

    /// The account has `devices` now: one signed out or verified is new no longer.
    pub fn listed(&self, devices: &[AccountDevice]) {
        self.keep(|session| {
            devices.iter().any(|device| {
                device.device_id == session.device.as_str() && device.trust != DeviceTrust::Verified
            })
        });
    }

    /// The user said that `shown` are theirs. Returns those that were new.
    pub fn accept(&self, shown: &[DeviceId]) -> Vec<String> {
        let accepted = self
            .vm
            .snapshot()
            .iter()
            .filter(|session| shown.contains(&session.device))
            .map(|session| session.device.to_string())
            .collect();
        self.keep(|session| !shown.contains(&session.device));
        accepted
    }

    /// Nobody is signed in any more.
    pub fn clear(&self) {
        self.told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.keep(|_| false);
    }

    fn keep(&self, keep: impl Fn(&NewSession) -> bool) {
        let before = self.vm.snapshot();
        let kept: Arc<[NewSession]> = before
            .iter()
            .filter(|session| keep(session))
            .cloned()
            .collect();
        if kept.len() != before.len() {
            self.vm.publish(kept);
        }
    }
}

fn shown_name(device: &NewDevice) -> String {
    let name = device.name.as_deref().unwrap_or(&device.device_id);
    let mut chars = name.chars().filter(|c| !c.is_control());
    let mut shown: String = chars.by_ref().take(NAME_CHARS).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_and_one_without_a_name_goes_by_its_id() {
        let named = |name: Option<&str>| {
            shown_name(&NewDevice {
                device_id: "ABC".to_owned(),
                name: name.map(ToOwned::to_owned),
            })
        };
        assert_eq!(named(None), "ABC");
        assert_eq!(named(Some("Pho\nne")), "Phone");
        assert_eq!(named(Some(&"x".repeat(41))), format!("{}…", "x".repeat(40)));
        assert_eq!(named(Some(&"x".repeat(40))), "x".repeat(40));
    }
}
