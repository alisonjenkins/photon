//! The core's one-shot events, taken in as Bevy messages.
//!
//! The core pushes an [`Event`] to the sink attached here and asks for a frame. That frame
//! drains the channel into [`CoreEvent`] messages, which features read like any other message:
//! nothing polls the core for them. An event pushed before the sink is attached is dropped by
//! the core, so the sink goes on as soon as the [`ClientHandle`] is there.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;
use photon_api::events::{Event, EventSink, EventsApi};

use crate::client_bridge::{BridgeSet, ClientHandle};

/// One event the core pushed.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct CoreEvent(pub Event);

/// The drain. Readers of [`CoreEvent`] run after this set to see the events in the frame they
/// came in.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoreEventsSet;

/// Attaches the sink to the core and drains it every frame.
#[derive(Debug, Default, Clone, Copy)]
pub struct CoreEventsPlugin;

impl Plugin for CoreEventsPlugin {
    fn build(&self, app: &mut App) {
        let (sender, receiver) = channel();
        app.add_message::<CoreEvent>()
            .insert_resource(Inbox {
                sender: Mutex::new(sender),
                receiver: Mutex::new(receiver),
            })
            .add_systems(
                Update,
                (
                    attach.run_if(resource_exists_and_changed::<ClientHandle>),
                    drain,
                )
                    .chain()
                    .in_set(CoreEventsSet)
                    .after(BridgeSet),
            );
    }
}

/// Both ends of the channel: the sender is cloned into each sink attached.
#[derive(Resource, Debug)]
struct Inbox {
    sender: Mutex<Sender<Event>>,
    receiver: Mutex<Receiver<Event>>,
}

/// The core's end: a push is a send, which never blocks.
#[derive(Debug)]
struct ChannelSink(Mutex<Sender<Event>>);

impl EventSink for ChannelSink {
    fn push(&self, event: Event) {
        // The receiver lives as long as the app; a failed send means it is shutting down.
        let sent = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(event);
        if sent.is_err() {
            tracing::debug!("core event dropped; the app is shutting down");
        }
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn attach(client: Res<ClientHandle>, inbox: Res<Inbox>) {
    let sender = inbox
        .sender
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    client
        .core()
        .attach_events(Arc::new(ChannelSink(Mutex::new(sender))));
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn drain(inbox: Res<Inbox>, mut events: MessageWriter<CoreEvent>) {
    let receiver = inbox
        .receiver
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    events.write_batch(receiver.try_iter().map(CoreEvent));
}
