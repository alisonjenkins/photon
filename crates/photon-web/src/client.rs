//! The real client for the browser build, behind a `Send + Sync` handle.
//!
//! The SDK's client is not `Send` on `wasm32`, but Bevy resources must be. [`WebClientPort`]
//! keeps the [`RealPort`] on the page's thread inside a
//! [`LocalActor`] and implements [`ClientPort`] by posting each call to it. Only requests,
//! results and plain-data updates cross; the client never does.
//!
//! The non-blocking `poll_*` methods cannot wait for the actor. They read what earlier
//! pumps left in the inbox and, when it is empty, ask the actor for one more pump. An update
//! therefore shows up a frame after it arrives, which a UI that polls every frame does not
//! notice.
//!
//! What must answer at once goes to the port itself, which the page's thread keeps in [`PORTS`].
//! There is no other thread, so [`WebClientPort::here`] always finds it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use photon_client::{EncryptionStatus, ListDiff, Media, MediaSize, RecoveryKey, RoomSummary};
use photon_platform::BoxFuture;
use photon_platform::local_actor::{ActorStopped, LocalActor, LocalFuture};

use photon_core::client_port::DevicesPort;
use photon_core::client_port::{
    AccountInfo, ClientPortError, EncryptionPort, IdentitiesUpdate, MessagesPort, OpenedRoom, PasswordSignIn, SessionPort,
    RealPort, RoomsPort, SsoSignIn, ThreadUpdate, ThreadsPort, TimelineUpdate, TypingPort,
    TypingUpdate, VerificationCommand, VerificationUpdate,
};
mod calls;
mod devices;
mod drafts;
mod encryption;
mod identity_reset;
mod image_packs;
mod messages;
mod receipts;
mod rooms;
mod reminders;
mod scheduled;
mod saved;
mod search;
mod server_page;
mod session;
mod threads;
mod typing;

thread_local! {
    /// The ports started on this thread, which stay for as long as the page does.
    static PORTS: RefCell<Vec<RealPort>> = const { RefCell::new(Vec::new()) };
}

/// Updates the actor has pulled out of the client and the UI has not read yet.
#[derive(Default)]
struct Inbox {
    rooms: Mutex<VecDeque<Vec<ListDiff<RoomSummary>>>>,
    timeline: Mutex<VecDeque<TimelineUpdate>>,
    thread: Mutex<VecDeque<ThreadUpdate>>,
    unread_threads: Mutex<VecDeque<photon_client::UnreadThreads>>,
    typing: Mutex<VecDeque<TypingUpdate>>,
    identities: Mutex<VecDeque<IdentitiesUpdate>>,
    new_devices: Mutex<VecDeque<Vec<photon_client::NewDevice>>>,
    verification: Mutex<VecDeque<VerificationUpdate>>,
    /// A pump is queued or running, so asking for another would only pile jobs up.
    pumping: AtomicBool,
}

fn locked<T>(queue: &Mutex<VecDeque<T>>) -> std::sync::MutexGuard<'_, VecDeque<T>> {
    // A poisoned lock only means a holder panicked; the queue is still a queue.
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`ClientPort`] over a [`RealPort`] that lives on the page's thread.
pub struct WebClientPort {
    actor: LocalActor<RealPort>,
    /// Where in [`PORTS`] the port is.
    index: usize,
    inbox: Arc<Inbox>,
    /// The homeserver of the last sign-in before the page opened.
    last_homeserver: Option<String>,
}

impl WebClientPort {
    /// Move `port` onto the page's event loop. Call it on the page's thread.
    #[must_use]
    pub fn start(port: RealPort) -> Self {
        let last_homeserver = port.last_homeserver();
        let index = PORTS.with_borrow_mut(|ports| {
            ports.push(port.clone());
            ports.len().saturating_sub(1)
        });
        Self {
            index,
            actor: LocalActor::start(port, |future: LocalFuture| {
                wasm_bindgen_futures::spawn_local(future);
            }),
            inbox: Arc::default(),
            last_homeserver,
        }
    }

    /// A call builder that runs each call on this client's thread.
    #[must_use]
    pub fn call_builder(&self) -> crate::calls::WebCallBuilder {
        crate::calls::WebCallBuilder::new(self.actor.clone())
    }

    /// The port itself, on the page's thread.
    fn here(&self) -> Option<RealPort> {
        PORTS.with_borrow(|ports| ports.get(self.index).cloned())
    }

    /// Ask the port itself at once, as [`Self::here`] finds it. For what it must do as it is
    /// called, such as dropping the account on signing out.
    fn on_page<R: 'static>(
        &self,
        operation: &'static str,
        ask: impl FnOnce(RealPort) -> BoxFuture<'static, Result<R, ClientPortError>>,
    ) -> BoxFuture<'static, Result<R, ClientPortError>> {
        self.here().map_or_else(
            || -> BoxFuture<'static, _> {
                Box::pin(async move {
                    Err(ClientPortError::Failed {
                        operation,
                        source: Box::new(ActorStopped),
                    })
                })
            },
            ask,
        )
    }

    /// Run `job` on the client's thread and give its result back as the port's own future.
    fn forward<R, F, Fut>(
        &self,
        operation: &'static str,
        job: F,
    ) -> BoxFuture<'static, Result<R, ClientPortError>>
    where
        R: Send + 'static,
        F: FnOnce(RealPort) -> Fut + Send + 'static,
        Fut: Future<Output = Result<R, ClientPortError>> + 'static,
    {
        let call = self.actor.call(job);
        Box::pin(async move {
            match call.await {
                Ok(result) => result,
                Err(stopped) => Err(ClientPortError::Failed {
                    operation,
                    source: Box::new(stopped),
                }),
            }
        })
    }

    /// The next update in the queue chosen by `queue`; when there is none, ask the actor to
    /// look for more.
    fn next<T>(&self, queue: impl Fn(&Inbox) -> &Mutex<VecDeque<T>>) -> Option<T> {
        let found = locked(queue(&self.inbox)).pop_front();
        if found.is_none() {
            self.pump();
        }
        found
    }

    fn pump(&self) {
        if self.inbox.pumping.swap(true, Ordering::AcqRel) {
            return;
        }
        let inbox = Arc::clone(&self.inbox);
        let posted = self.actor.post(move |port| async move {
            let mut found = false;
            while let Some(batch) = port.poll_room_list() {
                locked(&inbox.rooms).push_back(batch);
                found = true;
            }
            while let Some(update) = port.poll_timeline() {
                locked(&inbox.timeline).push_back(update);
                found = true;
            }
            while let Some(update) = port.poll_thread() {
                locked(&inbox.thread).push_back(update);
                found = true;
            }
            while let Some(threads) = port.poll_unread_threads() {
                locked(&inbox.unread_threads).push_back(threads);
                found = true;
            }
            while let Some(update) = port.poll_typing() {
                locked(&inbox.typing).push_back(update);
            }
            while let Some(devices) = port.poll_new_devices() {
                locked(&inbox.new_devices).push_back(devices);
                found = true;
            }
            while let Some(update) = port.poll_changed_identities() {
                locked(&inbox.identities).push_back(update);
                found = true;
            }
            while let Some(update) = port.poll_verification() {
                locked(&inbox.verification).push_back(update);
                found = true;
            }
            inbox.pumping.store(false, Ordering::Release);
            if found {
                // The UI drew the frame that asked; it needs another to show these.
                photon_platform::ui_wake::request();
            }
        });
        if !posted {
            self.inbox.pumping.store(false, Ordering::Release);
        }
    }
}
