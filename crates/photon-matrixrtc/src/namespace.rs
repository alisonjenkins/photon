//! The namespace for every event type and field name this client invents.
//!
//! Anything the Matrix specs do not define goes under [`EXTENSION_NAMESPACE`], so we never
//! squat on `m.*` or another project's prefix (research R15).

/// Reverse-DNS namespace of this client's extensions: `com.alisonjenkins.photon.*`.
pub const EXTENSION_NAMESPACE: &str = "com.alisonjenkins.photon";

/// The membership field that says a device is sending music (spec 020 D6): its sound is
/// tuned for music, so others can show a badge. Other clients ignore it.
#[must_use]
pub fn music_field() -> String {
    extension_name("music")
}

/// Builds an extension event type or field name: `extension_name("x")` is
/// `com.alisonjenkins.photon.x`. For a constant, use `photon_types::extension_name!`.
#[must_use]
pub fn extension_name(suffix: &str) -> String {
    format!("{EXTENSION_NAMESPACE}.{suffix}")
}

#[cfg(test)]
// Panicking on a bad test setup is the correct failure.
#[allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{EXTENSION_NAMESPACE, extension_name};
    use std::path::{Path, PathBuf};

    #[test]
    fn extension_name_joins_namespace_and_suffix_with_a_dot() {
        assert_eq!(
            extension_name("rtc.thing"),
            format!("{EXTENSION_NAMESPACE}.rtc.thing")
        );
        assert_eq!(EXTENSION_NAMESPACE, "com.alisonjenkins.photon");
        assert_eq!(
            photon_types::extension_name!("rtc.thing"),
            extension_name("rtc.thing")
        );
    }

    fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {dir:?}: {e}"));
        for entry in entries {
            let path = entry
                .unwrap_or_else(|e| panic!("entry in {dir:?}: {e}"))
                .path();
            if path.is_dir() {
                rust_sources(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    /// The shipped code of `source`: without comments, and without the tests at its end.
    fn shipped(source: &str) -> impl Iterator<Item = &str> {
        let end = source.rfind("\n#[cfg(test)]\n").unwrap_or(source.len());
        source
            .get(..end)
            .expect("a line's end")
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
    }

    // The needle is the namespace plus a trailing dot, i.e. an extension *name* prefix. The
    // bare namespace is also the app id in `photon-types`, a different thing that happens
    // to share the string, so it is allowed. So are the names photon-native gives files and
    // D-Bus interfaces, which come from the app id and never reach Matrix. Tests spell names
    // out, so that they fail if what goes over the wire changes.
    #[test]
    fn no_other_source_spells_the_extension_namespace() {
        let needle = ["com", "alisonjenkins", "photon", ""].join(".");
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");

        let mut files = Vec::new();
        for entry in std::fs::read_dir(&crates).expect("the crates") {
            let src = entry.expect("a crate").path().join("src");
            if src.is_dir() {
                rust_sources(&src, &mut files);
            }
        }
        assert!(files.len() > 1, "scan found no sources under {crates:?}");

        let offenders: Vec<_> = files
            .iter()
            .filter(|p| !p.ends_with("photon-types/src/product.rs"))
            .filter(|p| !p.components().any(|part| part.as_os_str() == "photon-native"))
            .filter(|p| {
                let text = std::fs::read_to_string(p).expect("a source");
                shipped(&text).any(|line| line.contains(&needle))
            })
            .collect();
        assert!(
            offenders.is_empty(),
            "extension namespace must only be spelled in product.rs, use extension_name: {offenders:?}"
        );
    }
}
