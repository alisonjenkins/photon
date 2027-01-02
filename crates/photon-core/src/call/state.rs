//! The call state machine (data-model.md, "Call"). No I/O beyond a warning log, no Bevy, time is injected.
//!
//! The machine never performs work. Each accepted event returns the [`CallAction`]s the caller
//! (the session wiring, T107) must carry out, and the caller reports the outcome back as an event.

use std::time::Duration;

use thiserror::Error;

/// One `Joining` sub-step. Each reports on its own so a log line names the exact failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinStep {
    /// Our membership event was sent to the room.
    Membership,
    /// The JWT service issued a token for the SFU.
    Jwt,
    /// The SFU accepted the connection.
    Sfu,
}

/// Which `Joining` sub-steps have finished.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct JoiningProgress {
    pub membership_sent: bool,
    pub jwt: bool,
    pub sfu_connected: bool,
    /// How many times a step has failed.
    pub failures: u32,
    /// Set while the join waits to try the step that failed once more.
    pub retry_at: Option<Duration>,
}

/// One `Leaving` cleanup. A failed cleanup is not retried; see [`CallEvent::LeaveStepFailed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveStep {
    /// Our membership event was removed from the room.
    Membership,
    /// Camera, microphone and screen capture were released.
    Media,
}

/// Which `Leaving` cleanups have finished (succeeded or failed).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LeavingProgress {
    pub membership_removed: bool,
    pub media_released: bool,
}

/// Where a reconnect attempt stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconnectPhase {
    /// An attempt is running; waiting for `Restored` or `ReconnectFailed`.
    InFlight,
    /// The previous attempt failed; the next one starts on the first tick at or after `retry_at`.
    Waiting { retry_at: Duration },
}

/// Why a call failed. One variant per failure site.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CallError {
    #[error("membership event was never sent: {reason}")]
    MembershipNotSent { reason: String },
    #[error("the room does not let this account join calls")]
    NotAllowed,
    #[error("JWT service refused the token request: {reason}")]
    JwtRefused { reason: String },
    #[error("SFU unreachable: {reason}")]
    SfuUnreachable { reason: String },
    #[error("gave up reconnecting after {attempts} attempts")]
    ReconnectGaveUp { attempts: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallState {
    Idle,
    Joining(JoiningProgress),
    Connected,
    Reconnecting { attempt: u32, phase: ReconnectPhase },
    Failed(CallError),
    Leaving(LeavingProgress),
}

impl CallState {
    /// A short stable name, for log lines and invalid-transition errors.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Joining(_) => "Joining",
            Self::Connected => "Connected",
            Self::Reconnecting { .. } => "Reconnecting",
            Self::Failed(_) => "Failed",
            Self::Leaving(_) => "Leaving",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallEvent {
    /// The user asked to join, or a join that waits to try again is to do so now.
    JoinRequested,
    /// A `Joining` sub-step finished.
    StepDone(JoinStep),
    /// A `Joining` sub-step failed. `passing` when it may work if tried again, as what the
    /// network did is, and a refusal is not.
    StepFailed {
        step: JoinStep,
        reason: String,
        passing: bool,
    },
    /// The room refused our membership: this account may not join calls in it.
    JoinRefused,
    /// The SFU signalling connection dropped.
    SignallingLost,
    /// The running reconnect attempt succeeded.
    Restored,
    /// The running reconnect attempt failed.
    ReconnectFailed,
    /// Time passed; starts a waiting reconnect attempt once its delay is over.
    Tick,
    /// The host's network changed (Wi-Fi dropped or came back, a VPN went up or down). A
    /// connected call reconnects at once, since its SFU connection was made over the old
    /// network and dies silently; a reconnect waiting out its back-off tries now; one that
    /// gave up starts again. Harmless in every other state.
    NetworkChanged,
    /// The user asked to leave.
    LeaveRequested,
    /// Our membership event was removed from the room.
    MembershipRemoved,
    /// Camera, microphone and screen capture were released.
    MediaReleased,
    /// A `Leaving` cleanup failed. It counts as finished for that step; nothing is retried.
    LeaveStepFailed { step: LeaveStep, reason: String },
}

/// Work the caller must do after an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallAction {
    SendMembership,
    FetchJwt,
    ConnectSfu,
    /// Reconnect to the SFU; `attempt` starts at 1.
    Reconnect {
        attempt: u32,
    },
    RemoveMembership,
    ReleaseMedia,
}

/// The event does not apply in the current state; the state is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{event:?} is not valid while {state}")]
pub struct InvalidTransition {
    pub state: &'static str,
    pub event: CallEvent,
}

/// Reconnect timing: the wait after attempt `n` failed is `base_delay * 2^(n-1)`, capped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectPolicy {
    pub base_delay: Duration,
    pub max_delay: Duration,
    /// Attempts before the call fails; the first starts at once.
    pub max_attempts: u32,
    /// How many times a step of joining may fail before the join does. Few, as somebody is
    /// waiting to hear whether they are in.
    pub join_attempts: u32,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
            // About three and a half minutes of retrying: Wi-Fi that drops or a VPN that
            // comes up can take well over a minute to settle. A network change (see
            // `CallEvent::NetworkChanged`) retries at once whatever the back-off says.
            max_attempts: 12,
            // Seven seconds of waiting, besides what the attempts take.
            join_attempts: 4,
        }
    }
}

