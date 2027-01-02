//! `LiveKit` SFU WebSocket signaling client.
//!
//! Connects to the `LiveKit` SFU via WebSocket, sends/receives protobuf-encoded
//! `SignalRequest`/`SignalResponse` messages, and exposes an mpsc channel for
//! the room to consume incoming messages.

use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use prost::Message as ProstMessage;
use thiserror::Error;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tracing::Instrument;
use url::Url;

use livekit_protocol::signal_request;
use livekit_protocol::signal_response;
use livekit_protocol::{SignalRequest, SignalResponse};

use super::pings::SignalSilence;
use super::trust::SfuTrust;

#[derive(Error, Debug)]
pub enum SignalError {
    /// The configured SFU URL is not a URL at all (e.g. missing scheme, malformed
    /// percent-encoding). `url::ParseError` is the actual diagnosis -- "Invalid SFU URL"
    /// alone told a caller nothing beyond what they already knew.
    #[error("invalid SFU URL {url:?}")]
    InvalidUrl {
        url: String,
        #[source]
        source: url::ParseError,
    },
    /// `Url::set_scheme` refused to rewrite `http`/`https` to `ws`/`wss`.
    ///
    /// The `url` crate reports this as a bare `Err(())` -- it only happens for a
    /// "cannot-be-a-base" URL (no `//` authority, e.g. `https:opaque-thing` rather than
    /// `https://host/...`), and carries no lower-level cause to preserve. The rejected URL
    /// and the scheme change attempted are the whole diagnosis.
    ///
    /// X8 (`specs/BACKLOG-2026-08-09-errors.md`): verified experimentally, not just by
    /// inspection, that `build_ws_url` cannot actually reach this. `http`/`https`/`ws`/`wss`
    /// are all "special" schemes under the WHATWG URL spec the `url` crate implements, and a
    /// special-scheme URL cannot finish `Url::parse` without a host -- a probe of
    /// `http://`, `http:///path`, `http://example.com`, `https://x`, and others (host
    /// present, port present, userinfo present) showed every URL that parsed successfully
    /// also had a host and accepted `set_scheme("wss"/"ws")`, and every host-less input
    /// failed at `Url::parse` first with "empty host", before `set_scheme` is ever called.
    /// So this variant cannot be constructed by `build_ws_url` today.
    ///
    /// Kept rather than deleted anyway: `set_scheme` is a fallible library call returning
    /// `Result<(), ()>`, and the workspace denies `unwrap_used`/`expect_used`/`panic`, so
    /// the honest alternative to matching it is an `#[allow]`-scoped unwrap -- strictly
    /// worse than a named, documented, unreachable-today error variant that keeps the
    /// `Result` truthful if a future `url` release (or a future edit to `build_ws_url`
    /// that parses a wider set of inputs) ever makes it reachable again.
    #[error("SFU URL {url:?} has no authority to rewrite scheme {from:?} to {to:?}")]
    SchemeRewriteRejected {
        url: String,
        from: &'static str,
        to: &'static str,
    },
    /// The SFU URL's scheme was not one this client can dial.
    #[error("unsupported SFU URL scheme {scheme:?} (expected http, https, ws, or wss)")]
    UnsupportedScheme { scheme: String },
    /// The WebSocket handshake to the SFU (TCP connect, TLS, or HTTP Upgrade) failed.
    ///
    /// This is the failure that, reported as a bare string with no source and no tracing
    /// call, once read so much like something livekit-client itself would emit that it was
    /// blamed on the SFU's JS client for hours -- see Constitution Principle I. Keeping the
    /// real `tungstenite::Error` here is what lets a caller (or a human reading the log)
    /// tell a DNS failure from a TLS failure from a rejected upgrade.
    #[error("WebSocket handshake with the SFU failed")]
    // Boxed: `tungstenite::Error` is >130 bytes on its own, which would make every
    // `Result<_, SignalError>` that large even on the success path -- clippy's
    // `result_large_err` catches exactly this.
    Handshake(#[source] Box<tokio_tungstenite::tungstenite::Error>),
    /// The writer task has stopped, so the outgoing signal channel is closed.
    #[error("signal send channel closed")]
    ChannelClosed,
}

/// Incoming signal messages from the SFU, delivered via channel.
pub type SignalReceiver = mpsc::Receiver<signal_response::Message>;

/// How many messages from the SFU wait to be handled. When this many do, the socket is not
/// read until one is taken, so a busy room slows the SFU down and loses nothing.
const WAITING_MESSAGES: usize = 256;

/// The longest message taken from the SFU. A session description or a participant list of a
/// call with hundreds of people is well under a megabyte.
const LONGEST_MESSAGE: usize = 8 * 1024 * 1024;

/// Handle for sending signal requests to the SFU.
#[derive(Clone)]
pub struct SignalSender {
    tx: mpsc::UnboundedSender<SignalRequest>,
}

impl SignalSender {
    /// A sender wired to a receiver the test reads, standing in for the SFU socket.
    #[cfg(test)]
    pub(crate) fn test_channel() -> (Self, mpsc::UnboundedReceiver<SignalRequest>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    /// Send a signaling request to the SFU.
    ///
    /// # Errors
    ///
    /// Returns [`SignalError::ChannelClosed`] if the writer task has stopped
    /// and the outgoing channel is closed.
    pub fn send(&self, msg: signal_request::Message) -> Result<(), SignalError> {
        let req = SignalRequest { message: Some(msg) };
        self.tx.send(req).map_err(|_| SignalError::ChannelClosed)
    }
}

/// One WebSocket to the SFU, and the tasks that read and write it.
struct Socket {
    /// Ends the reader, by a message or by being dropped.
    stop_reading: mpsc::Sender<()>,
    /// Ends the writer though there is more to write. Dropped, it lets the writer finish.
    stop_writing: mpsc::Sender<()>,
    /// Gives back what it did not write.
    writer: JoinHandle<UnsentRequests>,
}

impl Socket {
    fn run(
        stream: WsStream,
        first: Vec<SignalRequest>,
        requests: UnsentRequests,
        silence: Arc<SignalSilence>,
    ) -> (Self, SignalReceiver) {
        let (write, read) = stream.split();
        // Channel: WebSocket → room (incoming responses)
        let (in_tx, in_rx) = mpsc::channel(WAITING_MESSAGES);
        let (stop_reading, reading_stops) = mpsc::channel(1);
        let (stop_writing, writing_stops) = mpsc::channel(1);
        // Propagate the ambient session span into these detached tasks so their
        // events keep the same correlation_id.
        let span = tracing::Span::current();
        let writer = tokio::spawn(
            ws_writer_loop(first, requests, write, writing_stops).instrument(span.clone()),
        );
        tokio::spawn(ws_reader_loop(read, in_tx, reading_stops, silence).instrument(span));
        let socket = Self {
            stop_reading,
            stop_writing,
            writer,
        };
        (socket, in_rx)
    }
}

/// A WebSocket the SFU took a session back on, not in use yet.
pub(super) struct Resumed {
    stream: WsStream,
    /// Messages for the room that came with the answer.
    early: Vec<signal_response::Message>,
}

/// Why a session was not taken back.
#[derive(Debug, Error)]
pub(super) enum ResumeError {
    /// The SFU was not reached. Another try may work.
    #[error("the SFU was not reached")]
    NotReached(#[source] SignalError),
    /// The SFU answered and will not take the session back, now or later.
    #[error("the SFU does not take the session back: {reason}")]
    Refused { reason: String },
    /// The connection closed before the SFU said whether it does.
    #[error("the SFU closed the connection without an answer")]
    NoAnswer,
    #[error("the SFU did not answer in time")]
    TimedOut,
}

/// `LiveKit` SFU WebSocket signaling client.
pub struct SignalClient {
    sender: SignalSender,
    silence: Arc<SignalSilence>,
    socket: Option<Socket>,
}

impl SignalClient {
    /// Connect to the `LiveKit` SFU.
    ///
    /// Opens a WebSocket to `wss://<sfu>/rtc?access_token=<token>&auto_subscribe=true&sdk=rust&protocol=9`.
    /// Spawns a background task that reads from the WebSocket and forwards
    /// `SignalResponse` messages to the returned receiver.
    ///
    /// Hands the receiver back directly, rather than stashing it in an `Option` field a
    /// caller then has to `take()`. A one-shot value that is only ever consumed once,
    /// immediately, by the one caller that has the freshly-returned `Self` in hand does
    /// not need a runtime "already taken" check -- there is no second caller who could
    /// race for it, so the only way the check can fail is a bug in this function, and the
    /// type system can say that more plainly than a `None` arm can. See X7 in
    /// `specs/BACKLOG-2026-08-09-errors.md`: the previous `Option`-and-`take` shape
    /// modelled an invariant as a runtime `ChannelClosed` error that nothing could ever
    /// legitimately trigger.
    ///
    /// # Errors
    ///
    /// Returns [`SignalError::InvalidUrl`], [`SignalError::SchemeRewriteRejected`], or
    /// [`SignalError::UnsupportedScheme`] if `sfu_url` is invalid, and
    /// [`SignalError::Handshake`] if the WebSocket handshake fails.
    pub async fn connect(
        sfu_url: &str,
        token: &str,
        trust: &SfuTrust,
    ) -> Result<(Self, SignalReceiver), SignalError> {
        let ws_url = build_ws_url(sfu_url, token)?;
        let stream = open(&ws_url, trust).await?;

        // Channel: room → WebSocket (outgoing requests)
        let (out_tx, out_rx) = mpsc::unbounded_channel::<SignalRequest>();
        let silence = Arc::new(SignalSilence::default());
        let (socket, in_rx) = Socket::run(stream, Vec::new(), out_rx, Arc::clone(&silence));

        Ok((
            Self {
                sender: SignalSender { tx: out_tx },
                silence,
                socket: Some(socket),
            },
            in_rx,
        ))
    }

