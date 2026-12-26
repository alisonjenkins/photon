//! Custom emoji in messages (spec 021 M21): what is taken from a message, and what its picture
//! may cost. The limits are those of `specs/021-element-parity/emoji-packs.md`.
//!
//! Anyone who can write in a room can put one in a message, so all of it is hostile input: over
//! a limit the emoji's name shows, and nothing more is fetched or decoded.

use std::collections::HashSet;
use std::io::Cursor;
use std::sync::Arc;

use html5ever::Attribute;
use html5ever::tokenizer::Tag;
use image::DynamicImage;
use photon_api::formatted::Emoticon;
use photon_api::media::MediaKey;
use photon_text::tr;

use crate::picture::DecodeError;

/// How many emoji of a message are pictures, counting each time one appears.
pub const MOST: usize = 200;

/// How many different ones.
pub const MOST_DIFFERENT: usize = 50;

/// The longest an emoji's name or description may be, in characters. The rest is cut.
pub const LONGEST_NAME: usize = 200;

/// The largest file fetched for one.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;

/// The longest side its picture may have.
pub const MAX_SIDE: u32 = 1024;

/// The most memory decoding it may take.
pub const MAX_DECODE_BYTES: u64 = 8 * 1024 * 1024;

/// The longest side kept: twice the height of the largest line it is drawn in.
pub const KEPT_SIDE: u32 = 64;

/// The emoji one message has so far, to keep to the limits.
#[derive(Debug, Default)]
pub struct Counted {
    all: usize,
    different: HashSet<MediaKey>,
}

impl Counted {
    /// Whether the message may have `picture` too.
    fn takes(&mut self, picture: &MediaKey) -> bool {
        let known = self.different.contains(picture);
        if self.all >= MOST || (!known && self.different.len() >= MOST_DIFFERENT) {
            return false;
        }
        self.all = self.all.saturating_add(1);
        if !known {
            self.different.insert(picture.clone());
        }
        true
    }
}

/// What an `img` tag stands for in a message.
#[derive(Debug)]
pub struct Found {
    /// What to read in its place.
    pub says: String,
    /// The picture to draw there. `None` for a picture that is no custom emoji, one with an
    /// address that is not to be fetched, and one over the limits.
    pub picture: Option<Emoticon>,
}

/// Read the `img` tag `tag`. `None` when it says nothing and is no emoji.
pub fn read(tag: &Tag, counted: &mut Counted) -> Option<Found> {
    let described = words(tag, "alt");
    let name = words(tag, "title");
    let key = attribute(tag, "data-mx-emoticon")
        .and_then(|_| attribute(tag, "src"))
        .and_then(address)
        .filter(|key| counted.takes(key));
    let says = described.clone().or_else(|| name.clone());
    let Some(key) = key else {
        return says.map(|says| Found {
            says,
            picture: None,
        });
    };
    let says = says.unwrap_or_else(|| tr!("Custom emoji").to_owned());
    let name: Arc<str> = name.or(described).unwrap_or_else(|| says.clone()).into();
    Some(Found {
        says,
        picture: Some(Emoticon { picture: key, name }),
    })
}

/// The `mxc:` address `src`, as the spec writes one. Nothing else is ever fetched.
fn address(src: &str) -> Option<MediaKey> {
    /// Longer than any homeserver makes one.
    const LONGEST: usize = 512;
    let (server, id) = src.strip_prefix("mxc://")?.split_once('/')?;
    let server_is_one = !server.is_empty()
        && server
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
    let id_is_one = !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    (server_is_one && id_is_one && src.len() <= LONGEST).then(|| MediaKey::new(src))
}

/// The words of the attribute `name`, on one line and cut to [`LONGEST_NAME`].
fn words(tag: &Tag, name: &str) -> Option<String> {
    let words: String = attribute(tag, name)?
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !turns_text(*c))
        .take(LONGEST_NAME)
        .collect();
    let words = words.trim();
    (!words.is_empty()).then(|| words.to_owned())
}

