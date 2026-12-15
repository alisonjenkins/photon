//! The contract of [`EventsApi`]: an attached sink gets each event once, and nothing reaches a
//! sink for the time it was not attached.

use std::sync::{Arc, Mutex, PoisonError};

use super::{Contract, Failures, expect_eq};
use crate::events::{Event, EventSink, EventsApi};

/// A core to test, plus a way to make it push one event.
pub trait EventsSubject: EventsApi {
    /// Make the core push exactly one event, and return the event it pushes.
    fn provoke(&self) -> Event;
}

/// A sink that keeps every event it is given, oldest first.
#[derive(Debug, Default)]
pub struct Recorder(Mutex<Vec<Event>>);

impl Recorder {
    /// Every event pushed so far, oldest first.
    #[must_use]
    pub fn events(&self) -> Vec<Event> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl EventSink for Recorder {
    fn push(&self, event: Event) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
    }
}

/// Run the checks every event source must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn events_contract<C: EventsSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: EventsSubject>() -> Contract<C> {
    Contract::new("events")
        .check(
            "an_event_with_no_sink_is_dropped_not_replayed",
            dropped_without_sink,
        )
        .check("an_attached_sink_gets_the_event_once", attached_gets_it)
        .check("a_detached_sink_gets_nothing_more", detached_gets_nothing)
        .check("a_new_sink_replaces_the_old_one", replaced)
}

fn attach<C: EventsSubject>(subject: &C) -> Arc<Recorder> {
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    subject.attach_events(sink);
    recorder
}

fn dropped_without_sink<C: EventsSubject>(subject: &C) -> Result<(), String> {
    subject.provoke();
    let recorder = attach(subject);
    expect_eq(
        "events a sink attached afterwards received",
        &recorder.events(),
        &Vec::new(),
    )
}

fn attached_gets_it<C: EventsSubject>(subject: &C) -> Result<(), String> {
    let recorder = attach(subject);
    let expected = subject.provoke();
    expect_eq("events received", &recorder.events(), &vec![expected])
}

fn detached_gets_nothing<C: EventsSubject>(subject: &C) -> Result<(), String> {
    let recorder = attach(subject);
    subject.detach_events();
    subject.provoke();
    expect_eq(
        "events received after detaching",
        &recorder.events(),
        &Vec::new(),
    )
}

fn replaced<C: EventsSubject>(subject: &C) -> Result<(), String> {
    let old = attach(subject);
    let new = attach(subject);
    let expected = subject.provoke();
    expect_eq(
        "events the replaced sink received",
        &old.events(),
        &Vec::new(),
    )?;
    expect_eq(
        "events the new sink received",
        &new.events(),
        &vec![expected],
    )
}
