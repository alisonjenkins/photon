//! What is typed as a room's address, before the homeserver sees it.

use photon_api::addresses::{AddressEdit, AddressFailure, RoomAddresses};

/// The longest a Matrix id may be, in bytes.
const LONGEST: usize = 255;

/// `edit` as the client takes it, for a room whose addresses are `now`. `Ok(None)` when the room
/// is already like that.
pub fn client_edit(
    edit: AddressEdit,
    now: &RoomAddresses,
) -> Result<Option<photon_client::AddressEdit>, AddressFailure> {
    Ok(match edit {
        AddressEdit::Add(typed) => {
            let address = whole(&typed, &now.server)?;
            let there = now.main.as_deref() == Some(address.as_str())
                || now.others.iter().any(|other| **other == *address);
            (!there).then_some(photon_client::AddressEdit::Add(address))
        }
        AddressEdit::Remove(address) => {
            Some(photon_client::AddressEdit::Remove(address.to_string()))
        }
        AddressEdit::MakeMain(address) => (now.main.as_ref() != Some(&address))
            .then(|| photon_client::AddressEdit::MakeMain(address.to_string())),
        AddressEdit::List(listed) => {
            (now.listed != listed).then_some(photon_client::AddressEdit::List(listed))
        }
    })
}

/// The whole address that `typed` means on `server`.
fn whole(typed: &str, server: &str) -> Result<String, AddressFailure> {
    let typed = typed.trim();
    let typed = typed.strip_prefix('#').unwrap_or(typed);
    let name = match typed.split_once(':') {
        Some((name, on)) if on == server => name,
        Some((_, on)) if on.contains('.') => return Err(AddressFailure::OtherServer),
        Some(_) => return Err(AddressFailure::BadAddress),
        None => typed,
    };
    let odd = |letter: char| letter.is_whitespace() || letter.is_control() || letter == '#';
    let address = format!("#{name}:{server}");
    if name.is_empty() || name.contains(odd) || address.len() > LONGEST {
        return Err(AddressFailure::BadAddress);
    }
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_taken_however_it_is_typed() {
        for typed in ["games", " #games ", "#games:example.org", "games:example.org"] {
            assert_eq!(
                whole(typed, "example.org").as_deref(),
                Ok("#games:example.org"),
                "{typed:?}"
            );
        }
    }

    #[test]
    fn what_cannot_be_an_address_here_is_refused() {
        for typed in ["", "#", "two words", "a:b", "a#b", ":example.org"] {
            assert_eq!(
                whole(typed, "example.org"),
                Err(AddressFailure::BadAddress),
                "{typed:?}"
            );
        }
        assert_eq!(
            whole(&"a".repeat(250), "example.org"),
            Err(AddressFailure::BadAddress)
        );
        assert_eq!(
            whole("#games:elsewhere.org", "example.org"),
            Err(AddressFailure::OtherServer)
        );
    }
}
