//! The one place the core's one-shot events leave it: the frontend's sink, while one is
//! attached. Notices and sounds pass the user's settings on the way out.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use photon_api::accounts::AccountId;
use photon_api::events::{Event, EventSink};
use photon_api::sounds::SoundId;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_platform::do_not_disturb::DoNotDisturb;
use photon_text::tr;

use crate::app_lock::AppLock;
use crate::request_ui_wake;
use crate::room_alerts::{self, AlertsByRoom};
use crate::runtime::{KeyClock, shared_clock, unix_now_ms};
use crate::settings::SettingsService;
use crate::settings::sections::notifications::{NotificationPrefs, OwnCall};
use crate::settings::sections::sounds::SoundPrefs;
use crate::settings::sections::time::TimePrefs;
use crate::snooze::Snoozer;
use crate::sounds::Gate;
use crate::streamer::Streamer;

/// The frontend's sink, if one is attached. Shared by every part of the core that pushes.
pub struct Events {
    sink: Mutex<Option<Arc<dyn EventSink>>>,
    gates: Mutex<Gates>,
    streamer: Streamer,
    lock: Arc<AppLock>,
}

/// What decides whether a notice or a sound goes out.
struct Gates {
    settings: Arc<SettingsService>,
    snoozer: Arc<Snoozer>,
    /// Milliseconds since the Unix epoch, for the quiet hours.
    wall_clock: fn() -> u64,
    clock: Arc<dyn KeyClock + Send + Sync>,
    sounds: Gate,
    /// Do Not Disturb: nothing goes out until it is lifted.
    quiet: bool,
    /// What this device does in a call, which can hold notices back.
    call: OwnCall,
    /// The desktop's own Do Not Disturb, where the platform can ask about it.
    desktop: Option<Arc<dyn DoNotDisturb>>,
}

