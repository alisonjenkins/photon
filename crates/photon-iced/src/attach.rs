//! Attaching a file or a pasted picture to the composer (spec 017, T043).
//!
//! The Attach button, or Ctrl+Shift+U in the field, opens the desktop's file chooser; the
//! chosen files wait on a card ([`crate::send_files`]), as do files dropped on the window and
//! files copied in a file manager and pasted. Ctrl+V in the field
//! also looks for a picture on the clipboard: a screenshot becomes the shown draft's
//! attachment, which the core keeps (`DraftsApi::attach`), drawn as a preview above the field.
//! Enter sends it, then whatever was typed; Escape or Remove drops it. Text on the clipboard
//! is pasted into the field as usual.
//!
//! Reading the clipboard and choosing a file are `photon_native`'s, shared with every GUI;
//! [`Attachments`] holds them so a test can stand in for both.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use photon_api::drafts::DraftAttachment;
use photon_api::session::BoxFuture;
pub use photon_native::files::{ChosenFile, MAX_ATTACH_BYTES};

/// What a clipboard read hands back: the picture on it, if any, or why it cannot be attached.
pub type Pasted = Result<Option<DraftAttachment>, String>;

/// What the file chooser hands back: the chosen file, `None` when it was closed, or why it
/// failed.
pub type Chosen = Result<Option<ChosenFile>, String>;

/// Where the files are that were chosen or copied, or why that is not known.
pub type Found = Result<Vec<PathBuf>, String>;

type ReadClipboard = dyn Fn() -> BoxFuture<Pasted> + Send + Sync;
type TakePicture = dyn Fn() -> BoxFuture<Pasted> + Send + Sync;
type ChooseFile = dyn Fn() -> BoxFuture<Chosen> + Send + Sync;
type FindFiles = dyn Fn() -> BoxFuture<Found> + Send + Sync;

/// Where pasted pictures and chosen files come from, and whether either is under way.
#[derive(Clone)]
pub struct Attachments {
    read: Arc<ReadClipboard>,
    choose: Arc<ChooseFile>,
    choose_many: Arc<FindFiles>,
    copied: Arc<FindFiles>,
    screenshot: Arc<TakePicture>,
    reading: bool,
    choosing: bool,
    taking: bool,
}

impl fmt::Debug for Attachments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attachments")
            .field("reading", &self.reading)
            .field("choosing", &self.choosing)
            .field("taking", &self.taking)
            .finish_non_exhaustive()
    }
}

impl Default for Attachments {
    /// The system clipboard and the desktop's file chooser.
    fn default() -> Self {
        Self::new(
            || {
                Box::pin(async {
                    photon_native::clipboard::read_clipboard(MAX_ATTACH_BYTES)
                        .await
                        .map_err(|error| error.to_string())
                })
            },
            || {
                Box::pin(async {
                    photon_native::files::choose_file()
                        .await
                        .map_err(|error| error.to_string())
                })
            },
        )
        .with_files(
            || {
                Box::pin(async {
                    photon_native::files::choose_files()
                        .await
                        .map_err(|error| error.to_string())
                })
            },
            || {
                Box::pin(async {
                    photon_native::clipboard::read_clipboard_files()
                        .await
                        .map_err(|error| error.to_string())
                })
            },
        )
        .with_screenshot(|| {
            Box::pin(async {
                photon_native::screenshot::take_screenshot(MAX_ATTACH_BYTES)
                    .await
                    .map_err(|error| error.to_string())
            })
        })
    }
}

impl Attachments {
    /// Read pictures with `read` and choose files with `choose`.
    pub fn new(
        read: impl Fn() -> BoxFuture<Pasted> + Send + Sync + 'static,
        choose: impl Fn() -> BoxFuture<Chosen> + Send + Sync + 'static,
    ) -> Self {
        Self {
            read: Arc::new(read),
            choose: Arc::new(choose),
            choose_many: Arc::new(|| Box::pin(std::future::ready(Ok(Vec::new())))),
            copied: Arc::new(|| Box::pin(std::future::ready(Ok(Vec::new())))),
            screenshot: Arc::new(|| Box::pin(std::future::ready(Ok(None)))),
            reading: false,
            choosing: false,
            taking: false,
        }
    }

    /// Choose files to send with `choose`, and find the ones copied in a file manager with
    /// `copied`. Without this there are none of either.
    #[must_use]
    pub fn with_files(
        mut self,
        choose: impl Fn() -> BoxFuture<Found> + Send + Sync + 'static,
        copied: impl Fn() -> BoxFuture<Found> + Send + Sync + 'static,
    ) -> Self {
        self.choose_many = Arc::new(choose);
        self.copied = Arc::new(copied);
        self
    }

    /// Take pictures of the screen with `take`. Without this there are none.
    #[must_use]
    pub fn with_screenshot(
        mut self,
        take: impl Fn() -> BoxFuture<Pasted> + Send + Sync + 'static,
    ) -> Self {
        self.screenshot = Arc::new(take);
        self
    }

    /// Take a picture of the screen, or `None` while the desktop is asking about one.
    pub fn take_screenshot(&mut self) -> Option<BoxFuture<Pasted>> {
        if self.taking {
            return None;
        }
        self.taking = true;
        Some((self.screenshot)())
    }

    /// The desktop answered about the screenshot.
    pub const fn screenshot_ended(&mut self) {
        self.taking = false;
    }

    /// Open the chooser for any number of files, or `None` while one is open.
    pub fn choose_many(&mut self) -> Option<BoxFuture<Found>> {
        if self.choosing {
            return None;
        }
        self.choosing = true;
        Some((self.choose_many)())
    }

    /// Find the files copied in a file manager.
    #[must_use]
    pub fn copied(&self) -> BoxFuture<Found> {
        (self.copied)()
    }

    /// Start reading the clipboard, or `None` while a read is under way.
    pub fn read(&mut self) -> Option<BoxFuture<Pasted>> {
        if self.reading {
            return None;
        }
        self.reading = true;
        Some((self.read)())
    }

    /// The clipboard read ended.
    pub const fn read_ended(&mut self) {
        self.reading = false;
    }

    /// Open the file chooser, or `None` while it is open.
    pub fn choose(&mut self) -> Option<BoxFuture<Chosen>> {
        if self.choosing {
            return None;
        }
        self.choosing = true;
        Some((self.choose)())
    }

    /// The chooser answered.
    pub const fn choose_ended(&mut self) {
        self.choosing = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle() -> Attachments {
        Attachments::new(
            || Box::pin(async { Ok(None) }),
            || Box::pin(async { Ok(None) }),
        )
    }

    #[test]
    fn its_log_line_says_whether_a_read_or_the_chooser_is_under_way() {
        let mut attachments = idle();
        assert_eq!(
            format!("{attachments:?}"),
            "Attachments { reading: false, choosing: false, taking: false, .. }"
        );
        let _read = attachments.read();
        let _choose = attachments.choose();
        assert_eq!(
            format!("{attachments:?}"),
            "Attachments { reading: true, choosing: true, taking: false, .. }"
        );
    }
}