    /// Ask the SFU on a new WebSocket to take the session of participant `sid` back. The one in
    /// use stays so until [`Self::take_over`]; the SFU closes it once it has answered here.
    pub(super) async fn resume(
        sfu_url: &str,
        token: &str,
        sid: &str,
        trust: &SfuTrust,
    ) -> Result<Resumed, ResumeError> {
        let url = build_resume_url(sfu_url, token, sid).map_err(ResumeError::NotReached)?;
        let mut stream = open(&url, trust).await.map_err(|error| {
            let refused = match &error {
                SignalError::Handshake(source) => refusal(source),
                _ => None,
            };
            refused.map_or(ResumeError::NotReached(error), |reason| {
                ResumeError::Refused { reason }
            })
        })?;
        while let Some(Ok(frame)) = stream.next().await {
            let WsMessage::Binary(data) = frame else {
                continue;
            };
            let message = SignalResponse::decode(data.as_ref())
                .ok()
                .and_then(|response| response.message);
            let early = match message {
                None => continue,
                Some(signal_response::Message::Leave(leave)) => {
                    return Err(ResumeError::Refused {
                        reason: format!("{:?}", leave.reason()),
                    });
                }
                Some(signal_response::Message::Reconnect(_)) => Vec::new(),
                // A server that does not answer goes straight on with the session.
                Some(other) => vec![other],
            };
            return Ok(Resumed { stream, early });
        }
        Err(ResumeError::NoAnswer)
    }

