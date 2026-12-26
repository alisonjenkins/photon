//! Links whose words name another site than the one they open, as in a phishing message.

use std::sync::Arc;

use photon_api::formatted::RunLink;
use photon_api::formatted::TextRun;
use url::Url;

use crate::links::link_spans;

/// The endings that make a bare name, such as `example.org`, read as a site. Endings that are
/// also those of files, such as `.rs` and `.md`, are left out.
const ENDINGS: [&str; 24] = [
    "ai", "app", "au", "bank", "biz", "ca", "ch", "co", "com", "de", "dev", "edu", "es", "eu",
    "fr", "gov", "info", "io", "it", "me", "net", "nl", "org", "uk",
];

/// The site that the web address `href` opens, without `www.`. It is read by the rules browsers
/// have, which open more spellings of an address than the usual one.
pub fn site(href: &str) -> Option<String> {
    let address = Url::parse(href).ok()?;
    if !matches!(address.scheme(), "https" | "http") {
        return None;
    }
    let host = address.host_str()?.trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then(|| host.to_owned())
}

/// The sites that `words` name.
fn named(words: &str) -> Vec<String> {
    let mut sites: Vec<String> = link_spans(words)
        .iter()
        .filter_map(|link| site(&link.href))
        .collect();
    let words = words.trim();
    if sites.is_empty() && !words.contains(char::is_whitespace) && !words.contains("://") {
        let bare = site(&format!("https://{words}")).filter(|host| {
            host.rsplit_once('.')
                .is_some_and(|(name, ending)| !name.is_empty() && ENDINGS.contains(&ending))
        });
        // An e-mail address names a person, not a site.
        sites.extend(bare.filter(|_| !words.contains('@')));
    }
    sites
}

/// The site that the link's `words` name when the link to `href` opens another one.
fn disguise(words: &str, href: &str) -> Option<Arc<str>> {
    let opens = site(href)?;
    named(words)
        .into_iter()
        .find(|says| *says != opens)
        .map(Arc::from)
}

/// Marks the links in `runs` whose words name another site than they open. The runs of one
/// link, such as one with a bold word in it, are read together.
pub fn mark(runs: &mut [TextRun]) {
    for link in runs.chunk_by_mut(|a, b| a.link.is_some() && a.link == b.link) {
        let Some(RunLink::Address(href)) = link.first().and_then(|run| run.link.clone()) else {
            continue;
        };
        let words: String = link.iter().map(|run| &*run.text).collect();
        if let Some(says) = disguise(&words, &href) {
            for run in link {
                run.link = Some(RunLink::Disguised {
                    href: Arc::clone(&href),
                    says: Arc::clone(&says),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(words: &str, href: &str) -> Option<String> {
        disguise(words, href).map(|says| says.to_string())
    }

    #[test]
    fn words_that_name_another_site_are_a_disguise() {
        let bank = Some("bank.example".to_owned());
        assert_eq!(says("https://bank.example/login", "https://evil.example/"), bank);
        assert_eq!(says("see http://www.bank.example.", "https://evil.example"), bank);
        assert_eq!(
            says("bank.com", "https://bank.com@evil.example/"),
            Some("bank.com".to_owned())
        );
        assert_eq!(
            says("BANK.com/login", "https://evil.example\\@bank.com"),
            Some("bank.com".to_owned())
        );
        assert_eq!(
            says("bank.com", "https://bank.com.evil.example"),
            Some("bank.com".to_owned())
        );
    }

    #[test]
    fn every_spelling_a_browser_opens_is_read() {
        for href in [
            "https:/evil.example",
            "https:evil.example",
            "https:\\\\evil.example",
            "https:///evil.example",
            "HTTPS:\\/evil.example",
            "https://bank.com%40evil.example@evil.example",
        ] {
            assert_eq!(says("bank.com", href).as_deref(), Some("bank.com"), "{href}");
        }
        // What is not seen in a name is not part of it either.
        let unseen = says("ba\u{ad}nk.com", "https://evil.example");
        assert_eq!(unseen.as_deref(), Some("bank.com"));
        assert_eq!(says("bücher.de", "https://xn--bcher-kva.de/"), None);
    }

    #[test]
    fn the_same_site_and_plain_words_are_not() {
        for (words, href) in [
            ("https://example.org/a", "https://www.example.org/b?c"),
            ("example.org", "http://EXAMPLE.org:8080/"),
            ("click here", "https://example.org"),
            ("main.rs", "https://example.org/main.rs"),
            ("e.g. this", "https://example.org"),
            ("someone@bank.com", "https://example.org"),
            ("bank.com", "mailto:help@example.org"),
        ] {
            assert_eq!(says(words, href), None, "{words} {href}");
        }
    }

    #[test]
    fn a_link_in_several_styles_is_read_as_one() {
        let href: Arc<str> = Arc::from("https://evil.example");
        let run = |text: &str, link: Option<RunLink>| TextRun {
            text: text.into(),
            style: photon_api::formatted::TextStyle::default(),
            link,
            spoiler: None,
            emoticon: None,
        };
        let address = Some(RunLink::Address(Arc::clone(&href)));
        let mut runs = [
            run("go to ", None),
            run("bank", address.clone()),
            run(".com", address),
        ];
        mark(&mut runs);
        let disguised = Some(RunLink::Disguised {
            href,
            says: Arc::from("bank.com"),
        });
        assert_eq!(runs.map(|run| run.link), [None, disguised.clone(), disguised]);
    }
}
