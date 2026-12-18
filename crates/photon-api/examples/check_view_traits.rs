//! Fails if a `*View` or `*Parts` trait (or `FrameSink`) gives a method a default body (spec 016 R5, FR-009).
//!
//! A default body would let a GUI skip a feature without saying so. The one allowed default is
//! `const SUPPORTED`. This reads the source with `syn`, so it is exact where a regex is not.
//! It also refuses a trait of that kind defined inside a macro, because it cannot see inside.
//!
//! Usage: `check_view_traits <file or directory>...`; run by `scripts/check-view-traits.sh`.
//! It is an example so `syn` stays a dev-dependency of `photon-api`.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::{Item, TraitItem};

/// The one default a view trait may carry.
const ALLOWED_DEFAULT_CONST: &str = "SUPPORTED";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Violation {
    line: usize,
    trait_name: String,
    what: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}: trait `{}` {}",
            self.line, self.trait_name, self.what
        )
    }
}

/// Which traits the rule covers.
fn is_checked(name: &str) -> bool {
    name.ends_with("View") || name.ends_with("Parts") || name == "FrameSink"
}

fn violations(source: &str) -> Result<Vec<Violation>, String> {
    let file = syn::parse_file(source).map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    collect(&file.items, &mut found);
    Ok(found)
}

fn collect(items: &[Item], found: &mut Vec<Violation>) {
    for item in items {
        match item {
            Item::Trait(item_trait) if is_checked(&item_trait.ident.to_string()) => {
                let trait_name = item_trait.ident.to_string();
                for member in &item_trait.items {
                    if let Some(what) = member_violation(member) {
                        found.push(Violation {
                            line: member.span().start().line,
                            trait_name: trait_name.clone(),
                            what,
                        });
                    }
                }
            }
            Item::Mod(module) => {
                if let Some((_, inner)) = &module.content {
                    collect(inner, found);
                }
            }
            Item::Macro(item_macro) if defines_checked_trait(item_macro.mac.tokens.clone()) => {
                found.push(Violation {
                    line: item_macro.span().start().line,
                    trait_name: "(inside a macro)".to_owned(),
                    what: "a view trait defined by a macro cannot be checked; write it out"
                        .to_owned(),
                });
            }
            _ => {}
        }
    }
}

fn member_violation(member: &TraitItem) -> Option<String> {
    match member {
        TraitItem::Fn(method) if method.default.is_some() => {
            Some(format!("method `{}` has a default body", method.sig.ident))
        }
        TraitItem::Const(constant)
            if constant.default.is_some() && constant.ident != ALLOWED_DEFAULT_CONST =>
        {
            Some(format!(
                "const `{}` has a default; only `{ALLOWED_DEFAULT_CONST}` may",
                constant.ident
            ))
        }
        TraitItem::Type(assoc) if assoc.default.is_some() => {
            Some(format!("type `{}` has a default", assoc.ident))
        }
        _ => None,
    }
}

/// True if the tokens contain `trait <name>` for a checked name, or `trait $<anything>`.
fn defines_checked_trait(tokens: TokenStream) -> bool {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut found = false;
    for (n, tree) in trees.iter().enumerate() {
        match tree {
            TokenTree::Ident(word) if word == "trait" => {
                found |= match trees.get(n.saturating_add(1)) {
                    Some(TokenTree::Ident(name)) => is_checked(&name.to_string()),
                    Some(TokenTree::Punct(punct)) => punct.as_char() == '$',
                    _ => false,
                };
            }
            TokenTree::Group(group) => found |= defines_checked_trait(group.stream()),
            _ => {}
        }
    }
    found
}

fn rust_files(path: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if path.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(path)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<_, _>>()?;
        entries.sort();
        for entry in entries {
            rust_files(&entry, out)?;
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        out.push(path.to_path_buf());
    }
    Ok(())
}

fn main() -> ExitCode {
    let roots: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if roots.is_empty() {
        eprintln!(
            "check-view-traits: no path given; usage: check_view_traits <file or directory>..."
        );
        return ExitCode::from(2);
    }
    let mut files = Vec::new();
    for root in &roots {
        if let Err(error) = rust_files(root, &mut files) {
            eprintln!("check-view-traits: cannot read {}: {error}", root.display());
            return ExitCode::from(2);
        }
    }
    let mut failed = false;
    for file in &files {
        let source = match std::fs::read_to_string(file) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("check-view-traits: cannot read {}: {error}", file.display());
                return ExitCode::from(2);
            }
        };
        match violations(&source) {
            Ok(found) => {
                for violation in found {
                    failed = true;
                    eprintln!("check-view-traits: {}: {violation}", file.display());
                }
            }
            Err(error) => {
                eprintln!(
                    "check-view-traits: cannot parse {}: {error}",
                    file.display()
                );
                return ExitCode::from(2);
            }
        }
    }
    if failed {
        eprintln!(
            "check-view-traits: view traits may not have default bodies; only `const SUPPORTED` may be defaulted"
        );
        return ExitCode::FAILURE;
    }
    eprintln!(
        "check-view-traits: {} files, no default bodies in view traits",
        files.len()
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]

    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/view_trait_with_default.rs");

    fn names(found: &[Violation]) -> Vec<(&str, &str)> {
        found
            .iter()
            .map(|v| (v.trait_name.as_str(), v.what.as_str()))
            .collect()
    }

    #[test]
    fn the_fixture_is_caught_item_by_item() {
        let found = violations(FIXTURE).unwrap_or_default();
        assert_eq!(
            names(&found),
            [
                ("ProvidedMethodView", "method `show` has a default body"),
                (
                    "ProvidedConstView",
                    "const `LIMIT` has a default; only `SUPPORTED` may"
                ),
                ("FrameSink", "method `clear` has a default body"),
                ("NestedView", "method `show` has a default body"),
                (
                    "(inside a macro)",
                    "a view trait defined by a macro cannot be checked; write it out"
                ),
                ("ProvidedRowParts", "method `header` has a default body"),
            ]
        );
    }

    #[test]
    fn violations_carry_the_line_of_the_member() {
        let found = violations(FIXTURE).unwrap_or_default();
        assert_eq!(found[0].line, 9);
    }

    #[test]
    fn a_clean_view_trait_passes() {
        let source = "pub trait CallView { const SUPPORTED: bool = true; fn show(&mut self); }";
        assert_eq!(violations(source), Ok(vec![]));
    }

    #[test]
    fn a_clean_parts_trait_passes() {
        let source = "pub trait RowParts { fn header(&mut self); }";
        assert_eq!(violations(source), Ok(vec![]));
    }

    #[test]
    fn a_macro_that_builds_trait_names_is_refused() {
        let source = "macro_rules! m { ($n:ident) => { pub trait $n {} }; }";
        assert_eq!(violations(source).map(|found| found.len()), Ok(1));
    }

    #[test]
    fn unparseable_source_is_an_error_not_a_pass() {
        assert!(violations("pub trait {").is_err());
    }

    #[test]
    fn the_real_contract_sources_pass() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        assert!(rust_files(&dir, &mut files).is_ok());
        assert!(!files.is_empty());
        for file in files {
            let source = std::fs::read_to_string(&file).unwrap_or_default();
            assert_eq!(violations(&source), Ok(vec![]), "{}", file.display());
        }
    }
}
