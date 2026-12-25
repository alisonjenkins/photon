#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::trivially_copy_pass_by_ref
)]

use std::io::Cursor;

use image::DynamicImage;
use image::ImageDecoder as _;
use image::ImageFormat;
use image::ImageReader;
use image::RgbImage;
use image::metadata::Orientation;

use super::Blanks;
use super::Unreadable;
use super::exif;
use super::without_details;

/// Stands for the place in each file.
const PLACE: &[u8] = b"51.5007N 0.1246W";

fn has_place(bytes: &[u8]) -> bool {
    bytes.windows(PLACE.len()).any(|at| at == PLACE)
}

fn picture(format: ImageFormat) -> Vec<u8> {
    let drawn = RgbImage::from_fn(8, 4, |x, _| image::Rgb([if x < 4 { 200 } else { 20 }, 90, 90]));
    let mut file = Cursor::new(Vec::new());
    DynamicImage::from(drawn)
        .write_to(&mut file, format)
        .expect("encode a test picture");
    file.into_inner()
}

/// EXIF that says to turn the picture, with the place after it.
fn turned_with_place() -> Vec<u8> {
    let mut tiff = exif::only(6);
    tiff.extend(PLACE);
    tiff
}

fn read(bytes: &[u8]) -> (Orientation, DynamicImage) {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .expect("read the test picture")
        .into_decoder()
        .expect("a picture");
    let way = decoder.orientation().expect("its way up");
    (way, DynamicImage::from_decoder(decoder).expect("its pixels"))
}

/// What is sent of `tagged` has no place, still goes the same way up, and has the same pixels.
#[track_caller]
fn assert_only_the_place_is_gone(tagged: Vec<u8>) {
    assert!(has_place(&tagged));
    let before = read(&tagged);
    assert_eq!(before.0, Orientation::Rotate90);
    let sent = without_details(tagged).expect("a sound file");
    assert!(!has_place(&sent));
    assert_eq!(read(&sent), before);
    assert_eq!(without_details(sent.clone()), Ok(sent), "a second time");
}

fn segment(marker: u8, body: &[&[u8]]) -> Vec<u8> {
    let body = body.concat();
    let len = u16::try_from(body.len().saturating_add(2)).expect("a short segment");
    [&[0xff, marker], &len.to_be_bytes()[..], &body].concat()
}

#[test]
fn a_jpeg_loses_its_place_wherever_it_is_written() {
    let plain = picture(ImageFormat::Jpeg);
    let (start, rest) = plain.split_at(2);
    let tagged = [
        start,
        &segment(0xe1, &[b"Exif\0\0", &turned_with_place()]),
        &segment(0xe1, &[b"http://ns.adobe.com/xap/1.0/\0", PLACE]),
        &segment(0xed, &[b"Photoshop 3.0\0", PLACE]),
        &segment(0xfe, &[PLACE]),
        rest,
        // A second picture or a clip, as phones add.
        PLACE,
    ]
    .concat();
    assert_only_the_place_is_gone(tagged);
}

#[test]
fn a_jpeg_keeps_its_colours() {
    let plain = picture(ImageFormat::Jpeg);
    let (start, rest) = plain.split_at(2);
    let colours = segment(0xe2, &[b"ICC_PROFILE\0\x01\x01", b"the profile"]);
    let sent = without_details([start, &colours, rest].concat()).expect("a sound file");
    assert!(sent.windows(colours.len()).any(|at| at == colours));
}

#[test]
fn a_png_loses_its_place_wherever_it_is_written() {
    let chunk = |kind: &[u8], body: &[u8]| {
        let len = u32::try_from(body.len()).expect("a short chunk");
        // Readers skip an optional chunk whose checksum is wrong, but not all of them EXIF.
        let summed = [kind, body].concat();
        let sum = super::png::checksum(&summed);
        [&len.to_be_bytes()[..], &summed, &sum.to_be_bytes()].concat()
    };
    let plain = picture(ImageFormat::Png);
    // After the first chunk, which is 25 bytes.
    let (start, rest) = plain.split_at(33);
    let tagged = [
        start,
        &chunk(b"eXIf", &turned_with_place()),
        &chunk(b"tEXt", &[b"Comment\0", PLACE].concat()),
        &chunk(b"iTXt", &[b"XML:com.adobe.xmp\0\0\0\0\0", PLACE].concat()),
        rest,
        PLACE,
    ]
    .concat();
    assert_only_the_place_is_gone(tagged);
}

