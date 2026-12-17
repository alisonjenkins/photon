//! Which local file a `file://` URI names, as the desktop portal hands them back.

/// The path a `file://` URI names, or `None` for any other kind of URI.
#[cfg(target_os = "linux")]
#[must_use]
pub fn path_from_uri(uri: &str) -> Option<std::path::PathBuf> {
    let url = url::Url::parse(uri).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    url.to_file_path().ok()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_file_uri_decodes_to_its_path() {
        assert_eq!(
            path_from_uri("file:///tmp/two%20words.png"),
            Some(std::path::PathBuf::from("/tmp/two words.png"))
        );
    }

    #[test]
    fn a_uri_of_another_scheme_names_no_file() {
        assert_eq!(path_from_uri("https://example.org/a.png"), None);
        assert_eq!(path_from_uri("not a uri"), None);
    }
}