impl Gates {
    /// Whether it is a time the user wants quiet: every day's quiet hours, or a snooze.
    fn in_quiet_hours(&self) -> bool {
        if self.snoozer.everywhere() {
            return true;
        }
        let hours = self
            .settings
            .value::<NotificationPrefs>()
            .unwrap_or_default()
            .quiet_hours;
        // The zone is looked up only for someone who has quiet hours.
        hours.on && {
            let clock = self.settings.value::<TimePrefs>().unwrap_or_default().clock();
            hours.hold(clock.minute_of_day((self.wall_clock)()))
        }
    }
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
        settings.keep::<AlertsByRoom>();
        Self {
            sink: Mutex::new(None),
            streamer: Streamer::new(Arc::clone(&settings)),
            lock: Arc::new(AppLock::new(Arc::clone(&settings))),
            gates: Mutex::new(Gates {
                snoozer: Arc::new(Snoozer::new(Arc::clone(&settings))),
                settings,
                wall_clock: unix_now_ms,
                clock: shared_clock(),
                sounds: Gate::default(),
                quiet: false,
                call: OwnCall::None,
                desktop: None,
            }),
        }
    }

    /// Gate by the values in `settings` from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<AlertsByRoom>();
        self.gates().settings = Arc::clone(&settings);
        self.lock.use_settings(Arc::clone(&settings));
        self.snoozer().use_settings(Arc::clone(&settings));
        self.streamer.use_settings(settings);
    }

    /// Time the sounds' repeat gap by `clock` from now on.
    pub fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        self.gates().clock = clock;
    }

    /// Tell the time of day by `wall_clock`, in milliseconds since the Unix epoch, from now on.
    pub fn use_wall_clock(&self, wall_clock: fn() -> u64) {
        self.gates().wall_clock = wall_clock;
        self.lock.use_wall_clock(wall_clock);
        self.snoozer().use_wall_clock(wall_clock);
    }

    /// The snoozes, which hold back notices and sounds until a time.
    pub(crate) fn snoozer(&self) -> Arc<Snoozer> {
        Arc::clone(&self.gates().snoozer)
    }

    /// Hold back every notice and sound while `quiet` (Do Not Disturb). One held back is gone.
    pub fn set_quiet(&self, quiet: bool) {
        self.gates().quiet = quiet;
    }

    /// Ask `desktop` before a sound that calls for attention, from now on.
    pub fn use_desktop(&self, desktop: Arc<dyn DoNotDisturb>) {
        self.gates().desktop = Some(desktop);
    }

    /// This device's part in a call is `call` from now on.
    pub fn set_call(&self, call: OwnCall) {
        self.gates().call = call;
        self.lock.set_call(call);
        self.streamer.set_call(call);
    }

    /// The lock on the window.
    pub(crate) const fn lock(&self) -> &Arc<AppLock> {
        &self.lock
    }

    /// What streamer mode does now.
    pub(crate) const fn streamer(&self) -> &Streamer {
        &self.streamer
    }

    /// Push `notice`, unless the user turned desktop notifications off or has them held back
    /// in a call like the one they are in. One held back is
    /// gone: turning them on again does not replay it. While Photon is locked a notice says only
    /// that there is something.
    pub fn notify(&self, notice: NotificationVm) {
        if let Some(notice) = self.let_out(notice) {
            self.push(Event::Notify(notice));
        }
    }

    /// As [`Self::notify`], for a room of `account`, which is not in use.
    pub fn notify_other(&self, account: AccountId, notice: NotificationVm) {
        if let Some(notice) = self.let_out(notice) {
            self.push(Event::NotifyOther { account, notice });
        }
    }

    /// `notice` as it goes out now; `None` when it is held back.
    fn let_out(&self, notice: NotificationVm) -> Option<NotificationVm> {
        if self.snoozer().holds(&notice) {
            tracing::debug!("notice held back; its room is snoozed");
        } else if !self.pops_up(&notice) {
            tracing::debug!("notice held back; its room does not pop up");
        } else if self.wants_notices() {
            return Some(if self.lock.is_locked() {
                wordless(notice)
            } else {
                notice
            });
        }
        None
    }

    /// Whether the room of `notice` lets it pop up.
    fn pops_up(&self, notice: &NotificationVm) -> bool {
        let settings = Arc::clone(&self.gates().settings);
        room_alerts::pops_up(&settings, notice)
    }

    /// Say `words` about a new sign-in to the account, unless notices are held back as for
    /// [`Self::notify`]. While Photon is locked it does not name the session.
    pub fn notify_new_session(&self, words: String) {
        if self.wants_notices() {
            self.push(Event::NewSession(if self.lock.is_locked() {
                tr(LOCKED_NEW_SESSION).to_owned()
            } else {
                words
            }));
        }
    }

    /// Whether a notice goes out now.
    fn wants_notices(&self) -> bool {
        let (wanted, quiet, in_call, at_rest) = {
            let gates = self.gates();
            let prefs = gates
                .settings
                .value::<NotificationPrefs>()
                .unwrap_or_default();
            (
                prefs.desktop,
                gates.quiet,
                prefs.silence.holds(gates.call),
                gates.in_quiet_hours(),
            )
        };
        if quiet {
            tracing::debug!("notice held back; do not disturb");
        } else if self.streamer.silences() {
            tracing::debug!("notice held back; streamer mode");
        } else if in_call {
            tracing::debug!("notice held back; the user is in a call");
        } else if at_rest {
            tracing::debug!("notice held back; quiet hours or snoozed");
        } else if wanted {
            return true;
        } else {
            tracing::debug!("notice held back; desktop notifications are off");
        }
        false
    }

    /// Whether `notice` makes a sound: as its room's choice says, and not while that is snoozed.
    pub fn is_heard(&self, notice: &NotificationVm) -> bool {
        let settings = Arc::clone(&self.gates().settings);
        room_alerts::sounds(&settings, notice) && !self.snoozer().holds(notice)
    }

    /// Push `sound` at the volume set, unless the user switched it off or it was pushed
    /// within the repeat gap. One that calls for attention, such as a ring, also waits for the
    /// desktop to say that Do Not Disturb is off; its own service holds back only pop-ups.
    pub fn play(&self, sound: SoundId) {
        if self.held_quiet(sound) {
            tracing::debug!(?sound, "sound held back; do not disturb");
            return;
        }
        if matches!(sound, SoundId::Mention | SoundId::Ring) && self.streamer.silences() {
            tracing::debug!(?sound, "sound held back; streamer mode");
            return;
        }
        let Some(volume) = self.allowed(sound) else {
            return;
        };
        let event = Event::PlaySound { sound, volume };
        match self.desktop_to_ask(sound).zip(self.sink()) {
            Some((desktop, sink)) => {
                desktop.unless_on(Box::new(move || hand_over(&*sink, event)));
            }
            None => self.push(event),
        }
    }

    /// Push `sound` because the user asked to hear it: Do Not Disturb and quiet hours do
    /// not hold it back, but the sound settings do.
    pub fn play_sample(&self, sound: SoundId) {
        if let Some(volume) = self.allowed(sound) {
            self.push(Event::PlaySound { sound, volume });
        }
    }

    /// Push `sound`, which the user plays into the call: they hear what the others hear, whatever
    /// the sound settings hold back, at the volume set there.
    pub fn play_own(&self, sound: SoundId) {
        let prefs = self.gates().settings.value::<SoundPrefs>();
        let volume = prefs.unwrap_or_default().volume.min(100);
        self.push(Event::PlaySound { sound, volume });
    }

    /// How loud the soundboard goes out to the others, as a factor of the sound as made.
    pub(crate) fn board_gain(&self) -> f32 {
        let prefs = self.gates().settings.value::<SoundPrefs>();
        prefs.unwrap_or_default().board_gain()
    }

    /// Whether Photon's own Do Not Disturb or the quiet hours silence `sound` now.
    fn held_quiet(&self, sound: SoundId) -> bool {
        // The sounds of a call the user is in tell them what happens in it.
        let calls_out = matches!(sound, SoundId::Mention | SoundId::Ring);
        let gates = self.gates();
        gates.quiet || (calls_out && gates.in_quiet_hours())
    }

    /// The volume to play `sound` at now, or `None` when the sound settings hold it back.
    fn allowed(&self, sound: SoundId) -> Option<u8> {
        let volume = {
            let mut gates = self.gates();
            let prefs = gates.settings.value::<SoundPrefs>().unwrap_or_default();
            let now = Duration::from_millis(gates.clock.now_ms());
            gates
                .sounds
                .allow(sound, prefs, now)
                .map(|_| prefs.volume.min(100))
        };
        if volume.is_none() {
            tracing::debug!(
                ?sound,
                "sound held back by the sound settings or repeat gap"
            );
        }
        volume
    }

    /// The desktop whose Do Not Disturb `sound` obeys, if there is one and the user wants that.
    fn desktop_to_ask(&self, sound: SoundId) -> Option<Arc<dyn DoNotDisturb>> {
        // The sounds of a call the user is in tell them what happens in it.
        if !matches!(sound, SoundId::Mention | SoundId::Ring) {
            return None;
        }
        let gates = self.gates();
        let prefs = gates.settings.value::<SoundPrefs>().unwrap_or_default();
        gates.desktop.clone().filter(|_| prefs.follow_desktop)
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
        hand_over(&*sink, event);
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

/// What a notice of a new sign-in says while Photon is locked.
const LOCKED_NEW_SESSION: &str =
    "New sign-in to your account. Unlock Photon to see which device it is.";

/// `notice` with nothing of the account in it.
fn wordless(notice: NotificationVm) -> NotificationVm {
    let body = match notice.kind {
        NotificationKind::Mention => tr!("Someone mentioned you"),
        NotificationKind::Invite => tr!("You have an invite"),
        NotificationKind::Messages(_) => tr!("You have new messages"),
        NotificationKind::Call => tr!("Someone is calling"),
        NotificationKind::Online => tr!("Someone came online"),
        NotificationKind::File => tr!("Someone wants to send you a file"),
        NotificationKind::Reaction => tr!("Someone reacted to your message"),
        NotificationKind::Reminder => tr!("You asked to be reminded of a message"),
        NotificationKind::Removed => tr!("You were removed from a room"),
    };
    NotificationVm {
        title: tr!("Photon is locked").to_owned(),
        body: body.to_owned(),
        ..notice
    }
}

/// Give `event` to `sink`, and ask the UI for a frame to take it in.
fn hand_over(sink: &dyn EventSink, event: Event) {
    tracing::trace!(kind = kind_of(&event), "event pushed");
    sink.push(event);
    request_ui_wake();
}

/// The event's name for logs; never its contents, which can carry message text.
const fn kind_of(event: &Event) -> &'static str {
    match event {
        Event::SignInFailed(_) => "sign_in_failed",
        Event::Notify(_) => "notify",
        Event::NotifyOther { .. } => "notify-other",
        Event::NewSession(_) => "new_session",
        Event::PlaySound { .. } => "play_sound",
        Event::Toast(_) => "toast",
        Event::Open(_) => "open",
        Event::OpenServerPage(_) => "open-server-page",
        Event::SaveDiagnostics => "save-diagnostics",
        Event::BlockInvites(_) => "block-invites",
        Event::ShowMedia(_) => "show-media",
        Event::ClearSearchIndex => "clear-search-index",
        Event::ReadOlderMessages => "read-older-messages",
        Event::ShowWindow => "show-window",
        Event::Quit => "quit",
        Event::Copy(_) => "copy",
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::app_lock::AppLockPrefs;
    use crate::settings::SettingsPage;
    use crate::settings::sections::streamer::StreamerPrefs;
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
    fn a_locked_photon_says_only_that_there_is_something() {
        #[derive(Default)]
        struct Notices(Mutex<Vec<NotificationVm>>);
        impl EventSink for Notices {
            fn push(&self, event: Event) {
                if let Event::Notify(notice) = event {
                    self.0
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(notice);
                }
            }
        }
        let settings = settings(true);
        settings.keep::<AppLockPrefs>();
        settings
            .set(&AppLockPrefs::with_pin())
            .expect("kept in memory");
        let events = Events::new(settings);
        let sink = Arc::new(Notices::default());
        events.attach(sink.clone());
        events
            .lock()
            .use_store(Arc::new(photon_platform::fake::FakeSecretStore::default()));

        events.notify(notice());

        let sent = sink.0.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            *sent,
            [NotificationVm {
                title: "Photon is locked".to_owned(),
                body: "Someone mentioned you".to_owned(),
                ..notice()
            }]
        );
        drop(sent);
    }

    #[test]
    fn nobody_at_the_computer_does_not_lock_a_call_until_it_ends() {
        let settings = settings(true);
        settings.keep::<AppLockPrefs>();
        settings
            .set(&AppLockPrefs::with_pin())
            .expect("kept in memory");
        let events = Events::new(settings);
        let secrets = Arc::new(photon_platform::fake::FakeSecretStore::default());
        let desktop = photon_platform::fake::FakeIdleWatch::default();
        events.lock().use_store(secrets);
        events.lock().use_idle_watch(Arc::new(desktop.clone()));
        events.lock().open_for_test();
        events.set_call(OwnCall::Joined);

        desktop.set_idle(true);
        assert!(!events.lock().is_locked());

        events.set_call(OwnCall::None);
        assert!(events.lock().is_locked());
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
    fn streamer_mode_holds_back_calls_for_attention_while_the_screen_is_shared() {
        let settings = settings(true);
        settings.register::<StreamerPrefs>();
        settings
            .edit(StreamerPrefs::PAGE.id, "when", &Edit::Choose(1))
            .expect("the row takes the edit");
        let events = Events::new(settings);
        let sink = Arc::new(Recording::default());
        events.attach(sink.clone());
        let went_out = |call| {
            let before = sink.len();
            events.set_call(call);
            events.notify(notice());
            events.play(SoundId::Ring);
            sink.len().saturating_sub(before)
        };
        assert_eq!(went_out(OwnCall::Sharing), 0);
        assert!(*events.streamer().hidden().snapshot());
        assert_eq!(went_out(OwnCall::Joined), 2);
        assert!(!*events.streamer().hidden().snapshot());

        events.set_call(OwnCall::Sharing);
        events.play(SoundId::CallJoin);
        assert_eq!(sink.len(), 3, "the call's own sounds still play");
    }

    /// A desktop whose Do Not Disturb is on or off, with an entry for each time it was asked.
    #[derive(Default)]
    struct Desktop {
        on: bool,
        asked: Mutex<Vec<()>>,
    }

    impl DoNotDisturb for Desktop {
        fn unless_on(&self, act: Box<dyn FnOnce() + Send>) {
            self.asked.lock().unwrap_or_else(PoisonError::into_inner).push(());
            if !self.on {
                act();
            }
        }
    }

    /// How many of a mention, a ring and someone joining play on `desktop`.
    fn played(desktop: &Arc<Desktop>, settings: Arc<SettingsService>) -> usize {
        let events = Events::new(settings);
        let sink = Arc::new(Recording::default());
        events.attach(sink.clone());
        events.use_desktop(Arc::<Desktop>::clone(desktop));
        for sound in [SoundId::Mention, SoundId::Ring, SoundId::CallJoin] {
            events.play(sound);
        }
        sink.len()
    }

    #[test]
    fn the_desktops_do_not_disturb_silences_mentions_and_rings_but_not_the_call() {
        let on = Arc::new(Desktop {
            on: true,
            ..Desktop::default()
        });
        assert_eq!(played(&on, settings(true)), 1);
        assert_eq!(played(&Arc::new(Desktop::default()), settings(true)), 3);

        let events = Events::new(settings(true));
        let sink = Arc::new(Recording::default());
        events.attach(sink.clone());
        events.use_desktop(on);
        events.play_sample(SoundId::Mention);
        assert_eq!(sink.len(), 1, "the user asked to hear it");
    }

    #[test]
    fn a_sample_is_heard_while_photon_is_quiet_but_not_when_switched_off() {
        let settings = settings(true);
        settings.register::<SoundPrefs>();
        let events = Events::new(settings.clone());
        let sink = Arc::new(Recording::default());
        events.attach(sink.clone());
        events.set_quiet(true);
        events.play(SoundId::Ring);
        assert_eq!(sink.len(), 0);
        events.play_sample(SoundId::Ring);
        assert_eq!(sink.len(), 1, "the user asked to hear it");

        settings
            .edit(SoundPrefs::PAGE.id, "enabled", &Edit::Toggle(false))
            .expect("the row takes the edit");
        events.play_sample(SoundId::Mention);
        assert_eq!(sink.len(), 1, "sounds are off");
    }

    #[test]
    fn a_user_who_does_not_follow_the_desktop_hears_everything() {
        let settings = settings(true);
        settings.register::<SoundPrefs>();
        settings
            .edit(
                SoundPrefs::PAGE.id,
                crate::settings::sections::sounds::FOLLOW_DESKTOP,
                &Edit::Toggle(false),
            )
            .expect("the row takes the edit");
        let on = Arc::new(Desktop {
            on: true,
            ..Desktop::default()
        });
        assert_eq!(played(&on, settings), 3);
        assert!(on.asked.lock().unwrap_or_else(PoisonError::into_inner).is_empty());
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
