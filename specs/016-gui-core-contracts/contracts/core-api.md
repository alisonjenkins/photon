# Contract: what `photon-core` implements

Sketches, not final signatures. Every method runs in a span `api.<area>.<method>` (FR-012).
Actions return at once or return a future; outcomes appear in the area's `Observable`.

```rust
pub trait PhotonCore: sealed::Sealed + SessionApi + RoomsApi + TimelineApi + DraftsApi
    + EncryptionApi + CallApi + ShareApi + SettingsApi + SoundsApi + KeymapApi + EventsApi {}
impl<T> PhotonCore for T where T: sealed::Sealed + SessionApi + RoomsApi + TimelineApi
    + DraftsApi + EncryptionApi + CallApi + ShareApi + SettingsApi + SoundsApi + KeymapApi
    + EventsApi {}

pub trait SessionApi {
    fn session(&self) -> &Observable<SessionVm>;
    fn restore(&self, s: Session<SignedOut>) -> BoxFuture<SessionSlot>;
    fn sign_in_password(&self, s: Session<SignedOut>, r: PasswordSignIn)
        -> BoxFuture<Result<Session<SignedIn>, SignInFailed>>;
    fn sign_in_sso(&self, s: Session<SignedOut>, r: SsoSignIn)
        -> BoxFuture<Result<Session<SignedIn>, SignInFailed>>;
    fn cancel_sign_in(&self);
    fn replace_sign_in(&self);
    fn sign_out(&self, s: Session<SignedIn>) -> BoxFuture<SignedOutAgain>;
    fn poll_session_ended(&self, s: Session<SignedIn>) -> SessionPoll;
    // Core::new returns (Core, Session<SignedOut>); see research R16
}

pub trait RoomsApi {
    fn room_list(&self) -> &ObservableList<RoomRow>;
    fn open_room(&self, s: &Session<SignedIn>, room: RoomId);
    fn create_room(&self, s: &Session<SignedIn>, room: NewRoom) -> Ticket;
    fn answer_invite(&self, s: &Session<SignedIn>, room: RoomId, accept: bool) -> Ticket;
}

pub trait TimelineApi {
    fn timeline(&self) -> &Observable<TimelineVm>;
    fn send(&self, s: &Session<SignedIn>, room: RoomId, draft: DraftId) -> Ticket;
    fn load_older(&self, room: RoomId);
    fn redact(&self, s: &Session<SignedIn>, ev: EventId, cap: &CanRedact) -> Ticket;
    fn mark_read(&self, room: RoomId, up_to: EventId);
    fn focus_changed(&self, focused: bool);
}

pub trait DraftsApi {
    fn composer_draft_id(&self, room: &str, thread_root: Option<&str>) -> DraftId;
    fn draft(&self, id: &DraftId) -> DraftVm;
    fn edit_draft(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError>;
    fn clear_draft(&self, id: &DraftId);
    // Mention autocomplete (step 8c): the GUI reports the caret, the core finds the `@`
    // word, reads the room's members once per room and publishes the ranked list.
    fn mentions(&self) -> &Observable<MentionsVm>;
    fn mention_caret(&self, s: &Session<SignedIn>, id: &DraftId, caret: usize)
        -> Option<BoxFuture<()>>;          // Some: a members read the GUI must run
    fn pick_mention(&self, id: &DraftId, user: &UserId) -> Option<MentionPick>;
    fn outgoing_mentions(&self, id: &DraftId) -> Vec<MentionSpan>;
}

pub trait CallApi {
    fn call(&self) -> &Observable<CallVm>;
    // join/leave/mute live on Call<S>
}

pub trait ShareApi {
    // each takes the joined call; the outcome shows in CallVm::local_share / share_prompt
    fn start_screen_share(&self, call: &Call<Joined>);
    fn start_stream_share(&self, call: &Call<Joined>);
    fn stop_share(&self, call: &Call<Joined>);
    fn next_share_audio(&self, call: &Call<Joined>);           // the choice after the one carried
    fn set_follow_active_tab(&self, call: &Call<Joined>, on: bool);
}

pub trait EventsApi {
    fn attach_events(&self, sink: Arc<dyn EventSink>);   // replaces the sink attached before
    fn detach_events(&self);                             // later events are dropped
}
```

`Ticket` is `#[must_use]`: dropping it without reading it is a lint error. Argument types
are moved, never required to be `Clone` (FR-023).

Each trait ships `photon_api::contract::<area>_contract<C: AreaApi>(make: impl Fn() -> C)`
behind feature `contract-tests`, run in `photon-core/tests` against `FakeCore`.
