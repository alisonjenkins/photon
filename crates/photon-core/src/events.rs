//! The one place the core's one-shot events leave it: the frontend's sink, while one is
//! attached. Notices and sounds pass the user's settings on the way out.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use photon_api::events::{Event, EventSink};
use photon_api::sounds::SoundId;
use photon_api::timeline::NotificationVm;

use crate::request_ui_wake;
use crate::runtime::{KeyClock, shared_clock};
use crate::settings::SettingsService;
use crate::settings::sections::notifications::{NotificationPrefs, OwnCall};
use crate::settings::sections::sounds::SoundPrefs;
use crate::sounds::Gate;

/// The frontend's sink, if one is attached. Shared by every part of the core that pushes.
pub struct Events {
    sink: Mutex<Option<Arc<dyn EventSink>>>,
    gates: Mutex<Gates>,
}

/// What decides whether a notice or a sound goes out.
struct Gates {
    settings: Arc<SettingsService>,
    clock: Arc<dyn KeyClock + Send + Sync>,
    sounds: Gate,
    /// Do Not Disturb: nothing goes out until it is lifted.
    quiet: bool,
    /// What this device does in a call, which can hold notices back.
    call: OwnCall,
}

impl Default for Events {
    fn default() -> Self {
        Self::new(Arc::new(SettingsService::in_memory(request_ui_wake)))
    }
}

impl fmt::Debug for Events {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Events")
            .field("attached", &self.sink().is_some())
            .finish()
    }
}

impl Events {
    /// Events gated by the values in `settings`, timed by the platform's clock.
    pub fn new(settings: Arc<SettingsService>) -> Self {
        Self {
            sink: Mutex::new(None),
            gates: Mutex::new(Gates {
                settings,
                clock: shared_clock(),
                sounds: Gate::default(),
                quiet: false,
                call: OwnCall::None,
            }),
        }
    }

