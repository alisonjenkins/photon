//! What our own receiver reports say of each inbound track, by `mid`.

use std::collections::HashMap;

use crate::peer_connection::PeerConnectionInner;
use crate::peer_connection::ingress_link;
use crate::video_pipeline::LinkHealth;

/// The latest link health of every inbound track `pc` has reported on.
#[must_use]
pub fn inbound_links(pc: &PeerConnectionInner) -> HashMap<String, LinkHealth> {
    pc.ingress_stats
        .values()
        .map(|stats| (stats.mid.to_string(), ingress_link(pc, stats)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::inbound_links;
    use crate::peer_connection::create_peer_connection;
    use crate::video_pipeline::LinkHealth;
    use std::time::Instant;
    use str0m::media::Mid;
    use str0m::stats::MediaIngressStats;

    fn report(mid: Mid, loss: Option<f32>, jitter: u32) -> MediaIngressStats {
        MediaIngressStats {
            mid,
            rid: None,
            bytes: 0,
            packets: 0,
            firs: 0,
            plis: 0,
            nacks: 0,
            rtt: None,
            loss,
            jitter,
            timestamp: Instant::now(),
            remote: None,
        }
    }

    #[test]
    fn jitter_and_loss_are_in_the_tracks_own_units() {
        let (audio, video) = (Mid::from("0"), Mid::from("1"));
        let mut pc = create_peer_connection("links".to_owned());
        pc.audio_mid = Some(audio);
        pc.video_mid = Some(video);
        pc.ingress_stats
            .insert(audio, report(audio, Some(0.02), 480));
        pc.ingress_stats
            .insert(video, report(video, Some(0.5), 900));

        let links = inbound_links(&pc);

        let measured = |loss, jitter| LinkHealth {
            packet_loss_pct: Some(loss),
            rtt_ms: None,
            jitter_ms: Some(jitter),
        };
        assert_eq!(links.get("0"), Some(&measured(2.0, 10.0)));
        assert_eq!(links.get("1"), Some(&measured(50.0, 10.0)));
    }

    /// str0m starts jitter at zero and sets it with the loss, so a zero without a loss is a
    /// track nothing has been measured of.
    #[test]
    fn jitter_is_unknown_until_the_first_receiver_report() {
        let video = Mid::from("1");
        let mut pc = create_peer_connection("links".to_owned());
        pc.video_mid = Some(video);
        pc.ingress_stats.insert(video, report(video, None, 0));

        assert_eq!(inbound_links(&pc).get("1"), Some(&LinkHealth::default()));
    }
}
