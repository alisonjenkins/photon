//! The browser's `WebClientPort` hands each call to the real port it wraps. A method it does
//! not forward falls back to the trait's default, which quietly does less: a message loses
//! its mentions, a poll cannot be answered, signing out does nothing. The wrapper only builds
//! for `wasm32`, so this checks its source instead: every method of the port that the real one
//! has is forwarded too.
//!
//! It is here and not in `photon-web` as `full ci` runs this crate's tests alone, and it reads
//! nothing but source files.
#![allow(clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// What a page does without, and why.
const NOT_IN_A_BROWSER: &[(&str, &[&str])] = &[
    (
        "a page holds one account",
        &[
            "choose_account",
            "follow_other_accounts",
            "keeps_several_accounts",
            "leave_other_accounts",
            "poll_other_account",
            "saved_accounts",
            "set_account_aside",
        ],
    ),
    (
        "a page cannot reach another computer without a server between them",
        &[
            "address_servers",
            "direct_peer",
            "poll_direct_word",
            "send_direct_word",
        ],
    ),
    (
        "a page reads and writes no files by their path",
        &["export_room_keys", "import_room_keys"],
    ),
    (
        "the real port has it on the desktop only",
        &["call_files", "fetch", "file_fetcher", "file_of"],
    ),
];

/// Names of the methods defined one level into a block in the `.rs` files of `dir` itself.
fn methods_in(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(dir).expect("the source folder lists") {
        let path = entry.expect("a folder entry reads").path();
        let source = path.extension().is_some_and(|ext| ext == "rs");
        // The ports themselves are beside the traits, with helpers of their own.
        if !source || path.ends_with("real.rs") || path.ends_with("fake.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).expect("a source file reads");
        names.extend(source.lines().filter_map(|line| {
            let name = line.strip_prefix("    fn ")?;
            let end = name.find(['(', '<'])?;
            name.get(..end).map(str::to_owned)
        }));
    }
    names
}

#[test]
fn the_browser_port_forwards_every_method_of_the_real_port() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let asked = methods_in(&crates.join("photon-core/src/client_port"));
    let real = methods_in(&crates.join("photon-core/src/client_port/real"));
    let web = methods_in(&crates.join("photon-web/src/client"));
    let without: BTreeSet<&str> = NOT_IN_A_BROWSER
        .iter()
        .flat_map(|(_, names)| names.iter().copied())
        .collect();

    let missing: Vec<&String> = real
        .intersection(&asked)
        .filter(|name| !web.contains(*name) && !without.contains(name.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "WebClientPort falls back to the trait default for {missing:?}"
    );

    let stale: Vec<&&str> = without
        .iter()
        .filter(|name| web.contains(**name) || !real.contains(**name))
        .collect();
    assert!(
        stale.is_empty(),
        "{stale:?} are forwarded now, or gone: take them off NOT_IN_A_BROWSER"
    );
    assert!(
        real.contains("send_text") && web.contains("send_text"),
        "the source scan found the methods"
    );
}
