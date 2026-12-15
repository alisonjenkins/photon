//! SC-006: a GUI calls the core through the contracts as direct calls, never through a
//! vtable. Two checks hold that up:
//!
//! - `tests/ui/gui_holds_dyn_core.rs` (compile-fail): a GUI cannot hold the core or a view
//!   as a trait object, so every contract call is resolved at compile time.
//! - this test: every `dyn` written in photon-api's source names a trait listed in
//!   [`ALLOWED`], with the reason it is not a GUI-to-core call. A new `dyn` fails here until
//!   someone adds it to the list and says why.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a test that cannot read its input should stop"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};

/// The traits photon-api may name behind `dyn`, and why that is not a contract call.
const ALLOWED: &[(&str, &str)] = &[
    (
        "Future",
        "`BoxFuture` is what an async call returns; the call itself is direct, the GUI's \
         executor polls the future",
    ),
    (
        "EventSink",
        "core to GUI, not GUI to core: the core holds the frontend's sink chosen at run time, \
         one call per event",
    ),
];

#[test]
fn every_dyn_in_photon_api_is_allowed() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in rust_files(&src) {
        let text =
            fs::read_to_string(&file).unwrap_or_else(|e| panic!("reading {}: {e}", file.display()));
        let tokens: TokenStream = text
            .parse()
            .unwrap_or_else(|e| panic!("tokenising {}: {e:?}", file.display()));
        let shown = file
            .strip_prefix(&src)
            .unwrap_or(&file)
            .display()
            .to_string();
        for name in dyn_traits(tokens) {
            found.entry(name).or_default().push(shown.clone());
        }
    }

    let unlisted: Vec<String> = found
        .iter()
        .filter(|(name, _)| !ALLOWED.iter().any(|(allowed, _)| allowed == name))
        .map(|(name, files)| format!("dyn {name} in {}", files.join(", ")))
        .collect();
    assert!(
        unlisted.is_empty(),
        "photon-api names traits behind `dyn` that are not in ALLOWED; a GUI-to-core call must \
         be direct (SC-006). Make it generic, or add it to ALLOWED with the reason it is not a \
         contract call: {unlisted:?}"
    );

    let stale: Vec<&str> = ALLOWED
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !found.contains_key(*name))
        .collect();
    assert!(
        stale.is_empty(),
        "ALLOWED lists traits photon-api no longer uses behind `dyn`; remove them: {stale:?}"
    );
}

#[test]
fn finds_dyn_in_nested_groups_but_not_in_comments_or_strings() {
    let tokens: TokenStream = r#"
        /// a dyn Comment
        type A = Pin<Box<dyn core::future::Future<Output = ()> + Send>>;
        fn f(x: &(dyn Sink + Sync)) { let _ = "dyn Text"; }
        // dyn Hidden
    "#
    .parse()
    .expect("fixture tokenises");
    assert_eq!(dyn_traits(tokens), ["Future", "Sink"]);
}

/// The last path segment of the trait after each `dyn`, in source order.
fn dyn_traits(tokens: TokenStream) -> Vec<String> {
    let mut names = Vec::new();
    let mut iter = tokens.into_iter().peekable();
    while let Some(token) = iter.next() {
        match token {
            TokenTree::Group(group) => names.extend(dyn_traits(group.stream())),
            TokenTree::Ident(ident) if ident == "dyn" => {
                let mut last = None;
                while let Some(next) = iter.peek() {
                    match next {
                        TokenTree::Ident(segment) => last = Some(segment.to_string()),
                        TokenTree::Punct(p) if p.as_char() == ':' => {}
                        _ => break,
                    }
                    iter.next();
                }
                names.push(last.expect("`dyn` is followed by a trait path"));
            }
            _ => {}
        }
    }
    names
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("listing {}: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("listing {}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
    files.sort();
    files
}
