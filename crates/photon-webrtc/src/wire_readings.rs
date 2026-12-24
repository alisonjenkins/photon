//! What the wire says of each inbound track now: its link, and how fast it arrives.

use std::collections::HashMap;
use std::time::Duration;
use std::time::Instant;

use str0m::media::Mid;
use str0m::stats::MediaIngressStats;
use str0m::stats::PeerStats;

use crate::inbound_links::inbound_links;
use crate::peer_connection::PeerConnectionInner;
use crate::video_pipeline::LinkHealth;

/// How old a report may be and still speak for now. str0m makes one about every second.
const FRESH: Duration = Duration::from_secs(5);

/// One inbound track, as its latest report has it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WireReading {
    pub link: LinkHealth,
    /// The track's own round trip, else the connection's.
    pub round_trip: Option<Duration>,
    pub kbps: Option<u32>,
}

/// How fast each inbound track arrives, worked out from one report to the next.
#[derive(Debug, Default)]
pub struct IngressRates {
    kbps: HashMap<Mid, u32>,
}

impl IngressRates {
    /// Learn from the report `now`, given the one `before` it for the same track.
    pub fn note(&mut self, before: Option<&MediaIngressStats>, now: &MediaIngressStats) {
        match before.and_then(|before| kbps_between(before, now)) {
            Some(rate) => self.kbps.insert(now.mid, rate),
            None => self.kbps.remove(&now.mid),
        };
    }
}

/// `None` when the count went back, as it does when a new track takes over the `mid`.
fn kbps_between(before: &MediaIngressStats, now: &MediaIngressStats) -> Option<u32> {
    let bits = u128::from(now.bytes.checked_sub(before.bytes)?).checked_mul(8)?;
    let elapsed = now.timestamp.checked_duration_since(before.timestamp)?;
    // Bits per millisecond are kilobits per second.
    u32::try_from(bits.checked_div(elapsed.as_millis())?).ok()
}

/// The round trip of the whole connection. The STUN checks measure it even where we send no
/// media, which is always so on the connection we receive on.
fn connection_round_trip(stats: &PeerStats) -> Option<Duration> {
    stats
        .selected_candidate_pair
        .as_ref()
        .and_then(|pair| pair.current_round_trip_time)
        .or(stats.rtt)
}

/// Every inbound track `pc` has a fresh report of, by `mid`.
#[must_use]
pub fn wire_readings(pc: &PeerConnectionInner, now: Instant) -> HashMap<String, WireReading> {
    let fresh = |at: Instant| now.saturating_duration_since(at) <= FRESH;
    let connection = pc
        .peer_stats
        .as_ref()
        .filter(|stats| fresh(stats.timestamp))
        .and_then(connection_round_trip);
    let links = inbound_links(pc);
    pc.ingress_stats
        .values()
        .filter(|stats| fresh(stats.timestamp))
        .map(|stats| {
            let mid = stats.mid.to_string();
            let reading = WireReading {
                link: links.get(&mid).copied().unwrap_or_default(),
                round_trip: stats.rtt.or(connection),
                kbps: pc.ingress_rates.kbps.get(&stats.mid).copied(),
            };
            (mid, reading)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::FRESH;
    use super::wire_readings;
    use crate::peer_connection::PeerConnectionInner;
    use crate::peer_connection::create_peer_connection;
    use crate::peer_connection::note_ingress_report;
    use std::net::Ipv4Addr;
    use std::net::SocketAddr;
    use std::time::Duration;
    use std::time::Instant;
    use str0m::media::Mid;
    use str0m::net::Protocol;
    use str0m::stats::CandidatePairStats;
    use str0m::stats::CandidateStats;
    use str0m::stats::MediaIngressStats;
    use str0m::stats::PeerStats;

    fn hear(pc: &mut PeerConnectionInner, bytes: u64, at: Instant, rtt: Option<Duration>) {
        note_ingress_report(
            pc,
            MediaIngressStats {
                mid: Mid::from("0"),
                rid: None,
                bytes,
                packets: 0,
                firs: 0,
                plis: 0,
                nacks: 0,
                rtt,
                loss: None,
                jitter: 0,
                timestamp: at,
                remote: None,
            },
        );
    }

    fn connection(at: Instant, rtt: Option<Duration>, stun: Option<Duration>) -> PeerStats {
        let end = || CandidateStats {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
        };
        PeerStats {
            peer_bytes_rx: 0,
            peer_bytes_tx: 0,
            bytes_rx: 0,
            bytes_tx: 0,
            timestamp: at,
            bwe_tx: None,
            egress_loss_fraction: None,
            ingress_loss_fraction: None,
            rtt,
            selected_candidate_pair: Some(CandidatePairStats {
                protocol: Protocol::Udp,
                local: end(),
                remote: end(),
                current_round_trip_time: stun,
                total_round_trip_time: Duration::ZERO,
                responses_received: 0,
            }),
        }
    }

    fn kbps(pc: &PeerConnectionInner, now: Instant) -> Option<u32> {
        wire_readings(pc, now).get("0").expect("a reading").kbps
    }

    #[test]
    fn the_rate_follows_the_reports_own_times() {
        let mut pc = create_peer_connection("rates".to_owned());
        let start = Instant::now();
        hear(&mut pc, 1_000, start, None);
        assert_eq!(kbps(&pc, start), None, "one report has no rate");

        let later = start + Duration::from_secs(2);
        hear(&mut pc, 251_000, later, None);
        assert_eq!(kbps(&pc, later), Some(1_000));

        let silent = later + Duration::from_secs(1);
        hear(&mut pc, 251_000, silent, None);
        assert_eq!(kbps(&pc, silent), Some(0));
    }

    #[test]
    fn a_count_that_went_back_is_a_new_track_with_no_rate_yet() {
        let mut pc = create_peer_connection("rates".to_owned());
        let start = Instant::now();
        hear(&mut pc, 0, start, None);
        let later = start + Duration::from_secs(1);
        hear(&mut pc, 125_000, later, None);
        let reused = later + Duration::from_secs(1);
        hear(&mut pc, 500, reused, None);
        assert_eq!(kbps(&pc, reused), None);
    }

    #[test]
    fn a_track_whose_reports_stopped_has_no_reading() {
        let mut pc = create_peer_connection("rates".to_owned());
        let start = Instant::now();
        hear(&mut pc, 0, start, None);
        assert!(wire_readings(&pc, start + FRESH).contains_key("0"));
        assert!(wire_readings(&pc, start + FRESH * 2).is_empty());
    }

    #[test]
    fn the_round_trip_falls_back_from_the_track_to_the_connection() {
        let ms = Duration::from_millis;
        let mut pc = create_peer_connection("round-trip".to_owned());
        let now = Instant::now();
        let round_trip = |pc: &PeerConnectionInner| {
            wire_readings(pc, now)
                .get("0")
                .expect("a reading")
                .round_trip
        };

        hear(&mut pc, 0, now, None);
        assert_eq!(round_trip(&pc), None);
        pc.peer_stats = Some(connection(now, Some(ms(40)), None));
        assert_eq!(round_trip(&pc), Some(ms(40)));
        pc.peer_stats = Some(connection(now, Some(ms(40)), Some(ms(30))));
        assert_eq!(round_trip(&pc), Some(ms(30)));
        hear(&mut pc, 0, now, Some(ms(20)));
        assert_eq!(round_trip(&pc), Some(ms(20)));
    }
}