impl ReconnectPolicy {
    /// The wait after attempt `failed_attempt` (1-based) failed.
    #[must_use]
    pub fn delay_after(&self, failed_attempt: u32) -> Duration {
        let doublings = failed_attempt.saturating_sub(1).min(31);
        let factor = 1_u32.checked_shl(doublings).unwrap_or(u32::MAX);
        self.base_delay.saturating_mul(factor).min(self.max_delay)
    }
}

/// A connection lost sooner than this after an attempt restored it was never of use: the SFU
/// answered, but no sound or picture got through, as on a network that blocks them. A browser
/// takes up to about half a minute to find that out.
const HELD: Duration = Duration::from_secs(40);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallMachine {
    state: CallState,
    policy: ReconnectPolicy,
    /// The attempt that restored the connection last, and when.
    restored: Option<(Duration, u32)>,
}

impl Default for CallMachine {
    fn default() -> Self {
        Self::new(ReconnectPolicy::default())
    }
}

impl CallMachine {
    #[must_use]
    pub const fn new(policy: ReconnectPolicy) -> Self {
        Self {
            state: CallState::Idle,
            policy,
            restored: None,
        }
    }

    #[must_use]
    pub const fn state(&self) -> &CallState {
        &self.state
    }

    /// Applies `event` at monotonic time `now`.
    ///
    /// # Errors
    /// [`InvalidTransition`] when the event does not apply to the current state.
    pub fn handle(
        &mut self,
        now: Duration,
        event: CallEvent,
    ) -> Result<Vec<CallAction>, InvalidTransition> {
        let result = match (&self.state, &event) {
            // A tick is a heartbeat, sent every frame whatever the state.
            (CallState::Reconnecting { .. }, CallEvent::Tick) => Some(self.on_tick(now)),
            (_, CallEvent::Tick) => Some((self.state.clone(), Vec::new())),
            (_, CallEvent::NetworkChanged) => Some(self.on_network_changed()),
            (CallState::Idle, CallEvent::JoinRequested) => Some((
                CallState::Joining(JoiningProgress::default()),
                vec![CallAction::SendMembership, CallAction::FetchJwt],
            )),
            (CallState::Joining(progress), CallEvent::JoinRequested) => {
                Self::on_join_again(*progress)
            }
            (CallState::Joining(progress), CallEvent::StepDone(step)) => {
                Self::on_step_done(*progress, *step)
            }
            (CallState::Joining(_), CallEvent::JoinRefused) => {
                Some((CallState::Failed(CallError::NotAllowed), Vec::new()))
            }
            (CallState::Joining(progress), CallEvent::StepFailed { step, reason, passing }) => {
                Some(self.on_step_failed(*progress, *step, reason, *passing, now))
            }
            (CallState::Connected, CallEvent::SignallingLost) => Some(self.on_lost(now)),
            (CallState::Reconnecting { .. }, CallEvent::Restored | CallEvent::ReconnectFailed) => {
                self.on_attempt_result(now, &event)
            }
            (
                CallState::Joining(_)
                | CallState::Connected
                | CallState::Reconnecting { .. }
                | CallState::Failed(_),
                CallEvent::LeaveRequested,
            ) => Some((
                CallState::Leaving(LeavingProgress::default()),
                vec![CallAction::RemoveMembership, CallAction::ReleaseMedia],
            )),
            (
                CallState::Leaving(progress),
                CallEvent::MembershipRemoved | CallEvent::MediaReleased,
            ) => Self::on_leave_step(*progress, &event),
            (CallState::Leaving(progress), CallEvent::LeaveStepFailed { step, reason }) => {
                Self::on_leave_step_failed(*progress, *step, reason)
            }
            _ => None,
        };
        match result {
            Some((state, actions)) => {
                self.state = state;
                Ok(actions)
            }
            None => Err(InvalidTransition {
                state: self.state.name(),
                event,
            }),
        }
    }

