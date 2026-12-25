//! Games on Steam that messages link to.

/// Where a game's page on Steam's site starts; its number follows.
const STORE: &str = "https://store.steampowered.com/app/";

/// The address of the page of game `app` on Steam's site.
#[must_use]
pub fn store_link(app: u32) -> String {
    format!("{STORE}{app}")
}

/// The address that shows, in Steam itself, the game whose page on Steam's site is at `href`.
///
/// `None` for any other address. The page has a button to play the game, or to get it, so
/// following a stranger's link starts nothing.
#[must_use]
pub fn in_steam(href: &str) -> Option<String> {
    let rest = href.strip_prefix(STORE)?;
    let app = rest.split(['/', '?', '#']).next()?;
    is_number(app).then(|| format!("steam://store/{app}"))
}

/// Whether `href` is one of the few `steam:` addresses Photon opens.
///
/// They are a game's page, and a lobby to join, as Steam copies it for a friend. Others can change Steam or run a game with options
/// of the sender's choice.
#[must_use]
pub fn is_steam_link(href: &str) -> bool {
    let Some(rest) = href.strip_prefix("steam://") else {
        return false;
    };
    let mut parts = rest.split('/');
    let numbers = match parts.next() {
        Some("store") => 1,
        Some("joinlobby") => 3,
        _ => return false,
    };
    let parts: Vec<_> = parts.collect();
    parts.len() == numbers && parts.into_iter().all(is_number)
}

/// Whether `text` is a number no longer than Steam's are.
fn is_number(text: &str) -> bool {
    (1..=20).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_games_page_opens_in_steam() {
        for href in [
            store_link(504_230),
            "https://store.steampowered.com/app/504230/Celeste/?l=en".to_owned(),
        ] {
            assert_eq!(in_steam(&href).as_deref(), Some("steam://store/504230"));
        }
        for href in [
            "https://store.steampowered.com/app/",
            "https://store.steampowered.com/app/x",
            "https://store.steampowered.com/bundle/1",
            "https://store.steampowered.com.evil.org/app/1",
            "https://example.org/app/1",
        ] {
            assert_eq!(in_steam(href), None, "{href}");
        }
    }

    #[test]
    fn only_a_games_page_and_a_lobby_are_steam_links() {
        for href in [
            "steam://store/504230",
            "steam://joinlobby/504230/109775240917178912/76561197960287930",
        ] {
            assert!(is_steam_link(href), "{href}");
        }
        for href in [
            "steam://run/504230",
            "steam://run/504230//-console/",
            "steam://uninstall/504230",
            "steam://store/",
            "steam://store/504230/",
            "steam://store/50%34",
            "steam://joinlobby/504230",
            "steam://connect/192.0.2.1:27015",
            "steam:store/504230",
            "https://store.steampowered.com/app/504230",
        ] {
            assert!(!is_steam_link(href), "{href}");
        }
    }
}
