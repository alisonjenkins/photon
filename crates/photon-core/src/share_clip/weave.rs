//! The order in which a clip's pictures and sound lie in its file.

use super::moments::Clip;

/// The samples of `clip` by when each comes, and whether each is sound. Its pictures are given
/// as `pictures`, as the file holds them.
pub fn weave<'a>(clip: &'a Clip, pictures: &'a [Vec<u8>]) -> Vec<(bool, &'a [u8])> {
    let of_pictures = clip
        .pictures
        .iter()
        .zip(pictures)
        .map(|(piece, data)| (piece.at, false, data.as_slice()));
    let of_sound = clip.sound.iter().map(|piece| (piece.at, true, &*piece.data));
    let mut all: Vec<_> = of_pictures.chain(of_sound).collect();
    // Each kind is in order already, and stays so.
    all.sort_by_key(|(at, _, _)| *at);
    all.into_iter().map(|(_, sound, data)| (sound, data)).collect()
}