    fn on_step_done(
        progress: JoiningProgress,
        step: JoinStep,
    ) -> Option<(CallState, Vec<CallAction>)> {
        let mut next = progress;
        let mut actions = Vec::new();
        match step {
            JoinStep::Membership if !next.membership_sent => next.membership_sent = true,
            JoinStep::Jwt if !next.jwt => {
                next.jwt = true;
                actions.push(CallAction::ConnectSfu);
            }
            // The SFU cannot be reached before a JWT exists to present to it.
            JoinStep::Sfu if next.jwt && !next.sfu_connected => next.sfu_connected = true,
            _ => return None,
        }
        let state = if next.membership_sent && next.jwt && next.sfu_connected {
            CallState::Connected
        } else {
            CallState::Joining(next)
        };
        Some((state, actions))
    }

    /// The steps that are left of a join that waited.
    fn on_join_again(progress: JoiningProgress) -> Option<(CallState, Vec<CallAction>)> {
        progress.retry_at?;
        let mut actions = Vec::new();
        if !progress.membership_sent {
            actions.push(CallAction::SendMembership);
        }
        if !progress.jwt {
            actions.push(CallAction::FetchJwt);
        }
        let next = JoiningProgress {
            retry_at: None,
            ..progress
        };
        Some((CallState::Joining(next), actions))
    }

    fn on_step_failed(
        &self,
        progress: JoiningProgress,
        step: JoinStep,
        reason: &str,
        passing: bool,
        now: Duration,
    ) -> (CallState, Vec<CallAction>) {
        let failures = progress.failures.saturating_add(1);
        let state = if passing && failures < self.policy.join_attempts {
            let wait = self.policy.delay_after(failures);
            tracing::warn!(
                ?step,
                reason,
                failures,
                retry_in_ms = wait.as_millis(),
                "a step of joining the call failed; it is tried again"
            );
            CallState::Joining(JoiningProgress {
                // A token is good for one connection, so the SFU is tried with a new one.
                jwt: progress.jwt && step != JoinStep::Sfu,
                failures,
                retry_at: Some(now.saturating_add(wait)),
                ..progress
            })
        } else {
            let reason = reason.to_owned();
            CallState::Failed(match step {
                JoinStep::Membership => CallError::MembershipNotSent { reason },
                JoinStep::Jwt => CallError::JwtRefused { reason },
                JoinStep::Sfu => CallError::SfuUnreachable { reason },
            })
        };
        (state, Vec::new())
    }