    /// Go on over the WebSocket of `resumed` instead of the one in use.
    ///
    /// What was queued and did not leave yet is given to `first`, which returns what to send
    /// before anything else. `None` when `first` does, and when the queue is lost: the session
    /// cannot go on then.
    pub(super) async fn take_over(
        &mut self,
        resumed: Resumed,
        first: impl FnOnce(Vec<signal_request::Message>) -> Option<Vec<signal_request::Message>>,
    ) -> Option<(Vec<signal_response::Message>, SignalReceiver)> {
        let old = self.socket.take()?;
        // Fails when the writer has ended by itself, which is as well.
        let _ = old.stop_writing.send(()).await;
        drop(old.stop_reading);
        let mut requests = old
            .writer
            .await
            .inspect_err(|error| tracing::error!(%error, "the signal writer did not end well"))
            .ok()?;
        let mut unsent = Vec::new();
        while let Ok(request) = requests.try_recv() {
            unsent.extend(request.message);
        }
        let first = first(unsent)?
            .into_iter()
            .map(|message| SignalRequest {
                message: Some(message),
            })
            .collect();
        self.silence.heard();
        let silence = Arc::clone(&self.silence);
        let (socket, receiver) = Socket::run(resumed.stream, first, requests, silence);
        self.socket = Some(socket);
        Some((resumed.early, receiver))
    }

    /// Get a cloneable sender for sending requests to the SFU.
    #[must_use]
    pub fn sender(&self) -> SignalSender {
        self.sender.clone()
    }

    /// How long the SFU has left our pings unanswered.
    #[must_use]
    pub fn silence(&self) -> Arc<SignalSilence> {
        Arc::clone(&self.silence)
    }

