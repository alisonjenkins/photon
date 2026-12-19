//! The browser's `WebClientPort` hands each call to the real port it wraps. A method it does
//! not forward falls back to the trait's default, which quietly does less: a message loses
//! its mentions, the `@` picker gets nobody. The wrapper only builds for `wasm32`, so this
//! checks its source instead: every method the real port implements is forwarded too.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// Methods the browser build does without for now. Each one still needs forwarding.
const NOT_FORWARDED_YET: &[&str] = &[
    "call_account",
    "create_room",
    "poll_encryption_status",
    "poll_session_ended",
    "poll_sync_status",
    "restart_sync",
    "sign_out",
];

/// Names of the methods defined one level into an `impl` block in the `.rs` files of `dir`.
fn methods_in(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(dir).expect("the source folder lists") {
        let path = entry.expect("a folder entry reads").path();
        if path.extension().is_none_or(|ext| ext != "rs") {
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
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let real = methods_in(&here.join("../photon-core/src/client_port/real"));
    let web = methods_in(&here.join("src/web_client"));

    let missing: Vec<&String> = real
        .iter()
        .filter(|name| !web.contains(*name) && !NOT_FORWARDED_YET.contains(&name.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "WebClientPort falls back to the trait default for {missing:?}"
    );

    let stale: Vec<&&str> = NOT_FORWARDED_YET
        .iter()
        .filter(|name| web.contains(**name))
        .collect();
    assert!(
        stale.is_empty(),
        "{stale:?} are forwarded now: take them off NOT_FORWARDED_YET"
    );
    assert!(
        real.contains("send_text") && web.contains("send_text"),
        "the source scan found the methods"
    );
}
