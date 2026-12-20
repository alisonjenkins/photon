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
| 4 | Sign out, warning when this device holds the only keys | `ui/sign_out` | Helper (`sign_out`) | – | T011, T046 |
| 5 | Startup error when no GPU is usable | `ui/startup_error` | API (`StringsApi`); the GPU probe stays per GUI | – | T021 |
| 6 | Sync-lost banner with retry | `ui/sync_banner` | API (`SyncApi`) | – | T012, T036 |
| 7 | Reconnect when the network changes | `network.rs` | Helper (`network`) + Platform | done (`photon_native::network::follow`, T029) | T020 |
| 8 | Browser passphrase gate for the secret store | `ui/passphrase` | Helper (`passphrase`) | – | T013, T048 |
| 9 | Signed-out backdrop and logo | `ui/backdrop`, `ui/logo` | Bevy (3D) | – | look pass T092 (not in parity) |

## Room list and navigation

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 10 | Room list with names, order and unread badges | `ui/room_list` | API | done | – |
| 11 | Mention counts and lit mentions | `ui/room_list` | API | done | T030 |
| 12 | Room avatars | `ui/avatars` | Helper (`avatars`) + Port (media) | part (initial disc; pictures after T044) | T014, T030 |
| 13 | Who is in a room's call, on its row | `ui/room_list` | API (`RoomRow::call`) | done | T030 |
| 14 | Spaces rail with badges | `ui/room_list` | API (`NavigationApi`) | – | T015, T031 |
| 15 | Room switcher card (Ctrl+K) | `ui/room_switcher` | API (`NavigationApi::switcher`) | – | T015, T032 |
| 16 | Next and previous room keys | `ui/keymap` | API (`NavigationApi::step_room`) | – | T015, T032 |
| 17 | Accept or decline an invite | `ui/invite` | API | – | T033 |
| 18 | Create a room dialog | `ui/create_room` | API | – | T033 |
| 19 | Start a DM dialog | `ui/start_dm` | API | – | T033 |
| 20 | Resize panels, hide the room list | `ui/panel_sizes` | Bevy | done | T061 |
| 21 | Narrow and portrait layouts, rooms drawer | `ui/layout`, `ui/fit` | Bevy | done | T061 |

## Timeline

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 22 | Messages with sender, time and body | `ui/timeline` | API | done | – |
| 23 | Day dividers | `ui/timeline` | API (`day`) | – | T034 |
| 24 | Folded room notices (joins, setup) | `ui/timeline` | API (`RowKind`) | – | T034 |
| 25 | Call rows with Join | `ui/timeline` | API (`RowKind::Call`) | – | T034 |
| 26 | Sending and not-sent marks | `ui/timeline` | API (`status`) | – | T034 |
| 27 | "New messages" line and count | `ui/timeline/view/unread` | API | – | T034 |
| 28 | Mark read while reading, focus aware | `client_bridge/receipts` | API | – | T034 |
| 29 | Load older history, keep place | `ui/timeline/history` | API | – | T034 |
| 30 | Who is typing | `ui/typing` | API | – | T034 |
| 31 | Arrival rise and channel-switch fade | `ui/timeline/arrive` | Bevy | – | look pass T093 (not in parity) |
| 32 | Mention highlight in messages | `ui/timeline` | API (`mentions_me`) | – | T034 |
| 33 | Quoted reply line | `ui/reply` | API (`quote`, `DraftsApi::reply_to`) | – | T016, T035 |
| 34 | Reaction chips, press to toggle | `ui/timeline` | API | done | T035 |
| 35 | Edited mark | `ui/timeline` | API (`edited`) | – | T034 |
| 36 | Sender avatars | `ui/avatars` | Helper + Port | – | T014, T034 |
| 37 | Selectable text, copy | `ui/text_select` | Bevy | – | T037 (research R2) |
| 38 | Links open; matrix.to links open rooms | `ui/links` | API (`links`, `LinksApi::classify_link`) | – | T017, T037 |
| 39 | Copy a message's permalink | `ui/links` | API (`LinksApi::copy_permalink`) | – | T017, T037 |
| 40 | Message hover bar (react, reply, thread, more) | `ui/timeline` | Bevy | done | T035 |
| 41 | Sync failure notice on the timeline | `ui/timeline` | API (`failure`) | – | T034 |

## Composer and message actions

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 42 | Composer with drafts kept per room and thread | `ui/composer`, `ui/draft_sync` | API (drafts) | done | T038 |
| 43 | Send text | `ui/composer` | API | done | T038 |
| 44 | IME input, selection, clipboard in the composer | `ui/composer` | Bevy (widget) | – | T038 (research R3) |
| 45 | @mention picker with avatars | `ui/mentions` | API | – | T039 |
| 46 | Reply to a message | `ui/reply` | API (`in_reply_to`) | done | T035 |
| 47 | Edit a message (and Up edits the last one) | `ui/edit` | API (`edit` + `CanEdit`) | done | T018, T040 |
| 48 | Delete a message, after asking | `ui/delete` | API (`redact` + `CanRedact`) | done | T040 |
| 49 | Emoji picker with search, sections, recent | `ui/emoji_picker` | API (`EmojiApi`) + Bevy (grid) | – | T019, T041 |
| 50 | Typing notices sent | `ui/typing` | API | done | T038 |
| 51 | Threads: open, read, answer | `client_bridge` (thread) | API (`thread`, `open_thread`, `close_thread`) | done | T018, T042 |
| 52 | Attach a file (file chooser) | `ui/attach` | Port (`send_file`) + Platform (portal) | – | T018, T020, T043 |
| 53 | Paste a picture, preview, send | `ui/paste` | Port + Platform (clipboard) | – | T018, T020, T043 |
| 54 | Pictures in messages | `ui/media` | Port (`fetch_media`) + Helper (`picture`) | – | T014, T044 |
| 55 | Image viewer with zoom | `ui/image_viewer` | Bevy | – | T044 |
| 56 | Save a file to Downloads, open it | `ui/files` | Port + Helper (`saved_file`, `download_name`) | – | T014, T044 |

