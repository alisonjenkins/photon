//! The browser build's sign-in redirect, as plain functions over URLs.
//!
//! In the browser the authorization page opens in a pop-up window. The homeserver sends it back
//! to `sso-callback.html` next to the app's page, which hands its own address to the app with
//! `postMessage` and closes. These functions say where that page is and which messages to
//! believe; the window and event plumbing that calls them is in `oauth.rs`.

use url::Url;

/// The page the homeserver redirects to, shipped next to `index.html` by `just web-build`.
pub const CALLBACK_PAGE: &str = "sso-callback.html";

/// The addresses the client registers with: its home page, and the callback page.
///
/// The home page is the folder the app's page is in, and the callback page sits in that same
/// folder: a web client's redirect must be on the same host as its home page.
///
/// # Errors
/// The page address does not parse.
pub fn page_urls(page: &str) -> Result<(Url, Url), url::ParseError> {
    let mut client_uri = Url::parse(page)?;
    client_uri.set_query(None);
    client_uri.set_fragment(None);
    // The folder: drop the last path segment ("index.html"), keep the trailing slash.
    if !client_uri.path().ends_with('/') {
        let folder = client_uri
            .path()
            .rsplit_once('/')
            .map_or_else(|| "/".to_owned(), |(head, _)| format!("{head}/"));
        client_uri.set_path(&folder);
    }
    let redirect_uri = client_uri.join(CALLBACK_PAGE)?;
    Ok((client_uri, redirect_uri))
}

/// The redirect in a `postMessage` from the callback page, if it is one to believe.
///
/// It must come from this page's own origin, be the callback page's address and carry the
/// `state` this sign-in sent. Anything else (another page's message, an old sign-in's
/// redirect) is ignored.
#[must_use]
pub fn accepted_callback(
    sender_origin: &str,
    page_origin: &str,
    data: &str,
    redirect_uri: &Url,
    expected_state: &str,
) -> Option<Url> {
    if sender_origin != page_origin {
        return None;
    }
    let url = Url::parse(data).ok()?;
    let same_page = url.origin() == redirect_uri.origin() && url.path() == redirect_uri.path();
    let ours = url
        .query_pairs()
        .any(|(key, value)| key == "state" && value == expected_state);
    (same_page && ours).then_some(url)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_page_in_a_folder_registers_that_folder_and_its_callback() {
        let (client, redirect) =
            page_urls("https://alisonjenkins.github.io/photon/?room=x#top").unwrap();
        assert_eq!(client.as_str(), "https://alisonjenkins.github.io/photon/");
        assert_eq!(
            redirect.as_str(),
            "https://alisonjenkins.github.io/photon/sso-callback.html"
        );
    }

    #[test]
    fn a_named_page_registers_its_folder() {
        let (client, redirect) = page_urls("http://localhost:8080/index.html").unwrap();
        assert_eq!(client.as_str(), "http://localhost:8080/");
        assert_eq!(redirect.as_str(), "http://localhost:8080/sso-callback.html");
    }

    #[test]
    fn a_page_address_that_does_not_parse_is_an_error() {
        assert!(page_urls("not a url").is_err());
    }

    fn redirect() -> Url {
        Url::parse("https://app.example/photon/sso-callback.html").unwrap()
    }

    const ORIGIN: &str = "https://app.example";

    #[test]
    fn the_callback_with_this_sign_ins_state_is_accepted() {
        let data = "https://app.example/photon/sso-callback.html?code=abc&state=s1";
        let url = accepted_callback(ORIGIN, ORIGIN, data, &redirect(), "s1").unwrap();
        assert_eq!(url.as_str(), data);
    }

    #[test]
    fn a_message_from_another_origin_is_ignored() {
        let data = "https://app.example/photon/sso-callback.html?code=abc&state=s1";
        assert!(
            accepted_callback("https://evil.example", ORIGIN, data, &redirect(), "s1").is_none()
        );
    }

    #[test]
    fn another_sign_ins_state_is_ignored() {
        let data = "https://app.example/photon/sso-callback.html?code=abc&state=old";
        assert!(accepted_callback(ORIGIN, ORIGIN, data, &redirect(), "s1").is_none());
    }

    #[test]
    fn a_message_that_is_not_the_callback_page_is_ignored() {
        assert!(accepted_callback(ORIGIN, ORIGIN, "hello", &redirect(), "s1").is_none());
        let elsewhere = "https://app.example/photon/other.html?state=s1";
        assert!(accepted_callback(ORIGIN, ORIGIN, elsewhere, &redirect(), "s1").is_none());
    }

    #[test]
    fn an_error_redirect_with_our_state_is_passed_on_for_the_sdk_to_report() {
        let data = "https://app.example/photon/sso-callback.html?error=access_denied&state=s1";
        assert!(accepted_callback(ORIGIN, ORIGIN, data, &redirect(), "s1").is_some());
    }
}
