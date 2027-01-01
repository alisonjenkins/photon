//! The core's executor and the platform services it needs (spec 016 R9).
//!
//! [`Executor`] runs the futures the core spawns: a tokio runtime natively, the page's event
//! loop in the browser. Completions update core state and call [`crate::request_ui_wake`];
//! nothing here knows a GUI toolkit. The GUI half of the old `platform.rs` (Bevy plugins,
//! windows, dialogs) stays in `photon-bevy`.
//!
//! Also here: the clocks (`sleep`, [`unix_now_ms`], [`call_clock`]), the session-metadata
//! IO and `open_in_browser`, each with one native and one browser body.

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use photon_platform::{BoxFuture, MaybeSend, MaybeSync};
use tracing::Instrument as _;

/// Worker threads of the async runtime.
#[cfg(not(target_arch = "wasm32"))]
const ASYNC_WORKERS: usize = 4;

/// Time for a call's key exchange: a clock to stamp rotations and a way to wait for a switch.
/// Injected so the call owner stays free of a runtime and `wasm32` builds still compile.
pub trait KeyClock: MaybeSend + MaybeSync {
    /// Milliseconds on a monotonic clock; only differences matter.
    fn now_ms(&self) -> u64;

    /// Resolves after `ms` milliseconds.
    fn sleep(&self, ms: u64) -> BoxFuture<'static, ()>;
}

/// [`KeyClock`] over the tokio runtime the call task runs on.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy)]
pub struct TokioClock {
    start: tokio::time::Instant,
}

