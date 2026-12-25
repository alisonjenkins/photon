//! The list of the account's sessions, served through `SessionsApi`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::sessions::{EndSession, SessionRow, SessionTrust, SessionsNotice, SessionsVm};
use photon_api::{DeviceId, Observable};
use photon_client::{AccountDevice, DeviceSignOut, DeviceTrust};
use photon_text::tr;
use photon_text::trn;

use crate::client_port::ClientPortError;
use crate::links::{LinkTarget, classify};
use crate::request_ui_wake;

/// Comes before the address a session was last active from.
const FROM: &str = " from ";

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// The open list of sessions.
#[derive(Debug)]
pub struct SessionsShared {
    vm: Observable<Option<SessionsVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Bumped by each open and close, so what a closed list asked for is dropped.
    opened: u64,
    /// Bumped by each read, so an older answer is dropped.
    read: u64,
    list: Option<SessionsVm>,
    /// Streamer mode hides where each session is.
    hidden: bool,
}

impl State {
    /// The list as the GUI may show it.
    fn shown(&self) -> Option<SessionsVm> {
        let mut list = self.list.clone()?;
        if self.hidden {
            list.rows = list.rows.iter().cloned().map(without_address).collect();
        }
        Some(list)
    }
}

/// Which opening of the list a request belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened(u64);

impl SessionsShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<SessionsVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, state: MutexGuard<'_, State>) {
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Open the list, or keep it open, reading. Returns the read's number.
    pub fn open(&self) -> u64 {
        let mut state = self.state();
        state.read = state.read.wrapping_add(1);
        let read = state.read;
        if state.list.is_none() {
            state.opened = state.opened.wrapping_add(1);
        }
        let list = state.list.get_or_insert_default();
        list.reading = true;
        list.notice = None;
        self.publish(state);
        read
    }

    /// The read numbered `read` ended, at `now_ms`.
    pub fn listed(
        &self,
        read: u64,
        answer: Result<Vec<AccountDevice>, ClientPortError>,
        now_ms: u64,
    ) {
        let mut state = self.state();
        if state.read != read {
            return;
        }
        let Some(list) = state.list.as_mut() else {
            return;
        };
        list.reading = false;
        match answer {
            Ok(devices) => {
                list.rows = rows(devices, now_ms);
                if !list.busy
                    && let Some(ending) = list.ending.take()
                {
                    // One signed out elsewhere meanwhile is asked about no longer.
                    list.ending = still_there(&list.rows, &ending.devices)
                        .map(|devices| EndSession { devices, ..ending });
                }
            }
            Err(error) => {
                tracing::warn!(%error, "sessions not read");
                list.notice = Some(SessionsNotice::ReadFailed);
            }
        }
        self.publish(state);
    }

    /// Leave out where each session is, or show it again.
    pub fn hide(&self, hidden: bool) {
        let mut state = self.state();
        state.hidden = hidden;
        if state.list.is_some() {
            self.publish(state);
        }
    }

    /// Close the list.
    pub fn close(&self) {
        let mut state = self.state();
        if state.list.take().is_some() {
            state.opened = state.opened.wrapping_add(1);
            self.publish(state);
        }
    }

    /// Start renaming `device`: the new name, trimmed. `None` when there is nothing to do.
    pub fn start_rename(&self, device: &DeviceId, name: &str) -> Option<(Opened, String)> {
        let name = name.trim();
        let mut state = self.state();
        let opened = Opened(state.opened);
        let list = state.list.as_mut().filter(|list| !list.busy)?;
        let row = list.rows.iter().find(|row| row.device == *device)?;
        if name.is_empty() || *row.name == *name {
            return None;
        }
        list.busy = true;
        list.notice = None;
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some((opened, name.to_owned()))
    }

    /// The rename of `device` to `name` ended.
    pub fn renamed(
        &self,
        opened: Opened,
        device: &DeviceId,
        name: &str,
        answer: Result<(), ClientPortError>,
    ) {
        self.finish(opened, |list| match answer {
            Ok(()) => {
                list.rows = list
                    .rows
                    .iter()
                    .cloned()
                    .map(|row| {
                        if row.device == *device {
                            SessionRow {
                                name: Arc::from(name),
                                ..row
                            }
                        } else {
                            row
                        }
                    })
                    .collect();
            }
            Err(error) => {
                tracing::warn!(%error, "session not renamed");
                list.notice = Some(SessionsNotice::RenameFailed);
            }
        });
    }

    /// Ask about signing `devices` out, except this app's own session.
    pub fn ask_end(&self, devices: &[DeviceId]) {
        let mut state = self.state();
        let Some(list) = state.list.as_mut().filter(|list| !list.busy) else {
            return;
        };
        let Some(devices) = still_there(&list.rows, devices) else {
            return;
        };
        list.ending = Some(EndSession {
            devices,
            needs_password: false,
        });
        list.notice = None;
        self.publish(state);
    }

    /// Stop asking.
    pub fn keep(&self) {
        let mut state = self.state();
        let Some(list) = state.list.as_mut().filter(|list| !list.busy) else {
            return;
        };
        if list.ending.take().is_some() {
            list.notice = None;
            self.publish(state);
        }
    }

    /// The user said yes, with a password or not: the sessions to sign out.
    pub fn confirm_end(&self, has_password: bool) -> Option<(Opened, Arc<[DeviceId]>)> {
        let mut state = self.state();
        let opened = Opened(state.opened);
        let list = state.list.as_mut().filter(|list| !list.busy)?;
        let ending = list
            .ending
            .as_ref()
            .filter(|ending| has_password || !ending.needs_password)?;
        let devices = Arc::clone(&ending.devices);
        list.busy = true;
        list.notice = None;
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some((opened, devices))
    }

    /// The sign-out of `devices` ended. Returns the web page to go on at, if there is one.
    pub fn ended(
        &self,
        opened: Opened,
        devices: &Arc<[DeviceId]>,
        answer: Result<DeviceSignOut, ClientPortError>,
    ) -> Option<Arc<str>> {
        let mut page = None;
        self.finish(opened, |list| {
            let ask_password = Some(EndSession {
                devices: Arc::clone(devices),
                needs_password: true,
            });
            (list.ending, list.notice) = match answer {
                Ok(DeviceSignOut::Done) => {
                    list.rows = list
                        .rows
                        .iter()
                        .filter(|row| !devices.contains(&row.device))
                        .cloned()
                        .collect();
                    (None, None)
                }
                Ok(DeviceSignOut::NeedsPassword) => (ask_password, None),
                Ok(DeviceSignOut::WrongPassword) => {
                    (ask_password, Some(SessionsNotice::WrongPassword))
                }
                Ok(DeviceSignOut::OnWebsite(url)) if is_web_page(&url) => {
                    page = Some(Arc::from(url));
                    (None, Some(SessionsNotice::OnWebsite))
                }
                Ok(DeviceSignOut::OnWebsite(_)) => {
                    tracing::warn!("the homeserver's account page is not a web address");
                    (None, Some(SessionsNotice::SignOutNotOffered))
                }
                Ok(DeviceSignOut::NotOffered) => (None, Some(SessionsNotice::SignOutNotOffered)),
                Err(error) => {
                    tracing::warn!(%error, "sessions not signed out");
                    (list.ending.take(), Some(SessionsNotice::SignOutFailed))
                }
            };
        });
        page
    }

    /// A rename or sign-out asked for by the list as it was `opened` ended.
    fn finish(&self, opened: Opened, change: impl FnOnce(&mut SessionsVm)) {
        let mut state = self.state();
        if state.opened != opened.0 {
            return;
        }
        let Some(list) = state.list.as_mut() else {
            return;
        };
        list.busy = false;
        change(list);
        self.publish(state);
    }
}

