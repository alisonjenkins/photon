//! Picking a screen or window on a system that lists them but shows no picker of its own.

use photon_platform::{PickError, PickRequest, ShareSource, SourceChooser};
use photon_types::{CaptureSource, CaptureSourceKind};

/// There was nothing to ask the user about.
#[derive(Debug, thiserror::Error)]
#[error("there is no screen or window to share")]
pub struct NothingListed;

/// List what can be shared, then let the user choose with `chooser`.
///
/// `list` asks the system, which may take a while, so it runs off the async threads. Dropping
/// the future closes the question.
///
/// # Errors
///
/// [`PickError::Cancelled`] when the user closes the question or another one replaces it,
/// [`PickError::Picker`] with [`NothingListed`] when nothing that `request` allows is there to
/// share, and whatever `list` failed with.
pub async fn pick_listed(
    list: impl FnOnce() -> Result<Vec<CaptureSource>, PickError> + Send + 'static,
    request: PickRequest,
    chooser: &SourceChooser,
) -> Result<ShareSource, PickError> {
    let listed =
        tokio::task::spawn_blocking(list)
            .await
            .map_err(|source| PickError::Picker {
                source: Box::new(source),
            })??;
    let sources: Vec<ShareSource> = listed
        .into_iter()
        .filter(|source| match source.kind {
            CaptureSourceKind::Monitor => request.monitors,
            CaptureSourceKind::Window => request.windows,
        })
        .map(share_source)
        .collect();
    if sources.is_empty() {
        return Err(PickError::Picker {
            source: Box::new(NothingListed),
        });
    }
    chooser.ask(sources).await
}

fn share_source(source: CaptureSource) -> ShareSource {
    let CaptureSource { id, name, kind, .. } = source;
    match kind {
        CaptureSourceKind::Monitor => ShareSource::Monitor { id, name },
        CaptureSourceKind::Window => ShareSource::Window { id, title: name },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use photon_platform::SourcePrompt;

    use super::*;

    const EVERYTHING: PickRequest = PickRequest {
        monitors: true,
        windows: true,
    };

    fn listed(id: &str, name: &str, kind: CaptureSourceKind) -> CaptureSource {
        CaptureSource {
            id: id.to_owned(),
            name: name.to_owned(),
            kind,
            thumbnail: None,
        }
    }

    fn a_screen_and_a_window() -> Vec<CaptureSource> {
        vec![
            listed("monitor-1", "Left screen", CaptureSourceKind::Monitor),
            listed("window-7", "Notes", CaptureSourceKind::Window),
        ]
    }

    fn notes() -> ShareSource {
        ShareSource::Window {
            id: "window-7".to_owned(),
            title: "Notes".to_owned(),
        }
    }

    /// Picks from `sources` while `answer` handles the question, which must come within 5 s.
    async fn pick_with(
        sources: Vec<CaptureSource>,
        request: PickRequest,
        answer: impl FnOnce(&SourceChooser, SourcePrompt),
    ) -> Result<ShareSource, PickError> {
        let chooser = SourceChooser::default();
        let user = async {
            loop {
                if let Some(prompt) = chooser.prompt() {
                    answer(&chooser, prompt);
                    return std::future::pending().await;
                }
                tokio::task::yield_now().await;
            }
        };
        let picked = pick_listed(move || Ok(sources), request, &chooser);
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                picked = picked => picked,
                never = user => never,
            }
        })
        .await
        .unwrap_or_else(|_| {
            Err(PickError::Picker {
                source: "the pick did not finish in time".into(),
            })
        })
    }

    #[tokio::test]
    async fn the_user_chooses_from_every_screen_and_window() {
        let picked = pick_with(a_screen_and_a_window(), EVERYTHING, |chooser, prompt| {
            assert_eq!(
                prompt.sources,
                vec![
                    ShareSource::Monitor {
                        id: "monitor-1".to_owned(),
                        name: "Left screen".to_owned(),
                    },
                    notes(),
                ]
            );
            assert!(chooser.choose(prompt.id, &notes()));
        })
        .await;

        assert!(matches!(picked, Ok(source) if source == notes()));
    }

    #[tokio::test]
    async fn only_the_requested_kind_is_offered() {
        let only_windows = PickRequest {
            monitors: false,
            windows: true,
        };
        let picked = pick_with(a_screen_and_a_window(), only_windows, |chooser, prompt| {
            assert_eq!(prompt.sources, vec![notes()]);
            assert!(chooser.cancel(prompt.id));
        })
        .await;

        assert!(matches!(picked, Err(PickError::Cancelled)));
    }

    #[tokio::test]
    async fn an_empty_list_is_an_error_and_not_an_empty_question() {
        let only_screens = PickRequest {
            monitors: true,
            windows: false,
        };
        let sources = vec![listed("window-7", "Notes", CaptureSourceKind::Window)];
        let picked = pick_with(sources, only_screens, |_, prompt| {
            assert_eq!(prompt.sources, Vec::new(), "nothing should be asked");
        })
        .await;

        assert!(
            matches!(picked, Err(PickError::Picker { source }) if source.is::<NothingListed>())
        );
    }

    #[tokio::test]
    async fn a_failed_listing_is_passed_on() {
        let chooser = SourceChooser::default();
        let picked = pick_listed(|| Err(PickError::PermissionDenied), EVERYTHING, &chooser).await;

        assert!(matches!(picked, Err(PickError::PermissionDenied)));
        assert_eq!(chooser.prompt(), None);
    }
}
