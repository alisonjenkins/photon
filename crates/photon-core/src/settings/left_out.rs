//! Settings a build leaves out, as it has nothing that would follow them.

use photon_api::settings::Page;

use super::sections::calls;
use super::sections::camera;
use super::sections::notifications;
#[cfg(not(target_arch = "wasm32"))]
use super::sections::obs;
use super::sections::search;
use super::sections::shortcuts;
use super::sections::sounds;
use super::sections::telemetry;
use super::sections::voice;

/// Rows of the page with this id, or the whole page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    Page(&'static str),
    Rows(&'static str, &'static [&'static str]),
}

/// What does nothing in a browser.
///
/// The browser works on the microphone and the camera itself: Photon's own voice stages, camera
/// effects, soundboard and push to talk are not in between. A page signs in one account, keeps no
/// index of the messages, and is started without an environment.
pub const IN_A_BROWSER: &[LeftOut] = &[
    LeftOut::Rows(calls::PAGE.id, &["talking-muted"]),
    LeftOut::Page(camera::PAGE.id),
    LeftOut::Rows(notifications::PAGE.id, &["other-accounts"]),
    LeftOut::Page(search::PAGE.id),
    LeftOut::Rows(shortcuts::PAGE.id, &["Lock Photon", "Share from OBS, or stop"]),
    LeftOut::Rows(telemetry::PAGE.id, &["otlp"]),
    LeftOut::Rows(
        voice::PAGE.id,
        &[
            "defer_echo",
            "high_pass",
            "push_to_talk",
            "sensitivity",
            "test",
            "volume",
        ],
    ),
    LeftOut::Rows(sounds::PAGE.id, &["board-volume"]),
];

/// What does nothing on a phone, which has no OBS beside it to take a picture from.
#[cfg(not(target_arch = "wasm32"))]
pub const ON_A_PHONE: &[LeftOut] = &[
    LeftOut::Page(obs::PAGE.id),
    LeftOut::Rows(shortcuts::PAGE.id, &["Share from OBS, or stop"]),
];

/// `page` without what `left_out` names; `None` when that is all of it.
pub(super) fn without(mut page: Page, left_out: &[LeftOut]) -> Option<Page> {
    let rows = page.rows.len();
    for left in left_out {
        match left {
            LeftOut::Page(id) if *id == page.info.id => return None,
            LeftOut::Rows(id, rows) if *id == page.info.id => {
                page.rows.retain(|row| !rows.contains(&row.id));
            }
            LeftOut::Page(_) | LeftOut::Rows(..) => {}
        }
    }
    (page.rows.len() == rows || !page.rows.is_empty()).then_some(page)
}
