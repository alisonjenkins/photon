//! What others said in the open room since it was last asked, for a screen reader to say.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::timeline::RowKind;
use photon_api::timeline::TimelineRow;
use photon_api::timeline::TimelineVm;
use photon_text::trn;

use crate::read_aloud::words;

/// The most messages said one by one. More came in while the network was away, or belong to a
/// busy room, and are only counted.
const MOST: usize = 3;

/// The open room and its newest row when it was last asked.
#[derive(Debug, Default)]
pub struct NewlySaid(Mutex<Option<(RoomId, Arc<str>)>>);

impl NewlySaid {
    /// What came in below the newest row of the time before, as it is read aloud: who wrote it
    /// and what. Nothing for a room that was not open then, or while an older part of the room
    /// is on show. What `me` wrote is left out.
    pub fn take(&self, timeline: &TimelineVm, me: Option<&UserId>) -> Vec<String> {
        let mut newest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let now = timeline
            .room
            .clone()
            .filter(|_| timeline.past.is_none())
            .zip(timeline.rows.last().map(|row| Arc::clone(&row.id)));
        let before = std::mem::replace(&mut *newest, now.clone());
        drop(newest);
        let (Some((room, _)), Some((last_room, last))) = (now, before) else {
            return Vec::new();
        };
        if room != last_room {
            return Vec::new();
        }
        // The rows are looked through from the newest, so a wake with nothing new costs little.
        // A row that is gone says nothing of what came after it.
        let Some(at) = timeline.rows.iter().rposition(|row| row.id == last) else {
            return Vec::new();
        };
        let new: Vec<&TimelineRow> = timeline
            .rows
            .iter()
            .skip(at.saturating_add(1))
            .filter(|row| matches!(row.kind, RowKind::Message) && Some(&row.sender_id) != me)
            .collect();
        if new.len() > MOST {
            return vec![trn!(new.len(), "One new message", "{n} new messages")];
        }
        new.into_iter().map(words).collect()
    }
}
