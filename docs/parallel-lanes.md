# Working in parallel lanes without merge conflicts

Many lanes (threads, people) land PRs on `main` at once through the merge train. A PR that
conflicts drops out of the train, has to merge `main`, and waits for its checks again. Most
conflicts came from a few shared spots that every lane edited, so the layout and these rules
keep lanes on different lines.

## Rules for every PR

1. **Branch from `main`, never from another open PR.** A stacked PR goes dirty whenever the
   one below it changes or lands, and cannot board the train until it is retargeted. If work
   needs something unmerged, land that first, or make the second PR independent of it.
2. **Keep PRs small and short-lived.** Open it as soon as one task is done; the longer a
   branch lives, the more it collides.
3. **Insert in sorted order; never append to the end of a shared list.** Enum variants,
   match arms, struct fields, `mod` lists, `use` lines and allowlists are alphabetical, so two
   lanes adding entries touch different lines. Appending puts every lane on the same line.
4. **One item per `use` line in shared files** (`use a::B;`, not `use a::{B, C};`). rustfmt
   re-wraps a whole brace group when one name is added.
5. **Do not tick `specs/*/tasks.md` or `parity-matrix.md` in feature PRs.** Status lives in the
   PR; one docs PR updates the spec's status in a batch now and then.
6. **Merge `main` into a queued PR only when it really conflicts.** Each merge restarts CI and
   the train skips the PR while it runs.
7. **A new feature goes in new files.** Add a module rather than growing a shared one, and
   keep the edits to shared files to one-line, sorted inserts.

## Adding a feature: let the build list what is left

Logic goes in `photon-core`; the GUI only draws it and asks for it. The checks run in this order,
so a branch can start in the core and follow the errors (Alison, 2026-12-22):

1. Add the call to its `*Api` trait. `photon-api/tests/api_methods.rs` fails until the call names
   the `UserAction` it serves, or says why no user asks for it.
2. Add the `UserAction`. `photon-iced` does not build until `way_in_for` says where its user
   reaches it, and declining it does not build either. `expected_request` names the port request,
   and iced's action-coverage harness drives the control and checks that the request arrives.
3. Something new to show goes in a `*View` or `*Parts` trait. Those have no default bodies, so
   iced does not build until it draws it, and an area left `Unsupported` does not build.

Bevy is the VR GUI: it still answers for each action, with
`UserAction::X => WayIn::declined::<VrOnly>()` when the feature is for the flat window.

What the build cannot see: whether a control does what its name says (the coverage harness checks
that), and logic written in a GUI crate that belongs in the core (review, and
`scripts/check-crate-boundaries.sh`).

## Texts people read

Write them in English where they are used; `photon-text` looks the translation up by that English
and falls back to it, so a missing translation never breaks anything.

- In a view or a message: `tr!("Leave room")`, `tr!("Leave {room}?", room = name)`, and for a
  number of things `trn!(count, "One reply", "{n} replies")`. For a constant: `tr(NOTHING_FOUND)`.
- A constant from another file needs its `tr(…)` where it is shown, just as one of your own.
- One English word with two meanings ("Space", the key and the group of rooms):
  `tr_in("a room", "Space")`, with `msgctxt "a room"` in the `.po` file. A number with a decimal
  point goes through `photon_text::decimal`.
- What failed (`operation` in the errors of the client port) stays English in the code, so logs can
  be searched. It is translated as it is shown, so a new one needs its German too.
- A settings row's label, options, buttons and fixed hint need nothing: they are looked up as the
  page is published. A hint with a value in it is made with `tr!`.
- Write whole sentences. One glued together from parts cannot be translated.
- Add the German to `crates/photon-text/po/de.po` if you can, in the group of the same screen.
  Changing an English text means changing its `msgid` there too. New settings rows need
  their German, which `photon-core/tests/pages_in_german.rs` checks.

## photon-iced: adding a feature

- The area: a new `src/<feature>.rs`, with `pub mod <feature>;` in `lib.rs` at its sorted
  place.
- `IcedFrontend` (`frontend.rs`): one `pub(crate)` field and one line in `new`, both sorted.
  Shell code reaches the field directly; add no accessor method.
- Messages (`shell.rs`): one `Message` variant, sorted (clippy checks it), and one arm in
  `update`, in the same order (a test checks it). The arm calls a method; put the methods in
  a new `src/shell/<feature>.rs` holding `impl<C: PhotonCore> Shell<C> { ... }` with
  `pub(super)` methods, not at the end of `shell.rs`.
- Copying a new view-model: a field in `Shown`, a `show_<feature>` line in `refresh` and its
  method, all in `src/shell/refresh.rs` at their sorted places.
- Cards: `top_card` (`frontend.rs`) and `dismiss_card` (`shell.rs`) are in priority order, the
  one list that is not sorted; put a new card where it belongs in front-to-back order.
- Screen readers: a button is called by the words on it, so one that shows only an icon needs
  `.named(tr!("…"))`. A checkbox or toggler with its words beside it is `bare_checkbox` or
  `focusable_toggler`, which take the name. A field is `crate::field::text_input`, called by its
  hint or its `.named(…)`. The tests' `support::click` and `support::draw` fail on a control
  without a name.