#[test]
fn a_webp_loses_its_place_wherever_it_is_written() {
    let chunk = |kind: &[u8], body: &[u8]| {
        let len = u32::try_from(body.len()).expect("a short chunk");
        let pad = vec![0; body.len() % 2];
        [kind, &len.to_le_bytes(), body, &pad].concat()
    };
    let plain = picture(ImageFormat::WebP);
    let pixels = plain.get(12..).expect("its chunks");
    // It has EXIF and XMP, and is 8 by 4, each less one.
    let flags = [0x0c, 0, 0, 0, 7, 0, 0, 3, 0, 0];
    let chunks = [
        b"WEBP",
        &chunk(b"VP8X", &flags)[..],
        pixels,
        &chunk(b"EXIF", &turned_with_place()),
        &chunk(b"XMP ", PLACE),
    ]
    .concat();
    assert_only_the_place_is_gone(chunk(b"RIFF", &chunks));
}

fn part(kind: &[u8; 4], body: &[&[u8]]) -> Vec<u8> {
    let body = body.concat();
    let len = u32::try_from(body.len().saturating_add(8)).expect("a short box");
    [&len.to_be_bytes()[..], kind, &body].concat()
}

/// A picture file whose item 1 is its pixels and item 2 its EXIF.
fn heic() -> Vec<u8> {
    let head = part(b"ftyp", &[b"heic\0\0\0\0mif1"]);
    let item = |id: u8, kind: &[u8]| part(b"infe", &[&[2, 0, 0, 0, 0, id, 0, 0], kind, &[0]]);
    let names = part(
        b"iinf",
        &[&[0, 0, 0, 0, 0, 2], &item(1, b"hvc1"), &item(2, b"Exif")],
    );
    let details = [&[0, 0, 0, 6], &b"Exif\0\0"[..], &turned_with_place()].concat();
    let meta = |pixels: u8, details_at: u8| {
        let place = |id: u8, at: u8, len: usize| {
            let len = u8::try_from(len).expect("a short item");
            [0, id, 0, 0, 0, 1, 0, 0, 0, at, 0, 0, 0, len]
        };
        let places = part(
            b"iloc",
            &[
                &[0, 0, 0, 0, 0x44, 0, 0, 2],
                &place(1, pixels, 6),
                &place(2, details_at, details.len()),
            ],
        );
        part(b"meta", &[&[0; 4], &names, &places])
    };
    let pixels = head.len() + meta(0, 0).len() + 8;
    let at = |at: usize| u8::try_from(at).expect("a short file");
    [
        head,
        meta(at(pixels), at(pixels + 6)),
        part(b"mdat", &[b"pixels", &details]),
    ]
    .concat()
}

#[test]
fn a_heic_loses_its_place_and_nothing_in_it_moves() {
    let tagged = heic();
    assert!(has_place(&tagged));
    let sent = without_details(tagged.clone()).expect("a sound file");
    assert!(!has_place(&sent));
    assert_eq!(sent.len(), tagged.len());
    let pixels = tagged.windows(6).position(|at| at == b"pixels").expect("pixels");
    assert_eq!(sent.get(..pixels + 6), tagged.get(..pixels + 6));
}

/// When a video says it was made.
const TIMES: &[u8] = b"madenow!";

/// The `mdia` box of a track of `kind`, whose samples of `sizes` stand two to a chunk at `chunks`.
fn media(kind: &[u8; 4], sizes: &[u8], chunks: &[u8]) -> Vec<u8> {
    let list = |of: &[u8]| -> Vec<u8> { of.iter().flat_map(|at| [0, 0, 0, *at]).collect() };
    let count = |of: &[u8]| [0, 0, 0, u8::try_from(of.len()).expect("a short list")];
    let table = part(
        b"stbl",
        &[
            &part(b"stsz", &[&[0; 8], &count(sizes), &list(sizes)]),
            &part(b"stsc", &[&[0; 4], &[0, 0, 0, 1], &[0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1]]),
            &part(b"stco", &[&[0; 4], &count(chunks), &list(chunks)]),
        ],
    );
    part(
        b"mdia",
        &[
            &part(b"mdhd", &[&[0; 4], TIMES]),
            &part(b"hdlr", &[&[0; 8], kind]),
            &part(b"minf", &[&table]),
        ],
    )
}

/// A video with a track of `kind` that holds the place, in two chunks around the pictures.
fn video(kind: &[u8; 4]) -> Vec<u8> {
    let head = part(b"ftyp", &[b"qt  \0\0\0\0"]);
    let (one, two) = PLACE.split_at(5);
    let first = u8::try_from(head.len() + 8).expect("a short file");
    let long = |of: &[u8]| u8::try_from(of.len()).expect("a short sample");
    let sizes = [2, long(one) - 2, long(two)];
    let chunks = [first, first + long(one) + 6];
    let header = part(b"tkhd", &[&[0; 4], TIMES]);
    let pictures = media(b"vide", &[6], &[first + long(one)]);
    let telling = part(b"trak", &[&header, &media(kind, &sizes, &chunks)]);
    [
        head,
        part(b"mdat", &[one, b"pixels", two]),
        part(
            b"moov",
            &[
                &part(b"mvhd", &[&[0; 4], TIMES]),
                &part(b"trak", &[&header, &pictures, &part(b"udta", &[PLACE])]),
                &telling,
                &part(b"meta", &[PLACE]),
                &part(b"udta", &[PLACE]),
                &[0; 4],
            ],
        ),
        part(b"uuid", &[PLACE]),
        part(b"free", &[PLACE]),
    ]
    .concat()
}