/// Those of `devices` that `rows` lists, without this app's own; `None` when none is left.
fn still_there(rows: &[SessionRow], devices: &[DeviceId]) -> Option<Arc<[DeviceId]>> {
    let there: Arc<[DeviceId]> = rows
        .iter()
        .filter(|row| !row.current && devices.contains(&row.device))
        .map(|row| row.device.clone())
        .collect();
    (!there.is_empty()).then_some(there)
}

/// Whether the browser can open `url`. The homeserver chose it, so it is checked here.
pub fn is_web_page(url: &str) -> bool {
    let web = url.starts_with("https://") || url.starts_with("http://");
    web && matches!(classify(url), Some(LinkTarget::Web(_)))
}

/// This app's session first, then the one heard from last.
fn rows(mut devices: Vec<AccountDevice>, now_ms: u64) -> Arc<[SessionRow]> {
    devices.sort_by_key(|device| {
        (
            !device.current,
            std::cmp::Reverse(device.last_seen_ms),
            device.device_id.clone(),
        )
    });
    devices
        .into_iter()
        .map(|device| SessionRow {
            last_seen: last_seen(&device, now_ms).map(Arc::from),
            name: Arc::from(device.name.unwrap_or_else(|| device.device_id.clone())),
            device: DeviceId::new(device.device_id),
            trust: match device.trust {
                DeviceTrust::Verified => SessionTrust::Verified,
                DeviceTrust::Unverified => SessionTrust::Unverified,
                DeviceTrust::Unknown => SessionTrust::Unknown,
                DeviceTrust::NoKeys => SessionTrust::NoKeys,
            },
            current: device.current,
        })
        .collect()
}

fn last_seen(device: &AccountDevice, now_ms: u64) -> Option<String> {
    let ago = ago(now_ms.saturating_sub(device.last_seen_ms?));
    Some(device.last_seen_ip.as_ref().map_or_else(
        || tr!("Last active {ago}", ago = ago),
        |ip| format!("{}{}{ip}", tr!("Last active {ago}", ago = ago), tr(FROM)),
    ))
}

/// `row` with the time it was last active, but not from where.
fn without_address(row: SessionRow) -> SessionRow {
    let last_seen = row
        .last_seen
        .as_deref()
        .and_then(|seen| seen.split(tr(FROM)).next())
        .map(Arc::from);
    SessionRow { last_seen, ..row }
}

fn ago(ms: u64) -> String {
    match ms {
        ms if ms < 5 * MINUTE_MS => tr!("just now").to_owned(),
        ms if ms < HOUR_MS => trn!(ms / MINUTE_MS, "1 minute ago", "{n} minutes ago"),
        ms if ms < DAY_MS => trn!(ms / HOUR_MS, "1 hour ago", "{n} hours ago"),
        ms => trn!(ms / DAY_MS, "1 day ago", "{n} days ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_since_is_told_in_its_largest_unit() {
        for (ms, words) in [
            (0, "just now"),
            (5 * MINUTE_MS - 1, "just now"),
            (5 * MINUTE_MS, "5 minutes ago"),
            (HOUR_MS - 1, "59 minutes ago"),
            (HOUR_MS, "1 hour ago"),
            (DAY_MS - 1, "23 hours ago"),
            (DAY_MS, "1 day ago"),
            (400 * DAY_MS, "400 days ago"),
        ] {
            assert_eq!(ago(ms), words);
        }
    }

    #[test]
    fn only_a_web_address_is_a_page_to_open() {
        assert!(is_web_page(
            "https://account.example.org/?action=x&device_id=A"
        ));
        assert!(is_web_page("http://localhost:8080/account"));
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:a@b.org",
            "",
        ] {
            assert!(!is_web_page(url), "{url}");
        }
    }
}
