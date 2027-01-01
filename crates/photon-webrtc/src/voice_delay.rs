//! How long a remote voice has to wait for its late packets, from how late they come.
//!
//! Two things follow from it: how much sound waits to be played, which is the delay everyone
//! hears, and how long a packet that did not come is waited for before its place is filled in.

use std::time::{Duration, Instant};

/// How late packets are is counted in steps of this many milliseconds.
const STEP_MS: u16 = 10;
/// As many steps as are told apart. What is later than that is not waited for.
const STEPS: usize = 31;
/// The share of packets that may come too late, one in a hundred.
const TOO_LATE: f32 = 0.01;
/// What is left of a packet's weight after each that follows. At 50 a second, the last ten
/// seconds count.
const FADE: f32 = 0.998;
/// Packets on time that a track is credited with, so that one late one at the beginning does
/// not count for much.
const CREDIT: f32 = 100.0;
/// How long the fastest packet is remembered at least. The clocks of both ends drift apart,
/// and the way through the network changes.
const FASTEST_FOR: Duration = Duration::from_secs(5);
/// Later than this, and it is the sender's clock that jumped.
const JUMP_US: i64 = 2_000_000;

/// What has to wait besides the time a packet may be late: a packet's own sound, and what the
/// speaker takes at once.
const MARGIN: Duration = Duration::from_millis(40);
const SHALLOWEST: Duration = Duration::from_millis(60);
/// Of the sound that waits, what has to be left when a packet is given up.
const KEPT: Duration = Duration::from_millis(50);

/// How much sound a packet usually holds.
const A_PACKET: Duration = Duration::from_millis(20);
/// A resend comes this much later than the way there and back takes: a missing packet shows
/// when the next one comes.
const RESEND_TAKES: Duration = Duration::from_millis(35);
/// The way there and back until it was measured.
const USUAL_ROUND_TRIP: Duration = Duration::from_millis(80);
/// After this many packets that were waited for long enough, it shows whether it pays.
const TRIED_ENOUGH: f32 = 10.0;
/// What a packet counts that was lost alone, and another lost with others. The next one mostly
/// carries a copy of the last before it, so that waiting for it gains less.
const ALONE: f32 = 0.5;
const ITSELF: f32 = 1.0;
/// The share of them that has to come.
const PAYS: f32 = 0.3;

/// How late the packets of one track are.
#[derive(Debug, Clone)]
pub struct VoiceDelay {
    /// A packet's arrival and its time in the sender's clock, from which others are measured.
    first: Option<(Instant, u64)>,
    /// The least a packet took since `turned`, and in the time before that. In microseconds.
    fastest: [i64; 2],
    turned: Option<Instant>,
    /// The weight of the packets by how late they were.
    late: [f32; STEPS],
    round_trip: Duration,
    /// Missing packets that were waited for long enough, and how many of them came.
    waited_for: f32,
    came: f32,
}

impl Default for VoiceDelay {
    fn default() -> Self {
        let mut late = [0.0; STEPS];
        if let Some(on_time) = late.first_mut() {
            *on_time = CREDIT;
        }
        Self {
            first: None,
            fastest: [i64::MAX; 2],
            turned: None,
            late,
            round_trip: USUAL_ROUND_TRIP,
            waited_for: 0.0,
            came: 0.0,
        }
    }
}

impl VoiceDelay {
    /// A packet spoken at `time`, in samples of 48 kHz, arrived at `received`.
    pub fn arrived(&mut self, time: u64, received: Instant) {
        let &mut (first_received, first_time) = self.first.get_or_insert((received, time));
        let took = micros_from(first_received, received)
            .saturating_sub(spoken_micros_from(first_time, time));
        let turned = *self.turned.get_or_insert(received);
        if received.saturating_duration_since(turned) >= FASTEST_FOR {
            self.turned = Some(received);
            self.fastest = [took, self.fastest[0]];
        }
        self.fastest[0] = self.fastest[0].min(took);
        let fastest = self.fastest[0].min(self.fastest[1]);
        let late = took.saturating_sub(fastest);
        let jumped_ahead = self.fastest[1] != i64::MAX
            && self.fastest[1].saturating_sub(took) > JUMP_US;
        if late > JUMP_US || jumped_ahead {
            self.first = Some((received, time));
            self.fastest = [0, i64::MAX];
            self.turned = Some(received);
            return;
        }
        self.count(Duration::from_micros(u64::try_from(late).unwrap_or(0)), ITSELF);
    }