## Calls

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 57 | Call status line | `call/panel` | API | done | – |
| 58 | Join and leave a real call | `call/owner` | API + `photon-native` | – | T050 |
| 59 | Video tiles from lent pictures | `call/tiles` | API (`FrameSink`) | done | – |
| 60 | Video tiles from imported DMA-BUF | `call/gpu_import` | API (`show_gpu_frame`) | declined (wgpu 27) | T070 (research R1) |
| 61 | Control bar: mic, camera, share, share audio, leave | `ui/call_bar` | API | – | T051 |
| 62 | Device picker for mic and camera | `ui/device_picker` | Partial | – | T022, T052 |
| 63 | Tile name pill, mute badge, speaking glow | `ui/stage_chrome`, `ui/mic_badge` | API (`ParticipantRow`, `CallPrefs`) | part (names) | T053 |
| 64 | Avatar cards for people with no camera | `ui/stage_avatars` | API + Helper (avatars) | – | T053 |
| 65 | Grid and focused (speaker) views | `call/stage`, `call/focused` | Bevy | – | T054 |
| 66 | Tile menu: volume, mute for me | `ui/tile_menu`, `ui/participants` | API (`set_participant_volume`) | – | T055 |
| 67 | "X is sharing, Watch" prompt | `share/panel` | API (`SharePromptVm`) | – | T056 |
| 68 | Share a screen or window (portal) | `share/*` | API + `photon-native` | – | T056 |
| 69 | Share audio and follow the active tab | `ui/call_bar` | API | – | T056 |
| 70 | Share from OBS (WHIP) | `obs/*` | API (`CallVm::obs_endpoint`) + `photon-native::obs` | part (drawn over the fake; the real provider comes with T029's wiring) | T023, T057 |
| 71 | What's-being-shared indicator | `share/indicator` | API (`ShareVm`) | – | T056 |
| 72 | Notice for media that cannot be shown | `call/unsupported` | API (`CallVm::unsupported`, T024) | – | T024, T053 |
| 73 | Call presence for the open room | `call/presence` | API (`CallVm::presence`, T024) | – | T024, T051 |

## Watch party

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 74 | Chat folds while a share is watched | `ui/chat_fold` | Bevy | – | T065 |
| 75 | New messages as cards over the stream | `ui/chat_cards` | Bevy | – | T065 |
| 76 | Controls step aside when the mouse rests | `ui/watch_idle` | API (`CallApi::watch_activity`, `WatchVm`, T025) | – | T025, T065 |
| 77 | Zoom into a share (wheel, keys, zoom bar) | `ui/share_zoom`, `call/zoom` | Bevy | – | T066 |
| 78 | Pop a screen out into its own window | `ui/share_window`, `call/pop_out` | Bevy | – | T067 |
| 79 | Full screen a watched screen | `ui/share_window` | Bevy | – | T067 |

## Encryption

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 80 | Verify this session (emoji SAS) | `ui/verification` | API | – | T047 |
| 81 | Verify another user | `ui/verification` | API + Helper (`verify_user`) | – | T013, T047 |
| 82 | Set up recovery, see the key once | `ui/recovery` | API | – | T047 |
| 83 | Restore from recovery | `ui/recovery` | API | – | T047 |

## Settings, shortcuts and the rest

| # | Feature | Bevy module | Contract | iced | Task |
|---|---------|-------------|----------|------|------|
| 84 | Settings pages (account, calls, notifications, sounds, OBS, shortcuts, telemetry) | `ui/settings`, `settings/*` | API | – | spec 016 (iced settings task) |
| 85 | Settings page buttons (account, telemetry) | `settings/sections` | API (settings actions as events; `SettingsApi::show_telemetry`, T026) | – | T026 |
| 86 | Keyboard shortcuts from the core's keymap | `ui/keymap` | API | part (Tab only) | T045 |
| 87 | Shortcuts help card (Ctrl+/) | `ui/keymap/shortcuts_help` | API | – | T045 |
| 88 | One focus model, visible focus rings | `ui/focus`, `ui/focus_ring` | Bevy | part (`FocusableButton`) | T045 |
| 89 | Desktop notifications, click opens the room | `notifications/*` | API (`Event::Notify`) + Platform | – | T020, T046 |
| 90 | Sound effects | `sounds` | API (`Event::PlaySound`) + Platform | – | T020, T046 |
| 91 | Save diagnostics | `ui/save_diagnostics`, `diagnostics_export` | Platform | – | T020, T046 |
| 92 | Telemetry to OTLP (opt-in) | `otlp/*` | Platform | – | T020 |
| 93 | Colour emoji in text | `emoji_font` | Bevy (font) | – | T041 |

## Count

93 rows. iced: 6 done (1, 2, 10, 22, 57, 59), 6 in part (3, 11, 43, 63, 86, 88), 1
declined until research R1 (60), 80 not started. Contract: 45 rows are on the API already
and can be drawn now; 48 need contract or wiring work first (Helper, Port, Bevy logic,
Platform or Partial). Rows 9 and 31 belong to the later look pass (spec US7) and do not
count towards full parity, so full parity is 91 rows.
