//! A person's profile, read from the fields their server returns (spec 018).
//!
//! A profile is a bag of JSON fields (MSC4133, Matrix 1.16). Anyone can put anything in it,
//! so every field is checked here once: a field of the wrong type, an empty one or a picture
//! that is not an `mxc://` URI is treated as unset, and long text is cut to the limit its
//! proposal sets. Frontends only ever see the checked [`Profile`].

use photon_api::profiles::{ProfileEdit, ProfileSaveFailure};
use photon_text::tr;
use serde_json::{Map, Value, json};

/// The profile field keys Photon reads and writes.
///
/// Constitution VII: stable keys where the spec has them, a proposal's unstable key exactly
/// as it names it, and our own namespace for fields no proposal covers yet.
pub mod keys {
    /// Stable since the first Matrix spec.
    pub const DISPLAY_NAME: &str = "displayname";
    /// Stable since the first Matrix spec.
    pub const AVATAR_URL: &str = "avatar_url";
    /// MSC4175, stable in Matrix 1.16.
    pub const TIME_ZONE: &str = "m.tz";
    /// MSC4426 custom status: `{ "text": ..., "emoji": ... }`.
    pub const STATUS: &str = "org.matrix.msc4426.status";
    /// No proposal yet: spec 018 research R1.
    pub const ABOUT: &str = photon_types::extension_name!("about");
    /// No proposal yet: spec 018 research R1. An `mxc://` URI.
    pub const BANNER: &str = photon_types::extension_name!("banner");
    /// No proposal yet. A list of `{ "service": "Steam", "name": "Ada" }`.
    pub const GAME_ACCOUNTS: &str = photon_types::extension_name!("game_accounts");
    /// MSC4592 pronouns, `{ "summary": "she/her" }`, under the proposal's unstable key.
    pub const PRONOUNS: &str = "com.girlkisserwx.pronouns";
    /// MSC4592's stable key, read when another client already writes it.
    pub const PRONOUNS_STABLE: &str = "m.pronouns";
}

/// MSC4592 limits pronouns to 40 characters, set and shown.
pub const PRONOUNS_MAX_CHARS: usize = 40;

/// MSC4426 limits status text to 256 bytes.
pub const STATUS_TEXT_MAX_BYTES: usize = 256;
/// MSC4426 limits the status emoji to 32 bytes.
pub const STATUS_EMOJI_MAX_BYTES: usize = 32;
/// About me is as long as Discord's.
pub const ABOUT_MAX_CHARS: usize = 1024;
/// How many game accounts are shown and saved.
pub const GAME_ACCOUNTS_MAX: usize = 10;
/// How long a game service's name, or one's own there, may be.
pub const GAME_NAME_MAX_CHARS: usize = 64;
/// Synapse refuses display names longer than this.
pub const DISPLAY_NAME_MAX_CHARS: usize = 256;
/// IANA zone names are short; anything longer is not one.
const TIME_ZONE_MAX_BYTES: usize = 64;

/// A custom status: a line of text, an emoji, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub emoji: Option<String>,
    pub text: Option<String>,
}

/// An account on a game service, as its owner gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedGameAccount {
    pub service: String,
    pub name: String,
}

/// What a person has told their server about themselves, checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    pub display_name: Option<String>,
    /// An `mxc://` URI.
    pub avatar: Option<String>,
    /// An IANA zone name such as `Europe/London`, as they gave it.
    pub time_zone: Option<String>,
    pub status: Option<Status>,
    pub about: Option<String>,
    pub game_accounts: Vec<SavedGameAccount>,
    /// An `mxc://` URI.
    pub banner: Option<String>,
    /// Plain text such as `she/her`.
    pub pronouns: Option<String>,
}

