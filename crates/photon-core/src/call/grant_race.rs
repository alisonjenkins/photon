//! Asks for a call's SFU grant again while an earlier request still waits for its answer.
//!
//! A request sent into a dead link does not notice when the link returns: the system waits
//! longer and longer between its tries to connect, and the HTTP client gives up only after
//! half a minute. So a call that reconnects asks anew every few seconds and takes the first
//! answer. The earlier requests stay, as a slow link may need longer than that for one.

use futures_util::future::{Either, select};
use futures_util::{StreamExt, stream::FuturesUnordered};
use photon_matrixrtc::sfu_grant::{GrantRequest, SfuGrant, SfuGrantError, SfuGrantProvider};

use crate::runtime::KeyClock;

/// How long a request goes unanswered before another one joins it.
const ASK_AGAIN_MS: u64 = 3_000;

/// Requests in one race. When the last has waited its time too, the attempt is over.
const MOST_ASKS: u32 = 10;

/// Why [`race`] got no grant.
#[derive(Debug, thiserror::Error)]
pub(super) enum RaceLost {
    #[error(transparent)]
    Refused(SfuGrantError),
    #[error("none of {MOST_ASKS} requests was answered")]
    Unanswered,
}

/// The first grant that `grants` hands out. Fails once every request made so far has failed,
/// as then something does answer, or the system knows that there is no way out.
pub(super) async fn race<G: SfuGrantProvider>(
    grants: &G,
    request: &GrantRequest,
    clock: &dyn KeyClock,
) -> Result<SfuGrant, RaceLost> {
    let mut asked = FuturesUnordered::new();
    for _ in 0..MOST_ASKS {
        asked.push(grants.grant(request));
        let mut wait = clock.sleep(ASK_AGAIN_MS);
        loop {
            let Either::Left((answer, rest)) = select(asked.next(), wait).await else {
                break;
            };
            match answer {
                Some(Ok(grant)) => return Ok(grant),
                Some(Err(error)) if asked.is_empty() => return Err(RaceLost::Refused(error)),
                _ => wait = rest,
            }
        }
    }
    Err(RaceLost::Unanswered)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use photon_matrixrtc::sfu_grant::Jwt;
    use tokio::time::Instant;

    use super::*;
    use crate::runtime::TokioClock;

    /// A link that is dead at first: what is asked in that time is never answered.
    struct DeadAtFirst {
        start: Instant,
        dead_for: Duration,
        /// How long an answer takes once the link is back; `None` refuses at once.
        takes: Option<Duration>,
        asks: AtomicU32,
    }

    impl DeadAtFirst {
        fn new(dead_for: u64, takes: Option<u64>) -> Self {
            Self {
                start: Instant::now(),
                dead_for: Duration::from_secs(dead_for),
                takes: takes.map(Duration::from_secs),
                asks: AtomicU32::new(0),
            }
        }
    }

    impl SfuGrantProvider for DeadAtFirst {
        async fn grant(&self, _request: &GrantRequest) -> Result<SfuGrant, SfuGrantError> {
            self.asks.fetch_add(1, Ordering::Relaxed);
            if self.start.elapsed() < self.dead_for {
                std::future::pending::<()>().await;
            }
            let Some(takes) = self.takes else {
                return Err(SfuGrantError::ServiceRequest {
                    host: "sfu.example.org".to_owned(),
                    status: Some(403),
                    reason: "no".to_owned(),
                });
            };
            tokio::time::sleep(takes).await;
            Ok(SfuGrant {
                url: "wss://sfu.example.org".to_owned(),
                jwt: Jwt::new("token".to_owned()),
            })
        }
    }

    fn request() -> GrantRequest {
        GrantRequest {
            room_id: "!room:example.org".to_owned(),
            device_id: "DEVICE".to_owned(),
        }
    }

    async fn race_over(link: &DeadAtFirst) -> (Result<SfuGrant, RaceLost>, Duration) {
        let start = Instant::now();
        let outcome = race(link, &request(), &TokioClock::new()).await;
        (outcome, start.elapsed())
    }

    #[tokio::test(start_paused = true)]
    async fn a_link_that_returns_gives_the_grant_within_seconds() {
        let link = DeadAtFirst::new(10, Some(0));
        let (outcome, took) = race_over(&link).await;
        assert!(outcome.is_ok());
        assert_eq!(took.as_secs(), 12);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_answer_is_waited_for() {
        let link = DeadAtFirst::new(0, Some(8));
        let (outcome, took) = race_over(&link).await;
        assert!(outcome.is_ok());
        assert_eq!(took.as_secs(), 8);
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_ends_it_at_once() {
        let link = DeadAtFirst::new(0, None);
        let (outcome, took) = race_over(&link).await;
        assert!(matches!(outcome, Err(RaceLost::Refused(_))));
        assert_eq!(took.as_secs(), 0);
        assert_eq!(link.asks.load(Ordering::Relaxed), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_dead_link_ends_it_after_half_a_minute() {
        let link = DeadAtFirst::new(600, Some(0));
        let (outcome, took) = race_over(&link).await;
        assert!(matches!(outcome, Err(RaceLost::Unanswered)));
        assert_eq!(took.as_secs(), 30);
        assert_eq!(link.asks.load(Ordering::Relaxed), MOST_ASKS);
    }
}
