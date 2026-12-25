//! Several messages as one text ([`photon_api::chat_log`]).

use photon_api::EventId;
use photon_api::timeline::Attachment;
use photon_api::timeline::TimelineRow;

/// The rows of `rows`, oldest first, whose messages are in `picked`, as plain text.
#[must_use]
pub fn chat_log(rows: &[TimelineRow], picked: &[EventId]) -> String {
    let mut log = String::new();
    let mut day = None;
    let mut written = None;
    for row in rows {
        day = row.day.as_ref().or(day);
        let Some(event) = &row.event_id else {
            continue;
        };
        if !picked.contains(event) {
            continue;
        }
        if let Some(day) = day.filter(|day| written != Some(*day)) {
            if !log.is_empty() {
                log.push('\n');
            }
            log.push_str(day);
            log.push('\n');
            written = Some(day);
        }
        for part in ["[", &*row.time, "] ", &*row.sender, ": ", &*said(row), "\n"] {
            log.push_str(part);
        }
    }
    log
}

/// What the message says: its words, or what is attached to it.
fn said(row: &TimelineRow) -> String {
    let file = match &row.attachment {
        Some(
            Attachment::Audio { name, caption, .. }
            | Attachment::File { name, caption, .. }
            | Attachment::Video { name, caption, .. },
        ) => {
            let caption = caption.as_ref().map(|caption| format!(" {caption}"));
            return format!("[{name}]{}", caption.unwrap_or_default());
        }
        Some(
            Attachment::Image { name, .. }
            | Attachment::Sticker { name, .. }
            | Attachment::Voice { name, .. },
        ) => name,
        None => return row.body.to_string(),
    };
    if row.body.is_empty() || row.body == *file {
        format!("[{file}]")
    } else {
        format!("[{file}] {}", row.body)
    }
}
