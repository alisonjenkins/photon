# Plan: custom emoji and sticker packs (M21)

What S15 and FR-007 to FR-011 of [spec.md](spec.md) ask for, with the numbers they leave open.
The format is [MSC2545](https://github.com/matrix-org/matrix-spec-proposals/blob/main/proposals/2545-emotes.md),
part of Matrix since July 2026. Read on 2026-12-26.

## What is there already

- Stickers from others are drawn, and moving pictures play (M8). `photon-core/src/moving.rs`
  decodes GIF, WebP and PNG animations within limits, in pure Rust.
- `photon-core/src/formatted.rs` reads messages. An `<img>` is replaced by its `alt` or `title`
  today, and nothing is fetched.
- `photon-core/src/media.rs` fetches a picture once for all who hold it and decodes at most two at
  a time.

## The limits

All are constants in one new file, `photon-core/src/emoticon.rs`, each with a test just under and
just over it.

| What | Limit | Over it |
|---|---|---|
| Address | `mxc:` only, asked of the user's own homeserver | the name shows, nothing is fetched |
| Format, told from the bytes | PNG, JPEG, WebP, GIF | the name shows |
| Download | 512 KiB for an emoji, 2 MiB for a sticker; stopped there, whatever the size it claims | the name shows |
| Picture size | 1,024 px a side for an emoji, 2,048 px for a sticker, read from the header before decoding | the name shows |
| Memory while decoding | 8 MiB for an emoji, 32 MiB for a sticker | the name shows |
| Kept size | 64 px a side for an emoji, 512 px for a sticker | made smaller |
| Frames | 120 for an emoji, 240 for a sticker | the first frame |
| Pixels decoded for one animation | 32 million for an emoji, 128 million for a sticker | the first frame |
| Memory of one animation's frames | 2 MiB for an emoji; 16 MiB for a sticker, whose frames are first made smaller, down to 128 px | the first frame |
| Frame rate | 30 a second; a faster one keeps its length and drops frames | |
| Different emoji in a message | 50 | the names of the rest show |
| Emoji in a message, counting repeats | 200 | the names of the rest show |
| Pictures read from a pack | 500 (an event of 64 KiB holds about 400) | the rest is left out |
| Packs read from a room | 50 | the rest is left out |
| Name (shortcode) | 100 bytes of `a-z A-Z 0-9 - _` to send one; others still show | not offered |
| Description of a picture, name of a pack | 200 characters shown | cut |
| Parent spaces followed | 5, each once | the chain ends there |
| Memory for all emoji and stickers | 24 MiB | the longest unseen goes first; what is in view beyond it shows its name |

An encrypted room's sticker counts as a sticker here too. A sticker over these limits still opens
in the picture viewer, where the limits for photos hold.

## Rules that are not numbers

- **Nothing is fetched before it is near the view**, and one picture once, however often it shows.
  A failure is not tried again until the message is shown anew.
- **Encrypted rooms**: "Load custom emoji in encrypted rooms", on by default as S15 implies. Off,
  the names show and no request is made. Rooms that hide media show names as well.
- **A name never becomes a picture by itself.** A typed `:name:` stays text. Only a choice from
  the list or the picker puts one in.
- **A picture is never larger than its line of text**, whatever `height` or `width` the message
  gives, so it cannot cover or push away other words. A message of emoji only may show them
  larger, as it does the usual ones.
- **Names come from strangers.** They are drawn as plain text with control and direction
  characters taken out, are never links and never reach a log. Hidden words cover them too.
- **A pack from another room** is used only after it is turned on, kept in the account data event
  `m.image_pack.rooms`. If the account leaves that room, the pack is gone from the pickers.
- **What a pack's owner changes later** shows in the picker, never in what was already sent: a
  message carries the address of its own picture.
- **One clock** drives every animation in view. It stops with the window unfocused, with the
  picture out of view, with animations off, and there is none when nothing moves.

## Old names

Packs are read from `m.room.image_pack` and from `im.ponies.room_emotes`; of two with one state
key the one set last counts. Photon writes a pack under both, as Cinny 5.0.3 (December 2026) knows
the old name alone. Only the one that counts is taken apart, so the limits stay as they are.

The account's list of packs used everywhere is read from `m.image_pack.rooms` or, without that,
from `im.ponies.emote_rooms`, and written to the first only. The two apps keep that choice apart.

## In what order

Each is one pull request that can ship alone.

1. **Read them**: `formatted.rs` turns an `<img data-mx-emoticon>` into a run that has a picture,
   with the limits on counts, sizes and addresses. The app still shows names.
2. **Show still ones**: fetching and decoding within the limits, the cache, and drawing in a line.
   iced's rich text has no pictures in it, so a widget lays the text out with room for each picture
   and draws it at the place iced reports for that span. Names on hover and to screen readers.
3. **Settings and hiding**: encrypted rooms, animations, hiding one picture.
4. **Play moving ones** on the one clock. Stickers move to these limits.
5. **Read packs** of the room, its spaces and those turned on, and offer them after `:`.
6. **Pick and send** emoji and stickers, with the notice that they are not encrypted.
7. **Turn packs on and off**, and hide a whole pack.
8. **Make and change packs**, for those with the power.

The parsers of messages and of packs get fuzz targets in `fuzz/` with steps 1 and 5.

## Left out

- Reactions with a custom picture (MSC4027 is open).
- SVG, and AVIF until a decoder is reviewed.
- Encrypted packs: Matrix has none yet.
