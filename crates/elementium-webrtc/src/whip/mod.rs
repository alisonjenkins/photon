//! OBS over WHIP (spec 012): a loopback WHIP endpoint whose stream becomes the screen share
//! without being decoded or re-encoded.
//!
//! [`WhipIngest::arm`] opens the endpoint; the session OBS starts is the share. When OBS
//! offers again while a session is live (it was restarted, or its connection failed and it
//! started streaming again before Photon noticed), the new session takes over and the share
//! carries on with its stream. When the live session ends (OBS stops, the connection drops,
//! the stream gate refuses), the ingest ends with it and the endpoint closes. Nothing listens
//! before `arm` or after the end.

pub mod gate;
pub mod http;
pub mod session;
pub mod token;

use std::sync::{Arc, Mutex, PoisonError, Weak};

use elementium_platform::BoxFuture;
use elementium_platform::codec::VideoCodec;
use elementium_platform::encoded_share::{EncodedMedia, EncodedShareEnd, EncodedShareSource};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use self::http::{Answer, OfferRefusal, WhipSessions};
use self::session::{SessionConfig, SessionShared};
pub use self::token::WhipToken;

/// Frames buffered between the session loop and the writer: about two seconds of 30 fps
/// video with its audio. A reader further behind than that drops frames rather than grow.
const FRAME_QUEUE: usize = 128;

/// A live WHIP endpoint and the share it carries.
#[derive(Debug)]
pub struct WhipIngest {
    sessions: Arc<Sessions>,
    frames: tokio::sync::Mutex<mpsc::Receiver<EncodedMedia>>,
    listeners: Vec<JoinHandle<()>>,
}

impl WhipIngest {
    /// Open the endpoint on loopback `port`, accepting `token`.
    ///
    /// # Errors
    /// The bind error, for example when the port is in use.
    pub async fn arm(port: u16, token: WhipToken) -> std::io::Result<Self> {
        Self::arm_with(port, token, SessionConfig::default()).await
    }

    /// [`Self::arm`] with session timings of the caller's choosing (tests).
    ///
    /// # Errors
    /// The bind error.
    pub async fn arm_with(
        port: u16,
        token: WhipToken,
        config: SessionConfig,
    ) -> std::io::Result<Self> {
        let listeners = http::bind(port).await?;
        let (tx, rx) = mpsc::channel(FRAME_QUEUE);
        let sessions = Arc::new_cyclic(|this| Sessions {
            config,
            frames: Mutex::new(Some(tx)),
            live: Mutex::new(None),
            this: this.clone(),
        });
        let token = Arc::new(token);
        let listeners = listeners
            .into_iter()
            .map(|listener| {
                let sessions: Arc<dyn WhipSessions> = Arc::<Sessions>::clone(&sessions);
                tokio::spawn(http::serve(listener, Arc::clone(&token), sessions))
            })
            .collect();
        tracing::info!(port, "WHIP endpoint listening on loopback");
        Ok(Self {
            sessions,
            frames: tokio::sync::Mutex::new(rx),
            listeners,
        })
    }

    /// Frames dropped because the reader was behind; PLIs sent to OBS.
    #[must_use]
    pub fn counters(&self) -> (u64, u64) {
        self.sessions.live().map_or((0, 0), |s| {
            (
                s.dropped.load(std::sync::atomic::Ordering::Relaxed),
                s.plis_sent.load(std::sync::atomic::Ordering::Relaxed),
            )
        })
    }

    /// Whether OBS has connected.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.sessions.live().is_some()
    }

    fn close_listeners(&self) {
        for listener in &self.listeners {
            listener.abort();
        }
    }
}

impl Drop for WhipIngest {
    fn drop(&mut self) {
        self.close_listeners();
        if let Some(session) = self.sessions.live() {
            session.stop();
        }
    }
}

impl EncodedShareSource for WhipIngest {
    fn video_codec(&self) -> VideoCodec {
        VideoCodec::H264
    }

    fn size(&self) -> Option<(u32, u32)> {
        self.sessions.live().and_then(|s| s.size())
    }

    fn next(&self) -> BoxFuture<'_, Option<EncodedMedia>> {
        Box::pin(async move {
            let frame = self.frames.lock().await.recv().await;
            if frame.is_none() {
                // The session ended (its sender dropped): the share ends, and so does the
                // endpoint, so nothing is left listening.
                self.close_listeners();
            }
            frame
        })
    }

    fn request_keyframe(&self) {
        if let Some(session) = self.sessions.live() {
            session.request_keyframe();
        }
    }

    fn end_reason(&self) -> Option<EncodedShareEnd> {
        self.sessions.live().and_then(|s| s.end_reason())
    }

    fn stop(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.close_listeners();
            self.sessions
                .frames
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(session) = self.sessions.live() {
                session.stop();
            }
            self.frames.lock().await.close();
        })
    }
}

/// The endpoint's live session.
#[derive(Debug)]
struct Sessions {
    config: SessionConfig,
    /// Each session sends with a clone. Dropped when the live session ends on its own, so
    /// the reader sees the end once that session's clone is gone too; a session that was
    /// taken over leaves it.
    frames: Mutex<Option<mpsc::Sender<EncodedMedia>>>,
    live: Mutex<Option<(String, Arc<SessionShared>)>>,
    /// For the end callback a session is given.
    this: Weak<Self>,
}

impl Sessions {
    fn live(&self) -> Option<Arc<SessionShared>> {
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(_, shared)| Arc::clone(shared))
    }

    /// Session `id`'s loop ended. If it is still the live one, the share ends with it.
    fn ended(&self, id: &str) {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        if live.as_ref().is_some_and(|(live_id, _)| live_id == id) {
            self.frames
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
        }
    }
}

impl WhipSessions for Sessions {
    fn offer(&self, sdp: &str) -> Result<Answer, OfferRefusal> {
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        let frames = self
            .frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            // The share has ended (or been stopped): this arming takes no more sessions.
            .ok_or(OfferRefusal::Busy)?;
        let shared = Arc::new(SessionShared::default());
        let id = session_id();
        let this = self.this.clone();
        let ended_id = id.clone();
        let ended = Box::new(move || {
            if let Some(sessions) = this.upgrade() {
                sessions.ended(&ended_id);
            }
        });
        // A refused offer leaves the endpoint, and any live session, as they were: OBS
        // retries, or the user fixes what was refused and starts again.
        let answer = session::accept(sdp, frames, Arc::clone(&shared), self.config, ended)?;
        if let Some((old, previous)) = live.replace((id.clone(), shared)) {
            // Only the token holder gets this far: OBS itself, started again. The old
            // session would only time out; the share carries on with the new one.
            tracing::info!(old, new = %id, "OBS offered again; the new session takes over");
            previous.stop();
        }
        drop(live);
        Ok(Answer {
            sdp: answer,
            session: id,
        })
    }

    fn delete(&self, id: &str) -> bool {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        match live.as_ref() {
            Some((live_id, shared)) if live_id == id => {
                shared.end(EncodedShareEnd::SourceStopped);
                shared.stop();
                true
            }
            _ => false,
        }
    }
}

/// A resource id for the session: unguessable is not needed (DELETE needs the token too),
/// unique is.
fn session_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("s{nanos:x}")
}
