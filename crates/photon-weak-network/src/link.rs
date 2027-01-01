//! One direction of the simulated link: what becomes of each packet, and when it arrives.
//!
//! No clock and no I/O: the caller says what time it is. The model is a bottleneck with a
//! queue, then a wire that loses and delays. Packets never overtake each other, as on Wi-Fi
//! and phone data, where the radio link puts them back in order.

use std::time::Duration;

/// What a link is like for a while.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// The share of packets lost, 0 to 1.
    pub loss: f64,
    /// How many packets are lost in a row, on average. 1 for losses that come alone.
    pub burst: f64,
    /// The time one way.
    pub delay: Duration,
    /// A packet takes up to this much longer, evenly spread.
    pub jitter: Duration,
    /// What fits through. `None` for no limit.
    pub kbps: Option<u32>,
    /// How long a packet may wait for its turn before the queue is full and it is lost.
    pub queue: Duration,
    /// Nothing gets through.
    pub down: bool,
    /// UDP is blocked, as on some guest Wi-Fi.
    pub no_udp: bool,
}

impl Shape {
    /// A good connection.
    pub const GOOD: Self = Self {
        loss: 0.0,
        burst: 1.0,
        delay: Duration::from_millis(20),
        jitter: Duration::ZERO,
        kbps: None,
        queue: Duration::from_millis(500),
        down: false,
        no_udp: false,
    };
}

/// What becomes of a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Arrives {
        at: Duration,
        /// How long it waited behind others.
        queued: Duration,
    },
    /// Lost on the wire, blocked, or the link is down.
    Lost,
    /// The queue was full.
    Overflowed,
}

/// Counts of one direction.
#[derive(Debug, Clone, Default)]
pub struct Tally {
    pub packets: u64,
    pub bytes: u64,
    pub lost: u64,
    pub overflowed: u64,
    /// How long each packet that got through waited, in milliseconds.
    pub queued_ms: Vec<u32>,
}

/// One direction of a link.
#[derive(Debug)]
pub struct Link {
    shape: Shape,
    random: Random,
    /// In a run of losses.
    losing: bool,
    /// When the bottleneck is done with what it has.
    free_at: Duration,
    /// When the last packet arrives.
    last: Duration,
    tally: Tally,
}

impl Link {
    pub const fn new(shape: Shape, seed: u64) -> Self {
        Self {
            shape,
            random: Random(seed),
            losing: false,
            free_at: Duration::ZERO,
            last: Duration::ZERO,
            tally: Tally {
                packets: 0,
                bytes: 0,
                lost: 0,
                overflowed: 0,
                queued_ms: Vec::new(),
            },
        }
    }

    pub const fn set(&mut self, shape: Shape) {
        self.shape = shape;
    }

    /// What was counted since the last time.
    pub fn take_tally(&mut self) -> Tally {
        std::mem::take(&mut self.tally)
    }

    /// A packet of `bytes` enters at `now`.
    pub fn offer(&mut self, now: Duration, packet: &[u8]) -> Fate {
        let fate = self.fate(now, packet);
        self.tally.packets += 1;
        match fate {
            Fate::Arrives { queued, .. } => {
                self.tally.bytes += packet.len() as u64;
                self.tally.queued_ms.push(queued.as_millis() as u32);
            }
            Fate::Lost => self.tally.lost += 1,
            Fate::Overflowed => self.tally.overflowed += 1,
        }
        fate
    }

    fn fate(&mut self, now: Duration, packet: &[u8]) -> Fate {
        if self.shape.down || (self.shape.no_udp && is_udp(packet)) {
            return Fate::Lost;
        }
        let free_at = self.free_at.max(now);
        let queued = free_at - now;
        if self.shape.kbps.is_some() && queued > self.shape.queue {
            return Fate::Overflowed;
        }
        let takes = self.shape.kbps.map_or(Duration::ZERO, |kbps| {
            Duration::from_secs_f64(packet.len() as f64 * 8.0 / (f64::from(kbps) * 1000.0))
        });
        self.free_at = free_at + takes;
        // Lost after the bottleneck: a packet the radio loses still took its time there.
        if self.loses() {
            return Fate::Lost;
        }
        let late = self.shape.jitter.mul_f64(self.random.next());
        let at = (self.free_at + self.shape.delay + late).max(self.last);
        self.last = at;
        Fate::Arrives { at, queued }
    }