    /// `missing` packets were given up. While resends may come, the wait has to be long enough
    /// for one.
    pub fn gave_up(&mut self, missing: u8) {
        let resend = self.resend_late();
        if step_of(resend) >= STEPS {
            return;
        }
        let weight = if missing == 1 { ALONE } else { ITSELF };
        for _ in 0..missing {
            if self.waits_for(resend) {
                self.waited_for = self.waited_for.mul_add(0.95, 1.0);
                self.came *= 0.95;
            } else {
                // Tried again after some hundred more: the network may be another by then.
                self.waited_for *= 0.999;
            }
            if self.waiting_pays() {
                self.count(resend, weight);
            }
        }
    }

    /// A packet came `behind` the one that follows it, and in time. Only one that is as late as
    /// a resend counts as one: others took a slower way.
    pub fn came_after_all(&mut self, behind: Duration) {
        if behind.saturating_mul(4) < self.round_trip.saturating_mul(3) {
            return;
        }
        self.waited_for = self.waited_for.mul_add(0.95, 1.0);
        self.came = self.came.mul_add(0.95, 1.0);
    }

    /// The way to the server and back takes this long.
    pub const fn set_round_trip(&mut self, round_trip: Duration) {
        self.round_trip = round_trip;
    }

    /// How much sound should wait to be played.
    pub fn depth(&self) -> Duration {
        self.lateness().saturating_add(MARGIN).max(SHALLOWEST)
    }

    /// How long a missing packet is waited for, once one after it has come.
    pub fn hold(&self) -> Duration {
        self.depth().saturating_sub(KEPT)
    }

    const fn resend_late(&self) -> Duration {
        self.round_trip.saturating_add(RESEND_TAKES)
    }

    /// Whether a packet this late is still waited for. The wait begins with the next packet.
    fn waits_for(&self, late: Duration) -> bool {
        self.hold().saturating_add(A_PACKET) >= late
    }

    fn waiting_pays(&self) -> bool {
        self.waited_for < TRIED_ENOUGH || self.came >= PAYS * self.waited_for
    }

    fn count(&mut self, late: Duration, counts: f32) {
        for weight in &mut self.late {
            *weight *= FADE;
        }
        let step = step_of(late).min(STEPS.saturating_sub(1));
        if let Some(weight) = self.late.get_mut(step) {
            *weight += counts;
        }
    }

    /// What all but the latest of the packets are no later than.
    fn lateness(&self) -> Duration {
        let may_be_later = TOO_LATE * self.late.iter().sum::<f32>();
        let mut later = 0.0;
        let mut steps = STEPS;
        for weight in self.late.iter().rev() {
            later += weight;
            if later > may_be_later {
                break;
            }
            steps = steps.saturating_sub(1);
        }
        let steps = u32::try_from(steps).unwrap_or(0);
        Duration::from_millis(u64::from(STEP_MS)).saturating_mul(steps)
    }
}

fn step_of(late: Duration) -> usize {
    let step = late.as_millis().checked_div(u128::from(STEP_MS));
    step.and_then(|step| usize::try_from(step).ok()).unwrap_or(usize::MAX)
}

/// The microseconds from `first` to `then`, which may be before it.
fn micros_from(first: Instant, then: Instant) -> i64 {
    let after = then.saturating_duration_since(first).as_micros();
    let before = first.saturating_duration_since(then).as_micros();
    let signed = |micros| i64::try_from(micros).unwrap_or(i64::MAX);
    signed(after).saturating_sub(signed(before))
}

/// As [`micros_from`], of samples of 48 kHz.
fn spoken_micros_from(first: u64, then: u64) -> i64 {
    let apart = i64::try_from(then.abs_diff(first)).unwrap_or(i64::MAX);
    // 1,000,000 / 48,000.
    let micros = apart.saturating_mul(125).checked_div(6).unwrap_or(0);
    if then < first { micros.saturating_neg() } else { micros }
}

