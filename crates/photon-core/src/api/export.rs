//! [`ExportApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_util::future::Abortable;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::export::ExportApi;
use photon_api::export::ExportFailed;
use photon_api::export::ExportFormat;
use photon_api::export::ExportRange;
use photon_api::export::ExportState;
use photon_api::export::ExportVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_text::tr;
use photon_text::trn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;
use crate::export_file::Gathered;
use crate::export_file::file_name;
use crate::export_file::write;
use crate::runtime;
use crate::settings::sections::time::TimePrefs;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// The most messages one file holds, so that a long history cannot use up the memory.
const MOST: usize = 200_000;

impl<P: RoomsPort + Clone + Send + Sync + 'static> ExportApi for Core<P> {
    fn exporting(&self) -> &Observable<Option<ExportVm>> {
        self.export.vm()
    }

    fn open_export(&self, room: &RoomId) {
        let name = self.rooms.with_encrypted(|rooms| {
            let row = rooms.rows.iter().find(|row| row.id == *room);
            row.map_or_else(|| Arc::from(room.as_str()), |row| Arc::clone(&row.name))
        });
        self.export.open(room, name);
    }

    fn choose_export(&self, range: ExportRange, format: ExportFormat) {
        self.export.choose(range, format);
    }

    fn start_export(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (generation, card, stop) = self.export.start()?;
        let shared = Arc::clone(&self.export);
        let Some(folder) = self.media.downloads() else {
            shared.goes(generation, ExportState::Failed(ExportFailed::NoDownloads));
            return None;
        };
        let clock = self
            .settings
            .value::<TimePrefs>()
            .unwrap_or_default()
            .clock();
        let days = card.range.days();
        let since = days.map_or(0, |days| {
            runtime::unix_now_ms().saturating_sub(days.saturating_mul(DAY_MS))
        });
        let client = self.port.clone();
        let span = tracing::info_span!("export.chat", room = %card.room, range = ?card.range);
        let export = async move {
            let mut gathered = Gathered::default();
            let mut from = None;
            let mut full;
            loop {
                let read = client.chat_history(card.room.to_string(), from.clone()).await;
                let part = match read {
                    Ok(part) => part,
                    Err(error) => {
                        tracing::warn!(%error, "chat not exported");
                        shared.goes(generation, ExportState::Failed(ExportFailed::History));
                        return;
                    }
                };
                let covered = part.latest_ms.is_some_and(|at| at < since);
                for event in part.events {
                    if event.timestamp_ms >= since {
                        gathered.take(event);
                    }
                }
                shared.goes(generation, ExportState::Reading(gathered.count()));
                full = gathered.count() >= MOST;
                // A homeserver that points back at the same part would never end.
                if part.next.is_none() || part.next == from || covered || full {
                    break;
                }
                from = part.next;
            }
            let messages = gathered.finish();
            let count = messages.len();
            if count == 0 {
                shared.goes(generation, ExportState::Failed(ExportFailed::Empty));
                return;
            }
            let written = crate::media::off_thread(move || -> std::io::Result<_> {
                let bytes = write(card.format, &card.name, &messages, &clock)?;
                let name = file_name(card.format, &card.name);
                crate::saved_file::write_private(&folder, &name, &bytes)
            })
            .await;
            let ended = match written {
                Some(Ok(path)) => {
                    tracing::info!(count, "chat exported");
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let mut line = trn!(
                        count,
                        "Saved 1 message to {name} in Downloads.",
                        "Saved {n} messages to {name} in Downloads.",
                        name = name
                    );
                    if full {
                        line.push(' ');
                        line.push_str(tr!("Older ones did not fit."));
                    }
                    ExportState::Done(line.into())
                }
                failed => {
                    let cause = failed.and_then(Result::err);
                    tracing::warn!(?cause, "exported chat not written");
                    ExportState::Failed(ExportFailed::Write)
                }
            };
            shared.goes(generation, ended);
        };
        Some(Box::pin(async move {
            if Abortable::new(export.instrument(span), stop).await.is_err() {
                tracing::info!("chat export stopped");
            }
        }))
    }

    fn close_export(&self) {
        self.export.close();
    }
}
