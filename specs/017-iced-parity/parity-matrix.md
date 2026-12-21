# Parity Matrix: Bevy vs iced (spec 017)

Surveyed on `main` at `cd7a4f2` (2026-12-18). One row per thing a person can do or see in
the Bevy GUI on a flat screen. When this spec is done, every row's **iced** column is
**done** or **declined** with a named reason other than `NotYetBuilt`.

**Contract** says where Bevy gets the feature's logic today:

- **API**: through `photon-api` (the contract). iced can use it now.
- **Helper**: a `photon_core` function or type that Bevy imports directly. Not on the
  contract, so iced cannot reach it and the compiler does not force it.
- **Port**: Bevy calls the client port itself (`ClientHandle`), bypassing the core.
- **Bevy**: the logic still lives in Bevy systems.
- **Platform**: a platform service Bevy wires in `platform.rs` / `main.rs`.
- **Partial**: some of it on the contract; the task starts with an audit.

**iced**: **done**, **part** (some of it), or **–** (not started). **Task** is the
tasks.md id that closes the row; contract tasks (Phase 2) come before drawing tasks.

## Start and session

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 1 | Password sign-in | `ui/sign_in` | API | done | – |
| 2 | SSO sign-in in the browser | `ui/sign_in` | API | done | – |
| 3 | Restore the saved session on start | `client_bridge/session` | API | done (real account by default, T029; sign-in check on a real account pending) | T020 |
| 4 | Sign out, warning when this device holds the only keys | `ui/sign_out` | Helper (`sign_out`) | done (#762, #795) | T011, T046 |
| 5 | Startup error when no GPU is usable | `ui/startup_error` | API (`StringsApi`); the GPU probe stays per GUI | done (#754) | T021 |
| 6 | Sync-lost banner with retry | `ui/sync_banner` | API (`SyncApi`) | done (#672, #754) | T012, T036 |
| 7 | Reconnect when the network changes | `network.rs` | Helper (`network`) + Platform | done (`photon_native::network::follow`, T029) | T020 |
| 8 | Browser passphrase gate for the secret store | `ui/passphrase` | Helper (`passphrase`) | done (#702) | T013, T048 |
| 9 | Signed-out backdrop and logo | `ui/backdrop`, `ui/logo` | Bevy (3D) | – | look pass T092 (not in parity) |

## Room list and navigation

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 10 | Room list with names, order and unread badges | `ui/room_list` | API | done | – |
| 11 | Mention counts and lit mentions | `ui/room_list` | API | done | T030 |
| 12 | Room avatars | `ui/avatars` | Helper (`avatars`) + Port (media) | part (initial disc; room pictures not drawn yet) | T014, T030 |
| 13 | Who is in a room's call, on its row | `ui/room_list` | API (`RoomRow::call`) | done | T030 |
| 14 | Spaces rail with badges | `ui/room_list` | API (`NavigationApi`) | done (#788) | T015, T031 |
| 15 | Room switcher card (Ctrl+K) | `ui/room_switcher` | API (`NavigationApi::switcher`) | done (#794) | T015, T032 |
| 16 | Next and previous room keys | `ui/keymap` | API (`NavigationApi::step_room`) | done (#794) | T015, T032 |
| 17 | Accept or decline an invite | `ui/invite` | API | done (#682) | T033 |
| 18 | Create a room dialog | `ui/create_room` | API | done (#683) | T033 |
| 19 | Start a DM dialog | `ui/start_dm` | API | done (#683) | T033 |
| 20 | Resize panels, hide the room list | `ui/panel_sizes` | Bevy | done | T061 |
| 21 | Narrow and portrait layouts, rooms drawer | `ui/layout`, `ui/fit` | Bevy | done | T061 |

## Timeline

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 22 | Messages with sender, time and body | `ui/timeline` | API | done | – |
| 23 | Day dividers | `ui/timeline` | API (`day`) | done (#787) | T034 |
| 24 | Folded room notices (joins, setup) | `ui/timeline` | API (`RowKind`) | done (#787) | T034 |
| 25 | Call rows with Join | `ui/timeline` | API (`RowKind::Call`) | done (#787) | T034 |
| 26 | Sending and not-sent marks | `ui/timeline` | API (`status`) | done (#787) | T034 |
| 27 | "New messages" line and count | `ui/timeline/view/unread` | API | done (#829, #847) | T034 |
| 28 | Mark read while reading, focus aware | `client_bridge/receipts` | API | done (#829) | T034 |
| 29 | Load older history, keep place | `ui/timeline/history` | API | done (#829) | T034 |
| 30 | Who is typing | `ui/typing` | API | done (#855) | T034 |
| 31 | Arrival rise and channel-switch fade | `ui/timeline/arrive` | Bevy | – | look pass T093 (not in parity) |
| 32 | Mention highlight in messages | `ui/timeline` | API (`mentions_me`) | done (#787) | T034 |
| 33 | Quoted reply line | `ui/reply` | API (`quote`, `DraftsApi::reply_to`) | done (#697, #812) | T016, T035 |
| 34 | Reaction chips, press to toggle | `ui/timeline` | API | done | T035 |
| 35 | Edited mark | `ui/timeline` | API (`edited`) | done (#713) | T034 |
| 36 | Sender avatars | `ui/avatars` | Helper + Port | done (#855) | T014, T034 |
| 37 | Selectable text, copy | `ui/text_select` | Bevy | part (copy permalink and links; message text is not selectable yet, R2) | T037 (research R2) |
| 38 | Links open; matrix.to links open rooms | `ui/links` | API (`links`, `LinksApi::classify_link`) | done (#792) | T017, T037 |
| 39 | Copy a message's permalink | `ui/links` | API (`LinksApi::copy_permalink`) | done (#792) | T017, T037 |
| 40 | Message hover bar (react, reply, thread, more) | `ui/timeline` | Bevy | done | T035 |
| 41 | Sync failure notice on the timeline | `ui/timeline` | API (`failure`) | done (#787) | T034 |

## Composer and message actions

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 42 | Composer with drafts kept per room and thread | `ui/composer`, `ui/draft_sync` | API (drafts) | done | T038 |
| 43 | Send text | `ui/composer` | API | done | T038 |
| 44 | IME input, selection, clipboard in the composer | `ui/composer` | Bevy (widget) | part (iced text input; Alison's IME and paste hand check pending) | T038 (research R3) |
| 45 | @mention picker with avatars | `ui/mentions` | API | done (#674) | T039 |
| 46 | Reply to a message | `ui/reply` | API (`in_reply_to`) | done | T035 |
| 47 | Edit a message (and Up edits the last one) | `ui/edit` | API (`edit` + `CanEdit`) | done | T018, T040 |
| 48 | Delete a message, after asking | `ui/delete` | API (`redact` + `CanRedact`) | done | T040 |
| 49 | Emoji picker with search, sections, recent | `ui/emoji_picker` | API (`EmojiApi`) + Bevy (grid) | done (#797, #832) | T019, T041 |
| 50 | Typing notices sent | `ui/typing` | API | done | T038 |
| 51 | Threads: open, read, answer | `client_bridge` (thread) | API (`thread`, `open_thread`, `close_thread`) | done | T018, T042 |
| 52 | Attach a file (file chooser) | `ui/attach` | Port (`send_file`) + Platform (portal) | done (#844) | T018, T020, T043 |
| 53 | Paste a picture, preview, send | `ui/paste` | Port + Platform (clipboard) | done (#844) | T018, T020, T043 |
| 54 | Pictures in messages | `ui/media` | Port (`fetch_media`) + Helper (`picture`) | done (#745) | T014, T044 |
| 55 | Image viewer with zoom | `ui/image_viewer` | Bevy | done (#745) | T044 |
| 56 | Save a file to Downloads, open it | `ui/files` | Port + Helper (`saved_file`, `download_name`) | done (#745) | T014, T044 |

## Calls

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 57 | Call status line | `call/panel` | API | done | – |
| 58 | Join and leave a real call | `call/owner` | API + `photon-native` | done (#679, real account #742; real call in the T058 check) | T050 |
| 59 | Video tiles from lent pictures | `call/tiles` | API (`FrameSink`) | part (drawn in tests; nothing feeds remote slots to iced's sink in a real call yet, T098) | – |
| 60 | Video tiles from imported DMA-BUF | `photon-gpu-import` (shared) | API (`show_gpu_frame`) | part (#793 import works; same missing frame feed, T098) | – |
| 61 | Control bar: mic, camera, share, share audio, leave | `ui/call_bar` | API | done (#679) | T051 |
| 62 | Device picker for mic and camera | `ui/device_picker` | Partial | done (#734) | T022, T052 |
| 63 | Tile name pill, mute badge, speaking glow | `ui/stage_chrome`, `ui/mic_badge` | API (`ParticipantRow`, `CallPrefs`) | done (#733) | T053 |
| 64 | Avatar cards for people with no camera | `ui/stage_avatars` | API + Helper (avatars) | part (avatar card with initial; no picture yet) | T053 |
| 65 | Grid and focused (speaker) views | `call/stage`, `call/focused` | Bevy | done (#676) | T054 |
| 66 | Tile menu: volume, mute for me | `ui/tile_menu`, `ui/participants` | API (`set_participant_volume`) | done (#676) | T055 |
| 67 | "X is sharing, Watch" prompt | `share/panel` | API (`SharePromptVm`) | done (#732) | T056 |
| 68 | Share a screen or window (portal) | `share/*` | API + `photon-native` | done (#732) | T056 |
| 69 | Share audio and follow the active tab | `ui/call_bar` | API | done (#732) | T056 |
| 70 | Share from OBS (WHIP) | `obs/*` | API (`CallVm::obs_endpoint`) + `photon-native::obs` | part (#782 over the fake; real provider wiring in progress) | T023, T057 |
| 71 | What's-being-shared indicator | `share/indicator` | API (`ShareVm`) | done (#732) | T056 |
| 72 | Notice for media that cannot be shown | `call/unsupported` | API (`CallVm::unsupported`, T024) | done (#733) | T024, T053 |
| 73 | Call presence for the open room | `call/presence` | API (`CallVm::presence`, T024) | done (#679, #814) | T024, T051 |

## Watch party

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 74 | Chat folds while a share is watched | `ui/chat_fold` | Bevy | done (#824) | T065 |
| 75 | New messages as cards over the stream | `ui/chat_cards` | Bevy | done (#824) | T065 |
| 76 | Controls step aside when the mouse rests | `ui/watch_idle` | API (`CallApi::watch_activity`, `WatchVm`, T025) | done (#824) | T025, T065 |
| 77 | Zoom into a share (wheel, keys, zoom bar) | `ui/share_zoom`, `call/zoom` | Bevy | done (#809) | T066 |
| 78 | Pop a screen out into its own window | `ui/share_window`, `call/pop_out` | Bevy | done (#821) | T067 |
| 79 | Full screen a watched screen | `ui/share_window` | Bevy | done (#821) | T067 |

## Encryption

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 80 | Verify this session (emoji SAS) | `ui/verification` | API | done (#671) | T047 |
| 81 | Verify another user | `ui/verification` | API + Helper (`verify_user`) | done (#702) | T013, T047 |
| 82 | Set up recovery, see the key once | `ui/recovery` | API | done (#671) | T047 |
| 83 | Restore from recovery | `ui/recovery` | API | done (#671) | T047 |

## Settings, shortcuts and the rest

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 84 | Settings pages (account, calls, notifications, sounds, OBS, shortcuts, telemetry) | `ui/settings`, `settings/*` | API | done (spec 016 iced settings) | spec 016 (iced settings task) |
| 85 | Settings page buttons (account, telemetry) | `settings/sections` | API (settings actions as events; `SettingsApi::show_telemetry`, T026) | done (#766) | T026 |
| 86 | Keyboard shortcuts from the core's keymap | `ui/keymap` | API | done (#784) | T045 |
| 87 | Shortcuts help card (Ctrl+/) | `ui/keymap/shortcuts_help` | API | done (#784) | T045 |
| 88 | One focus model, visible focus rings | `ui/focus`, `ui/focus_ring` | Bevy | done (#784) | T045 |
| 89 | Desktop notifications, click opens the room | `notifications/*` | API (`Event::Notify`) + Platform | done (#698) | T020, T046 |
| 90 | Sound effects | `sounds` | API (`Event::PlaySound`) + Platform | done (#698) | T020, T046 |
| 91 | Save diagnostics | `ui/save_diagnostics`, `diagnostics_export` | Platform | – (not built) | T020, T046 |
| 92 | Telemetry to OTLP (opt-in) | `otlp/*` | Platform | done (#834) | T020 |
| 93 | Colour emoji in text | `emoji_font` | Bevy (font) | done (#797, #832) | T041 |

## Count

93 rows. iced: 6 done (1, 2, 10, 22, 57, 59), 6 in part (3, 11, 43, 63, 86, 88), 1
declined until research R1 (60), 80 not started. Contract: 45 rows are on the API already
and can be drawn now; 48 need contract or wiring work first (Helper, Port, Bevy logic,
Platform or Partial). Rows 9 and 31 belong to the later look pass (spec US7) and do not
count towards full parity, so full parity is 91 rows.