#[cfg(test)]
// A few fixed numbers of milliseconds, far from any overflow.
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Packets of 20 ms that come as late as `late` says of each.
    fn after(delay: &mut VoiceDelay, packets: std::ops::Range<u64>, late: impl Fn(u64) -> u64) {
        let (start, time) = match delay.first {
            Some((received, time)) => (received, time),
            None => (Instant::now(), 0),
        };
        for packet in packets {
            let received = start + ms(packet * 20 + late(packet));
            delay.arrived(time + packet * 960, received);
        }
    }

    #[test]
    fn a_good_network_waits_as_little_as_before() {
        let mut delay = VoiceDelay::default();
        assert_eq!((delay.depth(), delay.hold()), (ms(60), ms(10)));
        after(&mut delay, 0..3_000, |packet| packet % 9);
        assert_eq!((delay.depth(), delay.hold()), (ms(60), ms(10)));
    }

    #[test]
    fn late_packets_are_waited_for_and_forgotten_when_they_stop() {
        let mut delay = VoiceDelay::default();
        after(&mut delay, 0..500, |packet| (packet * 37) % 100);
        assert_eq!(delay.depth(), ms(140));
        after(&mut delay, 500..600, |_| 0);
        assert!(delay.depth() > ms(100), "not at once: {:?}", delay.depth());
        after(&mut delay, 600..4_000, |_| 0);
        assert_eq!(delay.depth(), ms(60));
    }

    #[test]
    fn a_single_late_packet_changes_nothing() {
        let mut delay = VoiceDelay::default();
        after(&mut delay, 0..600, |packet| if packet == 300 { 200 } else { 0 });
        assert_eq!(delay.depth(), ms(60));
    }

    #[test]
    fn nothing_waits_longer_than_there_is_a_use_in() {
        let mut delay = VoiceDelay::default();
        after(&mut delay, 0..500, |packet| packet % 50 * 30);
        assert_eq!(delay.depth(), ms(350));
    }

    /// The way through the network became longer, which is no reason to wait for anyone.
    #[test]
    fn a_longer_way_is_soon_the_usual_one() {
        let mut delay = VoiceDelay::default();
        after(&mut delay, 0..500, |_| 0);
        after(&mut delay, 500..4_000, |_| 150);
        assert_eq!(delay.depth(), ms(60));
    }

    #[test]
    fn clocks_that_drift_apart_are_followed() {
        let mut delay = VoiceDelay::default();
        // One in 2,000, which is more than any real clock.
        after(&mut delay, 0..20_000, |packet| packet / 100);
        assert_eq!(delay.depth(), ms(60));
    }

    #[test]
    fn a_senders_clock_that_jumps_does_not_count() {
        for (jump, back) in [(1_000_000, false), (1_000_000, true)] {
            let mut delay = VoiceDelay::default();
            let start = Instant::now();
            for packet in 0..1_000_u64 {
                let spoken = 2_000_000 + packet * 960;
                let time = match (packet < 500, back) {
                    (true, _) => spoken,
                    (false, true) => spoken - jump,
                    (false, false) => spoken + jump,
                };
                delay.arrived(time, start + ms(packet * 20));
            }
            assert_eq!(delay.depth(), ms(60), "{back}");
        }
    }

    /// Packets of which one in twenty is missing, and comes again if `resent`.
    fn with_losses(delay: &mut VoiceDelay, packets: std::ops::Range<u64>, resent: bool) {
        for packet in packets {
            if packet % 20 == 7 {
                if resent && delay.waits_for(delay.resend_late()) {
                    after(delay, packet..packet + 1, |_| 115);
                    delay.came_after_all(ms(90));
                } else {
                    delay.gave_up(1);
                }
            } else {
                after(delay, packet..packet + 1, |_| 0);
            }
        }
    }

    #[test]
    fn resends_are_waited_for_while_they_come() {
        let mut delay = VoiceDelay::default();
        with_losses(&mut delay, 0..3_000, true);
        assert!(delay.waits_for(ms(115)), "{:?}", delay.hold());
        assert!(delay.depth() <= ms(180), "{:?}", delay.depth());
        after(&mut delay, 3_000..6_000, |_| 0);
        assert_eq!(delay.depth(), ms(60), "nothing is lost any more");
    }

    #[test]
    fn a_server_that_never_resends_is_not_waited_for() {
        let mut delay = VoiceDelay::default();
        with_losses(&mut delay, 0..3_000, false);
        assert_eq!(delay.depth(), ms(60));
    }

    #[test]
    fn a_resend_that_takes_too_long_is_not_waited_for() {
        let mut delay = VoiceDelay::default();
        delay.set_round_trip(ms(300));
        with_losses(&mut delay, 0..1_000, true);
        assert_eq!(delay.depth(), ms(60));
    }

    #[test]
    fn a_rare_loss_is_filled_in_without_a_wait() {
        let mut delay = VoiceDelay::default();
        for packet in 0..3_000 {
            if packet % 100 == 7 {
                delay.gave_up(1);
            } else {
                after(&mut delay, packet..packet + 1, |_| 0);
            }
        }
        assert_eq!(delay.depth(), ms(60));
    }
}
