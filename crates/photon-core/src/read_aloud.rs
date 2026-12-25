//! Reading a message aloud, served through `ReadAloudApi`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::read_aloud::{ReadAloudFailure, ReadAloudVm};
use photon_api::timeline::TimelineRow;
use photon_api::{EventId, Observable};
use photon_platform::speech::{Speech, SpeechError};

use crate::request_ui_wake;

/// The most of one message that is read, in characters: some ten minutes.
const LONGEST: usize = 8_000;

/// What stands for a web address, which nobody can follow when it is read out.
const LINK: &str = "link";

/// What is being read, and the voice.
pub struct ReadAloudShared {
    vm: Observable<ReadAloudVm>,
    voice: Mutex<Voice>,
}

#[derive(Default)]
struct Voice {
    speech: Option<Arc<dyn Speech>>,
    /// Bumped by each reading and each stop, so the end of an older one is dropped.
    turn: u64,
}

impl std::fmt::Debug for ReadAloudShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadAloudShared")
            .field("vm", &self.vm.snapshot())
            .finish_non_exhaustive()
    }
}

impl ReadAloudShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(ReadAloudVm::default(), request_ui_wake),
            voice: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<ReadAloudVm> {
        &self.vm
    }

    fn voice(&self) -> MutexGuard<'_, Voice> {
        self.voice.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Read with `speech` from now on.
    pub fn use_speech(&self, speech: Arc<dyn Speech>) {
        self.voice().speech = Some(speech);
        self.show(None, None);
    }

    fn show(&self, reading: Option<EventId>, failure: Option<ReadAloudFailure>) {
        let offered = self.voice().speech.is_some();
        let vm = ReadAloudVm {
            offered,
            reading,
            failure,
        };
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }

    /// Read `row`, in place of what is being read.
    pub fn read(self: &Arc<Self>, event: EventId, row: &TimelineRow) {
        let mut voice = self.voice();
        let Some(speech) = voice.speech.clone() else {
            return;
        };
        voice.turn = voice.turn.wrapping_add(1);
        let turn = voice.turn;
        drop(voice);
        self.show(Some(event), None);
        let shared = Arc::clone(self);
        speech.say(
            words(row),
            Box::new(move |how| shared.ended(turn, how)),
        );
    }

    fn ended(&self, turn: u64, how: Result<(), SpeechError>) {
        if self.voice().turn != turn {
            return;
        }
        let failure = how.err().map(|error| match error {
            SpeechError::NoService => ReadAloudFailure::NoService,
            SpeechError::Failed => ReadAloudFailure::Failed,
        });
        self.show(None, failure);
    }

    /// Stop reading, and put a failure away.
    pub fn stop(&self) {
        let mut voice = self.voice();
        voice.turn = voice.turn.wrapping_add(1);
        let speech = voice.speech.clone();
        drop(voice);
        if self.vm.snapshot().reading.is_some()
            && let Some(speech) = speech
        {
            speech.stop();
        }
        self.show(None, None);
    }
}

/// What is read of `row`: who wrote it, then what they wrote.
fn words(row: &TimelineRow) -> String {
    let mut said = format!("{}: ", row.sender);
    let mut from = 0;
    for link in &*row.links {
        let (Some(before), Some(shown)) =
            (row.body.get(from..link.start), row.body.get(link.start..link.end))
        else {
            break;
        };
        said.push_str(before);
        said.push_str(if shown.contains("://") { LINK } else { shown });
        from = link.end;
    }
    said.push_str(row.body.get(from..).unwrap_or_default());
    if let Some((end, _)) = said.char_indices().nth(LONGEST) {
        said.truncate(end);
    }
    said
}
