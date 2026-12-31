//! The bytes of a file on their way over a [`DirectLink`]: read here, written there.

use std::fs::File;
use std::io::Read as _;
use std::io::Seek as _;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;

use photon_api::direct_files::DirectFileFailed;
use photon_api::media::SavedFile;
use photon_platform::direct_link::DirectLink;
use photon_platform::direct_link::LARGEST_PIECE;
use photon_platform::direct_link::Piece;
use photon_platform::maybe_send::MaybeSend;

use crate::media::off_thread;
use crate::photo_details::Blanks;
use crate::saved_file::create_new;
use crate::saved_file::create_private;
use crate::saved_file::mark_from_others;

/// How much is read or written at once, and how often the one who gets the file says how much
/// they have.
const AT_ONCE: usize = 1024 * 1024;
/// How much may be on its way: what the one who gets it has not said to have.
const AHEAD: u64 = 8 * 1024 * 1024;

/// A file to send, and what of it is left out.
pub struct Source {
    file: File,
    blanks: Blanks,
}

/// Opens the file at `path`. It goes without the place, time and device it was made with if
/// `strip`.
///
/// # Errors
/// The file cannot be read, or its details cannot be removed.
pub async fn open(path: PathBuf, strip: bool) -> Result<Source, DirectFileFailed> {
    let opened = off_thread(move || {
        let mut file = File::open(path).map_err(|error| {
            tracing::warn!(%error, "a file to send could not be opened");
            DirectFileFailed::NotRead
        })?;
        let blanks = if strip {
            Blanks::find(&mut file).map_err(|error| {
                tracing::warn!(%error, "a file is not offered");
                DirectFileFailed::DetailsNotRemoved
            })?
        } else {
            Blanks::default()
        };
        file.rewind().map_err(|_| DirectFileFailed::NotRead)?;
        Ok(Source { file, blanks })
    });
    opened.await.unwrap_or(Err(DirectFileFailed::NotRead))
}

/// Reads up to [`AT_ONCE`] bytes of `from`, and gives it back with them.
async fn read_some(mut from: Source) -> Option<(Source, Vec<u8>)> {
    off_thread(move || {
        let at = usize::try_from(from.file.stream_position().ok()?).ok()?;
        let mut bytes = vec![0; AT_ONCE];
        let mut len = 0;
        while let Some(room) = bytes.get_mut(len..).filter(|room| !room.is_empty()) {
            match from.file.read(room).ok()? {
                0 => break,
                read => len = len.saturating_add(read),
            }
        }
        bytes.truncate(len);
        from.blanks.lay(at, &mut bytes);
        Some((from, bytes))
    })
    .await
    .flatten()
}

/// Waits for the other side to say how much it has.
async fn has(link: &dyn DirectLink) -> Result<u64, DirectFileFailed> {
    loop {
        match link.next().await {
            Some(Piece::Note(note)) => {
                if let Ok(has) = note.parse() {
                    return Ok(has);
                }
            }
            Some(Piece::Bytes(_)) => {}
            None => return Err(DirectFileFailed::NoConnection),
        }
    }
}

/// Sends `file`, of `bytes` bytes, over `link`, and says how much is there.
///
/// # Errors
/// The file cannot be read or has another size now, or the connection is lost.
pub async fn give(
    link: &dyn DirectLink,
    mut file: Source,
    bytes: u64,
    mut told: impl FnMut(u64) + MaybeSend,
) -> Result<(), DirectFileFailed> {
    let mut sent = 0_u64;
    let mut there = 0_u64;
    while there < bytes {
        while there < bytes && (sent >= bytes || sent.saturating_sub(there) >= AHEAD) {
            there = has(link).await?.min(sent).max(there);
            told(there);
        }
        if sent >= bytes {
            continue;
        }
        let (read, some) = read_some(file).await.ok_or(DirectFileFailed::NotRead)?;
        file = read;
        let len = u64::try_from(some.len()).unwrap_or(u64::MAX);
        sent = sent.saturating_add(len);
        if some.is_empty() || sent > bytes {
            return Err(DirectFileFailed::NotRead);
        }
        for piece in some.chunks(LARGEST_PIECE) {
            link.send(Piece::Bytes(piece.to_vec()))
                .await
                .map_err(|_| DirectFileFailed::NoConnection)?;
        }
    }
    Ok(())
}

/// A file that is not whole yet. It goes when this is dropped.
struct Part {
    path: PathBuf,
    whole: bool,
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.whole
            && let Err(error) = std::fs::remove_file(&self.path)
        {
            tracing::warn!(%error, "part of a file was left behind");
        }
    }
}

/// Gives `part` the name `name`, or the first free variant of it, in `dir`.
fn finish(file: &File, mut part: Part, dir: &Path, name: &str) -> std::io::Result<SavedFile> {
    file.sync_all()?;
    // The new empty file holds the name, so that nothing else is replaced.
    let (_, path) = create_new(dir, name)?;
    if let Err(error) = std::fs::rename(&part.path, &path) {
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    part.whole = true;
    mark_from_others(&path);
    let saved = path
        .file_name()
        .map_or_else(|| name.to_owned(), |name| name.to_string_lossy().into_owned());
    Ok(SavedFile::new(saved, path))
}

/// Writes the `bytes` bytes that come over `link` to a file called `name` in `dir`, and says
/// how much is there.
///
/// # Errors
/// The file cannot be written, more comes than was offered, or the connection is lost.
pub async fn take(
    link: &dyn DirectLink,
    dir: PathBuf,
    name: String,
    bytes: u64,
    mut told: impl FnMut(u64) + MaybeSend,
) -> Result<SavedFile, DirectFileFailed> {
    let folder = dir.clone();
    let unfinished = format!("{name}.part");
    let made = off_thread(move || {
        create_private(&folder, &unfinished).map(|(file, path)| (file, Part { path, whole: false }))
    });
    let (mut file, part) = made
        .await
        .and_then(Result::ok)
        .ok_or(DirectFileFailed::NotWritten)?;
    let mut there = 0_u64;
    while there < bytes {
        let mut some = Vec::with_capacity(AT_ONCE.saturating_add(LARGEST_PIECE));
        let left = bytes.saturating_sub(there);
        let wanted = usize::try_from(left).unwrap_or(AT_ONCE).min(AT_ONCE);
        while some.len() < wanted {
            match link.next().await {
                Some(Piece::Bytes(piece)) => some.extend_from_slice(&piece),
                Some(Piece::Note(_)) => {}
                None => return Err(DirectFileFailed::NoConnection),
            }
        }
        let len = u64::try_from(some.len()).unwrap_or(u64::MAX);
        if len > left {
            tracing::warn!("more came than was offered");
            return Err(DirectFileFailed::NoConnection);
        }
        let written = off_thread(move || file.write_all(&some).map(|()| file));
        file = written
            .await
            .and_then(Result::ok)
            .ok_or(DirectFileFailed::NotWritten)?;
        there = there.saturating_add(len);
        told(there);
        if there < bytes {
            say(link, there).await?;
        }
    }
    let saved = off_thread(move || finish(&file, part, &dir, &name))
        .await
        .and_then(Result::ok)
        .ok_or(DirectFileFailed::NotWritten)?;
    // Only now, so that the one who gave it is not told that it arrived when it did not. It is
    // here either way.
    let _ = say(link, there).await;
    Ok(saved)
}

async fn say(link: &dyn DirectLink, there: u64) -> Result<(), DirectFileFailed> {
    link.send(Piece::Note(there.to_string()))
        .await
        .map_err(|_| DirectFileFailed::NoConnection)
}
