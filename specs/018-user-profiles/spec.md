# Feature Specification: Discord-Style User Profiles

**Feature Branch**: `spec/018-user-profiles`

**Created**: 2026-12-18

**Status**: Draft

**Input**: Alison, 2026-12-18: "Something else I would like to do is work on the profiles of
users. I want to bring them more in line with like parity of what Discord has."

Builds on spec 015 (US2 member list, US9 own profile, US14 presence), spec 016 (logic lives in
`photon-core` behind `photon-api`) and spec 017 (every feature is drawn by both photon-bevy
and photon-iced, and the compiler makes sure of it).

## Why

On Discord, a person is one click away: click their name or picture anywhere and a card
shows who they are, what they are doing, what you share with them, and buttons to message,
call or mention them. Your own card is something you dress up.

In Photon today a person is a name string. Surveyed on main `b039e90`:

| Where | What Photon shows | What it cannot do |
|---|---|---|
| Timeline | display name (`TimelineRow::sender`, a string, no user id), avatar in Bevy | click a name or picture: nothing opens |
| @mention picker | name, avatar, user id (`client_port::room_members`) | open the person |
| Call tile | name pill, mic state; right-click menu: volume, mute for me, watch screen | see who they are, message them |
| Settings, Account | "Signed in as" user id, recovery key, sign out | change name, picture or anything else |
| Room | no member list (spec 015 US2, not built) | |

So the gap is almost the whole feature, not polish.

## What Matrix can carry (December 2026)

| Discord | Matrix | State | Photon needs |
|---|---|---|---|
| Display name, avatar | `displayname`, `avatar_url` | stable | own editing (SDK `Account::set_display_name`, `upload_avatar`) |
| Server nickname / server avatar | per-room `m.room.member` displayname/avatar | stable | read already; editing new |
| Username | the user id `@name:server` | stable | show it, copy it |
| Local time | `m.tz` profile field (MSC4175, spec v1.16) | stable | read/write |
| Custom profile fields | extended profiles, `m.profile_fields` capability (MSC4133, spec v1.16) | stable; server must allow | capability check |
| Pronouns | MSC4592 "Extensible User Pronouns" (supersedes MSC4247, closed December 2026) | proposal: unstable key exactly as the MSC names it | R1 |
| Custom status (emoji + text) | MSC4426 `org.matrix.msc4426.status` | proposal; matrix-sdk 0.20 `Account::set_status` behind `unstable-msc4426` | enable feature |
| "In a call" badge | MSC4426 `org.matrix.msc4426.call` | proposal, same SDK feature | set on join/leave |
| Online / idle / offline | `m.presence` online / unavailable / offline | stable; on for Alison's server, some servers turn it off | hide dots when absent |
| Do not disturb | MSC3026 `org.matrix.msc3026.busy` presence | proposal; needs `msc3026_enabled` in Synapse (home-cluster PR 1947) | US4 |
| About me (bio), banner | no MSC that clients agree on | our namespace `com.alisonjenkins.photon.*` unless R1 finds a shared key | R1 |
| Roles | room power levels (Admin 100, Moderator 50, custom) | stable | label from power level |
| Mutual servers | rooms and spaces both accounts are in | computed locally from joined rooms; MSC2666 server endpoint is unstable | local first |
| Member since | `m.room.member` join event time, per room | stable | per room only |
| Private note on a user | none: account data in our namespace | ours | P2 |
| Verified badge | cross-signing (already in core, `verify_user`) | stable | show it |
| Block | ignore list (`m.ignored_user_list`) | stable | |
| Profile theme colours, effects, decorations (Nitro) | none | ours | P3, cosmetic |

Constitution VII applies: unstable prefixes exactly as each proposal names them, our own
`com.alisonjenkins.photon.` namespace for anything with no proposal, and every extra field
degrades to nothing when another client or server lacks it. Profile fields are public to
anyone who can look the user up, so the editor says so beside each field.

## Decisions

- **2026-12-18, Alison (card)**: carry all the Discord-style fields (name, picture, pronouns,
  custom status, local time, about me, banner, presence) **plus Do Not Disturb**. DND uses
  MSC3026 busy presence, enabled on her homeserver by home-cluster PR 1947, and falls back
  to online with the custom status on servers without it.

## User stories

### US1 - Open a person's card (P1)

Clicking or tapping a person's name or picture anywhere (timeline sender, mention pill,
member list, call tile, room list DM, typing line) opens a card beside it, as on Discord.
Escape or clicking outside closes it.

The card shows, top to bottom, only what exists: banner (or a colour from their avatar),
avatar with presence dot, display name, room nickname if different, user id with copy,
pronouns, custom status, verified badge, local time ("14:05 for them"), about me, roles in
this room, member of this room since, and rooms and spaces in common (count, expands to the
list). Buttons: Message (opens or starts the DM), Call (starts a call in the DM), Mention
(puts the pill in the composer), and a menu with Copy user ID, Verify, Ignore, and for
moderators Kick and Ban (spec 015 US13).

**Acceptance**: clicking Alice's name in the timeline shows her card with name, user id and
Message; a field she has not set takes no space; a field the server refuses to return never
shows an error inside the card.