    /// Gracefully disconnect from the SFU.
    pub async fn disconnect(&mut self) {
        tracing::info!("Disconnecting from LiveKit SFU");
        // Send Leave request. This only fails if the writer task's channel is already
        // closed, which means `Leave` can never reach the SFU over this connection --
        // the server has no other way to learn we are gone and will keep this
        // participant's session alive until its own timeout fires, which is visible to
        // every other participant in the room and can affect a fast reconnect (X9:
        // previously discarded with `let _ =` and no log, so this never surfaced).
        if let Err(e) = self.sender.send(signal_request::Message::Leave(
            livekit_protocol::LeaveRequest {
                can_reconnect: false,
                // `DisconnectReason` is a fieldless protobuf enum (no `From<_> for i32`
                // impl generated by prost); the enum-to-i32 cast is infallible.
                #[allow(clippy::as_conversions)]
                reason: livekit_protocol::DisconnectReason::ClientInitiated as i32,
                ..Default::default()
            },
        )) {
            tracing::warn!(
                reason = %e,
                "could not queue Leave request; the SFU may still believe this call is active"
            );
        }
        // Signal shutdown to reader. A failure here just means the reader task's own
        // shutdown channel is already gone -- it has already ended by itself (the
        // server closed the socket, or the read loop errored out and returned), so
        // there is nothing left to tell it. That is the ordinary shape of a shutdown
        // race, not a condition with a consequence for the SFU or the next call:
        // judged uninteresting and left unlogged.
        if let Some(socket) = self.socket.take() {
            let _ = socket.stop_reading.send(()).await;
        }
    }
}

/// Open a WebSocket to the SFU at `ws_url`.
async fn open(ws_url: &str, trust: &SfuTrust) -> Result<WsStream, SignalError> {
    tracing::info!(url = %redact_token(ws_url), "connect attempt started");
    let connecting = tokio_tungstenite::connect_async_tls_with_config(
        ws_url,
        Some(limits()),
        false,
        trust.connector(),
    );
    match connecting.await {
        Ok((stream, _)) => {
            tracing::info!("websocket connected to LiveKit SFU");
            Ok(stream)
        }
        Err(e) => {
            tracing::error!(reason = %e, "signaling connect failed");
            Err(SignalError::Handshake(Box::new(e)))
        }
    }
}

/// Why the SFU turned a WebSocket away for good, if it did: the token is not good any more, or
/// the room is gone. Anything else may be the network, or a proxy before the SFU.
fn refusal(error: &tokio_tungstenite::tungstenite::Error) -> Option<String> {
    let tokio_tungstenite::tungstenite::Error::Http(response) = error else {
        return None;
    };
    let status = response.status();
    matches!(status.as_u16(), 400 | 401 | 403 | 404).then(|| status.to_string())
}

/// The URL that asks for the session of participant `sid` back.
///
/// # Errors
///
/// As [`build_ws_url`].
fn build_resume_url(sfu_url: &str, token: &str, sid: &str) -> Result<String, SignalError> {
    let joining = build_ws_url(sfu_url, token)?;
    let mut url = Url::parse(&joining).map_err(|source| SignalError::InvalidUrl {
        url: sfu_url.to_owned(),
        source,
    })?;
    url.query_pairs_mut()
        .append_pair("reconnect", "1")
        .append_pair("sid", sid);
    Ok(url.to_string())
}

/// Build the WebSocket URL for `LiveKit` signaling.
///
/// # Errors
///
/// Returns [`SignalError::InvalidUrl`] if `sfu_url` fails to parse,
/// [`SignalError::SchemeRewriteRejected`] if its scheme cannot be rewritten to a WebSocket
/// scheme, or [`SignalError::UnsupportedScheme`] if it names neither `http(s)` nor `ws(s)`.
fn build_ws_url(sfu_url: &str, token: &str) -> Result<String, SignalError> {
    let mut url = Url::parse(sfu_url).map_err(|e| SignalError::InvalidUrl {
        url: sfu_url.to_owned(),
        source: e,
    })?;

    // Ensure we use wss:// scheme
    match url.scheme() {
        "https" => url
            .set_scheme("wss")
            .map_err(|()| SignalError::SchemeRewriteRejected {
                url: sfu_url.to_owned(),
                from: "https",
                to: "wss",
            })?,
        "http" => url
            .set_scheme("ws")
            .map_err(|()| SignalError::SchemeRewriteRejected {
                url: sfu_url.to_owned(),
                from: "http",
                to: "ws",
            })?,
        "wss" | "ws" => {}
        s => {
            return Err(SignalError::UnsupportedScheme {
                scheme: s.to_owned(),
            });
        }
    }

    // Set the path to /rtc
    url.set_path("/rtc");

    // Add query parameters
    url.query_pairs_mut()
        .append_pair("access_token", token)
        .append_pair("auto_subscribe", "true")
        .append_pair("sdk", "rust")
        .append_pair("protocol", "9");

    Ok(url.to_string())
}

/// Replace the `access_token` query parameter's value with a placeholder.
///
/// The join URL carries a `LiveKit` JWT that grants the right to join the room, publish and
/// subscribe, for as long as it is valid -- an hour, by default. Logged whole, it is a
/// working credential sitting in a log file, a terminal scrollback, a CI artefact or a
/// bug report, and anyone holding it can join the call. Nothing else in the URL is
/// sensitive, and the rest is genuinely useful when diagnosing a connection, so the token
/// alone is replaced rather than the line being dropped.
///
/// Deliberately not "log the first few characters": a prefix of a JWT is its header, which
/// is the same for every token this codebase mints and identifies nothing.
fn redact_token(url: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(url) else {
        // Unparseable here means the URL was built and then mangled. Returning it as-is
        // would put the token back in the log, which is the one outcome to avoid.
        return "<unparseable url>".to_owned();
    };
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| {
            if k == "access_token" {
                (k.into_owned(), "<redacted>".to_owned())
            } else {
                (k.into_owned(), v.into_owned())
            }
        })
        .collect();
    parsed.query_pairs_mut().clear().extend_pairs(pairs);
    parsed.to_string()
}

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;
type WsWrite = futures_util::stream::SplitSink<WsStream, WsMessage>;
type WsRead = futures_util::stream::SplitStream<WsStream>;

/// Requests on their way to the WebSocket.
type UnsentRequests = mpsc::UnboundedReceiver<SignalRequest>;

/// Background task: sends `first` and then every outgoing `SignalRequest` to the WebSocket.
///
/// Ends when the WebSocket fails, when nobody can send any more, and when told to stop. Gives
/// back the requests, for the WebSocket that takes this one's place; they wait there until it
/// does.
async fn ws_writer_loop(
    first: Vec<SignalRequest>,
    mut requests: UnsentRequests,
    mut ws_write: WsWrite,
    mut stop: mpsc::Receiver<()>,
) -> UnsentRequests {
    let stopped = tokio::select! {
        () = write_requests(first, &mut requests, &mut ws_write) => false,
        // A write to a network that is gone can take many minutes to fail.
        Some(()) = stop.recv() => true,
    };
    if stopped {
        return requests;
    }
    tracing::info!("signal writer loop ended");
    // Best-effort: send a clean WebSocket close frame now that nothing more will be
    // written. If the socket already failed (the `send` error above, which is already
    // logged) this is expected to fail too and is not worth a second alarm; logged at
    // debug rather than left silent so a *surprise* failure -- the socket looked fine,
    // `Leave` above went out, and closing it still errored -- is still visible to
    // someone deliberately looking, without adding warning-level noise to every
    // ordinary disconnect.
    if let Err(e) = ws_write.close().await {
        tracing::debug!(reason = %e, "closing the SFU websocket after the writer loop ended failed");
    }
    requests
}

/// Encodes requests to protobuf and sends them, until the WebSocket fails or there are no more.
async fn write_requests(
    first: Vec<SignalRequest>,
    requests: &mut UnsentRequests,
    ws_write: &mut WsWrite,
) {
    let mut first = first.into_iter();
    loop {
        let next = match first.next() {
            Some(request) => Some(request),
            None => requests.recv().await,
        };
        let Some(req) = next else {
            return;
        };
        let mut buf = Vec::with_capacity(req.encoded_len());
        if let Err(e) = req.encode(&mut buf) {
            tracing::error!(reason = %e, "encoding SignalRequest failed");
            continue;
        }
        if let Err(e) = ws_write.send(WsMessage::Binary(buf.into())).await {
            tracing::error!(reason = %e, "websocket send failed");
            return;
        }
    }
}

/// What is taken from the SFU's socket at most.
fn limits() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(LONGEST_MESSAGE))
        .max_frame_size(Some(LONGEST_MESSAGE))
}

