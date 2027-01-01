//! How requests to the homeserver travel: the system's proxy settings, none, or one address.
//!
//! An address that is not fully understood is refused here. The HTTP library ignores a proxy it
//! cannot read and connects directly, which would undo the reason somebody chose one.

use std::fmt;

use url::Host;
use url::Url;
use zeroize::Zeroizing;

use crate::Connection;

/// The proxy requests to the homeserver go through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProxyChoice {
    /// What the system says. On Linux: `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY`.
    #[default]
    System,
    /// Connect directly, whatever the system says.
    Direct,
    Through(ProxyAddress),
}

/// Safe to show and to log: a password in the address is left out.
impl fmt::Display for ProxyChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System => f.write_str("the system's proxy settings"),
            Self::Direct => f.write_str("no proxy"),
            Self::Through(address) => write!(f, "the proxy {address}"),
        }
    }
}

/// How a proxy is spoken to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyScheme {
    Http,
    Https,
    /// Names are looked up on this device, and only the address found is sent to the proxy.
    Socks5,
    /// The proxy looks names up, so the lookups do not show on this network.
    Socks5h,
}

impl ProxyScheme {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "http" => Some(Self::Http),
            "https" => Some(Self::Https),
            "socks5" => Some(Self::Socks5),
            "socks5h" => Some(Self::Socks5h),
            _ => None,
        }
    }
}

/// The address of a proxy, which may carry a username and password.
///
/// `Display` and `Debug` leave the password out.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyAddress {
    url: Url,
    scheme: ProxyScheme,
}

/// Why a proxy address was refused. Never quotes the text, which may hold a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProxyAddressError {
    #[error("the address must start with http://, https://, socks5:// or socks5h://")]
    Scheme,
    #[error("the address cannot be read; write it like socks5h://127.0.0.1:9050")]
    Unreadable,
    #[error("the address needs a plain host name or IP address")]
    Host,
    #[error("the port must be between 1 and 65535")]
    Port,
    #[error("the address must end after the host and port")]
    Trailing,
}

impl ProxyAddress {
    /// Read an address somebody typed or a settings file kept.
    ///
    /// # Errors
    /// [`ProxyAddressError`] when any part is not one a proxy address can have.
    pub fn parse(text: &str) -> Result<Self, ProxyAddressError> {
        let text = text.trim();
        let (scheme, _) = text.split_once("://").ok_or(ProxyAddressError::Scheme)?;
        let scheme = ProxyScheme::from_name(&scheme.to_ascii_lowercase())
            .ok_or(ProxyAddressError::Scheme)?;
        let url = Url::parse(text).map_err(|error| match error {
            url::ParseError::InvalidPort => ProxyAddressError::Port,
            url::ParseError::EmptyHost => ProxyAddressError::Host,
            _ => ProxyAddressError::Unreadable,
        })?;
        let plain_host = match url.host() {
            Some(Host::Domain(name)) => is_plain_name(name),
            Some(Host::Ipv4(_) | Host::Ipv6(_)) => true,
            None => false,
        };
        if !plain_host {
            return Err(ProxyAddressError::Host);
        }
        if url.port() == Some(0) {
            return Err(ProxyAddressError::Port);
        }
        if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
            return Err(ProxyAddressError::Trailing);
        }
        Ok(Self { url, scheme })
    }

    #[must_use]
    pub const fn scheme(&self) -> ProxyScheme {
        self.scheme
    }

    #[must_use]
    pub fn has_password(&self) -> bool {
        self.url.password().is_some()
    }

    /// The same address with its password removed. The username stays.
    #[must_use]
    pub fn without_password(&self) -> Self {
        let mut url = self.url.clone();
        // Fails only for a URL without a host, which `parse` refuses.
        let removed = url.set_password(None);
        debug_assert!(removed.is_ok(), "a proxy address always has a host");
        Self {
            url,
            scheme: self.scheme,
        }
    }

    /// The whole address, password included. Only for a secret store.
    #[must_use]
    pub fn secret_text(&self) -> Zeroizing<String> {
        Zeroizing::new(self.url.as_str().to_owned())
    }
}

