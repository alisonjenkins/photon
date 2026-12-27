---
description: "Tasks for spec 021: parity with Element"
---

# Tasks: Parity with Element

**Input**: [spec.md](spec.md), [parity.md](parity.md), [spec 015](../015-ux-gaps/spec.md).

**Tests**: mandatory (constitution III). Each task adds its failing test first: contract cases in
`photon-api/src/contract/`, core tests over the fake port, iced tests driving the control.
Mutation runs cover only the diff.

**Working rules**: [parallel lanes](../../docs/parallel-lanes.md). Branch from `main`, one PR per
task, core call and iced screen together, new files, no status ticks here from feature PRs.

**Format**: `[ID] [P?] [Gap] Description`. `[P]` can run beside other `[P]` tasks.

## Phase 0: Groundwork

- [ ] T001 The desktop client follows `main` on iced (spec 017 T080)
- [ ] T002 The build fails while iced declines an action or leaves an area undrawn; a core call
      must name its action; Bevy may decline with `VrOnly`
- [x] T003 [P] Right-hand side panel in iced holding one page at a time (members, thread and the
      room panel), with Back and Close, and the narrow layout's full-width form. The members list
      and thread move into it
- [x] T004 [P] Right-click menu widget in iced: opens at the pointer, closes on Escape and outside
      clicks, arrow keys and Enter work, and Menu or Shift+F10 opens it from the keyboard

## Phase 1: Daily use

Four lanes, one thread each. Tasks inside a lane are in order unless marked `[P]`.

### Lane A: calls

- [x] T010 [C1] Being rung: the core turns a call notification for me into a ringing state with
      its caller, kind and lifetime; a card with Join and Decline, the ringtone, a desktop
      notification; it stops when answered or declined on another device, or when time runs out
- [x] T011 [C1] Ringing others: send the notification when I start a call, ringing in a DM and
      notifying in a group; missed and declined calls show in the timeline
- [x] T012 [C3] Check delayed events on the homeserver, then schedule a leave on join, restart it
      while in the call, and send it on leaving; without support, today's behaviour stays
- [x] T013 [P] [C4] Choose the speaker, in the call bar's menus and Settings
- [x] T014 [C4] Check before joining: camera preview, microphone level, the three devices; can be
      skipped for good

### Lane B: calls across homeservers

- [x] T020 [C2] `test-env` runs a second homeserver with its own media server, federated with the
      first, and the call harness has a test that fails today
- [x] T021 [C2] The core works out each member's media server and the set to connect to, as a pure
      rule with tests
- [x] T022 [C2] A session per media server: publish on one, subscribe on every one; keys go to all
- [x] T023 [C2] Joining, leaving and failing of one server mid-call touches only its people

### Lane C: messages

- [x] T030 [M2] Failed sends say why and offer Retry and Delete, files included, also after a
      restart
- [x] T031 [M1] The core parses `formatted_body` into a safe tree of the allowed set; fuzzed;
      anything else becomes text
- [x] T032 [M1] iced draws the tree: inline styles, links and mentions, still selectable
- [x] T033 [M1] iced draws blocks: code with Copy, quotes, lists, headings, spoilers
- [x] T034 [M1] Markdown typed in the composer, and in an edit, is sent as formatted body with its
      plain fallback

### Lane D: rooms

- [x] T040 [R1] Room panel: name, topic, picture, encryption, people (needs T003)
- [x] T041 [R1] Leave, with a warning for a DM and for the last admin
- [x] T042 [R3] Find people by name in Start chat, with a full Matrix ID still accepted
- [x] T043 [R1] Invite from the room panel, using T042's search
- [x] T044 [P] [R2] Change the name, topic and picture, read-only without the power
- [x] T045 [R4] Preview and join a room from an address or link
- [x] T046 [R4] Browse and search the server's public rooms
- [x] T047 [R4] A space's rooms I have not joined, with Join

**Checkpoint**: SC-001 and SC-002, on Alison's account, before Phase 2 starts.

## Phases 2 and 3

The rows of [parity.md](parity.md) with that phase, broken into tasks here when Phase 1 is close
to done. Order for Phase 2: R7, A1, M11, A3 first; M6 and M7 wait for the decoder sandbox
(spec 010), which is not built yet.

M21 comes after M1, M8 and M15, in this order, each safe to ship alone: show custom emoji and
stickers from others with every limit of FR-007 to FR-010; then pick and send them; then make and
manage packs. Its limits and steps are in [emoji-packs.md](emoji-packs.md).
