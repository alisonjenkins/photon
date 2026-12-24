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

/// The `file://` URI of the file at `path`, or `None` for a path that is not whole.
#[cfg(target_os = "linux")]
#[must_use]
pub fn uri_from_path(path: &std::path::Path) -> Option<String> {
    url::Url::from_file_path(path).ok().map(String::from)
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
    fn a_path_and_its_uri_name_the_same_file() {
        let path = std::path::Path::new("/tmp/50% of two,words#1.png");
        let uri = uri_from_path(path).unwrap_or_default();
        assert_eq!(uri, "file:///tmp/50%25%20of%20two,words%231.png");
        assert_eq!(path_from_uri(&uri).as_deref(), Some(path));
        assert_eq!(uri_from_path(std::path::Path::new("a.png")), None);
    }

    #[test]
    fn a_uri_of_another_scheme_names_no_file() {
        assert_eq!(path_from_uri("https://example.org/a.png"), None);
        assert_eq!(path_from_uri("not a uri"), None);
    }
}
