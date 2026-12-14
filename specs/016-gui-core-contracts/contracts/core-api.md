# Contract: what `photon-core` implements

Sketches, not final signatures. Every method runs in a span `api.<area>.<method>` (FR-012).
Actions return at once or return a future; outcomes appear in the area's `Observable`.

```rust
pub trait PhotonCore: sealed::Sealed + SessionApi + RoomsApi + TimelineApi + DraftsApi
    + EncryptionApi + CallApi + ShareApi + SettingsApi + SoundsApi + KeymapApi {}
impl<T> PhotonCore for T where T: sealed::Sealed + SessionApi + RoomsApi + TimelineApi
    + DraftsApi + EncryptionApi + CallApi + ShareApi + SettingsApi + SoundsApi + KeymapApi {}

pub trait SessionApi {
    fn session(&self) -> &Observable<SessionVm>;
    fn restore(&self) -> impl Future<Output = SessionSlot> + MaybeSend;
    // typestate transitions are methods on Session<S>, see data-model.md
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

pub trait CallApi {
    fn call(&self) -> &Observable<CallVm>;
    // join/leave/mute live on Call<S>
}
```

`Ticket` is `#[must_use]`: dropping it without reading it is a lint error. Argument types
are moved, never required to be `Clone` (FR-023).

Each trait ships `photon_api::contract::<area>_contract<C: AreaApi>(make: impl Fn() -> C)`
behind feature `contract-tests`, run in `photon-core/tests` against `FakeCore`.
