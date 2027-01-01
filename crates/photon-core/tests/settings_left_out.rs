//! Settings that would do nothing in a browser or on a phone are not offered there.

use photon_api::settings::Page;
use photon_api::settings::SettingsApi as _;
use photon_core::Core;
use photon_core::settings::IN_A_BROWSER;
use photon_core::settings::LeftOut;
use photon_core::settings::ON_A_PHONE;
use photon_core::settings::SettingsService;

const fn wake() {}

fn shows(pages: &[Page], page: &str, row: &str) -> bool {
    pages
        .iter()
        .filter(|shown| shown.info.id == page)
        .any(|shown| shown.rows.iter().any(|shown| shown.id == row))
}

/// The pages of a build that leaves out `left_out`, once none of it shows.
fn pages_without(left_out: &'static [LeftOut]) -> Vec<Page> {
    let everything = Core::new(()).0;
    let everything = everything.settings().snapshot();
    let build = SettingsService::in_memory(wake).without(left_out);
    let build = Core::new(()).0.with_settings(build);
    let build = build.settings().snapshot();

    for left in left_out {
        match left {
            LeftOut::Page(page) => {
                assert!(build.pages.iter().all(|shown| shown.info.id != *page));
            }
            LeftOut::Rows(page, rows) => {
                for row in *rows {
                    assert!(shows(&everything.pages, page, row), "no row {page}/{row}");
                    assert!(!shows(&build.pages, page, row), "{page}/{row} shows");
                }
            }
        }
    }
    build.pages.to_vec()
}

#[test]
fn a_browser_is_not_offered_what_does_nothing_there() {
    let pages = pages_without(IN_A_BROWSER);
    assert!(shows(&pages, "voice", "noise"));
    assert!(shows(&pages, "telemetry", "diagnostics"));
}

#[test]
fn a_phone_is_not_offered_sharing_from_obs() {
    let everything = Core::new(()).0;
    let everything = everything.settings().snapshot();
    assert!(everything.pages.iter().any(|page| page.info.id == "obs"));

    let pages = pages_without(ON_A_PHONE);
    assert!(pages.iter().any(|page| page.info.id == "camera"));
}
