//! Settings that would do nothing in a browser are not offered there.

use photon_api::settings::Page;
use photon_api::settings::SettingsApi as _;
use photon_core::Core;
use photon_core::settings::IN_A_BROWSER;
use photon_core::settings::LeftOut;
use photon_core::settings::SettingsService;

const fn wake() {}

fn shows(pages: &[Page], page: &str, row: &str) -> bool {
    pages
        .iter()
        .filter(|shown| shown.info.id == page)
        .any(|shown| shown.rows.iter().any(|shown| shown.id == row))
}

#[test]
fn a_browser_is_not_offered_what_does_nothing_there() {
    let everything = Core::new(()).0;
    let everything = everything.settings().snapshot();
    let browser = SettingsService::in_memory(wake).without(IN_A_BROWSER);
    let browser = Core::new(()).0.with_settings(browser);
    let browser = browser.settings().snapshot();

    for left in IN_A_BROWSER {
        match left {
            LeftOut::Page(page) => {
                assert!(browser.pages.iter().all(|shown| shown.info.id != *page));
            }
            LeftOut::Rows(page, rows) => {
                for row in *rows {
                    assert!(shows(&everything.pages, page, row), "no row {page}/{row}");
                    assert!(!shows(&browser.pages, page, row), "{page}/{row} shows");
                }
            }
        }
    }
    assert!(shows(&browser.pages, "voice", "noise"));
    assert!(shows(&browser.pages, "telemetry", "diagnostics"));
}
