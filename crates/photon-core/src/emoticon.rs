//! Custom emoji in messages (spec 021 M21): what is taken from a message, and what its picture
//! may cost. The limits are those of `specs/021-element-parity/emoji-packs.md`.
//!
//! Anyone who can write in a room can put one in a message, so all of it is hostile input: over
//! a limit the emoji's name shows, and nothing more is fetched or decoded.

use std::collections::HashSet;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use html5ever::Attribute;
use html5ever::tokenizer::Tag;
use image::DynamicImage;
use photon_api::formatted::Emoticon;
use photon_api::media::MediaKey;
use photon_api::media::Picture;
use photon_api::media::PictureState;
use photon_text::tr;

use crate::moving::MovingLimits;
use crate::moving::decode_moving;
use crate::picture::DecodeError;

/// How many emoji of a message are pictures, counting each time one appears.
pub const MOST: usize = 200;

/// How many different ones.
pub const MOST_DIFFERENT: usize = 50;

/// The longest an emoji's name or description may be, in characters. The rest is cut.
pub const LONGEST_NAME: usize = 200;

/// What one picture may cost, and what is kept of it.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The largest file fetched.
    pub file_bytes: u64,
    /// The longest side of the picture as it was sent.
    pub side: u32,
    /// The most memory decoding may take.
    pub decode_bytes: u64,
    /// The longest side kept.
    pub kept_side: u32,
    /// What it may cost to play. Over it, the first frame shows.
    pub moving: MovingLimits,
}

/// The shortest a frame is shown: no more than 30 a second.
const MIN_SHOWN: Duration = Duration::from_millis(33);

/// The limits of an emoji in a line of text. The side kept is twice the height of the largest
/// line one is drawn in.
pub const EMOJI: Limits = Limits {
    file_bytes: 512 * 1024,
    side: 1024,
    decode_bytes: 8 * 1024 * 1024,
    kept_side: 64,
    moving: MovingLimits {
        max_side: 64,
        min_side: 64,
        max_bytes: 2 * 1024 * 1024,
        max_pixels: 32_000_000,
        max_alloc: 8 * 1024 * 1024,
        max_frames: 120,
        min_shown: MIN_SHOWN,
        whole: true,
    },
};

