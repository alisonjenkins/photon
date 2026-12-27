# Parity Table: Element vs Photon (spec 021)

Surveyed 2026-12-22: Element Web and Desktop `develop` at `9567598`, Element Call at `dc8c8a2`,
Photon `main` at `afe71b6`, matrix-sdk 0.20.1. Read from source; no app was run.

One row per thing Element offers that Photon does not. **Size** is an estimate in PRs: S one,
M two or three, L four or more. **Phase** is when it is planned. **Spec** is where its behaviour
is written: a user story (US) of [spec 015](../015-ux-gaps/spec.md), or a story (S) of
[this one](spec.md). **Status** is **–**, **part** or **done**; as with spec 017, a batch docs
PR updates it, not the feature PRs.

Features beyond this table, from Element's issue trackers, Discord, Zoom and Teams, wait in the
[backlog](backlog.md).

## Calls

| # | Missing in Photon | Photon on 2026-12-22 | Size | Phase | Spec | Status |
|---|---|---|---|---|---|---|
| C1 | Ring people and be rung, with Join and Decline | Reads call notifications as a timeline line; never sends one | M | 1 | 015 US1 | done (#1010, #1033, #1238, #1240, #1270) |
| C2 | Calls with people on other homeservers | Joins only its own server’s media server; Element Call joins everyone’s | L | 1 | S2 | done (#1013, #1028, #1046) |
| C3 | Drop out of the call list after a crash | Lingers for up to 4 hours; no delayed leave | M | 1 | S2 | done (#1014) |
| C4 | Check microphone, camera and speaker before joining | Microphone and camera picked in a call; no speaker choice | M | 1 | 015 US5 | done (#1020, #1034) |
| C5 | Raise hand and emoji reactions | None | M | 2 | 015 US16 | done (#1118) |
| C6 | Voice-only calls | Every call is announced as video | S | 2 | S1 | done (#1133) |
| C7 | Push to talk | None; Element Call uses the space bar | M | 2 | 015 US7 | done (#1102, #1383) |
| C8 | Low bandwidth mode | None | S | 3 | S1 | done (#1373) |
| C9 | Choose camera and share resolution, frame rate, bitrate and codec | Camera fixed at up to 720p | M | 3 | S1 | done (#1233 size, frame rate and bitrate, #1375 sharp text, #1510 60 pictures a second, #1511 codec) |
| C10 | Small floating call window | Screens pop out, the call does not | M | 3 | S1 | done (#1374) |
| C11 | Matrix 2.0 calls (sticky events) | Sends the older membership, still Element Call’s default | M | 3 | S1 | part (#1524 reads them; still joins the older way) |

## Messages

| # | Missing in Photon | Photon on 2026-12-22 | Size | Phase | Spec | Status |
|---|---|---|---|---|---|---|
| M1 | Formatted text, code blocks, quotes, lists, spoilers, both ways | Plain text only | L | 1 | 015 US3 | done (#1012, #1023, #1264, #1282 tables) |
| M2 | Retry or delete a message that failed to send | Shows “not sent” with no way to act | S | 1 | S3 | done (#1021, #1280) |
| M3 | Start a thread, list a room’s threads, see unread threads everywhere | Opens threads that already exist | M | 2 | 015 US13; S4 (list) | done (#1124, #1126 list with unread marks, #1535 a window of its own, #1705 marks for unread threads outside their room’s list, #1794 replies among the room’s messages) |
| M4 | Forward, pin with a banner, report, view source | None | M | 2 | 015 US13 | done (#1110 forward, #1121 pin, #1163 source, #1164 report) |
| M5 | See a message’s edit history | “Edited” mark only | S | 3 | S4 | done (#1171) |
| M6 | Record and play voice messages | Shown as a file | M | 2 | 015 US12; S5 (record) | done (#1401 play, #1466 record, #1575 as text, #1580 speed) |
| M7 | Play video and audio in the timeline | Shown as a file | L | 2 | 015 US12 | done (#1484 MP4, #1505 and #1590 sound, #1538 WebM, #1576) |
| M8 | Animated GIFs and stickers | Stickers are a line of text | M | 2 | 015 US12 | done (#1146, #1152, #1201) |
| M9 | Vote in, create and end polls | A line of text | M | 2 | 015 US12; S7 (create) | done (#1142, #1263) |
| M10 | See who has read what; send private receipts | Sends public receipts, shows none | M | 2 | 015 US14 | done (#1145) |
| M11 | Search a room or every room | None | L | 2 | 015 US11 | done (#1078, #1566 older history) |
| M12 | Drag and drop, several files at once, captions | One file at a time | M | 2 | S5 | done (#1130, #1800 rename, reorder and add files) |
| M13 | Jump to latest | Has “new messages” only | S | 2 | 015 US16 | done (#1103, #1797 a room opens where it was left) |
| M14 | Warn when a message came from an unverified device | The client layer knows, but no screen shows it | S | 2 | S6 | done (#1101) |
| M15 | Complete emoji and room names while typing; slash commands | Completes people only | M | 3 | S7 | done (#1084 emoji, #1212 rooms, #1191 commands, #1273 skin tones, #1802 own text shortcuts) |
| M16 | Link previews | None | M | 3 | 015 US16 | done (#1310) |
| M17 | A room’s files list; next and previous picture | One picture at a time | M | 3 | S8 | done (#1179, #1506) |
| M18 | Strip location data from photos before sending (Labs in Element) | Not offered | S | 3 | S5 | done (#1311) |
| M19 | Export a chat | None | M | 3 | S8 | done (#1189) |
| M20 | Jump to a date (Labs in Element) | None | S | 3 | S8 | done (#1169, #1796 the date while scrolling) |
| M21 | Custom emoji and sticker packs, animated ones too (Element does not have them; added 2026-12-22) | None | L | 3 | S15 | done (#1704 limits, #1707 shown, #1710 hiding, #1713 and #1724 moving, #1716 by name, #1718 picker, #1720 everywhere, #1722 making packs, #1725 fuzzed, #1727 packs by the old name; tried with Cinny 5.0.3) |

## Rooms and people

| # | Missing in Photon | Photon on 2026-12-22 | Size | Phase | Spec | Status |
|---|---|---|---|---|---|---|
| R1 | Room panel with topic, people, Invite and Leave | Member list only; a room can’t be left | M | 1 | 015 US2 | done (#1022 leave, #1057, #1086 invite) |
| R2 | Change a room’s name, topic and picture | Set only when creating it, without a picture | S | 1 | 015 US2 | done (#1066) |
| R3 | Find people by name | Needs a full Matrix ID | S | 1 | 015 US4 | done (#1041) |
| R4 | Join by address or link, browse public rooms, see a space’s other rooms | Links open only rooms you’re in | M | 1 | 015 US4 | done (#1047, #1071, #1080) |
| R5 | Right-click a room: favourite, low priority, mark read or unread, leave | None | M | 2 | 015 US8, US16 | done (#1099, #1128, #1168) |
| R6 | Filter by unread, people, favourites or mentions; sections and sorting | One list per space | M | 2 | 015 US16; S11 (filters) | done (#1138 filters, #1227 sorting, #1351 and #1498 headings, #1529 and #1581 by hand) |
| R7 | Notifications per room, account defaults, keywords | One desktop on/off switch | M | 2 | 015 US8 | done (#1100, #1119, #1244, #1248, #1254, #1261, #1355, #1428) |
| R8 | Remove, ban and unban people; change their role | Moderators can delete messages only | M | 2 | 015 US13 | done (#1105, #1540 across a space) |
| R9 | Ignore someone, block invites, hide media from strangers | None | M | 2 | S9 | done (#1143, #1222, #1414, #1551, #1553) |
| R10 | Full room settings: who can join, history, addresses, permissions | None | L | 3 | S10 | done (#1252, #1358, #1360, #1403) |
| R11 | Follow a room to its upgraded replacement | A notice, with no link to the new room | S | 2 | S10 | done (#1117, #1194) |
| R12 | Create and manage spaces | Shows spaces only | L | 3 | S11 | done (#1290, #1304, #1441, #1470, #1567) |
| R13 | Ask to join a room (Labs in Element) | None | M | 3 | S10 | done (#1278, #1291) |

## Account and security

| # | Missing in Photon | Photon on 2026-12-22 | Size | Phase | Spec | Status |
|---|---|---|---|---|---|---|
| A1 | See, rename, verify and sign out your sessions | None | M | 2 | 015 US9 | done (#1112, #1277, #1284) |
| A2 | Change your profile picture | Name, status, pronouns, about and time zone can be changed | S | 2 | 015 US9 | done (#1165) |
| A3 | Reset your identity, change the recovery key, export keys | Set up and restore recovery only | M | 2 | S12 | done (#1150, #1160, #1299, #1300, #1306) |
| A4 | Warn when someone’s identity changes | None | S | 2 | S6 | done (#1140) |
| A5 | Find the server from a user ID; show only its sign-in methods; sign-up link | Asks for the server and shows both methods | M | 2 | 015 US15 | done (#1166, #1326, #1348) |
| A6 | Sign in or link a device by QR code | None | M | 3 | 015 US15 | done (#1288, #1422) |
| A7 | Links to the server’s page for password, email and closing the account | None | S | 3 | S12 | done (#1253) |

## The app

| # | Missing in Photon | Photon on 2026-12-22 | Size | Phase | Spec | Status |
|---|---|---|---|---|---|---|
| D1 | Text size | Fixed | S | 2 | 015 US10 | done (#1109, #1626 for messages alone) |
| D2 | Light, high-contrast and compact looks | Dark only | M | 3 | 015 US17; S14 (light, compact) | done (#1182 compact, #1274 accent colour, #1469 and #1530 light and high contrast, #1619 own messages stand out, #1680 black) |
| D3 | Screen reader support | None | L | 3 | 015 US10 | part (#1684, #1688, #1697: Linux; not tried with Orca itself yet) |
| D4 | Tray icon, start at login, unread count on the taskbar | None | M | 3 | 015 US8; S13 (tray, login) | part (#1148 login, #1180 tray) |
| D5 | Open Matrix links from other apps, automatic updates, spell check | None | M | 3 | S13 | part (#1161 and #1386 links, #1196 spell check) |
| D6 | Other languages | English only | L | 3 | 015 US17 | done (#1668, #1673, #1676: German; texts of new features are translated as they come) |
| D7 | Time format, and hiding joins and leaves | Fixed; joins are folded together | S | 3 | S14 | done (#1098, #1125, #1285) |

## Left out

Not planned, and not counted above: widgets, integration managers and Jitsi rooms; legacy
one-to-one calls and the dial pad (spec 009); identity servers; usage analytics, surveys and work
modules; location sharing and maps; maths, a PDF viewer and chat effects.
