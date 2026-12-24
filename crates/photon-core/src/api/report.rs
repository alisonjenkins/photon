//! [`ReportApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::report::ReportApi;
use photon_api::report::ReportState;
use photon_api::report::ReportVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::present::preview;

/// How much of the message the card shows, in characters.
const PREVIEW_CHARS: usize = 120;

impl<P: MessagesPort> ReportApi for Core<P> {
    fn reporting(&self) -> &Observable<Option<ReportVm>> {
        self.report.vm()
    }

    #[tracing::instrument(name = "report.open", skip_all, fields(%event))]
    fn open_report(&self, event: &EventId) -> bool {
        let timeline = self.timeline.vm().snapshot();
        let row = timeline
            .rows
            .iter()
            .find(|row| row.event_id.as_ref() == Some(event) && row.acts.report);
        let (Some(room), Some(row)) = (timeline.room.clone(), row) else {
            tracing::warn!("not a message that can be reported");
            return false;
        };
        let encrypted = self
            .rooms
            .with_encrypted(|rooms| rooms.encrypted.contains(room.as_str()));
        let card = ReportVm {
            event: event.clone(),
            sender: Arc::clone(&row.sender),
            preview: preview(&row.body, PREVIEW_CHARS).into(),
            encrypted,
            state: ReportState::NotAsked,
        };
        self.report.open(room, card);
        true
    }

    fn send_report(&self, _: &Session<SignedIn>, reason: &str) -> Option<BoxFuture<()>> {
        let (room, event) = self.report.begin()?;
        let reason = reason.trim();
        let reason = (!reason.is_empty()).then(|| reason.to_owned());
        let sending = self
            .port
            .report_message(room.to_string(), event.to_string(), reason);
        let shared = Arc::clone(&self.report);
        Some(Box::pin(
            async move {
                let answer = sending.await;
                match &answer {
                    Ok(()) => tracing::info!(%room, "message reported"),
                    Err(error) => tracing::warn!(%room, %error, "message not reported"),
                }
                shared.ended(&event, answer.is_ok());
            }
            .instrument(tracing::info_span!("report.send")),
        ))
    }

    fn close_report(&self) {
        self.report.close();
    }
}
