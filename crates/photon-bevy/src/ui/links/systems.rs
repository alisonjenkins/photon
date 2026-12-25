//! The systems behind [`super::LinksPlugin`].

use std::sync::Arc;

use bevy::prelude::*;
use photon_client::{EventRef, ItemBody};
use photon_api::links::{LinkGo, LinksApi, PermalinkFailed};
use photon_api::{EventId, RoomId};

use super::{
    CopyLinkRequested, JUMP_PAGES, JumpTarget, LinkClipboard, LinkOpener, OpenLinkRequested,
};
use crate::client_bridge::{
    ClientHandle, CloseThreadRequested, HistoryState, LoadOlderRequested, OpenRoomRequested,
    RoomOpenState, ThreadState, TimelineState,
};
use crate::runtime::{AsyncBridge, Reply};
use crate::ui::files::FileNotice;

fn open_room_id(open: &RoomOpenState) -> Option<&str> {
    match open {
        RoomOpenState::Open(room) => Some(&room.room_id),
        RoomOpenState::Opening { room_id } => Some(room_id),
        _ => None,
    }
}

/// Opens each pressed link where the core says it goes: a room or message this account is in
/// inside Photon, anything else safe outside it. Unsafe links are dropped.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
#[tracing::instrument(name = "links.open", skip_all)]
pub(super) fn open_links(
    mut requests: MessageReader<OpenLinkRequested>,
    client: Option<Res<ClientHandle>>,
    open: Res<RoomOpenState>,
    thread: Res<ThreadState>,
    opener: Res<LinkOpener>,
    mut jump: ResMut<JumpTarget>,
    mut open_rooms: MessageWriter<OpenRoomRequested>,
    mut close_threads: MessageWriter<CloseThreadRequested>,
) {
    let Some(client) = client else {
        return;
    };
    for request in requests.read() {
        let (room, event) = match client.core().classify_link(&request.href) {
            // The VR GUI does not write bots' commands.
            None | Some(LinkGo::Write(_)) => continue,
            // The VR GUI has no join card; the browser shows the room.
            Some(LinkGo::Outside(href) | LinkGo::Join(href)) => {
                open_outside(&opener, &href);
                continue;
            }
            // Nor does it find someone's card without a room they are in.
            Some(LinkGo::Person(_)) => {
                open_outside(&opener, &request.href);
                continue;
            }
            Some(LinkGo::Room { room, event }) => (room, event),
            Some(LinkGo::Call(room)) => (room, None),
        };
        if open_room_id(&open) != Some(room.as_str()) {
            open_rooms.write(OpenRoomRequested {
                room_id: room.as_str().to_owned(),
            });
        }
        if thread.open.is_some() {
            close_threads.write(CloseThreadRequested);
        }
        *jump = JumpTarget {
            sought: event.map(|event| (room.as_str().to_owned(), event.as_str().to_owned())),
            pages_left: JUMP_PAGES,
            found: false,
        };
    }
}

fn open_outside(opener: &LinkOpener, href: &str) {
    if let Err(error) = (opener.0)(href) {
        tracing::warn!(%error, "link not opened");
    }
}

/// Puts a permalink to each asked-for message of the open room on the clipboard.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "links.copy", skip_all)]
pub(super) fn copy_links(
    mut requests: MessageReader<CopyLinkRequested>,
    open: Res<RoomOpenState>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
    mut links: ResMut<LinksToCopy>,
) {
    for request in requests.read() {
        let RoomOpenState::Open(room) = &*open else {
            continue;
        };
        let link = client.core().copy_permalink(
            &RoomId::new(room.room_id.as_str()),
            &EventId::new(request.event_id.as_str()),
        );
        links.0.push(bridge.request(link));
    }
}

/// Permalinks asked for and not made yet, oldest first.
#[derive(Resource, Default)]
pub(super) struct LinksToCopy(Vec<Reply<Result<Arc<str>, PermalinkFailed>>>);

/// Puts each permalink made on the clipboard and says how the copy went.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn copy_answered_links(
    mut links: ResMut<LinksToCopy>,
    clipboard: Res<LinkClipboard>,
    mut system_clipboard: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut notice: Option<ResMut<FileNotice>>,
    time: Res<Time>,
) {
    if links.0.is_empty() {
        return;
    }
    let mut answered = Vec::new();
    links.0.retain_mut(|reply| match reply.try_take() {
        Ok(None) => true,
        Ok(Some(result)) => {
            answered.push(result);
            false
        }
        Err(_) => {
            tracing::warn!("permalink request dropped before it finished");
            false
        }
    });
    let now = time.elapsed_secs_f64();
    for result in answered {
        let said = match result {
            Ok(link) => match (clipboard.0)(system_clipboard.as_deref_mut(), &link) {
                Ok(()) => ("Link to the message copied.".to_owned(), false),
                Err(error) => {
                    tracing::warn!(%error, "link not copied");
                    ("Couldn't copy the link.".to_owned(), true)
                }
            },
            Err(error) => {
                tracing::warn!(%error, "permalink not made");
                (format!("Couldn't copy the link: {error}"), true)
            }
        };
        if let Some(notice) = notice.as_deref_mut() {
            notice.show(said.0, said.1, now);
        }
    }
}

/// Looks for the linked message in its room's timeline, loading older pages until it shows
/// up, the room's start is reached, or [`JUMP_PAGES`] pages have been asked for.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn seek_jump(
    timeline: Res<TimelineState>,
    history: Res<HistoryState>,
    mut jump: ResMut<JumpTarget>,
    mut older: MessageWriter<LoadOlderRequested>,
) {
    let Some((room_id, event_id)) = jump.sought.clone() else {
        return;
    };
    if jump.found
        || timeline.room_id.as_deref() != Some(room_id.as_str())
        || timeline.items.is_empty()
    {
        return;
    }
    let has_it = timeline.items.iter().any(|item| {
        matches!(&item.body, ItemBody::Event(event)
            if matches!(&event.event_ref, EventRef::Remote { event_id: id } if *id == event_id))
    });
    if has_it {
        jump.found = true;
        return;
    }
    // Wait for the room's history to be the one sought, and for any page in flight.
    if history.room_id.as_deref() != Some(room_id.as_str()) || history.loading {
        return;
    }
    if history.reached_start || history.error.is_some() || jump.pages_left == 0 {
        tracing::info!("linked message not found");
        jump.sought = None;
        return;
    }
    jump.pages_left = jump.pages_left.saturating_sub(1);
    older.write(LoadOlderRequested { room_id });
}