    /// Gilbert's model: runs of losses whose mean length is `burst`, and `loss` of all lost.
    fn loses(&mut self) -> bool {
        let Shape { loss, burst, .. } = self.shape;
        if loss <= 0.0 {
            self.losing = false;
            return false;
        }
        let ends = 1.0 / burst.max(1.0);
        let starts = (ends * loss / (1.0 - loss).max(0.001)).min(1.0);
        let roll = self.random.next();
        self.losing = if burst <= 1.0 {
            roll < loss
        } else if self.losing {
            roll >= ends
        } else {
            roll < starts
        };
        self.losing
    }
}

/// Whether an IP packet carries UDP. Neither family's extension headers are looked through.
fn is_udp(packet: &[u8]) -> bool {
    const UDP: u8 = 17;
    let protocol = match packet.first().map(|first| first >> 4) {
        Some(4) => packet.get(9),
        Some(6) => packet.get(6),
        _ => None,
    };
    protocol == Some(&UDP)
}

/// `SplitMix64`: the same seed loses the same packets, so two runs can be compared.
#[derive(Debug)]
struct Random(u64);

impl Random {
    /// The next number from 0 up to 1.
    const fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^= mixed >> 31;
        (mixed >> 11) as f64 / (1_u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn udp(len: usize) -> Vec<u8> {
        let mut packet = vec![0; len];
        packet[0] = 0x45;
        packet[9] = 17;
        packet
    }

    /// Sends a packet every 20 ms and says which were lost.
    fn losses(shape: Shape, packets: u64) -> Vec<bool> {
        let mut link = Link::new(shape, 7);
        (0..packets)
            .map(|n| link.offer(ms(n * 20), &udp(100)) == Fate::Lost)
            .collect()
    }

    #[test]
    fn a_good_link_only_delays() {
        let mut link = Link::new(Shape::GOOD, 1);
        let fate = link.offer(ms(5), &udp(1000));
        assert_eq!(
            fate,
            Fate::Arrives {
                at: ms(25),
                queued: Duration::ZERO
            }
        );
    }

    #[test]
    fn the_asked_share_is_lost_alone_or_in_runs() {
        for burst in [1.0, 4.0] {
            let shape = Shape {
                loss: 0.05,
                burst,
                ..Shape::GOOD
            };
            let lost = losses(shape, 100_000);
            let count = lost.iter().filter(|lost| **lost).count();
            let runs = lost.windows(2).filter(|pair| !pair[0] && pair[1]).count();
            assert!((4_500..=5_500).contains(&count), "{count} of 100000 lost");
            let run = count as f64 / runs as f64;
            assert!(
                (run - burst).abs() < burst * 0.1,
                "runs of {run}, not {burst}"
            );
        }
    }

    #[test]
    fn a_slow_link_queues_and_then_overflows() {
        let shape = Shape {
            kbps: Some(800),
            queue: ms(100),
            ..Shape::GOOD
        };
        let mut link = Link::new(shape, 1);
        // 1000 bytes take 10 ms at 800 kbit/s.
        let fates: Vec<_> = (0..20).map(|_| link.offer(ms(0), &udp(1000))).collect();
        assert_eq!(
            fates[1],
            Fate::Arrives {
                at: ms(40),
                queued: ms(10)
            }
        );
        assert!(matches!(fates[10], Fate::Arrives { .. }));
        assert_eq!(fates[11], Fate::Overflowed);
        assert_eq!(link.take_tally().overflowed, 9);
    }

    #[test]
    fn late_packets_do_not_overtake() {
        let shape = Shape {
            jitter: ms(100),
            ..Shape::GOOD
        };
        let mut link = Link::new(shape, 3);
        let mut last = Duration::ZERO;
        for n in 0..1000 {
            let Fate::Arrives { at, .. } = link.offer(ms(n * 5), &udp(100)) else {
                panic!("lost");
            };
            assert!(at >= last);
            last = at;
        }
    }

    #[test]
    fn blocked_udp_leaves_tcp_alone() {
        let shape = Shape {
            no_udp: true,
            ..Shape::GOOD
        };
        let mut link = Link::new(shape, 1);
        assert_eq!(link.offer(ms(0), &udp(100)), Fate::Lost);
        let mut tcp = udp(100);
        tcp[9] = 6;
        assert!(matches!(link.offer(ms(0), &tcp), Fate::Arrives { .. }));
    }

    #[test]
    fn nothing_passes_a_link_that_is_down() {
        let mut link = Link::new(
            Shape {
                down: true,
                ..Shape::GOOD
            },
            1,
        );
        assert_eq!(link.offer(ms(0), &udp(100)), Fate::Lost);
        link.set(Shape::GOOD);
        assert!(matches!(link.offer(ms(0), &udp(100)), Fate::Arrives { .. }));
    }
}
