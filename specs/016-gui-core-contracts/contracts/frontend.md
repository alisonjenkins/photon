# Contract: what every GUI implements

```rust
pub trait Frontend {
    type SignIn: SignInView;
    type RoomList: RoomListView;
    type Timeline: TimelineView;
    type Composer: ComposerView;
    type Encryption: EncryptionView;
    type Call: CallView;
    type ScreenShare: ScreenShareView;
    type Settings: SettingsView;
    type Notifications: NotificationView;
    type Keymap: KeymapView;

    fn sign_in(&mut self) -> &mut Self::SignIn;
    fn room_list(&mut self) -> &mut Self::RoomList;
    fn timeline(&mut self) -> &mut Self::Timeline;
    fn composer(&mut self) -> &mut Self::Composer;
    fn encryption(&mut self) -> &mut Self::Encryption;
    fn call(&mut self) -> &mut Self::Call;
    fn screen_share(&mut self) -> &mut Self::ScreenShare;
    fn settings(&mut self) -> &mut Self::Settings;
    fn notifications(&mut self) -> &mut Self::Notifications;
    fn keymap(&mut self) -> &mut Self::Keymap;
}

pub trait CallView {
    const SUPPORTED: bool = true;           // the only allowed associated default
    fn show_call(&mut self, call: &CallVm);
    fn show_mute(&mut self, mute: &MuteVm);
    fn frames(&mut self) -> &mut impl FrameSink;
}

pub trait ScreenShareView {
    const SUPPORTED: bool = true;
    fn show_share(&mut self, share: Option<&ShareVm>);          // None while nothing is shared
    fn show_share_prompt(&mut self, prompt: Option<&SharePromptVm>);
}

pub struct Unsupported<R: Reason>(PhantomData<R>);
impl<R: Reason> CallView for Unsupported<R> { const SUPPORTED: bool = false; /* no-op bodies */ }
```

Rules (checked by `scripts/check-view-traits.sh`, FR-009):

- No method in a `*View` trait has a default body. `const SUPPORTED` is the one allowed
  default.
- A GUI may opt out only with `type X = Unsupported<SomeReason>;`.
- Adding a method to a `*View` trait, or a variant to a view-model enum, must break every
  GUI build; the PR that does it updates every GUI or adds an `Unsupported` line.
- Views receive borrowed view-models (`&CallVm`), so they cannot keep or mutate core state.

The core drives views: when an area's `Observable` version changes, `run` calls that area's
`show_*` methods with the new snapshot, then the GUI draws. With no change, no method is
called and no frame is requested (FR-004).

One-shot events (a notification, a sound, a failed sign-in) are not state, so no view shows
them. The GUI attaches one `EventSink` through `EventsApi::attach_events`; the core pushes
each `Event` to it from whichever thread the change happened on and then asks for a frame.
The sink only hands the event to the GUI's own thread, which drains what came in when it
wakes. The GUI never polls for events, and one pushed while no sink is attached is dropped.
`NotificationView` therefore has no `show_*` method: a GUI implements it to say it shows
the `Notify` events it drains, and `Unsupported` says it does not.