/// Give `message` to the room, waiting while it has [`WAITING_MESSAGES`] to handle. `false`
/// when the reader should stop: the room is gone, or the call is being left.
async fn hand_over(
    tx: &mpsc::Sender<signal_response::Message>,
    message: signal_response::Message,
    shutdown_rx: &mut mpsc::Receiver<()>,
) -> bool {
    tokio::select! {
        sent = tx.send(message) => {
            if sent.is_err() {
                tracing::info!("Signal receiver dropped, stopping reader");
            }
            sent.is_ok()
        }
        _ = shutdown_rx.recv() => {
            tracing::info!("signal reader received shutdown");
            false
        }
    }
}

/// Background task: reads from WebSocket, decodes `SignalResponse`, forwards to channel.
async fn ws_reader_loop(
    mut ws_read: WsRead,
    tx: mpsc::Sender<signal_response::Message>,
    mut shutdown_rx: mpsc::Receiver<()>,
    silence: Arc<SignalSilence>,
) {
    loop {
        tokio::select! {
            msg = ws_read.next() => {
                if matches!(msg, Some(Ok(_))) {
                    silence.heard();
                }
                match msg {
                    Some(Ok(WsMessage::Binary(data))) => {
                        match SignalResponse::decode(data.as_ref()) {
                            Ok(resp) => {
                                if let Some(message) = resp.message
                                    && !hand_over(&tx, message, &mut shutdown_rx).await
                                {
                                    break;
                                }
                            }
                            Err(e) => {
                                tracing::warn!(reason = %e, "decoding SignalResponse failed");
                            }
                        }
                    }
                    Some(Ok(WsMessage::Close(_))) => {
                        tracing::info!("websocket closed by server");
                        break;
                    }
                    Some(Ok(_)) => {
                        // Ping/Pong/Text frames — ignore
                    }
                    Some(Err(e)) => {
                        tracing::error!(reason = %e, "websocket read failed");
                        break;
                    }
                    None => {
                        tracing::info!("websocket stream ended");
                        break;
                    }
                }
            }
            _ = shutdown_rx.recv() => {
                tracing::info!("signal reader received shutdown");
                break;
            }
        }
    }
    tracing::info!("signal reader loop ended");
}