/// The limits of a sticker.
pub const STICKER: Limits = Limits {
    file_bytes: 2 * 1024 * 1024,
    side: 2048,
    decode_bytes: 32 * 1024 * 1024,
    kept_side: 512,
    moving: MovingLimits {
        max_side: 512,
        min_side: 128,
        max_bytes: 16 * 1024 * 1024,
        max_pixels: 128_000_000,
        max_alloc: 32 * 1024 * 1024,
        max_frames: 240,
        min_shown: MIN_SHOWN,
        whole: true,
    },
};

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
pub fn address(src: &str) -> Option<MediaKey> {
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

/// The words of the attribute `name`, made fit to show.
fn words(tag: &Tag, name: &str) -> Option<String> {
    cleaned(attribute(tag, name)?)
}

/// `words` from a stranger on one line, cut to [`LONGEST_NAME`]. `None` when none are left.
pub fn cleaned(words: &str) -> Option<String> {
    let words: String = words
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

/// The picture in `bytes`, which plays when it moves and may do so within `limits`.
///
/// # Errors
/// [`DecodeError`] when `bytes` are more than `limits` allow, no PNG, JPEG, WebP or GIF, or a
/// picture that is damaged or over the limits.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<PictureState, DecodeError> {
    // First the still one, whose size is checked before anything is decoded.
    let still = first_frame(bytes, limits)?;
    match decode_moving(bytes, limits.moving) {
        Ok(Some(moving)) => return Ok(PictureState::Moving(moving)),
        Ok(None) => {}
        Err(error) => tracing::debug!(%error, "a picture that moves shows its first frame"),
    }
    let rgba = still.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(PictureState::Ready(Picture {
        width,
        height,
        rgba: rgba.into_raw().into(),
    }))
}

/// The picture in `bytes`, or its first frame, no larger than is kept.
fn first_frame(bytes: &[u8], limits: &Limits) -> Result<DynamicImage, DecodeError> {
    if u64::try_from(bytes.len()).map_or(true, |len| len > limits.file_bytes) {
        let error =
            image::error::LimitError::from_kind(image::error::LimitErrorKind::InsufficientMemory);
        return Err(DecodeError::Decode(image::ImageError::Limits(error)));
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut within = image::Limits::default();
    within.max_image_width = Some(limits.side);
    within.max_image_height = Some(limits.side);
    within.max_alloc = Some(limits.decode_bytes);
    reader.limits(within);
    let decoded = reader.decode()?;
    let side = limits.kept_side;
    Ok(if decoded.width() > side || decoded.height() > side {
        decoded.thumbnail(side, side)
    } else {
        decoded
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use image::Frame;
    use image::RgbaImage;
    use image::codecs::gif::GifEncoder;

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

    fn gif(side: u32, frames: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = GifEncoder::new(&mut bytes);
        for _ in 0..frames {
            let frame = Frame::new(RgbaImage::new(side, side));
            encoder.encode_frame(frame).expect("encodes");
        }
        drop(encoder);
        bytes
    }

    /// The size of what is kept of `bytes`, and how many frames it has.
    fn kept(bytes: &[u8], limits: &Limits) -> (u32, u32, usize) {
        match decode(bytes, limits).expect("it is within the limits") {
            PictureState::Ready(still) => (still.width, still.height, 1),
            PictureState::Moving(moving) => (moving.width, moving.height, moving.frames.len()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_picture_is_kept_small_and_in_its_shape() {
        for limits in [EMOJI, STICKER] {
            let (side, small) = (limits.side, limits.kept_side);
            let large = png(side, side / 2);
            assert_eq!(kept(&large, &limits), (small, small / 2, 1));
            assert_eq!(kept(&png(20, 10), &limits), (20, 10, 1));
        }
    }

    #[test]
    fn a_side_too_long_is_refused() {
        for limits in [EMOJI, STICKER] {
            let over = limits.side.saturating_add(1);
            assert!(decode(&png(over, 1), &limits).is_err());
            assert!(decode(&png(1, over), &limits).is_err());
        }
    }

    #[test]
    fn a_file_too_large_is_refused_unread() {
        for limits in [EMOJI, STICKER] {
            let mut bytes = png(4, 4);
            let most = usize::try_from(limits.file_bytes).expect("it fits");
            bytes.resize(most, 0);
            assert!(decode(&bytes, &limits).is_ok());
            bytes.push(0);
            assert!(decode(&bytes, &limits).is_err());
        }
    }

    #[test]
    fn a_moving_one_plays_up_to_the_most_frames_and_is_still_past_them() {
        for limits in [EMOJI, STICKER] {
            let most = limits.moving.max_frames;
            assert_eq!(kept(&gif(8, most), &limits), (8, 8, most));
            let over = gif(8, most.saturating_add(1));
            assert_eq!(kept(&over, &limits), (8, 8, 1));
        }
    }

    #[test]
    fn a_moving_one_that_costs_too_much_shows_its_first_frame() {
        // 1,024 by 1,024 is a little over a million pixels a frame.
        assert_eq!(kept(&gif(1024, 30), &EMOJI), (64, 64, 30));
        assert_eq!(kept(&gif(1024, 31), &EMOJI), (64, 64, 1));
    }

    #[test]
    fn a_long_sticker_is_made_smaller_to_play() {
        assert_eq!(kept(&gif(512, 16), &STICKER), (512, 512, 16));
        assert_eq!(kept(&gif(512, 17), &STICKER), (256, 256, 17));
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert!(decode(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", &EMOJI).is_err());
        assert!(decode(b"", &EMOJI).is_err());
    }
}