/// Characters that change the direction of the text around them, which would let a name put
/// other words of the message in another order.
const fn turns_text(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn attribute<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    tag.attrs
        .iter()
        .find(|Attribute { name: found, .. }| &*found.local == name)
        .map(|attribute| &*attribute.value)
}

/// The picture in `bytes`, or its first frame, no larger than [`KEPT_SIDE`] a side.
///
/// # Errors
/// [`DecodeError`] when `bytes` are more than [`MAX_FILE_BYTES`], no PNG, JPEG, WebP or GIF, or
/// a picture that is damaged or over the limits.
pub fn decode(bytes: &[u8]) -> Result<DynamicImage, DecodeError> {
    if u64::try_from(bytes.len()).map_or(true, |len| len > MAX_FILE_BYTES) {
        let error =
            image::error::LimitError::from_kind(image::error::LimitErrorKind::InsufficientMemory);
        return Err(DecodeError::Decode(image::ImageError::Limits(error)));
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let decoded = reader.decode()?;
    Ok(
        if decoded.width() > KEPT_SIDE || decoded.height() > KEPT_SIDE {
            decoded.thumbnail(KEPT_SIDE, KEPT_SIDE)
        } else {
            decoded
        },
    )
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::formatted;
    use photon_api::formatted::FormattedBody;
    use photon_api::formatted::TextRun;

    const CAT: &str = "mxc://example.org/cat";

    fn img(src: &str, rest: &str) -> String {
        format!("<img data-mx-emoticon src=\"{src}\" {rest} height=\"32\" />")
    }

    fn runs(html: &str) -> Vec<TextRun> {
        let body = formatted::parse(html, false, "");
        let mut runs = Vec::new();
        if let Some(body) = &body {
            FormattedBody::for_each_run(body, &mut |run: &TextRun| runs.push(run.clone()));
        }
        runs
    }

    /// What each run reads as, and the picture it is.
    fn seen(html: &str) -> Vec<(String, Option<String>)> {
        runs(html)
            .into_iter()
            .map(|run| {
                let picture = run.emoticon.map(|emoji| emoji.picture.as_str().to_owned());
                (run.text.to_string(), picture)
            })
            .collect()
    }

    #[test]
    fn an_emoji_is_a_run_of_its_own_with_its_description() {
        let html = format!("so {} there", img(CAT, "alt=\"a cat\" title=\"cat_luv\""));
        assert_eq!(
            seen(&html),
            [
                ("so ".to_owned(), None),
                ("a cat".to_owned(), Some(CAT.to_owned())),
                (" there".to_owned(), None),
            ]
        );
        let emoji = runs(&html).into_iter().find_map(|run| run.emoticon);
        assert_eq!(emoji.expect("an emoji").name.as_ref(), "cat_luv");
    }

    #[test]
    fn two_of_the_same_stay_two() {
        let one = img(CAT, "alt=\"a cat\"");
        assert_eq!(seen(&format!("{one}{one}")).len(), 2);
    }

    #[test]
    fn only_a_matrix_address_is_a_picture() {
        for address in [
            "https://example.org/cat.png",
            "//example.org/cat",
            "data:image/png;base64,AAAA",
            "file:///etc/passwd",
            "MXC://example.org/cat",
            "mxc://example.org",
            "mxc://example.org/",
            "mxc:///cat",
            "mxc://example.org/a/b",
            "mxc://example.org/../cat",
            "mxc://example.org/cat?width=1",
            "mxc://user@example.org/cat",
            "",
        ] {
            let html = format!("<b>x</b>{}", img(address, "alt=\"a cat\""));
            let pictures = seen(&html)
                .into_iter()
                .filter(|(_, picture)| picture.is_some());
            assert_eq!(pictures.count(), 0, "{address}");
            assert!(
                seen(&html).iter().any(|(text, _)| text == "a cat"),
                "{address}"
            );
        }
    }

    #[test]
    fn a_picture_that_is_no_emoji_is_its_words_alone() {
        let html = format!("<b>x</b><img src=\"{CAT}\" alt=\"a cat\">");
        assert_eq!(
            seen(&html),
            [("x".to_owned(), None), ("a cat".to_owned(), None)]
        );
    }

    #[test]
    fn one_with_no_words_still_reads_as_something() {
        assert_eq!(
            seen(&img(CAT, "")),
            [("Custom emoji".to_owned(), Some(CAT.to_owned()))]
        );
        assert_eq!(
            seen(&img(CAT, "alt=\" \" title=\"cat\"")),
            [("cat".to_owned(), Some(CAT.to_owned()))]
        );
    }

    #[test]
    fn a_name_cannot_turn_or_break_the_text_around_it() {
        let html = img(CAT, "alt=\"a\u{202e}b\nc\u{2066}\u{7}\"");
        assert_eq!(seen(&html), [("ab c".to_owned(), Some(CAT.to_owned()))]);
    }

    #[test]
    fn a_name_is_never_a_link() {
        let html = img(CAT, "alt=\"https://example.org\"");
        assert!(runs(&html).iter().all(|run| run.link.is_none()));
    }

    #[test]
    fn a_long_name_is_cut() {
        let longest = "a".repeat(LONGEST_NAME);
        let html = img(CAT, &format!("alt=\"{longest}b\""));
        assert_eq!(seen(&html), [(longest, Some(CAT.to_owned()))]);
    }

    fn pictures(html: &str) -> usize {
        seen(html)
            .iter()
            .filter(|(_, picture)| picture.is_some())
            .count()
    }

    #[test]
    fn past_the_most_only_names_show() {
        let one = img(CAT, "alt=\"a cat\"");
        assert_eq!(pictures(&one.repeat(MOST)), MOST);
        let html = one.repeat(MOST.saturating_add(1));
        assert_eq!(pictures(&html), MOST);
        assert_eq!(seen(&html).last(), Some(&("a cat".to_owned(), None)));
    }

    #[test]
    fn past_the_most_different_ones_only_known_ones_are_pictures() {
        let mut html = String::new();
        for at in 0..MOST_DIFFERENT {
            html.push_str(&img(&format!("mxc://example.org/{at}"), "alt=\"x\""));
        }
        assert_eq!(pictures(&html), MOST_DIFFERENT);
        html.push_str(&img(CAT, "alt=\"x\""));
        assert_eq!(pictures(&html), MOST_DIFFERENT);
        html.push_str(&img("mxc://example.org/0", "alt=\"x\""));
        assert_eq!(pictures(&html), MOST_DIFFERENT.saturating_add(1));
    }

    #[test]
    fn code_and_spoilers_keep_what_they_are() {
        let html = format!("<pre><code>{}</code></pre>", img(CAT, "alt=\"a cat\""));
        assert_eq!(pictures(&html), 0);
        let html = format!("<span data-mx-spoiler>{}</span>", img(CAT, "alt=\"a cat\""));
        let hidden = runs(&html);
        assert!(
            hidden
                .iter()
                .all(|run| run.spoiler.is_some() && run.emoticon.is_some())
        );
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(width, height)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("a PNG");
        bytes.into_inner()
    }

    #[test]
    fn a_picture_is_kept_small_and_in_its_shape() {
        let kept = decode(&png(MAX_SIDE, MAX_SIDE / 2)).expect("it is within the limits");
        assert_eq!((kept.width(), kept.height()), (KEPT_SIDE, KEPT_SIDE / 2));
        let kept = decode(&png(20, 10)).expect("it is within the limits");
        assert_eq!((kept.width(), kept.height()), (20, 10));
    }

    #[test]
    fn a_side_too_long_is_refused() {
        assert!(decode(&png(MAX_SIDE.saturating_add(1), 1)).is_err());
        assert!(decode(&png(1, MAX_SIDE.saturating_add(1))).is_err());
    }

    #[test]
    fn a_file_too_large_is_refused_unread() {
        let mut bytes = png(4, 4);
        let most = usize::try_from(MAX_FILE_BYTES).expect("it fits");
        bytes.resize(most, 0);
        assert!(decode(&bytes).is_ok());
        bytes.push(0);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert!(decode(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").is_err());
        assert!(decode(b"").is_err());
    }
}
