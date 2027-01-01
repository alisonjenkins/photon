//! Asks the SFU over the signalling socket whether it is still there.
//!
//! A socket whose network is gone stays open for many minutes, as the system only gives up on
//! it once what was written has gone unanswered for long enough, and a call may write nothing.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use livekit_protocol::{signal_request, signal_response};
use tokio::time::{Instant, Interval, MissedTickBehavior};

use super::signaling::{SignalReceiver, SignalSender};

/// How often to ask when the SFU does not say. `LiveKit`'s own default.
const USUAL_INTERVAL: Duration = Duration::from_secs(5);

/// How long the SFU has left a ping unanswered. Shared by the socket's reader, which hears the
/// SFU, and [`Pings`], which asks it.
///
/// Counted from a question rather than from the last message, so that a process that was held up
/// does not take its own sleep for the SFU's silence.
#[derive(Debug, Default)]
pub struct SignalSilence(Mutex<Option<Instant>>);

impl SignalSilence {
    /// Something came from the SFU, whatever it was.
    pub(super) fn heard(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The SFU was asked at `now`. An earlier question it has not answered keeps counting.
    pub(super) fn asked(&self, now: Instant) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(now);
    }

    /// How long a question has been open. Zero while none is.
    #[must_use]
    pub fn lasts(&self) -> Duration {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map_or(Duration::ZERO, |asked| asked.elapsed())
    }
}

/// Sends the pings of one room, between the messages that come in.
pub(super) struct Pings {
    sender: SignalSender,
    due: Interval,
    silence: Arc<SignalSilence>,
    /// The timestamp of the last ping, which its answer names, and when it was sent.
    last: Option<(i64, Instant)>,
    round_trip: Duration,
}

impl Pings {
    /// Pings every `interval_s` seconds, as the SFU asked for when we joined.
    pub(super) fn new(sender: SignalSender, interval_s: i32, silence: Arc<SignalSilence>) -> Self {
        let every = u64::try_from(interval_s)
            .ok()
            .filter(|seconds| *seconds > 0)
            .map_or(USUAL_INTERVAL, Duration::from_secs);
        let mut due = tokio::time::interval(every);
        due.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            sender,
            due,
            silence,
            last: None,
            round_trip: Duration::ZERO,
        }
    }

    /// The next message for the room, `None` once the socket is closed. Pings go out while it
    /// waits, and their answers stay here.
    pub(super) async fn next(&mut self, rx: &mut SignalReceiver) -> Option<signal_response::Message> {
        loop {
            tokio::select! {
                message = rx.recv() => match message {
                    Some(signal_response::Message::PongResp(pong)) => {
                        self.answered(pong.last_ping_timestamp);
                    }
                    other => return other,
                },
                now = self.due.tick() => self.ping(now),
            }
        }
    }

    fn ping(&mut self, now: Instant) {
        let timestamp = unix_ms();
        let ping = livekit_protocol::Ping {
            timestamp,
            rtt: i64::try_from(self.round_trip.as_millis()).unwrap_or(i64::MAX),
        };
        if let Err(error) = self.sender.send(signal_request::Message::PingReq(ping)) {
            // The writer is gone, so the reader is about to end and the room with it.
            tracing::debug!(%error, "could not ping the SFU");
            return;
        }
        self.last = Some((timestamp, now));
        self.silence.asked(now);
    }

    fn answered(&mut self, timestamp: i64) {
        if let Some((_, sent)) = self.last.take_if(|(last, _)| *last == timestamp) {
            self.round_trip = sent.elapsed();
            tracing::trace!(round_trip_ms = self.round_trip.as_millis(), "the SFU answered a ping");
        }
    }
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use livekit_protocol::SignalRequest;
    use tokio::sync::mpsc;

    struct Sfu {
        pings: Pings,
        silence: Arc<SignalSilence>,
        asked: mpsc::UnboundedReceiver<SignalRequest>,
        tell: mpsc::Sender<signal_response::Message>,
        told: SignalReceiver,
    }

    fn sfu(interval_s: i32) -> Sfu {
        let (sender, asked) = SignalSender::test_channel();
        let silence = Arc::new(SignalSilence::default());
        let (tell, told) = mpsc::channel(8);
        Sfu {
            pings: Pings::new(sender, interval_s, Arc::clone(&silence)),
            silence,
            asked,
            tell,
            told,
        }
    }

    impl Sfu {
        /// The room's loop for `time`, in which nothing comes for the room.
        async fn run(&mut self, time: Duration) {
            let next = self.pings.next(&mut self.told);
            assert!(tokio::time::timeout(time, next).await.is_err(), "a message for the room");
        }

        fn pings_sent(&mut self) -> Vec<livekit_protocol::Ping> {
            std::iter::from_fn(|| self.asked.try_recv().ok())
                .map(|request| match request.message {
                    Some(signal_request::Message::PingReq(ping)) => ping,
                    other => panic!("not a ping: {other:?}"),
                })
                .collect()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn it_pings_as_often_as_the_sfu_asks() {
        for (asked_for, sent) in [(2, 6), (5, 3), (0, 3), (-1, 3)] {
            let mut sfu = sfu(asked_for);
            sfu.run(Duration::from_millis(10_500)).await;
            assert_eq!(sfu.pings_sent().len(), sent, "every {asked_for} s");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn silence_counts_from_the_first_ping_without_an_answer() {
        let mut sfu = sfu(5);
        assert_eq!(sfu.silence.lasts(), Duration::ZERO);
        sfu.run(Duration::from_secs(12)).await;
        assert_eq!(sfu.silence.lasts(), Duration::from_secs(12));
        sfu.silence.heard();
        assert_eq!(sfu.silence.lasts(), Duration::ZERO);
        sfu.run(Duration::from_secs(4)).await;
        assert_eq!(sfu.silence.lasts(), Duration::from_secs(1), "asked again at 15 s");
    }

    #[tokio::test(start_paused = true)]
    async fn time_in_which_nothing_was_asked_is_not_silence() {
        let mut sfu = sfu(5);
        sfu.run(Duration::from_secs(1)).await;
        sfu.silence.heard();
        tokio::time::advance(Duration::from_secs(600)).await;
        assert_eq!(sfu.silence.lasts(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_stays_here_and_its_round_trip_goes_with_the_next_ping() {
        let mut sfu = sfu(5);
        sfu.run(Duration::from_millis(80)).await;
        let first = sfu.pings_sent();
        let [first] = first.as_slice() else {
            panic!("one ping at once: {first:?}");
        };
        assert_eq!(first.rtt, 0);
        let pong = livekit_protocol::Pong {
            last_ping_timestamp: first.timestamp,
            timestamp: 1,
        };
        sfu.tell
            .send(signal_response::Message::PongResp(pong))
            .await
            .expect("sent");
        sfu.run(Duration::from_secs(5)).await;
        let rtts: Vec<i64> = sfu.pings_sent().iter().map(|ping| ping.rtt).collect();
        assert_eq!(rtts, [80]);
    }

    #[tokio::test(start_paused = true)]
    async fn messages_for_the_room_pass_and_a_closed_socket_ends_it() {
        let Sfu {
            mut pings,
            tell,
            mut told,
            ..
        } = sfu(5);
        let message = signal_response::Message::Pong(3);
        tell.send(message.clone()).await.expect("sent");
        assert_eq!(pings.next(&mut told).await, Some(message));
        drop(tell);
        assert_eq!(pings.next(&mut told).await, None);
    }
}