    fn on_tick(&self, now: Duration) -> (CallState, Vec<CallAction>) {
        match self.state {
            CallState::Reconnecting {
                attempt,
                phase: ReconnectPhase::Waiting { retry_at },
            } if now >= retry_at => (
                CallState::Reconnecting {
                    attempt,
                    phase: ReconnectPhase::InFlight,
                },
                vec![CallAction::Reconnect { attempt }],
            ),
            _ => (self.state.clone(), Vec::new()),
        }
    }

    fn on_network_changed(&self) -> (CallState, Vec<CallAction>) {
        match self.state {
            CallState::Reconnecting {
                attempt,
                phase: ReconnectPhase::Waiting { .. },
            } => (
                CallState::Reconnecting {
                    attempt,
                    phase: ReconnectPhase::InFlight,
                },
                vec![CallAction::Reconnect { attempt }],
            ),
            CallState::Connected | CallState::Failed(CallError::ReconnectGaveUp { .. }) => (
                CallState::Reconnecting {
                    attempt: 1,
                    phase: ReconnectPhase::InFlight,
                },
                vec![CallAction::Reconnect { attempt: 1 }],
            ),
            _ => (self.state.clone(), Vec::new()),
        }
    }

    fn on_attempt_result(
        &mut self,
        now: Duration,
        event: &CallEvent,
    ) -> Option<(CallState, Vec<CallAction>)> {
        let CallState::Reconnecting {
            attempt,
            phase: ReconnectPhase::InFlight,
        } = self.state
        else {
            return None;
        };
        let state = if matches!(event, CallEvent::Restored) {
            self.restored = Some((now, attempt));
            CallState::Connected
        } else {
            self.after_failed(attempt, now)
        };
        Some((state, Vec::new()))
    }

    /// The connection dropped: try again at once, unless the last attempt gave one that did not
    /// hold. That attempt then counts as failed.
    fn on_lost(&mut self, now: Duration) -> (CallState, Vec<CallAction>) {
        match self.restored.take() {
            Some((at, attempt)) if now.saturating_sub(at) < HELD => {
                (self.after_failed(attempt, now), Vec::new())
            }
            _ => (
                CallState::Reconnecting {
                    attempt: 1,
                    phase: ReconnectPhase::InFlight,
                },
                vec![CallAction::Reconnect { attempt: 1 }],
            ),
        }
    }

    /// What follows once `attempt` failed: a wait before the next one, or giving up.
    fn after_failed(&self, attempt: u32, now: Duration) -> CallState {
        if attempt >= self.policy.max_attempts {
            return CallState::Failed(CallError::ReconnectGaveUp { attempts: attempt });
        }
        CallState::Reconnecting {
            attempt: attempt.saturating_add(1),
            phase: ReconnectPhase::Waiting {
                retry_at: now.saturating_add(self.policy.delay_after(attempt)),
            },
        }
    }

    const fn on_leave_step(
        progress: LeavingProgress,
        event: &CallEvent,
    ) -> Option<(CallState, Vec<CallAction>)> {
        let mut next = progress;
        match event {
            CallEvent::MembershipRemoved if !next.membership_removed => {
                next.membership_removed = true;
            }
            CallEvent::MediaReleased if !next.media_released => next.media_released = true,
            _ => return None,
        }
        let state = if next.membership_removed && next.media_released {
            CallState::Idle
        } else {
            CallState::Leaving(next)
        };
        Some((state, Vec::new()))
    }

    fn on_leave_step_failed(
        progress: LeavingProgress,
        step: LeaveStep,
        reason: &str,
    ) -> Option<(CallState, Vec<CallAction>)> {
        let mut next = progress;
        match step {
            LeaveStep::Membership if !next.membership_removed => next.membership_removed = true,
            LeaveStep::Media if !next.media_released => next.media_released = true,
            _ => return None,
        }
        tracing::warn!(step = ?step, reason = %reason, "call leave step failed; not retried");
        let state = if next.membership_removed && next.media_released {
            CallState::Idle
        } else {
            CallState::Leaving(next)
        };
        Some((state, Vec::new()))
    }
}
