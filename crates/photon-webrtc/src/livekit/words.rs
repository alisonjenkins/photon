//! Short messages to everybody in the room, over the SFU's data channel.
//!
//! `LiveKit` hands what is written to the publisher connection's `_reliable` channel on to
//! everybody else's subscriber connection. Other clients use the same channel for messages of
//! their own, so ours carry a topic, and what has another one is not for us.

use photon_platform::call_media::WordsHeard;
use livekit_protocol::DataPacket;
use livekit_protocol::UserPacket;
use livekit_protocol::data_packet::Value;
use prost::Message as _;

use super::room::LiveKitRoom;
use crate::peer_connection::DataChannelInfo;
use crate::peer_connection::write_data_channel;

/// The channel `LiveKit` reads data that must arrive from.
const LABEL: &str = "_reliable";
/// Tells our messages from those of other clients.
const TOPIC: &str = photon_types::extension_name!("words");
/// The longest message taken in, with room to spare over what `LiveKit` lets through.
const LONGEST: usize = 64 * 1024;

/// The channel as an offer has it.
pub(super) fn channel() -> DataChannelInfo {
    DataChannelInfo {
        label: LABEL.to_owned(),
        ordered: true,
        max_retransmits: None,
        max_packet_life_time: None,
        protocol: String::new(),
    }
}

fn packed(words: &[u8]) -> Vec<u8> {
    DataPacket {
        value: Some(Value::User(UserPacket {
            payload: words.to_vec(),
            topic: Some(TOPIC.to_owned()),
            ..UserPacket::default()
        })),
        ..DataPacket::default()
    }
    .encode_to_vec()
}

fn unpacked(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > LONGEST {
        return None;
    }
    match DataPacket::decode(data).ok()?.value? {
        Value::User(packet) if packet.topic.as_deref() == Some(TOPIC) => Some(packet.payload),
        _ => None,
    }
}

impl LiveKitRoom {
    /// Sends `words` to everybody else in the room. `false` when they were not: nothing was
    /// published yet, so there is no connection to send on, or it has no room for them.
    #[must_use]
    pub fn send_words(&self, words: &[u8]) -> bool {
        let publisher = self.publisher_connection();
        let Ok(mut pc) = publisher.lock() else {
            return false;
        };
        match write_data_channel(&mut pc, LABEL, true, &packed(words)) {
            Ok(sent) => sent,
            Err(error) => {
                tracing::debug!(%error, "words were not sent");
                false
            }
        }
    }

    /// Calls `heard` with what others send so, from now on. It must not block.
    pub fn hear_words(&self, heard: WordsHeard) {
        if let Ok(mut pc) = self.subscriber_connection().lock() {
            pc.data_heard = Some(Box::new(move |data| {
                if let Some(words) = unpacked(data) {
                    heard(words);
                }
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_words_come_out_as_they_went_in_and_others_are_left_alone() {
        assert_eq!(unpacked(&packed(b"a key")), Some(b"a key".to_vec()));
        assert_eq!(unpacked(b"not a packet"), None);
        assert_eq!(unpacked(&packed(&vec![0; LONGEST])), None);
        let theirs = DataPacket {
            value: Some(Value::User(UserPacket {
                payload: b"hello".to_vec(),
                topic: Some("chat".to_owned()),
                ..UserPacket::default()
            })),
            ..DataPacket::default()
        };
        assert_eq!(unpacked(&theirs.encode_to_vec()), None);
    }
}