    /// Gate by the values in `settings` from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        self.gates().settings = settings;
    }

    /// Time the sounds' repeat gap by `clock` from now on.
    pub fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        self.gates().clock = clock;
    }

    /// Hold back every notice and sound while `quiet` (Do Not Disturb). One held back is gone.
    pub fn set_quiet(&self, quiet: bool) {
        self.gates().quiet = quiet;
    }

    /// This device's part in a call is `call` from now on.
    pub fn set_call(&self, call: OwnCall) {
        self.gates().call = call;
    }

    /// Push `notice`, unless the user turned desktop notifications off or has them held back
    /// in a call like the one they are in. One held back is
    /// gone: turning them on again does not replay it.
    pub fn notify(&self, notice: NotificationVm) {
        let (wanted, quiet, in_call) = {
            let gates = self.gates();
            let prefs = gates
                .settings
                .value::<NotificationPrefs>()
                .unwrap_or_default();
            (
                prefs.desktop,
                gates.quiet,
                prefs.silence.holds(gates.call),
            )
        };
        if quiet {
            tracing::debug!("notice held back; do not disturb");
        } else if in_call {
            tracing::debug!("notice held back; the user is in a call");
        } else if wanted {
            self.push(Event::Notify(notice));
        } else {
            tracing::debug!("notice held back; desktop notifications are off");
        }
    }

    /// Push `sound` at the volume set, unless the user switched it off or it was pushed
    /// within the repeat gap.
    pub fn play(&self, sound: SoundId) {
        let allowed = {
            let mut gates = self.gates();
            if gates.quiet {
                tracing::debug!(?sound, "sound held back; do not disturb");
                return;
            }
            let prefs = gates.settings.value::<SoundPrefs>().unwrap_or_default();
            let now = Duration::from_millis(gates.clock.now_ms());
            gates
                .sounds
                .allow(sound, prefs, now)
                .map(|_| prefs.volume.min(100))
        };
        if let Some(volume) = allowed {
            self.push(Event::PlaySound { sound, volume });
        } else {
            tracing::debug!(
                ?sound,
                "sound held back by the sound settings or repeat gap"
            );
        }
    }

    pub fn attach(&self, sink: Arc<dyn EventSink>) {
        tracing::debug!("event sink attached");
        *self.sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    pub fn detach(&self) {
        tracing::debug!("event sink detached");
        *self.sink.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Hand `event` to the attached sink and ask the UI for a frame to take it in; with no
    /// sink attached it is dropped.
    pub fn push(&self, event: Event) {
        let kind = kind_of(&event);
        // Pushed outside the lock, so a sink that attaches or pushes again cannot deadlock.
        let Some(sink) = self.sink() else {
            tracing::debug!(kind, "event dropped; no frontend attached");
            return;
        };
        tracing::trace!(kind, "event pushed");
        sink.push(event);
        request_ui_wake();
    }

    fn gates(&self) -> std::sync::MutexGuard<'_, Gates> {
        self.gates.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sink(&self) -> Option<Arc<dyn EventSink>> {
        self.sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The event's name for logs; never its contents, which can carry message text.
const fn kind_of(event: &Event) -> &'static str {
    match event {
        Event::SignInFailed(_) => "sign_in_failed",
        Event::Notify(_) => "notify",
        Event::PlaySound { .. } => "play_sound",
        Event::Toast(_) => "toast",
        Event::Open(_) => "open",
        Event::SaveDiagnostics => "save-diagnostics",
        Event::BlockInvites(_) => "block-invites",
        Event::ShowMedia(_) => "show-media",
        Event::ClearSearchIndex => "clear-search-index",
        Event::Copy(_) => "copy",
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::settings::SettingsPage;
    use photon_observability_test::LogCapture;
    use photon_api::RoomId;
    use photon_api::settings::Edit;
    use photon_api::timeline::{NotificationKind, NotificationVm};

    #[derive(Default)]
    struct Recording(Mutex<Vec<Event>>);

    impl EventSink for Recording {
        fn push(&self, event: Event) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
        }
    }

    impl Recording {
        fn len(&self) -> usize {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
        }
    }

    fn settings(desktop: bool) -> Arc<SettingsService> {
        let settings = SettingsService::in_memory(request_ui_wake);
        settings.register::<NotificationPrefs>();
        if !desktop {
            settings
                .edit(NotificationPrefs::PAGE.id, "desktop", &Edit::Toggle(false))
                .expect("the desktop row takes the edit");
        }
        Arc::new(settings)
    }

    fn notice() -> NotificationVm {
        NotificationVm {
            room: RoomId::new("!room:example.org"),
            title: "room".to_owned(),
            body: "hello".to_owned(),
            kind: NotificationKind::Mention,
        }
    }

    #[test]
    fn a_new_settings_source_gates_the_notices_from_then_on() {
        let events = Events::new(settings(false));
        let sink = Arc::new(Recording::default());
        events.attach(sink.clone());
        events.notify(notice());
        assert_eq!(sink.len(), 0);

        events.use_settings(settings(true));
        events.notify(notice());
        assert_eq!(sink.len(), 1);
    }

    #[test]
    fn do_not_disturb_holds_back_notices_and_sounds_until_lifted() {
        let events = Events::new(settings(true));
        let sink = Arc::new(Recording::default());
        events.attach(sink.clone());
        events.set_quiet(true);
        events.notify(notice());
        events.play(SoundId::Mention);
        assert_eq!(sink.len(), 0);

        events.set_quiet(false);
        events.notify(notice());
        assert_eq!(sink.len(), 1);
    }

    #[test]
    fn a_dropped_event_is_logged_by_its_kind() {
        let events = Events::default();
        let capture = LogCapture::new();
        capture.run(|| events.push(Event::SaveDiagnostics));
        let logged = capture
            .find_event("event dropped")
            .expect("the drop is logged");
        assert_eq!(logged.field("kind"), Some("save-diagnostics"));
    }
}