#[cfg(test)]
// Matches the precedent in `room.rs`'s test module: `expect`/`panic` on a clearly-labelled
// test assertion is the idiomatic way to fail a test with a message, and the workspace lint
// otherwise exists to keep them out of the paths users actually run.
#[allow(clippy::expect_used, clippy::panic, clippy::arithmetic_side_effects)]
mod tests {
    use crate::livekit::trust::SfuTrust;
    use super::{SignalClient, SignalError, SignalRequest, build_ws_url, redact_token};
    use livekit_protocol::{SignalResponse, signal_request, signal_response};
    use prost::Message as _;
    use tokio::sync::mpsc;

    /// A token that appears in the URL must not appear in what gets logged.
    ///
    /// Asserted against the real `build_ws_url` output rather than a hand-written URL, so
    /// that adding another token-bearing parameter to the join URL breaks this test rather
    /// than quietly widening what reaches the logs.
    #[test]
    fn the_join_token_never_reaches_the_log_line() {
        let token = "eyJhbGciOiJIUzI1NiJ9.aVeryRealLookingClaimsSection.andASignature";
        let url = build_ws_url("http://127.0.0.1:7880", token).unwrap_or_default();
        assert!(
            url.contains(token),
            "the URL under test must carry the token"
        );

        let logged = redact_token(&url);
        assert!(
            !logged.contains(token),
            "the join token must not survive into a log line: {logged}"
        );
        assert!(logged.contains("access_token=%3Credacted%3E") || logged.contains("<redacted>"));
        // The rest of the URL is what makes the line worth logging at all.
        assert!(logged.contains("127.0.0.1:7880"));
        assert!(logged.contains("protocol="));
    }

    /// A URL that cannot be parsed must not be logged verbatim as a fallback.
    #[test]
    fn an_unparseable_url_is_not_echoed_back() {
        assert_eq!(redact_token("not a url at all"), "<unparseable url>");
    }

    /// An `sfu_url` that isn't a URL at all must surface as `InvalidUrl` with the real
    /// `url::ParseError` attached, not a paraphrase of it.
    ///
    /// Before this variant existed, every parse failure collapsed into
    /// `Connection(format!("Invalid SFU URL: {e}"))` -- a caller could not match on it, and
    /// the underlying `ParseError` was only reachable by re-parsing the `Display` string.
    #[test]
    fn an_unparseable_sfu_url_is_reported_as_invalid_url_with_its_source() {
        let err = build_ws_url("not a url at all", "tok").expect_err("must fail to parse");
        match err {
            SignalError::InvalidUrl { url, source } => {
                assert_eq!(url, "not a url at all");
                // The point of the variant: the real parse error is still there to walk.
                let _: &dyn std::error::Error = &source;
            }
            other => panic!("expected InvalidUrl, got {other:?}"),
        }
    }

    /// A scheme this client cannot dial (anything but http/https/ws/wss) must surface as
    /// `UnsupportedScheme` naming the scheme it saw, not a formatted sentence a caller would
    /// have to parse back apart to find out what was wrong.
    #[test]
    fn an_unsupported_scheme_is_reported_by_name() {
        let err = build_ws_url("ftp://example.com", "tok").expect_err("ftp is not dialable");
        match err {
            SignalError::UnsupportedScheme { scheme } => assert_eq!(scheme, "ftp"),
            other => panic!("expected UnsupportedScheme, got {other:?}"),
        }
    }