### US2 - Room member list (P1)

The member list from spec 015 US2, grouped Discord-style by role (Admins, Moderators,
Members), online first when presence is available, with avatar, name and status line. Each
row opens the US1 card. This is where US1 is reached most, so it lands with or right after
US1.

### US3 - Edit my profile (P1)

Settings gains a Profile page with a live preview of my own card: display name, picture,
pronouns, custom status (emoji, text, clear after), time zone (default: the OS zone, with
"don't share"), about me, banner. Fields the server cannot store are shown disabled with the
reason, never silently dropped. My own card (click my avatar) has Edit profile.

### US4 - Presence and status (P2)

Online, idle (after N minutes without input, and when the window is hidden), Do Not
Disturb (MSC3026 busy; also silences Photon's notification sounds and pop-ups), invisible
(sends offline), shown as a dot on avatars in the member list, DMs and cards. Custom status
shows under names in the member list. In a call, MSC4426 `call` is set so others see it.
Nothing polls: presence comes from sync (FR-037 of spec 015).

### US5 - Per-room profile (P2)

Set a nickname and picture for one room or space ("server profile" on Discord), from the
room's menu or my card in that room.

### US6 - Private notes and cosmetics (P3)

A private note on any user, kept in my encrypted account data and shown only on my
devices. Profile accent colour. Decorations and effects stay out of scope.

## Requirements

- **FR-001**: All profile logic (fetching, caching, merging global and room profile, mutual
  rooms, role labels, local time, field validation) MUST live in `photon-core`; the card,
  member list and editor are `photon-api` view models (`ProfileCardVm`, `MemberListVm`,
  `ProfileEditorVm`) that photon-bevy and photon-iced both draw, enforced by the spec 017
  `Frontend` contract.
- **FR-002**: `TimelineRow`, call tiles and mention pills MUST carry the user id so any of
  them can open the card.
- **FR-003**: A card MUST open from cached data immediately and fill in fetched fields as
  they arrive (one profile request per user, cached with a short TTL, refetched on
  `m.room.member` changes). Opening a card MUST NOT block on the network.
- **FR-004**: Extended fields MUST be read and written only when the server advertises
  `m.profile_fields` (and allows the key); otherwise they are hidden on others' cards and
  disabled in the editor with the reason.
- **FR-005**: Fields with no stable key MUST use the proposal's unstable key exactly, or
  `com.alisonjenkins.photon.<field>`, recorded in the protocol-versions record (constitution
  VII). Text fields have length limits (status 256 bytes as MSC4426, about me 1024 chars)
  and are drawn as plain text; links in about me are the only rich content.
- **FR-006**: Mutual rooms MUST be computed locally from rooms this device knows; the
  MSC2666 endpoint MAY be used when the server advertises it.
- **FR-007**: No per-frame or polling work while a card is closed; an open card's local
  time ticks once a minute.
- **FR-008**: Avatars and banners MUST go through the existing avatar cache and the decoder
  sandbox (spec 010); banners are downscaled to the card width.

## Success criteria

- **SC-001**: From any of the five places in US1, a person's card opens in under 100 ms
  with cached data, in both GUIs.
- **SC-002**: A name, picture, pronouns, status and time zone set in Photon show in another
  client that reads those keys, and vice versa (fixture tests pin the wire shape).
- **SC-003**: Against a server without extended profiles, everything except the extended
  fields still works and nothing shows an error.
- **SC-004**: Idle CPU and RSS unchanged with the member list open (measured as in spec 016).

## Prioritised build order (small PRs off main, TDD)

1. Core: `UserProfile` model, profile port on `ClientPort` (fake + real), cache, merge of
   global and room profile, role label, local time. Unit tests first.
2. API: `ProfileCardVm` + `Command::OpenProfile(UserId)`; user id on `TimelineRow`, call
   tiles and mentions.
3. Bevy card, then iced card (contract forces both).
4. Member list VM + both GUIs (spec 015 US2).
5. Mutual rooms and spaces (local).
6. Own profile editor: name and picture (stable), then `m.tz`.
7. Extended fields: capability check, pronouns, custom status (enable SDK
   `unstable-msc4426`), about me, banner.
8. Presence dots and idle/invisible (needs server presence on).
9. Per-room nickname and picture.
10. Private notes, accent colour.

## Research to do

- **R1**: exact unstable keys for pronouns (MSC4592, which superseded MSC4247), about me and banner
  (Commet, Sable, Cinny forks), so Photon interoperates where a shared key exists.
- **R2** (done 2026-12-18): Alison's homeserver runs Synapse 1.163.0 (matrix-stack 26.10.2,
  MAS). Extended profile fields work on the stable `/profile/{user}/{key}` path
  (`uk.tcpip.msc4133.stable: true`), so pronouns, status, about me and banner need no server
  change. Presence is on (Synapse default). MSC2666 mutual rooms is off (404), which FR-006
  already covers by computing locally. MSC3026 busy presence is off; Do not disturb would
  need `msc3026_enabled` in home-cluster. MAS does not lock name or picture changes.
  `require_auth_for_profile_requests` is on, so profiles are fetched signed in only.