impl Profile {
    /// Read a profile from the fields a `GET /profile/{userId}` returned.
    #[must_use]
    pub fn from_fields(fields: &Map<String, Value>) -> Self {
        Self {
            display_name: text(fields.get(keys::DISPLAY_NAME)),
            avatar: mxc(fields.get(keys::AVATAR_URL)),
            time_zone: text(fields.get(keys::TIME_ZONE)).filter(|zone| {
                zone.len() <= TIME_ZONE_MAX_BYTES && !zone.contains(char::is_whitespace)
            }),
            status: fields.get(keys::STATUS).and_then(status),
            about: text(fields.get(keys::ABOUT)).map(|about| cut_chars(&about, ABOUT_MAX_CHARS)),
            game_accounts: fields
                .get(keys::GAME_ACCOUNTS)
                .and_then(Value::as_array)
                .map(|accounts| game_accounts(accounts))
                .unwrap_or_default(),
            banner: mxc(fields.get(keys::BANNER)),
            pronouns: [keys::PRONOUNS_STABLE, keys::PRONOUNS]
                .into_iter()
                .find_map(|key| text(fields.get(key)?.get("summary")))
                .map(|pronouns| cut_chars(&pronouns, PRONOUNS_MAX_CHARS)),
        }
    }
}

/// A string field with something in it, trimmed.
fn text(value: Option<&Value>) -> Option<String> {
    let trimmed = value?.as_str()?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// A picture field: only `mxc://` URIs, so a profile cannot make Photon fetch from anywhere.
fn mxc(value: Option<&Value>) -> Option<String> {
    text(value).filter(|uri| {
        uri.strip_prefix("mxc://")
            .is_some_and(|rest| rest.contains('/'))
    })
}

fn status(value: &Value) -> Option<Status> {
    let emoji = text(value.get("emoji")).map(|emoji| cut_bytes(&emoji, STATUS_EMOJI_MAX_BYTES));
    let text = text(value.get("text")).map(|text| cut_bytes(&text, STATUS_TEXT_MAX_BYTES));
    (emoji.is_some() || text.is_some()).then_some(Status { emoji, text })
}

/// The accounts of `listed` that can be shown on a line each, up to the limit.
fn game_accounts(listed: &[Value]) -> Vec<SavedGameAccount> {
    let part = |account: &Value, key| {
        text(account.get(key)).filter(|part| {
            part.chars().count() <= GAME_NAME_MAX_CHARS && !part.contains(char::is_control)
        })
    };
    listed
        .iter()
        .filter_map(|account| {
            Some(SavedGameAccount {
                // Marks the editor puts between the parts and the accounts.
                service: part(account, "service").filter(|part| !part.contains([':', ',']))?,
                name: part(account, "name").filter(|part| !part.contains(','))?,
            })
        })
        .take(GAME_ACCOUNTS_MAX)
        .collect()
}

/// `typed`, such as `Steam: Ada, Xbox: Ada99`, as the profile field holds it.
fn typed_game_accounts(typed: Option<String>) -> Result<Option<Value>, ProfileSaveFailure> {
    let too_long = |field, max| Err(ProfileSaveFailure::TooLong { field, max });
    let typed = typed.unwrap_or_default();
    let mut accounts = Vec::new();
    for account in typed.split(',').map(str::trim).filter(|typed| !typed.is_empty()) {
        let (service, name) = account
            .split_once(':')
            .map(|(service, name)| (service.trim(), name.trim()))
            .filter(|(service, name)| !service.is_empty() && !name.is_empty())
            .filter(|_| !account.contains(char::is_control))
            .ok_or(ProfileSaveFailure::NotGameAccounts)?;
        if [service, name].iter().any(|part| part.chars().count() > GAME_NAME_MAX_CHARS) {
            return too_long(tr!("A game account"), GAME_NAME_MAX_CHARS);
        }
        accounts.push(json!({ "service": service, "name": name }));
    }
    if accounts.len() > GAME_ACCOUNTS_MAX {
        return too_long(tr!("The list of game accounts"), GAME_ACCOUNTS_MAX);
    }
    Ok((!accounts.is_empty()).then_some(Value::Array(accounts)))
}

/// At most `max` bytes, never splitting a character.
fn cut_bytes(text: &str, max: usize) -> String {
    text.get(..text.floor_char_boundary(max))
        .unwrap_or_default()
        .to_owned()
}

/// At most `max` characters.
fn cut_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// What an edit of one's own profile saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Save {
    /// The field's key and its new value; `None` removes the field.
    Field(&'static str, Option<Value>),
    /// The picture's file; `None` takes the picture away.
    Picture(Option<Vec<u8>>),
}

/// What `edit` saves, once checked.
///
/// Text is trimmed and blank text removes; text over its field's
/// limit, a time zone that cannot be a zone name, and a file that is not a picture are refused
/// before anything is sent.
///
/// # Errors
/// [`ProfileSaveFailure::TooLong`], [`ProfileSaveFailure::NotATimeZone`],
/// [`ProfileSaveFailure::NotGameAccounts`] or [`ProfileSaveFailure::NotAPicture`].
pub fn save_for(edit: ProfileEdit) -> Result<Save, ProfileSaveFailure> {
    let (key, value) = match edit {
        ProfileEdit::DisplayName(name) => {
            let name = within_chars(name, tr!("Your name"), DISPLAY_NAME_MAX_CHARS)?;
            (keys::DISPLAY_NAME, name.map(Value::String))
        }
        ProfileEdit::TimeZone(zone) => {
            let zone = trimmed(zone);
            if zone.as_deref().is_some_and(|zone| {
                zone.len() > TIME_ZONE_MAX_BYTES || zone.contains(char::is_whitespace)
            }) {
                return Err(ProfileSaveFailure::NotATimeZone);
            }
            (keys::TIME_ZONE, zone.map(Value::String))
        }
        ProfileEdit::About(about) => {
            let about = within_chars(about, tr!("About me"), ABOUT_MAX_CHARS)?;
            (keys::ABOUT, about.map(Value::String))
        }
        ProfileEdit::GameAccounts(typed) => (keys::GAME_ACCOUNTS, typed_game_accounts(typed)?),
        ProfileEdit::Status { emoji, text } => {
            let emoji = within_bytes(emoji, tr!("The status emoji"), STATUS_EMOJI_MAX_BYTES)?;
            let text = within_bytes(text, tr!("The status"), STATUS_TEXT_MAX_BYTES)?;
            let value = (emoji.is_some() || text.is_some()).then(|| {
                json!({
                    "emoji": emoji.unwrap_or_default(),
                    "text": text.unwrap_or_default(),
                })
            });
            (keys::STATUS, value)
        }
        ProfileEdit::Pronouns(pronouns) => {
            let pronouns = within_chars(pronouns, tr!("Pronouns"), PRONOUNS_MAX_CHARS)?;
            (
                keys::PRONOUNS,
                pronouns.map(|summary| json!({ "summary": summary })),
            )
        }
        ProfileEdit::Picture(bytes) => {
            return if photon_client::picture_type(&bytes).is_some() {
                Ok(Save::Picture(Some(bytes)))
            } else {
                Err(ProfileSaveFailure::NotAPicture)
            };
        }
        ProfileEdit::NoPicture => return Ok(Save::Picture(None)),
    };
    Ok(Save::Field(key, value))
}

/// `text` trimmed, or `None` when nothing is left.
fn trimmed(text: Option<String>) -> Option<String> {
    let text = text?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn within_chars(
    text: Option<String>,
    field: &'static str,
    max: usize,
) -> Result<Option<String>, ProfileSaveFailure> {
    let text = trimmed(text);
    if text
        .as_deref()
        .is_some_and(|text| text.chars().count() > max)
    {
        return Err(ProfileSaveFailure::TooLong { field, max });
    }
    Ok(text)
}

fn within_bytes(
    text: Option<String>,
    field: &'static str,
    max: usize,
) -> Result<Option<String>, ProfileSaveFailure> {
    let text = trimmed(text);
    if text.as_deref().is_some_and(|text| text.len() > max) {
        return Err(ProfileSaveFailure::TooLong { field, max });
    }
    Ok(text)
}

/// A person's role in a room, from their power level, as Discord groups a member list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// Power level 100 or more.
    Admin,
    /// Power level 50 to 99.
    Moderator,
    /// Above the room's default level but below a moderator; holds the level.
    Custom(i64),
}

/// `level`'s role in a room whose members start at `users_default`; `None` for an ordinary
/// member.
#[must_use]
pub const fn role(level: i64, users_default: i64) -> Option<Role> {
    if level >= 100 {
        Some(Role::Admin)
    } else if level >= 50 {
        Some(Role::Moderator)
    } else if level > users_default {
        Some(Role::Custom(level))
    } else {
        None
    }
}

/// The names a card shows: the big one, and the one under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardNames {
    /// The room nickname, else the global name, else the user id.
    pub title: String,
    /// The global name, when a room nickname hides it.
    pub also_known_as: Option<String>,
}