fn holds(file: &[u8], what: &[u8]) -> bool {
    file.windows(what.len()).any(|at| at == what)
}

#[test]
fn a_video_loses_its_place_and_nothing_in_it_moves() {
    for kind in [b"meta", b"text", b"sbtl", b"camm"] {
        let video = video(kind);
        let sent = without_details(video.clone()).expect("a sound file");
        assert_eq!(sent.len(), video.len());
        let (one, two) = PLACE.split_at(5);
        for lost in [one, two, TIMES, kind] {
            assert!(holds(&video, lost));
            assert!(!holds(&sent, lost), "{kind:?}");
        }
        for kept in [&b"pixels"[..], b"vide", b"stco"] {
            let at = |file: &[u8]| file.windows(kept.len()).position(|at| at == kept);
            assert_eq!(at(&sent), at(&video));
        }
    }
}

#[test]
fn a_video_keeps_its_sound() {
    let sent = without_details(video(b"soun")).expect("a sound file");
    let (one, two) = PLACE.split_at(5);
    assert!(holds(&sent, one) && holds(&sent, two) && holds(&sent, b"soun"));
}

#[test]
fn a_video_whose_place_cannot_be_found_is_refused() {
    let whole = video(b"meta");
    // In pieces, each with its own list of samples.
    let pieces = [whole.clone(), part(b"moof", &[])].concat();
    assert_eq!(without_details(pieces), Err(Unreadable));
    for (from, to) in [(b"stco", b"free"), (b"hdlr", b"free"), (b"mvhd", b"gps "), (b"mvhd", b"cmov")] {
        let mut file = whole.clone();
        let at: Vec<usize> = file
            .windows(4)
            .enumerate()
            .filter(|(_, at)| at == from)
            .map(|(at, _)| at)
            .collect();
        for at in at {
            file.get_mut(at..at + 4).expect("a kind").copy_from_slice(to);
        }
        assert_eq!(without_details(file), Err(Unreadable), "{from:?}");
    }
}

#[test]
fn a_file_that_ends_early_is_refused_or_has_no_place() {
    let jpeg = {
        let plain = picture(ImageFormat::Jpeg);
        let (start, rest) = plain.split_at(2);
        [start, &segment(0xe1, &[b"Exif\0\0", &turned_with_place()]), rest].concat()
    };
    for whole in [jpeg, heic(), video(b"meta")] {
        for end in 12..whole.len() {
            let cut = whole.get(..end).expect("a part").to_vec();
            if let Ok(sent) = without_details(cut) {
                assert!(!has_place(&sent), "cut at {end}");
            }
        }
    }
}

#[test]
fn a_heic_that_does_not_say_where_its_details_are_is_refused() {
    let mut file = heic();
    let places = file.windows(4).position(|at| at == b"iloc").expect("iloc");
    file.get_mut(places..places + 4)
        .expect("iloc")
        .copy_from_slice(b"free");
    assert_eq!(without_details(file), Err(Unreadable));
}

#[test]
fn other_files_and_music_are_sent_as_they_are() {
    let song = [
        part(b"ftyp", &[b"M4A \0\0\0\0"]),
        part(b"moov", &[&part(b"udta", &[b"the title"])]),
    ]
    .concat();
    for file in [song, b"just notes".to_vec(), Vec::new()] {
        assert_eq!(without_details(file.clone()), Ok(file));
    }
}

#[test]
fn a_file_read_piece_by_piece_loses_the_same() {
    for whole in [heic(), video(b"meta"), video(b"soun"), b"just notes".to_vec()] {
        let sent = without_details(whole.clone()).expect("a sound file");
        let blanks = Blanks::find(&mut std::io::Cursor::new(&whole)).expect("a sound file");
        for size in [1, 3, 7, 64, whole.len()] {
            let mut at = 0;
            let mut pieces = Vec::new();
            for piece in whole.chunks(size) {
                let mut piece = piece.to_vec();
                blanks.lay(at, &mut piece);
                at += piece.len();
                pieces.extend(piece);
            }
            assert!(pieces == sent, "in pieces of {size}");
        }
    }
    let jpeg = picture(ImageFormat::Jpeg);
    assert!(Blanks::find(&mut std::io::Cursor::new(jpeg)).is_err());
}
