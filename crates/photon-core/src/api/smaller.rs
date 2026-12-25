//! [`SmallerApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use photon_api::session::BoxFuture;
use photon_api::smaller::SmallerApi;
use photon_platform::video_player::VideoPlayer;

use crate::Core;
use crate::media::off_thread;
use crate::media::off_thread_for_long;
use crate::smaller;
use crate::video_smaller;

/// Ends the work on a video once nobody waits for it.
struct EndsWork(Arc<AtomicBool>);

impl Drop for EndsWork {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The video in `file` made smaller by `player`, if it is one that gets smaller.
async fn smaller_video(
    player: Option<Arc<dyn VideoPlayer>>,
    file: &Arc<Vec<u8>>,
    tell: impl Fn(u8) + Send + Sync + 'static,
) -> Option<Vec<u8>> {
    let player = player?;
    let read = Arc::clone(file);
    let ended = Arc::new(AtomicBool::new(false));
    let _waited_for = EndsWork(Arc::clone(&ended));
    let work = move || {
        video_smaller::smaller(&*player, &read, &|done| {
            tell(done);
            !ended.load(Ordering::Relaxed)
        })
    };
    off_thread_for_long(work).await.flatten()
}

impl<P> SmallerApi for Core<P> {
    #[tracing::instrument(name = "smaller.file", skip_all, fields(bytes = bytes.len()))]
    fn smaller_file(
        &self,
        filename: String,
        bytes: Vec<u8>,
        tell: impl Fn(u8) + Send + Sync + 'static,
    ) -> BoxFuture<(String, Vec<u8>)> {
        let player = self.media.videos.hand.player();
        Box::pin(async move {
            // The file is kept back, to send it as it is should the work fail.
            let file = Arc::new(bytes);
            let read = Arc::clone(&file);
            if let Some(made) = off_thread(move || smaller::smaller(&read)).await.flatten() {
                tracing::info!(before = file.len(), after = made.bytes.len(), "made smaller");
                return (made.name(&filename), made.bytes);
            }
            if let Some(made) = smaller_video(player, &file, tell).await {
                tracing::info!(before = file.len(), after = made.len(), "a video made smaller");
                let name = filename.rsplit_once('.').map_or(&*filename, |(name, _)| name);
                return (format!("{name}.mp4"), made);
            }
            (filename, Arc::unwrap_or_clone(file))
        })
    }
}
