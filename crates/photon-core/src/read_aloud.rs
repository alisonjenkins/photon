//! Reading a message aloud, served through `ReadAloudApi`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::formatted::{Block, TextRun};
use photon_api::read_aloud::{ReadAloudFailure, ReadAloudVm};
use photon_api::timeline::TimelineRow;
use photon_api::{EventId, Observable};
use photon_platform::speech::{Speech, SpeechError};
use photon_text::tr;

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

/// What is read of `row`: who wrote it, then what they wrote, as it shows.
pub fn words(row: &TimelineRow) -> String {
    said_of(row, Spoilers::Open)
}

/// What is said of `row` by itself as it comes in, when nobody has opened its spoilers yet.
pub fn words_unopened(row: &TimelineRow) -> String {
    said_of(row, Spoilers::Closed)
}

/// `blocks` as text to read before anyone has opened its spoilers, links as they stand.
pub fn written_unopened(blocks: &[Block]) -> String {
    let mut text = String::new();
    say_blocks(blocks, Spoilers::ClosedInWriting, &mut text);
    text
}

/// Whether what spoilers hide is said.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spoilers {
    Open,
    Closed,
    /// Hidden, in text that is not spoken: a link can stay as it is.
    ClosedInWriting,
}

fn said_of(row: &TimelineRow, spoilers: Spoilers) -> String {
    let mut said = format!("{}: ", row.sender);
    match &row.formatted {
        // The sender can make the plain body say something else.
        Some(formatted) => say_blocks(&formatted.blocks, spoilers, &mut said),
        None => say_body(row, &mut said),
    }
    if let Some((end, _)) = said.char_indices().nth(LONGEST) {
        said.truncate(end);
    }
    said
}

fn say_body(row: &TimelineRow, said: &mut String) {
    let mut from = 0;
    for link in &*row.links {
        let (Some(before), Some(shown)) =
            (row.body.get(from..link.start), row.body.get(link.start..link.end))
        else {
            break;
        };
        said.push_str(before);
        said.push_str(link_words(shown));
        from = link.end;
    }
    said.push_str(row.body.get(from..).unwrap_or_default());
}

/// What is said for a link that shows as `shown`.
fn link_words(shown: &str) -> &str {
    if shown.contains("://") { LINK } else { shown }
}

/// Each block on a line of its own, which the voice pauses at.
fn say_blocks(blocks: &[Block], spoilers: Spoilers, said: &mut String) {
    for block in blocks {
        match block {
            Block::Paragraph(text) | Block::Heading { text, .. } => say_runs(text, spoilers, said),
            Block::Code(code) => said.push_str(&code.code),
            Block::Quote(quoted) => say_blocks(quoted, spoilers, said),
            Block::List { items, .. } => items.iter().for_each(|item| say_blocks(item, spoilers, said)),
            Block::Rule => {}
            Block::Table(table) => {
                for cell in table.rows.iter().flat_map(|row| row.iter()) {
                    say_runs(cell, spoilers, said);
                    said.push('\n');
                }
            }
        }
        said.push('\n');
    }
}

fn say_runs(runs: &[TextRun], spoilers: Spoilers, said: &mut String) {
    // The closed spoiler the last run was in, whose other runs add nothing.
    let mut closed = None;
    for run in runs {
        if let Some(spoiler) = run.spoiler.as_ref().filter(|_| spoilers != Spoilers::Open) {
            if closed.replace(spoiler.index) != Some(spoiler.index) {
                said.push_str(tr!("Spoiler"));
                if let Some(reason) = &spoiler.reason {
                    said.push_str(": ");
                    said.push_str(reason);
                }
            }
            continue;
        }
        closed = None;
        said.push_str(match run.link {
            Some(_) if spoilers != Spoilers::ClosedInWriting => link_words(&run.text),
            _ => &run.text,
        });
    }
}
