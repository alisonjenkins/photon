//! The headless run: restore the saved session, sync, optionally join a call, then idle.
//!
//! Nothing here polls. The core asks the UI to wake whenever something it published changed
//! ([`ui_wake`]); the loop sleeps until then, and its only timers are real deadlines: the end
//! of `--exit-after` and the network settling after a change.

use std::sync::Arc;
use std::time::Duration;

use photon_platform::{NetworkWatch, ui_wake};
use photon_api::calls::{CallStatus, CallVm};
use photon_api::rooms::RoomsApi;
use photon_api::session::{
    PasswordSignIn, Session, SessionApi, SessionSlot, SignedIn, SignedOut,
};
use photon_core::Core;
use photon_core::client_port::ClientPort;
use photon_core::network::{NetworkSettle, Settle};
use tokio::sync::Notify;
use tokio::time::Instant;

/// How long leaving the call at exit may take before the process goes anyway.
const LEAVE_TIMEOUT: Duration = Duration::from_secs(5);

/// What the run does once it is up.
#[derive(Debug, Default)]
pub struct Plan {
    /// The account to sign in to when no session is saved. Only a test harness gives one.
    pub sign_in: Option<PasswordSignIn>,
    /// The room whose call to join once signed in.
    pub join: Option<String>,
    /// Return after this long; `None` runs until the process is killed.
    pub exit_after: Option<Duration>,
}

/// Drive `core` until the plan's time is up. The call task must be wired into `core` already.
#[tracing::instrument(name = "headless.run", skip_all, fields(join = plan.join.is_some()))]
pub async fn run<P>(
    core: Core<P>,
    signed_out: Session<SignedOut>,
    plan: Plan,
    network: Box<dyn NetworkWatch>,
) where
    P: ClientPort + 'static,
{
    let wake = Arc::new(Notify::new());
    let on_core_change = Arc::clone(&wake);
    ui_wake::install(move || on_core_change.notify_one());
    let network_changed = Arc::new(Notify::new());
    let _watch = watch_network(&*network, &network_changed);

    let session = restore(&core, signed_out, plan.sign_in).await;
    if let Some(session) = &session {
        match core.start_room_list(session).await {
            Ok(()) => tracing::info!("room list opened"),
            Err(failure) => tracing::warn!(%failure, "room list not opened"),
        }
        if let Some(room) = &plan.join {
            tracing::info!("signed in; joining the call");
            if let Err(failure) = core.calls().start(room) {
                tracing::warn!(%failure, "the call did not start");
            }
        }
    }

    let deadline = plan.exit_after.and_then(|after| {
        let deadline = Instant::now().checked_add(after);
        if deadline.is_none() {
            tracing::warn!(?after, "--exit-after is out of range; running until killed");
        }
        deadline
    });
    let mut reported = None;
    let start = Instant::now();
    let mut settle = NetworkSettle::default();
    report_call(&core, &mut reported);
    loop {
        // Checked here so a settle that fell due while the loop was busy still runs.
        let settle_at = match settle.poll(start.elapsed()) {
            Settle::Idle => None,
            Settle::Wait(remaining) => Instant::now().checked_add(remaining),
            Settle::Settled => {
                core.network_settled().await;
                None
            }
        };
        tokio::select! {
            () = wake.notified() => {
                // The next change must wake the loop again.
                ui_wake::frame_started();
                if let Some(session) = &session {
                    core.poll_room_list(session);
                }
                report_call(&core, &mut reported);
            }
            () = network_changed.notified() => settle.changed(start.elapsed()),
            () = until(settle_at) => {}
            () = until(deadline) => {
                tracing::info!("exit-after reached; quitting");
                break;
            }
        }
    }
    leave(&core).await;
    ui_wake::uninstall();
}

/// Sleep until `at`; never, when there is no deadline.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

async fn restore<P: ClientPort + 'static>(
    core: &Core<P>,
    signed_out: Session<SignedOut>,
    sign_in: Option<PasswordSignIn>,
) -> Option<Session<SignedIn>> {
    match core.restore(signed_out).await {
        SessionSlot::SignedIn(session) => {
            tracing::info!("restored the saved session");
            Some(session)
        }
        SessionSlot::SignedOut(signed_out) => {
            let Some(request) = sign_in else {
                tracing::warn!("no saved session to restore; idling signed out");
                return None;
            };
            match core.sign_in_password(signed_out, request).await {
                Ok(session) => {
                    tracing::info!("signed in");
                    Some(session)
                }
                Err(refused) => {
                    tracing::warn!(failure = %refused.failure, "signing in failed; idling signed out");
                    None
                }
            }
        }
    }
}

/// Start the network watch and wake the loop on each change. The
/// returned guard stops the watch when dropped.
fn watch_network(
    network: &dyn NetworkWatch,
    changed: &Arc<Notify>,
) -> Option<photon_platform::BoxAny> {
    let changed = Arc::clone(changed);
    match network.watch(Arc::new(move || changed.notify_one())) {
        Ok(guard) => {
            tracing::info!("watching the network for changes");
            Some(guard)
        }
        Err(error) => {
            tracing::warn!(
                %error,
                cause = ?std::error::Error::source(&error),
                "cannot watch the network; reconnecting after a change waits for timeouts"
            );
            None
        }
    }
}

/// Leave the call, if one runs, so the room does not keep a member that is gone.
async fn leave<P: ClientPort + 'static>(core: &Core<P>) {
    if tokio::time::timeout(LEAVE_TIMEOUT, core.calls().leave())
        .await
        .is_err()
    {
        tracing::warn!(
            ?LEAVE_TIMEOUT,
            "the call did not end in time; exiting anyway"
        );
    }
}

/// Say on stdout when the call's state, its remote participant count or the media servers it
/// cannot join change, so a measuring script can wait for any of them.
fn report_call<P>(core: &Core<P>, last: &mut Option<String>) {
    let now = call_line(&core.calls().vm().snapshot());
    if last.as_ref() != Some(&now) {
        println!("{now}");
        *last = Some(now);
    }
}

fn call_line(call: &CallVm) -> String {
    let mut line = format!(
        "call {} participants={}",
        state_name(&call.status),
        call.participants.len()
    );
    if !call.missing_servers.is_empty() {
        let servers: Vec<&str> = call.missing_servers.iter().map(|m| &*m.server).collect();
        line.push_str(" missing=");
        line.push_str(&servers.join(","));
    }
    line
}

const fn state_name(status: &CallStatus) -> &'static str {
    match status {
        CallStatus::Idle => "idle",
        CallStatus::Joining => "joining",
        CallStatus::Connected => "connected",
        CallStatus::Reconnecting { .. } => "reconnecting",
        CallStatus::Failed(_) => "failed",
        CallStatus::Leaving => "leaving",
    }
}
