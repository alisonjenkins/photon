# Data Model: Headless Core With Compiler-Enforced Frontend Contracts

All types live in `photon-api` unless noted. None names a GUI toolkit, matrix-sdk or wgpu
type. Rules that apply to every type:

- **Shared, not copied**: snapshots are `Arc<T>`; lists are `Arc<[T]>`; text is `Arc<str>`
  or borrowed `&str` from a snapshot; media bytes are `bytes::Bytes` or `Arc<[u8]>`.
- **No secrets in snapshots**: passwords, recovery keys, access tokens and key material
  never appear in a view-model or `Debug` output.
- **Exhaustive enums**: state enums have no `#[non_exhaustive]` inside the workspace, so a
  new variant breaks every GUI `match` (FR-018).
- **Newtype ids**: no bare `String`, `u32` or `u64` crosses a contract for an id or unit.

## Identifiers and units (`ids.rs`)

| Type | Wraps | Validation |
| --- | --- | --- |
| `RoomId`, `EventId`, `UserId`, `DeviceId` | `Arc<str>` | Parsed once from the SDK's typed ids in the core; constructors behind `implementor` so a GUI cannot invent one from a string |
| `ParticipantId`, `TrackId` | existing `photon-platform` ids | re-exported |
| `DraftId` | enum: `Composer(RoomId)`, `SignInHomeserver`, `SignInUsername`, `SearchQuery`, `CreateRoomName` | |
| `Volume` | `u8` 0..=100 | constructor clamps |
| `Millis` | `u64` | |
| `CorrelationId` | existing | for spans |

## Typestates (`session.rs`, `calls.rs`)

```text
Core::new --> (Core, Session<SignedOut>)      the only signed-out session a GUI is given
SessionApi::sign_in_*(Session<SignedOut>) --ok--> Session<SignedIn>
        ^                                  |err (SignInFailed hands the session back)
        +----------------------------------+
SessionApi::sign_out(Session<SignedIn>) --> Session<SignedOut>
SessionApi::restore(Session<SignedOut>) --> SessionSlot
Session<SignedIn> --needs recovery--> carries RecoveryNeeded in its view-model (not a state)

Call<Idle> --join(self, RoomId)--> Call<Joining> --ok--> Call<Joined> --leave(self)--> Call<Idle>
Call<Joined> --connection lost--> stays Call<Joined>; CallVm.status = Reconnecting
```

Only `Session<SignedIn>` exposes rooms, timeline, send and encryption handles. Only
`Call<Joined>` exposes mute, camera, screen share and per-participant volume. GUIs hold
`SessionSlot` / `CallSlot`, enums over the states, provided by `photon-api`.

## View-models (one per area, delivered through `Observable<T>`)

| Type | Key fields | Notes |
| --- | --- | --- |
| `SessionVm` | `state: SessionState { SignedOut, SigningIn, SignedIn, SigningOut, Failed(SessionFailure) }`, `user: Option<UserSummary>` | `NeedsRecovery` and `sync` come with the encryption and rooms lanes (research R16). `SessionFailure` is an enum, not a string |
| `RoomListVm` | `ObservableList<RoomRow>`; `RoomRow { id, name: Arc<str>, avatar, unread: UnreadBadge, mentions: u32, in_call: bool, order_key }` | sorting done in core (FR-025) |
| `TimelineVm` | `room: RoomId`, `ObservableList<TimelineRow>`, `new_messages_line: Option<EventId>`, `new_messages: usize`, `typing: Arc<[UserSummary]>`, `at_start: bool` | rows carry formatted time and display names, ready to draw |
| `DraftVm` | `text: Arc<str>`, `mentions: Arc<[MentionSpan]>` per `DraftId` | |
| `MentionsVm` | `draft: Option<DraftId>`, `query: Option<MentionQuery { start, end, text }>`, `results: Arc<[MentionCandidate { user, name, avatar }]>` | one list, for the draft whose caret is in an `@` word; at most `MENTION_ROWS` results, the signed-in user left out. The highlight and Escape stay in the GUI |
| `NotificationVm` | `room: RoomId`, `title`, `body`, `kind: NotificationKind { Mention, Invite, Messages(u64) }` | the core picks what notifies from the room list's unread counts and writes the words; `kind` lets a GUI play the mention sound |
| `EncryptionVm` | `status`, `verification: Option<VerificationVm>`, `recovery: RecoveryState` | no keys |
| `CallVm` | `status: CallStatus { Idle, Joining, Connected, Reconnecting{retry_at}, Failed(CallFailure) }`, `participants: ObservableList<ParticipantRow>`, `mute: MuteVm`, `share_prompt: Option<SharePromptVm>`, `local_share: Option<ShareVm>` | |
| `SettingsVm` | `pages: Arc<[PageInfo]>`, `rows: Arc<[Row]>` per page | today's `publish_rows` data, moved |
| `KeymapVm` | `bindings: Arc<[(Action, KeyChord)]>` | `KeyChord` is photon-api's own key enum |
| `Strings` | `fn text(&self, MessageId) -> &str` | one table (FR-025) |

## Events (one-shot, not state)

`Event { SignInFailed(SessionFailure), Notify(NotificationVm), PlaySound { sound: SoundId,
volume: u8 }, Toast(MessageId) }`, delivered to the GUI's `EventSink`; dropped if no GUI is attached.

`Notify` is pushed when a room list poll changes the list: the core compares each room's
counts with the last list it saw, leaves out the room shown while the app has focus, and
pushes one `Notify` per new notice. The first list after sign-in only sets the baseline, and
signing out resets it. The core owns the desktop notifications setting and pushes a notice only
while it is on; one it held back is dropped, so turning the setting back on does not replay a
backlog.

`PlaySound` is pushed by the core for what the sound triggers used to watch in the GUI:
- the call's members changing, from the one place the call's state is written
  (`CallShared::publish_detail`): this device joining or leaving, or another person doing so
  while this device is in the call. A control change or the user's own other device is not
  a sound.
- one `Mention` for each room list poll that pushed any mention `Notify`, whatever the
  notifications setting says.

Whether a sound plays is the core's too, since it owns the sound settings: a sound the user
switched off, or one repeated within the throttle gap, is never pushed. A pushed `PlaySound`
carries the volume (0-100) to play it at, so a GUI plays what it is given and reads no setting.
The mention sound follows the sound settings only, not the desktop notifications setting.

`SignInFailed` is pushed when a sign-in or restore fails; the session view model keeps the
reason. `Toast` has no producer yet.

## Capabilities

`CanRedact`, `CanModerate`, `CanEditRoom`: zero-sized, constructed only by the core
(behind `implementor`), carried in `RoomRow` / `TimelineRow` when the user has the power
level. Actions that need one take `&Cap` as an argument.

## Frames (`frames.rs`)

| Type | Fields | Lifetime |
| --- | --- | --- |
| `CpuPicture` | `format: PixelFormat { I420, Nv12, Rgba }`, `width`, `height`, planes borrowed from it as `&[u8]` with strides | until the GUI drops it |
| `GpuFrame` (Linux) | a `DmaBufLease`: owned dup'd fds, `fourcc`, `modifier`, per-plane offset and stride, `width`, `height`, `LeaseKey` | until the GUI drops it after its GPU work; the decoder skips the surface meanwhile |
| `FrameTarget` | `ParticipantId` + `TrackKind` | |

Validation stays where it is today: picture geometry from a remote sender is checked once
(currently `call/picture.rs::upload`), moved to the core so every GUI gets checked frames.
