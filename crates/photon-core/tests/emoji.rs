//! The emoji picker's data through `EmojiApi`: what a query finds, and the recent emoji the
//! core keeps in a file between launches.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use elementium_client::fake::FakeClient;
use photon_api::emoji::{EmojiApi, EmojiSection, EmojiVm};
use photon_core::{Core, FakeCore, FakePort};

fn core_with(file: &std::path::Path) -> FakeCore {
    let (core, _entry) = Core::new(FakePort::new(FakeClient::new()));
    core.with_recent_emoji_file(file.to_owned())
}

fn recent(vm: &EmojiVm) -> Vec<&'static str> {
    let run = vm
        .runs
        .iter()
        .find(|run| run.section == EmojiSection::Recent)
        .expect("a recent run");
    vm.results[run.start..run.start + run.len]
        .iter()
        .map(|cell| cell.glyph)
        .collect()
}

#[test]
fn a_query_finds_its_emoji() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let core = core_with(&dir.path().join("recent.json"));

    let vm = core.emoji("tada");

    assert_eq!(vm.results.first().map(|cell| cell.glyph), Some("🎉"));
}

#[test]
fn a_used_emoji_is_recent_and_stays_recent_after_a_restart() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = dir.path().join("recent.json");
    let core = core_with(&file);

    core.emoji_used("🎉");

    assert_eq!(recent(&core.emoji("")), vec!["🎉"]);
    drop(core);
    assert_eq!(recent(&core_with(&file).emoji("")), vec!["🎉"]);
}