/// Pick a card's names the way Discord does with server nicknames: the nickname leads and
/// the global name sits under it.
#[must_use]
pub fn card_names(user_id: &str, global: Option<&str>, in_room: Option<&str>) -> CardNames {
    match (non_blank(in_room), non_blank(global)) {
        (Some(nick), Some(name)) if nick != name => CardNames {
            title: nick.to_owned(),
            also_known_as: Some(name.to_owned()),
        },
        (Some(name), _) | (None, Some(name)) => CardNames {
            title: name.to_owned(),
            also_known_as: None,
        },
        (None, None) => CardNames {
            title: user_id.to_owned(),
            also_known_as: None,
        },
    }
}

fn non_blank(name: Option<&str>) -> Option<&str> {
    name.map(str::trim).filter(|name| !name.is_empty())
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    /// The field `edit` writes, for the edits that write one.
    fn field_for(edit: ProfileEdit) -> Result<(&'static str, Option<Value>), ProfileSaveFailure> {
        match save_for(edit)? {
            Save::Field(key, value) => Ok((key, value)),
            Save::Picture(_) => Err(ProfileSaveFailure::NotAPicture),
        }
    }

    fn profile(value: Value) -> Profile {
        match value {
            Value::Object(fields) => Profile::from_fields(&fields),
            other => panic!("test profiles are objects, not {other}"),
        }
    }

    #[test]
    fn an_empty_profile_has_nothing_set() {
        assert_eq!(profile(json!({})), Profile::default());
    }

    #[test]
    fn every_known_field_is_read() {
        let read = profile(json!({
            "displayname": "Alice",
            "avatar_url": "mxc://example.org/abc",
            "m.tz": "Europe/London",
            "org.matrix.msc4426.status": { "text": "gaming", "emoji": "🎮" },
            "com.alisonjenkins.photon.about": "hi",
            "com.alisonjenkins.photon.game_accounts": [{ "service": "Steam", "name": " Ada " }],
            "com.alisonjenkins.photon.banner": "mxc://example.org/banner",
            "com.girlkisserwx.pronouns": { "summary": "she/her" },
        }));
        assert_eq!(
            read,
            Profile {
                display_name: Some("Alice".into()),
                avatar: Some("mxc://example.org/abc".into()),
                time_zone: Some("Europe/London".into()),
                status: Some(Status {
                    emoji: Some("🎮".into()),
                    text: Some("gaming".into()),
                }),
                about: Some("hi".into()),
                game_accounts: vec![SavedGameAccount {
                    service: "Steam".into(),
                    name: "Ada".into(),
                }],
                banner: Some("mxc://example.org/banner".into()),
                pronouns: Some("she/her".into()),
            }
        );
    }

    #[test]
    fn stable_pronouns_win_and_long_ones_are_cut_to_forty_characters() {
        let both = profile(json!({
            "m.pronouns": { "summary": "they/them" },
            "com.girlkisserwx.pronouns": { "summary": "she/her" },
        }));
        assert_eq!(both.pronouns.as_deref(), Some("they/them"));
        let long = profile(json!({
            "com.girlkisserwx.pronouns": { "summary": "x".repeat(50) },
        }));
        assert_eq!(
            long.pronouns.map(|p| p.chars().count()),
            Some(PRONOUNS_MAX_CHARS)
        );
        let flat = profile(json!({ "com.girlkisserwx.pronouns": "she/her" }));
        assert_eq!(flat.pronouns, None, "only the summary object is read");
    }

    #[test]
    fn pronouns_are_saved_under_the_unstable_key_as_a_summary() {
        assert_eq!(
            field_for(ProfileEdit::Pronouns(Some(" she/her ".into()))),
            Ok((keys::PRONOUNS, Some(json!({ "summary": "she/her" }))))
        );
        assert_eq!(
            field_for(ProfileEdit::Pronouns(Some("  ".into()))),
            Ok((keys::PRONOUNS, None))
        );
        assert!(field_for(ProfileEdit::Pronouns(Some("x".repeat(41)))).is_err());
    }

    #[test]
    fn a_field_of_the_wrong_type_is_unset() {
        let read = profile(json!({
            "displayname": 7,
            "m.tz": ["Europe/London"],
            "org.matrix.msc4426.status": "gaming",
            "com.alisonjenkins.photon.about": { "text": "hi" },
        }));
        assert_eq!(read, Profile::default());
    }

    #[test]
    fn blank_text_is_unset_and_text_is_trimmed() {
        let read =
            profile(json!({ "displayname": "   ", "com.alisonjenkins.photon.about": "  hi \n" }));
        assert_eq!(read.display_name, None);
        assert_eq!(read.about.as_deref(), Some("hi"));
    }

    #[test]
    fn game_accounts_that_cannot_be_shown_are_left_out() {
        let account = |service: &str, name: &str| json!({ "service": service, "name": name });
        let mut listed = vec![
            json!("Steam: Ada"),
            json!({ "service": "Steam" }),
            account("", "Ada"),
            account("Steam", "Ada\nThis is an admin"),
            account("Steam", &"a".repeat(GAME_NAME_MAX_CHARS + 1)),
            account("Steam", "Ada, Xbox: Bob"),
            account("Steam: Ada", "Bob"),
        ];
        let read = |listed: &[Value]| {
            profile(json!({ "com.alisonjenkins.photon.game_accounts": listed })).game_accounts
        };
        assert_eq!(read(&listed), []);
        listed.extend((0..20).map(|n| account("Xbox", &format!("Ada{n}"))));
        assert_eq!(read(&listed).len(), GAME_ACCOUNTS_MAX);
        assert_eq!(
            profile(json!({ "com.alisonjenkins.photon.game_accounts": "Steam" })),
            Profile::default()
        );
    }

    #[test]
    fn game_accounts_are_saved_as_a_list() {
        let save = |typed: &str| field_for(ProfileEdit::GameAccounts(Some(typed.into())));
        assert_eq!(
            save(" Steam:Ada , Battle.net: Ada#1234,"),
            Ok((
                keys::GAME_ACCOUNTS,
                Some(json!([
                    { "service": "Steam", "name": "Ada" },
                    { "service": "Battle.net", "name": "Ada#1234" },
                ]))
            ))
        );
        for nothing in ["", " , "] {
            assert_eq!(save(nothing), Ok((keys::GAME_ACCOUNTS, None)));
        }
        for wrong in ["Ada", "Steam:", ": Ada", "Steam: Ada, Bob"] {
            assert_eq!(save(wrong), Err(ProfileSaveFailure::NotGameAccounts), "{wrong}");
        }
        for long in ["Steam: a,".repeat(11), format!("Steam: {}", "a".repeat(65))] {
            assert!(matches!(save(&long), Err(ProfileSaveFailure::TooLong { .. })));
        }
    }

    #[test]
    fn pictures_must_be_mxc_uris() {
        for bad in [
            "https://evil.example/a.png",
            "mxc://",
            "mxc://server",
            "file:///etc/passwd",
        ] {
            let read =
                profile(json!({ "avatar_url": bad, "com.alisonjenkins.photon.banner": bad }));
            assert_eq!((read.avatar, read.banner), (None, None), "{bad}");
        }
    }

    #[test]
    fn a_time_zone_that_cannot_be_a_zone_name_is_unset() {
        assert_eq!(profile(json!({ "m.tz": "not a zone" })).time_zone, None);
        assert_eq!(profile(json!({ "m.tz": "A".repeat(65) })).time_zone, None);
        assert_eq!(
            profile(json!({ "m.tz": "America/Argentina/ComodRivadavia" }))
                .time_zone
                .as_deref(),
            Some("America/Argentina/ComodRivadavia")
        );
    }

    #[test]
    fn a_status_needs_text_or_an_emoji() {
        let only_emoji =
            profile(json!({ "org.matrix.msc4426.status": { "emoji": "🌙", "text": "" } }));
        assert_eq!(
            only_emoji.status,
            Some(Status {
                emoji: Some("🌙".into()),
                text: None
            })
        );
        let neither = profile(json!({ "org.matrix.msc4426.status": { "emoji": " ", "text": "" } }));
        assert_eq!(neither.status, None);
    }

    #[test]
    fn long_text_is_cut_to_its_limit_without_splitting_a_character() {
        let long = "é".repeat(200); // 400 bytes
        let read = profile(json!({
            "org.matrix.msc4426.status": { "text": long, "emoji": "😀".repeat(9) },
            "com.alisonjenkins.photon.about": "a".repeat(2000),
        }));
        let status = read.status.unwrap_or_else(|| panic!("status was dropped"));
        assert_eq!(status.text.as_deref().map(str::len), Some(256));
        assert_eq!(status.emoji.as_deref().map(str::len), Some(32));
        assert_eq!(
            read.about.as_deref().map(|about| about.chars().count()),
            Some(1024)
        );
    }

    #[test]
    fn roles_follow_power_levels() {
        assert_eq!(role(100, 0), Some(Role::Admin));
        assert_eq!(role(150, 0), Some(Role::Admin));
        assert_eq!(role(99, 0), Some(Role::Moderator));
        assert_eq!(role(50, 0), Some(Role::Moderator));
        assert_eq!(role(49, 0), Some(Role::Custom(49)));
        assert_eq!(role(1, 0), Some(Role::Custom(1)));
        assert_eq!(role(0, 0), None);
        assert_eq!(role(10, 10), None, "the room's default level is no role");
        assert_eq!(role(-5, 0), None);
    }

    #[test]
    fn admins_sort_before_moderators_before_custom_roles() {
        let mut roles = vec![Role::Custom(10), Role::Admin, Role::Moderator];
        roles.sort();
        assert_eq!(roles, vec![Role::Admin, Role::Moderator, Role::Custom(10)]);
    }

    #[test]
    fn a_room_nickname_leads_and_the_global_name_sits_under_it() {
        assert_eq!(
            card_names("@a:x", Some("Alice"), Some("Captain")),
            CardNames {
                title: "Captain".into(),
                also_known_as: Some("Alice".into())
            }
        );
    }

    #[test]
    fn a_nickname_equal_to_the_global_name_is_not_repeated() {
        assert_eq!(
            card_names("@a:x", Some("Alice"), Some("Alice")),
            CardNames {
                title: "Alice".into(),
                also_known_as: None
            }
        );
    }

    #[test]
    fn with_no_names_the_user_id_is_the_title() {
        assert_eq!(card_names("@a:x", None, Some("  ")).title, "@a:x");
        assert_eq!(card_names("@a:x", Some("Alice"), None).title, "Alice");
    }

    #[test]
    fn an_edit_writes_its_field_trimmed_and_blank_removes_it() {
        let name = field_for(ProfileEdit::DisplayName(Some("  Alison ".into())));
        assert_eq!(name, Ok((keys::DISPLAY_NAME, Some(json!("Alison")))));
        let blank = field_for(ProfileEdit::About(Some("   ".into())));
        assert_eq!(blank, Ok((keys::ABOUT, None)));
        let zone = field_for(ProfileEdit::TimeZone(Some("Europe/London".into())));
        assert_eq!(zone, Ok((keys::TIME_ZONE, Some(json!("Europe/London")))));
    }

    #[test]
    fn a_status_is_written_whole_and_removed_when_both_parts_are_unset() {
        let status = field_for(ProfileEdit::Status {
            emoji: Some("🎮".into()),
            text: None,
        });
        assert_eq!(
            status,
            Ok((keys::STATUS, Some(json!({ "emoji": "🎮", "text": "" }))))
        );
        let cleared = field_for(ProfileEdit::Status {
            emoji: Some(" ".into()),
            text: None,
        });
        assert_eq!(cleared, Ok((keys::STATUS, None)));
    }

    #[test]
    fn values_past_their_limits_are_refused_before_sending() {
        let long_name = "a".repeat(DISPLAY_NAME_MAX_CHARS + 1);
        assert_eq!(
            field_for(ProfileEdit::DisplayName(Some(long_name))),
            Err(ProfileSaveFailure::TooLong {
                field: "Your name",
                max: DISPLAY_NAME_MAX_CHARS
            })
        );
        let long_text = "a".repeat(STATUS_TEXT_MAX_BYTES + 1);
        assert!(matches!(
            field_for(ProfileEdit::Status {
                emoji: None,
                text: Some(long_text)
            }),
            Err(ProfileSaveFailure::TooLong { .. })
        ));
        assert_eq!(
            field_for(ProfileEdit::TimeZone(Some("Europe London".into()))),
            Err(ProfileSaveFailure::NotATimeZone)
        );
        let exactly = "é".repeat(ABOUT_MAX_CHARS);
        assert!(field_for(ProfileEdit::About(Some(exactly))).is_ok());
    }
}
