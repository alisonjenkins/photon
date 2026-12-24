//! Who reacted to a message with one emoji, or voted for an answer, in words.

use photon_client::Reaction;
use photon_client::Reactor;

use crate::emoji::TEXT_REACTION_CHARS;
use crate::present::preview;

/// How many people are named before the rest are a number.
const NAMED: usize = 20;

/// What to call `reactor`: their name, or the first part of their id.
fn name(reactor: &Reactor) -> &str {
    reactor
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| {
            let id = reactor.user_id.trim_start_matches('@');
            id.split_once(':').map_or(id, |(local, _)| local)
        })
}

/// "You, Bob and 2 others": `mine` when this account is one of the `count` people.
pub fn people(mine: bool, others: &[Reactor], count: u32) -> String {
    let own = mine.then_some("You");
    let mut people: Vec<String> = own
        .into_iter()
        .chain(others.iter().map(name))
        .take(NAMED)
        .map(ToOwned::to_owned)
        .collect();
    let all = usize::try_from(count).unwrap_or(usize::MAX);
    match all.saturating_sub(people.len()) {
        0 => {}
        1 if people.is_empty() => people.push("1 person".to_owned()),
        1 => people.push("1 other".to_owned()),
        many if people.is_empty() => people.push(format!("{many} people")),
        many => people.push(format!("{many} others")),
    }
    let last = people.pop().unwrap_or_default();
    if people.is_empty() {
        last
    } else {
        format!("{} and {last}", people.join(", "))
    }
}

/// "You, Bob and Carol reacted with :+1:".
#[must_use]
pub fn who_reacted(reaction: &Reaction) -> String {
    let key = emojis::get(&reaction.key)
        .and_then(emojis::Emoji::shortcode)
        .map_or_else(|| preview(&reaction.key, TEXT_REACTION_CHARS), |code| format!(":{code}:"));
    let who = people(reaction.mine, &reaction.others, reaction.count);
    format!("{who} reacted with {key}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reaction(mine: bool, others: &[(&str, Option<&str>)], count: u32) -> Reaction {
        Reaction {
            key: "👍".to_owned(),
            count,
            mine,
            others: others
                .iter()
                .map(|(id, name)| Reactor {
                    user_id: format!("@{id}:example.org"),
                    display_name: name.map(ToOwned::to_owned),
                })
                .collect(),
        }
    }

    #[test]
    fn everyone_is_named_with_this_account_first() {
        let bob = ("bob", Some("Bob"));
        let said = |mine, others: &[_], count| who_reacted(&reaction(mine, others, count));
        assert_eq!(said(true, &[], 1), "You reacted with :+1:");
        assert_eq!(said(false, &[bob], 1), "Bob reacted with :+1:");
        assert_eq!(
            said(true, &[bob, ("carol", None)], 3),
            "You, Bob and carol reacted with :+1:"
        );
    }

    #[test]
    fn a_crowd_ends_in_a_number() {
        let crowd = vec![("p", Some("P")); 25];
        let said = who_reacted(&reaction(false, &crowd, 25));
        assert!(said.ends_with("P and 5 others reacted with :+1:"), "{said}");
    }

    #[test]
    fn a_reaction_that_is_not_an_emoji_is_said_as_it_is() {
        let words = Reaction {
            key: "lol".to_owned(),
            ..reaction(true, &[], 1)
        };
        assert_eq!(who_reacted(&words), "You reacted with lol");
    }
}
