//! "Save diagnostics" in iced (spec 017, T046; FR-026): the recent redacted log lines and the
//! recent calls' diagnostics, written to one file, as Bevy does.
//!
//! The lines are kept by the layers [`crate::logging`] installs, and the file is written by
//! [`photon_native::diagnostics_export`], which both GUIs share. The settings' telemetry page
//! and Ctrl+Alt+Shift+D ask for a save; the shell shows the line [`Diagnostics::save`] hands
//! back. A page writes no files, so there the browser saves it ([`Diagnostics::handed_over`]).

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use photon_native::diagnostics_buffer::DiagnosticsBuffer;
use photon_native::diagnostics_export::{self, CallDiagnosticsLines};
use photon_text::tr;

/// What a save says when this run keeps no lines, such as the in-memory test runs.
pub const NOTHING_KEPT: &str = "This run keeps no diagnostics to save";
/// What a save says where the device has no place to write the file.
pub const NO_DIRECTORY: &str = "This device has no place to save diagnostics";

/// The lines a save writes and the folder it writes them to. Cloning shares the same lines.
#[derive(Debug, Clone, Default)]
pub struct Diagnostics {
    kept: Option<Kept>,
    dir: Option<PathBuf>,
    hand_over: Option<HandOver>,
}

/// Hands the lines to something else that saves them; the file's name, or why it was not.
#[derive(Clone)]
struct HandOver(Arc<dyn Fn() -> Result<String, String> + Send + Sync>);

impl fmt::Debug for HandOver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HandOver").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
struct Kept {
    log: DiagnosticsBuffer,
    calls: CallDiagnosticsLines,
}

impl Diagnostics {
    /// Save the lines `log` and `calls` hold to a new file in `dir`; `None` where there is no
    /// place to save.
    #[must_use]
    pub const fn new(
        log: DiagnosticsBuffer,
        calls: CallDiagnosticsLines,
        dir: Option<PathBuf>,
    ) -> Self {
        Self {
            kept: Some(Kept { log, calls }),
            dir,
            hand_over: None,
        }
    }

    /// Let `save` keep the lines and save them, as a browser does. It answers with the file's
    /// name, or why there is none.
    #[must_use]
    pub fn handed_over(save: impl Fn() -> Result<String, String> + Send + Sync + 'static) -> Self {
        Self {
            hand_over: Some(HandOver(Arc::new(save))),
            ..Self::default()
        }
    }

    /// Write the file now; the line to show: where it went, or why it was not written.
    #[must_use]
    pub fn save(&self) -> String {
        if let Some(HandOver(save)) = &self.hand_over {
            return match save() {
                Ok(name) => {
                    tracing::info!("diagnostics handed over");
                    tr!("Saved {name} to Downloads.", name = name)
                }
                Err(cause) => {
                    tracing::error!(%cause, "diagnostics not saved");
                    tr!("Could not save diagnostics: {cause}", cause = cause)
                }
            };
        }
        let Some(kept) = &self.kept else {
            tracing::info!("diagnostics not saved: this run keeps none");
            return tr(NOTHING_KEPT).to_owned();
        };
        let Some(dir) = &self.dir else {
            tracing::warn!("diagnostics not saved: no place to save them");
            return tr(NO_DIRECTORY).to_owned();
        };
        match diagnostics_export::export_with_calls(
            &kept.log.lines(),
            &kept.calls.lines(),
            dir,
            SystemTime::now(),
        ) {
            Ok(path) => {
                tracing::info!(path = %path.display(), "diagnostics saved");
                tr!("Diagnostics saved to {path}", path = path.display())
            }
            Err(error) => {
                let cause = std::error::Error::source(&error)
                    .map(ToString::to_string)
                    .unwrap_or_default();
                tracing::error!(%error, %cause, "diagnostics not saved");
                tr!("Could not save diagnostics: {error}: {cause}", error = error, cause = cause)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn kept_lines() -> (DiagnosticsBuffer, CallDiagnosticsLines) {
        (DiagnosticsBuffer::new(4), CallDiagnosticsLines::new(4))
    }

    #[test]
    fn a_save_with_nothing_kept_says_so() {
        assert_eq!(Diagnostics::default().save(), NOTHING_KEPT);
    }

    #[test]
    fn a_save_handed_over_names_the_file_or_the_cause() {
        let saved = Diagnostics::handed_over(|| Ok("photon.log".to_owned()));
        assert_eq!(saved.save(), "Saved photon.log to Downloads.");
        let refused = Diagnostics::handed_over(|| Err("no page".to_owned()));
        assert_eq!(refused.save(), "Could not save diagnostics: no page");
    }

    #[test]
    fn a_save_with_no_place_to_write_says_so() {
        let (log, calls) = kept_lines();
        assert_eq!(Diagnostics::new(log, calls, None).save(), NO_DIRECTORY);
    }

    #[test]
    fn a_save_writes_the_call_lines_then_the_log_and_names_the_file() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let (log, calls) = kept_lines();
        calls.push("call line".to_owned());
        let line = Diagnostics::new(log, calls, Some(dir.path().to_path_buf())).save();
        let file = std::fs::read_dir(dir.path())
            .expect("the folder reads")
            .map(|entry| entry.expect("an entry").path())
            .find(|path| path.extension().is_some_and(|ext| ext == "log"))
            .expect("a diagnostics file");
        assert_eq!(line, format!("Diagnostics saved to {}", file.display()));
        let text = std::fs::read_to_string(&file).expect("the file reads");
        assert!(text.starts_with(diagnostics_export::CALL_SECTION_HEADING), "{text}");
        assert!(text.contains("call line"), "{text}");
        assert!(text.contains(diagnostics_export::LOG_SECTION_HEADING), "{text}");
    }

    #[test]
    fn a_failed_save_names_the_cause() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        // A file where the folder should be: the folder cannot be made.
        let blocked = dir.path().join("taken");
        std::fs::write(&blocked, b"").expect("the file writes");
        let (log, calls) = kept_lines();
        let line = Diagnostics::new(log, calls, Some(blocked.join("diagnostics"))).save();
        assert!(line.starts_with("Could not save diagnostics: "), "{line}");
        assert!(line.contains("taken"), "{line}");
    }
}