impl fmt::Display for ProxyAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = self.without_password();
        f.write_str(shown.url.as_str().trim_end_matches('/'))
    }
}

impl fmt::Debug for ProxyAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyAddress")
            .field("address", &self.to_string())
            .field("has_password", &self.has_password())
            .finish_non_exhaustive()
    }
}

/// Whether `name` has only characters every part of the HTTP library reads the same way.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// Start building a client whose every request is made over `connection`. Build no other: one
/// that went around the proxy would show the network what the user hides.
///
/// # Errors
/// [`ClientError`](crate::ClientError) when the connection cannot be set up.
#[cfg(not(target_arch = "wasm32"))]
pub fn client_builder(
    connection: &Connection,
) -> Result<matrix_sdk::ClientBuilder, crate::ClientError> {
    let builder = matrix_sdk::Client::builder();
    let http = http_client(connection).map_err(|source| crate::ClientError::HttpClient {
        proxy: connection.proxy.to_string(),
        source,
    })?;
    Ok(builder.http_client(http))
}

/// Start building a client. A page in a browser cannot choose how it connects.
///
/// # Errors
/// [`ClientError`](crate::ClientError) when anything was chosen.
#[cfg(target_arch = "wasm32")]
pub fn client_builder(
    connection: &Connection,
) -> Result<matrix_sdk::ClientBuilder, crate::ClientError> {
    if *connection == Connection::default() {
        Ok(matrix_sdk::Client::builder())
    } else {
        Err(crate::ClientError::ConnectionInBrowser)
    }
}

/// The HTTP client for `connection`. The SDK would build one that sends something every ten
/// seconds while nothing happens, which wakes a laptop's or a phone's radio each time.
///
/// # Errors
/// Whatever the HTTP library says of the proxy, a certificate or its own set-up.
#[cfg(not(target_arch = "wasm32"))]
pub fn http_client(connection: &Connection) -> Result<reqwest::Client, reqwest::Error> {
    use std::time::Duration;

    // The SDK's own values: it applies them only to a client it builds itself.
    const USER_AGENT: &str = "matrix-rust-sdk";
    const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
    const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(5);
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(10);

    // Not the SDK's: longer than a sync the server holds open while nothing happens (30 s), whose
    // answer shows the connection to be alive, so only one that has gone quiet is asked.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(35);
    // What finds a dead connection as soon as the SDK's pings do, and costs nothing while idle:
    // how long something sent may go unconfirmed. Other systems do not offer it, so there the
    // pings stay.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    const UNCONFIRMED: Duration = Duration::from_secs(10);

    let authorities = connection
        .authorities
        .der()
        .iter()
        .map(|certificate| reqwest::Certificate::from_der(certificate))
        .collect::<Result<Vec<_>, _>>()?;
    let builder = trusting(reqwest::Client::builder(), authorities);
    let builder = match &connection.own_certificate {
        Some(own) => builder.identity(reqwest::Identity::from_pem(own.secret_text().as_bytes())?),
        None => builder,
    };
    let builder = match &connection.proxy {
        ProxyChoice::System => builder,
        ProxyChoice::Direct => builder.no_proxy(),
        // Not the SDK's own `proxy` setting: it logs the address, password included.
        ProxyChoice::Through(address) => builder
            .proxy(reqwest::Proxy::all(address.url.clone()).map_err(reqwest::Error::without_url)?),
    };
    let builder = builder
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .tls_version_min(reqwest::tls::Version::TLS_1_2)
        .http2_keep_alive_interval(KEEP_ALIVE_INTERVAL)
        .http2_keep_alive_timeout(KEEP_ALIVE_TIMEOUT)
        .http2_keep_alive_while_idle(true);
    #[cfg(any(target_os = "android", target_os = "linux"))]
    let builder = builder
        .tcp_keepalive(KEEP_ALIVE_INTERVAL)
        .tcp_user_timeout(UNCONFIRMED);
    builder
        .build()
        .map_err(reqwest::Error::without_url)
}