#[cfg(not(target_arch = "wasm32"))]
impl TokioClock {
    #[must_use]
    pub fn new() -> Self {
        Self {
            start: tokio::time::Instant::now(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for TokioClock {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl KeyClock for TokioClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn sleep(&self, ms: u64) -> BoxFuture<'static, ()> {
        Box::pin(tokio::time::sleep(Duration::from_millis(ms)))
    }
}

/// Runs the futures the async bridge is given.
///
/// Native builds own a tokio runtime; the browser build has no tokio and runs each future
/// on the page's event loop.
#[derive(Debug)]
pub struct Executor {
    #[cfg(not(target_arch = "wasm32"))]
    runtime: Option<tokio::runtime::Runtime>,
}

impl Executor {
    /// Start the executor.
    ///
    /// # Errors
    /// Returns an error if the operating system refuses the runtime's threads.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .thread_name("photon-async")
            // One worker per core (tokio's default) is 32 threads on a big desktop, each with
            // its own malloc arena; Matrix sync and call signalling need a few.
            .worker_threads(ASYNC_WORKERS)
            .enable_all()
            .build()?;
        Ok(Self {
            runtime: Some(runtime),
        })
    }

    /// Start the executor.
    ///
    /// # Errors
    /// Never fails in the browser; the signature matches the native one.
    #[cfg(target_arch = "wasm32")]
    #[allow(clippy::unnecessary_wraps)]
    pub const fn new() -> std::io::Result<Self> {
        Ok(Self {})
    }

    /// Run `task` to completion in the background.
    pub fn spawn(&self, task: impl Future<Output = ()> + MaybeSend + 'static) {
        // The span makes each piece of core work visible in a trace (constitution II).
        let task = task.instrument(tracing::debug_span!("core.runtime.task"));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(runtime) = &self.runtime {
            runtime.spawn(task);
        }
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(task);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Executor {
    /// Wait for `task`, the last thing to do as Photon ends. Not from within a task.
    pub fn finish(&self, task: impl Future<Output = ()>) {
        if let Some(runtime) = &self.runtime {
            runtime.block_on(task);
        }
    }
}

/// A cloneable handle that spawns onto an [`Executor`], for code that outlives the borrow of
/// the executor itself, such as a call task started from the core.
#[derive(Debug, Clone)]
pub struct Spawner {
    #[cfg(not(target_arch = "wasm32"))]
    handle: Option<tokio::runtime::Handle>,
}

impl Spawner {
    /// Run `task` to completion in the background. Natively, a task spawned after the
    /// executor stopped is dropped without running.
    pub fn spawn(&self, task: impl Future<Output = ()> + MaybeSend + 'static) {
        let task = task.instrument(tracing::debug_span!("core.runtime.task"));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(handle) = &self.handle {
            handle.spawn(task);
        }
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(task);
    }
}

impl Executor {
    /// A handle that spawns onto this executor.
    #[must_use]
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::missing_const_for_fn,
            reason = "the native body clones the runtime handle, so only the browser body is const-able"
        )
    )]
    pub fn spawner(&self) -> Spawner {
        Spawner {
            #[cfg(not(target_arch = "wasm32"))]
            handle: self
                .runtime
                .as_ref()
                .map(|runtime| runtime.handle().clone()),
        }
    }
}

/// What a line server answers with: the reply line (without its newline) for a request line.
pub type LineHandler =
    Arc<dyn Fn(String) -> Pin<Box<dyn Future<Output = String> + Send>> + Send + Sync>;

/// The longest request line a line server accepts. A longer one closes the connection.
pub const MAX_LINE_BYTES: u64 = 64 * 1024;

impl Executor {
    /// Listen on `addr` and answer every newline-terminated request line with `handler`'s
    /// reply line, one request and one reply at a time per connection. Returns the address
    /// bound, which differs from `addr` when its port is 0.
    ///
    /// # Errors
    /// The address could not be bound, or this target cannot listen (the browser build).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn serve_lines(
        &self,
        addr: SocketAddr,
        handler: LineHandler,
    ) -> std::io::Result<SocketAddr> {
        let runtime = self.runtime.as_ref().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotConnected, "the executor has stopped")
        })?;
        let listener = std::net::TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let bound = listener.local_addr()?;
        let _enter = runtime.enter();
        let listener = tokio::net::TcpListener::from_std(listener)?;
        runtime.spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _peer)) => {
                        tokio::spawn(serve_connection(stream, Arc::clone(&handler)));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "line server stopped accepting");
                        return;
                    }
                }
            }
        });
        Ok(bound)
    }

    /// Listen on `addr`.
    ///
    /// # Errors
    /// Always: the browser cannot listen on a socket.
    #[cfg(target_arch = "wasm32")]
    pub fn serve_lines(
        &self,
        addr: SocketAddr,
        handler: LineHandler,
    ) -> std::io::Result<SocketAddr> {
        drop((addr, handler));
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "the browser build cannot listen on a socket",
        ))
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn serve_connection(stream: tokio::net::TcpStream, handler: LineHandler) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use zeroize::Zeroize;

    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::new(read);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = (&mut reader)
            .take(MAX_LINE_BYTES.saturating_add(1))
            .read_until(b'\n', &mut buf)
            .await;
        let Ok(count) = read else { break };
        let ended = buf.ends_with(b"\n");
        if count == 0 || (!ended && u64::try_from(count).is_ok_and(|n| n > MAX_LINE_BYTES)) {
            break;
        }
        let line = String::from_utf8_lossy(buf.strip_suffix(b"\n").unwrap_or(&buf)).into_owned();
        // The line may carry a password; do not leave it in the reused buffer.
        buf.zeroize();
        let mut reply = handler(line).await;
        reply.push('\n');
        if write.write_all(reply.as_bytes()).await.is_err() {
            break;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Executor {
    fn drop(&mut self) {
        // Do not block app exit on tasks that are still waiting on the network.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Open the web page at `url` in the user's browser and return without waiting for them.
///
/// # Errors
/// [`std::io::ErrorKind::InvalidInput`] for anything but an `http` or `https` address: a server
/// chooses the sign-in page, and the system would start a program from a `file` address.
/// Otherwise the operating system's error when no opener exists or it fails; targets without
/// one report [`std::io::ErrorKind::Unsupported`].
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    let is_web_page =
        url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
    if !is_web_page {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a web address",
        ));
    }
    open_web_page(url)
}

#[cfg(windows)]
fn open_web_page(url: &str) -> std::io::Result<()> {
    open::that_detached(url)
}

#[cfg(target_os = "android")]
fn open_web_page(url: &str) -> std::io::Result<()> {
    webbrowser::open(url)
}

