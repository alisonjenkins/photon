//! What the call is about, in iced (spec 021 B34).

mod support;

use std::sync::Arc;

use photon_core::FakeCallCommand;
use photon_core::call::participants::{CallMemberSource, SyncParticipants};
use photon_core::call::presence_feed::{PresenceFeed, RoomParticipants};
use photon_iced::call_topic::CallTopicMsg;
use photon_iced::call_topic::SET_TOPIC;
use photon_iced::shell::Message;
use photon_platform::BoxFuture;
use photon_platform::call_media::ParticipantId;
use serde_json::json;
use support::{call_offers, click, client, pick_in_call, room, send, settle_hides, settle_shows, shell_with_port, shows};

#[test]
fn the_topic_is_written_beside_the_calls_line_and_taken_away_when_emptied() {
    let (mut shell, port) =
        shell_with_port(client().with_room(room("!general:example.org", "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    assert!(!shows(&shell, "Call options"), "no call is up");
    click(&mut shell, "Video call");
    pick_in_call(&mut shell, SET_TOPIC);
    let typed = |text: &str| Message::CallTopic(CallTopicMsg::Typed(text.to_owned()));
    send(&mut shell, typed("Raid night"));
    click(&mut shell, "Save topic");
    settle_shows(&mut shell, "Raid night");
    assert!(!shows(&shell, "Save topic"), "the field closed");

    click(&mut shell, "Raid night");
    send(&mut shell, typed("Something else"));
    click(&mut shell, "Cancel");
    assert!(shows(&shell, "Raid night"));

    click(&mut shell, "Raid night");
    send(&mut shell, typed(""));
    click(&mut shell, "Save topic");
    settle_hides(&mut shell, "Raid night");
    assert!(call_offers(&mut shell, SET_TOPIC));

    let said: Vec<_> = port
        .call_commands()
        .into_iter()
        .filter(|command| matches!(command, FakeCallCommand::Topic(_)))
        .collect();
    let topic = |text: &str| FakeCallCommand::Topic(text.to_owned());
    assert_eq!(said, [topic("Raid night"), topic("")]);
}

/// The call of every room: Amy is in it, and wrote what it is about.
struct RaidNight;

impl PresenceFeed for RaidNight {
    fn watch(&self, _room_id: &str) -> Result<RoomParticipants, String> {
        Ok(SyncParticipants {
            source: Box::new(Self),
            own: ParticipantId {
                user_id: "@me:example.org".to_owned(),
                device_id: "MINE".to_owned(),
            },
        })
    }
}

impl CallMemberSource for RaidNight {
    fn events(&self) -> BoxFuture<'_, Result<Vec<serde_json::Value>, String>> {
        let amy = "@amy:example.org";
        let member = json!({
            "type": "org.matrix.msc3401.call.member",
            "state_key": "_@amy:example.org_AMYS_m.call",
            "sender": amy,
            "origin_server_ts": photon_core::runtime::unix_now_ms(),
            "content": {
                "application": "m.call",
                "call_id": "",
                "scope": "m.room",
                "device_id": "AMYS",
                "expires": 14_400_000,
                "focus_active": { "type": "livekit", "focus_selection": "oldest_membership" },
                "foci_preferred": [{
                    "type": "livekit",
                    "livekit_service_url": "https://sfu.example.org",
                    "livekit_alias": "!general:example.org",
                }],
                "com.alisonjenkins.photon.call_topic": { "text": "Raid night", "at": 1 },
            },
        });
        Box::pin(async move { Ok(vec![member]) })
    }

    fn changed(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { false })
    }
}

#[test]
fn what_a_call_is_about_shows_before_it_is_joined() {
    let general = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: "@amy:example.org".to_owned(),
            display_name: Some("Amy".to_owned()),
            avatar: None,
        }],
        ..room("!general:example.org", "General")
    };
    let (mut shell, _port) = shell_with_port(client().with_room(general, Vec::new()));
    shell.core().calls().watch_presence(Arc::new(RaidNight));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "In the call here: Amy");
    settle_shows(&mut shell, "The call is about: Raid night");
}