/// `builder` trusting the system's authorities and `added`.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn trusting(
    builder: reqwest::ClientBuilder,
    added: Vec<reqwest::Certificate>,
) -> reqwest::ClientBuilder {
    builder.tls_certs_merge(added)
}

/// `builder` trusting the system's authorities and `added`. Read here, because the HTTP
/// library's own way panics in an app without its Kotlin class.
#[cfg(target_os = "android")]
fn trusting(
    builder: reqwest::ClientBuilder,
    added: Vec<reqwest::Certificate>,
) -> reqwest::ClientBuilder {
    let system = rustls_native_certs::load_native_certs();
    for error in &system.errors {
        tracing::warn!(%error, "one of the system's certificate authorities did not load");
    }
    tracing::debug!(
        count = system.certs.len(),
        "loaded the system's certificate authorities"
    );
    let system = system
        .certs
        .iter()
        .filter_map(|certificate| reqwest::Certificate::from_der(certificate).ok());
    builder.tls_certs_only(system.chain(added))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn parsed(text: &str) -> ProxyAddress {
        ProxyAddress::parse(text).unwrap()
    }

    #[test]
    fn every_supported_scheme_is_read() {
        for (text, scheme) in [
            ("http://proxy.example:3128", ProxyScheme::Http),
            ("https://proxy.example", ProxyScheme::Https),
            ("socks5://10.0.0.1:1080", ProxyScheme::Socks5),
            ("socks5h://127.0.0.1:9050", ProxyScheme::Socks5h),
            ("  SOCKS5H://[::1]:9050/ ", ProxyScheme::Socks5h),
        ] {
            assert_eq!(parsed(text).scheme(), scheme, "{text}");
        }
    }

    #[test]
    fn an_address_that_would_be_ignored_is_refused() {
        for (text, error) in [
            ("", ProxyAddressError::Scheme),
            ("127.0.0.1:9050", ProxyAddressError::Scheme),
            ("localhost:9050", ProxyAddressError::Scheme),
            ("socks4://127.0.0.1:9050", ProxyAddressError::Scheme),
            ("ftp://proxy.example", ProxyAddressError::Scheme),
            ("socks5h://:9050", ProxyAddressError::Host),
            ("socks5h://", ProxyAddressError::Host),
            ("socks5h://pro%20xy:9050", ProxyAddressError::Host),
            ("socks5h://proxy:0", ProxyAddressError::Port),
            ("socks5h://proxy:99999", ProxyAddressError::Port),
            ("http://proxy:8080/path", ProxyAddressError::Trailing),
            ("http://proxy:8080?a=b", ProxyAddressError::Trailing),
            ("http://proxy:8080#a", ProxyAddressError::Trailing),
        ] {
            assert_eq!(ProxyAddress::parse(text), Err(error), "{text}");
        }
    }

    #[test]
    fn the_password_is_never_printed() {
        let address = parsed("http://me:hunter2@proxy.example:3128");
        let choice = ProxyChoice::Through(address.clone());

        assert_eq!(address.to_string(), "http://me@proxy.example:3128");
        for printed in [
            format!("{address:?}"),
            format!("{choice:?}"),
            choice.to_string(),
        ] {
            assert!(!printed.contains("hunter2"), "{printed}");
        }
        assert!(address.has_password());
        assert!(!address.without_password().has_password());
        assert!(address.secret_text().contains("hunter2"));
    }

    #[test]
    fn a_shown_address_reads_back_as_the_same_address() {
        for text in [
            "http://me@proxy.example:3128",
            "socks5h://127.0.0.1:9050",
            "socks5://[::1]:1080",
        ] {
            let address = parsed(text);
            assert_eq!(parsed(&address.to_string()), address, "{text}");
        }
    }
}