#[cfg(not(any(windows, target_os = "android")))]
fn open_web_page(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    let opener = Some("xdg-open");
    #[cfg(target_os = "macos")]
    let opener = Some("open");
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let opener: Option<&str> = None;
    let Some(program) = opener else {
        return Err(std::io::Error::from(std::io::ErrorKind::Unsupported));
    };
    // The URL is one argument, never a shell string.
    let status = std::process::Command::new(program).arg(url).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "{program} exited with {status}"
        )))
    }
}

/// Waits `duration` on this target's timer: tokio natively, `setTimeout` in the browser.
pub async fn sleep(duration: std::time::Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(duration).await;
    #[cfg(target_arch = "wasm32")]
    photon_browser::time::sleep_ms(u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)).await;
}

/// Milliseconds since the Unix epoch. `SystemTime::now` panics in the browser.
#[must_use]
pub fn unix_now_ms() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            })
    }
    #[cfg(target_arch = "wasm32")]
    {
        whole_ms(photon_browser::time::unix_ms())
    }
}

/// The clock a call's key exchange stamps rotations with and waits on.
#[must_use]
pub fn call_clock() -> Arc<dyn KeyClock> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(TokioClock::new())
    }
    #[cfg(target_arch = "wasm32")]
    {
        Arc::new(BrowserClock)
    }
}

/// The platform's clock, shareable across threads so state that holds it can live in a
/// frontend's `Send` resources on `wasm32` too.
#[must_use]
pub(crate) fn shared_clock() -> Arc<dyn KeyClock + Send + Sync> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(TokioClock::new())
    }
    #[cfg(target_arch = "wasm32")]
    {
        Arc::new(BrowserClock)
    }
}

/// [`KeyClock`] over `performance.now()` and `setTimeout`.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy)]
struct BrowserClock;

#[cfg(target_arch = "wasm32")]
impl KeyClock for BrowserClock {
    fn now_ms(&self) -> u64 {
        whole_ms(photon_browser::time::monotonic_ms())
    }

    fn sleep(&self, ms: u64) -> photon_platform::BoxFuture<'static, ()> {
        Box::pin(sleep(std::time::Duration::from_millis(ms)))
    }
}

/// A JavaScript millisecond count as whole milliseconds; negative or NaN reads as 0.
#[cfg(target_arch = "wasm32")]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::as_conversions,
    reason = "a saturating float-to-int cast is the intent; milliseconds fit u64 for ages"
)]
const fn whole_ms(ms: f64) -> u64 {
    ms as u64
}

/// The saved session metadata at `path`, or `None` when nothing was saved.
///
/// # Errors
/// The read error when the saved bytes exist but cannot be read.
pub fn read_session_meta(path: &std::path::Path) -> std::io::Result<Option<Vec<u8>>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        local_storage()?
            .get_item(&path.to_string_lossy())
            .map(|value| value.map(String::into_bytes))
            .map_err(|error| js_error("read", &error))
    }
}

/// Save `bytes` as the session metadata at `path`, replacing what was there.
///
/// # Errors
/// The write error when the bytes cannot be stored.
pub fn write_session_meta(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::private_file::replace(path, bytes)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let text = std::str::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        local_storage()?
            .set_item(&path.to_string_lossy(), text)
            .map_err(|error| js_error("write", &error))
    }
}

/// Forget the session metadata at `path`. Succeeds when there is none.
///
/// # Errors
/// The removal error when saved bytes exist and cannot be removed.
pub fn remove_session_meta(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        local_storage()?
            .remove_item(&path.to_string_lossy())
            .map_err(|error| js_error("remove", &error))
    }
}

#[cfg(target_arch = "wasm32")]
fn local_storage() -> std::io::Result<web_sys::Storage> {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "this page has no localStorage",
            )
        })
}

#[cfg(target_arch = "wasm32")]
fn js_error(operation: &str, error: &web_sys::wasm_bindgen::JsValue) -> std::io::Error {
    std::io::Error::other(format!("localStorage {operation} failed: {error:?}"))
}