    /// The signal channel closing while a caller still expects it open must surface as
    /// `ChannelClosed`, not an unwrap panic or a swallowed `Err(())`.
    #[test]
    fn send_after_the_writer_task_is_gone_reports_channel_closed() {
        let (tx, rx) = mpsc::unbounded_channel::<SignalRequest>();
        drop(rx); // stands in for the writer task having stopped
        let sender = super::SignalSender { tx };

        let err = sender
            .send(signal_request::Message::Leave(
                livekit_protocol::LeaveRequest::default(),
            ))
            .expect_err("no receiver is listening");
        assert!(matches!(err, SignalError::ChannelClosed));
    }

    /// X9 (`specs/BACKLOG-2026-08-09-errors.md`): a `disconnect()` whose `Leave` request
    /// cannot even be queued must say so, at `WARN`, not swallow it with `let _ =`.
    ///
    /// Before this test existed, that path *did* use `let _ =` with no log call at all:
    /// the assertion below was written first and run against that code, where it failed
    /// because `find_event` found nothing -- there was nothing to find. This pins the
    /// regression: a `Leave` that never reaches the SFU because the writer task is
    /// already gone, with nothing anywhere saying it happened, is exactly the shape of
    /// silence Constitution Principle I was ratified over, applied to teardown instead
    /// of setup.
    #[tokio::test]
    async fn a_leave_that_cannot_be_queued_is_logged_not_swallowed() {
        use photon_observability_test::LogCapture;

        // Global, not `LogCapture::run`'s thread-local scoping: `disconnect` is async and
        // this crate's other tests never install a global capture, so there is nothing
        // for this one to collide with.
        let capture = LogCapture::new();
        capture.install_global();

        let (tx, rx) = mpsc::unbounded_channel::<SignalRequest>();
        drop(rx); // stands in for the writer task having already stopped
        let mut client = SignalClient {
            sender: super::SignalSender { tx },
            silence: std::sync::Arc::default(),
            socket: None,
        };

        client.disconnect().await;

        let event = capture
            .find_event("could not queue Leave request")
            .expect("a discarded Leave send must be logged, not silently dropped");
        assert_eq!(event.level, tracing::Level::WARN);
    }

