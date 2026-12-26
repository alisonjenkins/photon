//! Files the user gives the page, where a desktop has files on its disk.
//!
//! A browser never says where a file is. It hands the page a `File` to read from, so the page
//! keeps each one under a path of its own making and hands that out: the rest of Photon looks
//! at, reads and sends it the way it does a file on a disk, one at a time.

mod drops;

use std::cell::RefCell;
use std::path::Path;
use std::path::PathBuf;

use js_sys::BigInt;
use js_sys::Promise;
use js_sys::Uint8Array;
use photon_core::client_port::ClientPortError;
use photon_text::tr;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::File;
use web_sys::FileList;
use web_sys::HtmlInputElement;

use crate::files::ChosenFile;
use crate::files::FoundFile;
use crate::files::MAX_ATTACH_BYTES;

pub use drops::Drops;

thread_local! {
    /// The files given to the page so far, each at the place its path names. A `File` holds no
    /// contents, and one that was not sent is read again to try once more, so they stay.
    static GIVEN: RefCell<Vec<File>> = const { RefCell::new(Vec::new()) };
}

fn failed(why: String) -> ClientPortError {
    ClientPortError::Failed {
        operation: tr!("Attaching a file"),
        source: Box::new(std::io::Error::other(why)),
    }
}

#[allow(clippy::needless_pass_by_value, reason = "used with map_err")]
fn refused(value: JsValue) -> ClientPortError {
    failed(format!("{value:?}"))
}

/// Keep `file` for the page to read. Returns the path it goes by from now on.
fn keep(file: File) -> PathBuf {
    GIVEN.with_borrow_mut(|given| {
        given.push(file);
        PathBuf::from(given.len().saturating_sub(1).to_string())
    })
}

/// Keep each of `files`. Returns the paths they go by.
#[allow(clippy::needless_pass_by_value, reason = "used with map")]
fn keep_all(files: FileList) -> Vec<PathBuf> {
    (0..files.length())
        .filter_map(|at| files.item(at))
        .map(keep)
        .collect()
}

/// The file that goes by `path`.
fn given(path: &Path) -> Result<File, ClientPortError> {
    path.to_str()
        .and_then(|place| place.parse::<usize>().ok())
        .and_then(|place| GIVEN.with_borrow(|given| given.get(place).cloned()))
        .ok_or_else(|| failed("the page was not given this file".to_owned()))
}

/// Ask for files with the browser's chooser: what was chosen, or none when it was closed.
///
/// The browser opens it only soon after a key or a click.
async fn ask(several: bool) -> Result<Vec<PathBuf>, ClientPortError> {
    let input: HtmlInputElement = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| failed("there is no page".to_owned()))?
        .create_element("input")
        .map_err(refused)?
        .dyn_into()
        .map_err(|element| refused(element.into()))?;
    input.set_type("file");
    input.set_multiple(several);
    // Closing the chooser without a file is told as `cancel`.
    let answered = Promise::new(&mut |answer, _| {
        input.set_onchange(Some(&answer));
        input.set_oncancel(Some(&answer));
    });
    input.click();
    JsFuture::from(answered).await.map_err(refused)?;
    Ok(input.files().map(keep_all).unwrap_or_default())
}

/// Ask for one file and read it. `Ok(None)` when the chooser is closed without a file.
///
/// # Errors
/// [`ClientPortError`] when the browser opens no chooser, the file cannot be read, or it is
/// over [`MAX_ATTACH_BYTES`].
pub async fn choose_file() -> Result<Option<ChosenFile>, ClientPortError> {
    match ask(false).await?.into_iter().next() {
        Some(path) => read_file(path).await.map(Some),
        None => Ok(None),
    }
}

/// Ask for any number of files: the paths they go by, or none when the chooser is closed.
///
/// # Errors
/// [`ClientPortError`] when the browser opens no chooser.
pub async fn choose_files() -> Result<Vec<PathBuf>, ClientPortError> {
    ask(true).await
}

/// The name and size of the file that goes by `path`, if it can be attached.
///
/// # Errors
/// [`ClientPortError`] when the page was not given that file, or it is over
/// [`MAX_ATTACH_BYTES`].
pub async fn find_file(path: PathBuf) -> Result<FoundFile, ClientPortError> {
    let found = find_file_of_any_size(path).await?;
    if found.bytes > MAX_ATTACH_BYTES {
        return Err(ClientPortError::FileTooLarge {
            filename: found.filename,
            limit_mib: MAX_ATTACH_BYTES / (1024 * 1024),
        });
    }
    Ok(found)
}

/// The name and size of the file that goes by `path`, however large it is.
///
/// # Errors
/// [`ClientPortError`] when the page was not given that file.
#[allow(clippy::unused_async, reason = "same shape as on a desktop")]
pub async fn find_file_of_any_size(path: PathBuf) -> Result<FoundFile, ClientPortError> {
    let file = given(&path)?;
    let bytes = BigInt::new(&JsValue::from_f64(file.size()))
        .ok()
        .and_then(|size| u64::try_from(size).ok())
        .ok_or_else(|| failed(format!("{} has no size", file.name())))?;
    Ok(FoundFile {
        path,
        filename: file.name(),
        bytes,
    })
}

/// Read the file that goes by `path`.
///
/// # Errors
/// What [`find_file`] refuses, and a file that cannot be read, such as one deleted since.
pub async fn read_file(path: PathBuf) -> Result<ChosenFile, ClientPortError> {
    let found = find_file(path).await?;
    let read = given(&found.path)?.array_buffer();
    let bytes = JsFuture::from(read).await.map_err(refused)?;
    Ok(ChosenFile {
        filename: found.filename,
        bytes: Uint8Array::new(&bytes).to_vec(),
    })
}