    /// Connect to a stand-in for the SFU that sends `messages`, then waits.
    async fn connected_to(messages: Vec<Vec<u8>>) -> (SignalClient, super::SignalReceiver) {
        use futures_util::SinkExt as _;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bound");
        let at = listener.local_addr().expect("an address");
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.expect("a client");
            let mut socket = tokio_tungstenite::accept_async(socket)
                .await
                .expect("a websocket");
            for message in messages {
                if socket.send(super::WsMessage::Binary(message.into())).await.is_err() {
                    return;
                }
            }
            std::future::pending::<()>().await;
        });
        SignalClient::connect(&format!("ws://{at}"), "tok", &SfuTrust::default())
            .await
            .expect("connected")
    }

    fn pong(n: i64) -> signal_response::Message {
        signal_response::Message::Pong(n)
    }

    fn encoded(message: signal_response::Message) -> Vec<u8> {
        SignalResponse {
            message: Some(message),
        }
        .encode_to_vec()
    }

    #[tokio::test]
    async fn whatever_the_sfu_sends_ends_its_silence() {
        use futures_util::{SinkExt as _, StreamExt as _};
        use std::time::Duration;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bound");
        let at = listener.local_addr().expect("an address");
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.expect("a client");
            let mut socket = tokio_tungstenite::accept_async(socket)
                .await
                .expect("a websocket");
            // Answers the first thing it is told, with nothing for the room.
            let _ = socket.next().await;
            let ping = super::WsMessage::Ping(Vec::new().into());
            socket.send(ping).await.expect("sent");
            std::future::pending::<()>().await;
        });
        let url = format!("ws://{at}");
        let (client, _rx) = SignalClient::connect(&url, "tok", &SfuTrust::default())
            .await
            .expect("connected");

        let silence = client.silence();
        silence.asked(tokio::time::Instant::now());
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(silence.lasts() >= Duration::from_millis(50), "it was not told yet");

        client
            .sender()
            .send(signal_request::Message::Ping(1))
            .expect("queued");
        tokio::time::timeout(Duration::from_secs(10), async {
            while silence.lasts() > Duration::ZERO {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("its answer ends the silence");
    }

    #[tokio::test]
    async fn messages_beyond_what_may_wait_arrive_later_and_in_order() {
        let count = i64::try_from(super::WAITING_MESSAGES).expect("small") + 50;
        let (_client, mut rx) = connected_to((0..count).map(|n| encoded(pong(n))).collect()).await;

        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while rx.len() < super::WAITING_MESSAGES {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the queue fills");
        assert_eq!(rx.max_capacity(), super::WAITING_MESSAGES);

        for n in 0..count {
            assert_eq!(rx.recv().await, Some(pong(n)));
        }
    }

    #[tokio::test]
    async fn leaving_stops_a_reader_whose_queue_is_full() {
        let count = i64::try_from(super::WAITING_MESSAGES).expect("small") + 50;
        let (mut client, mut rx) =
            connected_to((0..count).map(|n| encoded(pong(n))).collect()).await;
        while rx.len() < super::WAITING_MESSAGES {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        client.disconnect().await;
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !rx.is_closed() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the reader stops");
        let mut waiting = 0;
        while rx.recv().await.is_some() {
            waiting += 1;
        }
        assert_eq!(waiting, super::WAITING_MESSAGES);
    }

    #[tokio::test]
    async fn a_message_over_the_limit_ends_the_connection() {
        let (_client, mut rx) = connected_to(vec![
            encoded(pong(1)),
            vec![0; super::LONGEST_MESSAGE + 1],
            encoded(pong(2)),
        ])
        .await;

        assert_eq!(rx.recv().await, Some(pong(1)));
        assert_eq!(rx.recv().await, None);
    }

    /// A WebSocket handshake that fails (here: nothing listening on the far end) must
    /// surface as `Handshake` carrying the real `tungstenite::Error`, not a bare string
    /// indistinguishable from a message livekit-client itself might emit -- the exact shape
    /// of the fault Constitution Principle I was ratified over.
    #[tokio::test]
    async fn a_refused_handshake_is_reported_as_handshake_with_its_source() {
        // Port 0 is never a real listener; connecting to it fails immediately at the
        // transport level, well before any WebSocket upgrade is attempted.
        // `SignalClient` deliberately has no `Debug` impl (it owns live channels and a
        // task handle, not inspectable state), so `expect_err`/`unwrap_err` cannot be
        // used here; match out the `Err` directly instead.
        let Err(err) = SignalClient::connect("http://127.0.0.1:0", "tok", &SfuTrust::default()).await else {
            panic!("nothing is listening on port 0");
        };
        match err {
            SignalError::Handshake(source) => {
                let _: &dyn std::error::Error = &source;
            }
            other => panic!("expected Handshake, got {other:?}"),
        }
    }

    /// `wss://` must be spoken by rustls, not by the system's OpenSSL.
    ///
    /// The signalling socket is the one TLS connection in the app that did not go through
    /// rustls: `native-tls` pulled in OpenSSL, a C TLS stack parsing bytes straight off the
    /// network. This serves a peer that answers the TLS handshake with garbage and asserts
    /// that the error came out of rustls. Under `native-tls` the same handshake fails as a
    /// `tungstenite::Error::Tls(Native)`, so this fails if the OpenSSL path ever comes back
    /// -- and it also fails if TLS is dropped altogether, which would surface as
    /// `TlsFeatureNotEnabled` instead of a handshake error.
    #[tokio::test]
    async fn wss_handshakes_go_through_rustls() {
        use tokio::io::AsyncWriteExt;
        use tokio_tungstenite::tungstenite::Error as WsError;

        let Ok(listener) = tokio::net::TcpListener::bind("127.0.0.1:0").await else {
            panic!("could not bind a loopback listener");
        };
        let Ok(addr) = listener.local_addr() else {
            panic!("a bound listener has an address");
        };
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                // Not a TLS ServerHello: any TLS client must reject this record.
                let _ = sock.write_all(b"HTTP/1.1 400 not tls\r\n\r\n").await;
                let _ = sock.shutdown().await;
            }
        });

        let url = format!("https://{addr}");
        let Err(err) = SignalClient::connect(&url, "tok", &SfuTrust::default()).await else {
            panic!("a garbage TLS peer must not complete a handshake");
        };
        let SignalError::Handshake(source) = err else {
            panic!("expected Handshake, got {err:?}");
        };
        let from_rustls = match source.as_ref() {
            WsError::Io(io) => io
                .get_ref()
                .is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some()),
            _ => false,
        };
        assert!(
            from_rustls,
            "the TLS handshake must fail inside rustls, got {source:?}"
        );
    }
}
