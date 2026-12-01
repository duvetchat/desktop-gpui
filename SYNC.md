# Sync with desktop-electrobun `dev`

The port followed desktop-electrobun at `4844d6f`. This file walks every commit from there to `ee43bef` (dev,
2026-12-01, version 1.2.16): 89 in all, the 32 merges into `dev`, the 3 merges inside a pull request, and the 54
commits they bring. Each one is checked against the port 1:1 and marked here, and its entry in ROADMAP.md with it.

**Status:** ⬜ to check · 🔧 being ported · ✅ ported (the port's PR) · ➖ nothing to port (why).

## Fixes and follow-ups, found before the list

A commit that fixes or finishes another is ported with it, in the same pull request.

| Commit | Fixes or finishes |
|---|---|
| 4292e60 (#604) | c74f4af: its test of a stale socket |
| e6c6e7a (#563) | be0cae8: the same formality pass, French and Spanish |
| b342e5d (#672) | 5193abd: a voice that goes before it joins takes its move's camera |
| 71ac88a (#694) | 9d64c53: a status that's only a gone custom emoji reads `:emoji:` |
| ff395ea (#694) | 9d64c53: a status's custom emoji is retried as a message's |
| 1ec24d7 | 55591bd: the full screen takes the focus |
| 2c12a71 | 55591bd: the window's place isn't kept during a stream's full screen |
| c4038f8 | 55591bd: a stream's drag ends when its handle goes |
| 42ad3d9 | 55591bd: a page that loads leaves the full screen |
| 2e64ed9 | 489a287: default stickers keep up with the API's packs |
| 9069df4 | 489a287: a conversation's sticker only beside an empty envelope |
| d941894 | 489a287: a message with text beside its sticker shows its text |
| 413f87a (#709) | 3c30a04: a start takes the core's marks of another group's welcome |
| c8df875 (#714) | b923e0a (#698): the other half of clearing a Space's description, the event's |
| b7f2f2d (merge in #697) | 55591bd against dev: the call stage's height beside `tilesWithMenu`, the `call_server_*` words |
| ca96341 (#747) | 700bd03: in a message's edit box, Ctrl+Z after a formatting key takes it back, from the box's own history |

## The commits

| # | Commit | PR | Kind | What | Status |
|---|---|---|---|---|---|
| 1 | f50fa6c | #669 | version | 1.2.3 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 2 | 218e787 | merge #670 | merge | f50fa6c | ✅ #184, with the version |
| 3 | 1abfe8a | #674 | tests | the live tests' gateway sends heartbeats; a failed wait shows what each device holds | ➖ the port has no live tests against a stack |
| 4 | c0bcbc5 | merge #675 | merge | 1abfe8a | ➖ with #3 |
| 5 | ccbb5df | #673 | app | an SVG is a file, not a picture (`isImageAttachment`) | ✅ #184 |
| 6 | 57fa6af | merge #676 | merge | ccbb5df | ✅ #184 |
| 7 | 8328029 | #377 | app, translations | a common password's refusal says so; the reset form stays | ✅ #186, with error-wording.ts, which the port lacked |
| 8 | bf88aba | merge #677 | merge | 8328029 | ✅ with #7 |
| 9 | 932f53c | #678 | version | 1.2.4 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 10 | 87b1acf | merge #679 | merge | 932f53c | ✅ #184, with the version |
| 11 | cf69d43 | #680 | app, translations | transfer a Space or a Team; TEAM_UPDATE | ✅ #186 |
| 12 | f2df36c | merge #682 | merge | cf69d43 | ✅ with #11 |
| 13 | ea01826 | #683 | version | 1.2.5 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 14 | e41f6c3 | merge #684 | merge | ea01826 | ✅ #184, with the version |
| 15 | 1df9522 | #379 | app, translations | delete the account | ✅ #186 |
| 16 | faca7bc | merge #686 | merge | 1df9522 | ✅ with #15 |
| 17 | 75af4ef | #687 | version | 1.2.6 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 18 | 433fea3 | merge #688 | merge | 75af4ef | ✅ #184, with the version |
| 19 | c74f4af | #604 | app | Duvet's own pipes checked as Discord's: within a second, held when undecided | ✅ #184 |
| 20 | 4e259dc | #653 | CI, app | a canary built on Windows or Linux is Duvet Canary | ➖ no installer or shortcuts: the port ships one executable a system, and has no canary channel |
| 21 | be0cae8 | #563 | translations | German loses its formal Sie | ✅ #184, with its test |
| 22 | a124b57 | #564 | docs | the messages README: how translations are reviewed | ➖ the port carries the messages, not their README |
| 23 | e6c6e7a | #563 | translations | French tu, a Spanish subjunctive (finishes #21) | ✅ #184 |
| 24 | 4292e60 | #604 | tests | the stale-socket test (fixes #19) | ✅ #184 (a real socket file left behind, `free_to_listen_tells_…`) |
| 25 | 6f5631f | merge #690 | merge | c74f4af, 4e259dc, be0cae8, a124b57, e6c6e7a, 4292e60 | ✅ #184, its commits as marked |
| 26 | 9c8d2e2 | #691 | version | 1.2.7 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 27 | b65aa9a | merge #692 | merge | 9c8d2e2 | ✅ #184, with the version |
| 28 | 55591bd | #697 | app | streams: the loader goes once it plays, full screen, the stream window and the call stage sized by the user | ✅ #190: full screen, the stream window's corner, the call stage's edge, sizes kept; the loader fix ➖ (the port draws a stream's frames by its sharer, with no element to reuse) |
| 29 | 9d64c53 | #694 | app, translations | custom status | ✅ #186 |
| 30 | 5193abd | #672 | app, translations | voice moderation in the member menu; a moderator's hold locks the user's buttons | ✅ #188 |
| 31 | b923e0a | #698 | app | a Space saved with a new image sends a cleared description or locale | ✅ #184 |
| 32 | 489a287 | #703 | app | default stickers | ✅ #192, from yuzucchii's #84: the packs, the picker, sending in rooms and conversations, the pictures fetched once and tried again; the port draws the animated WebP, as resvg plays no SVG animation |
| 33 | b342e5d | #672 | app | fixes #30 | ✅ #188 (the camera goes back on only for the join its move made) |
| 34 | 71ac88a | #694 | app | fixes #29 | ✅ #186 (a status that's only a gone custom emoji reads :name: or :emoji:) |
| 35 | ff395ea | #694 | app | fixes #29 | ✅ #186 (the port draws custom emojis from /emojis/{id}, retried as a message's) |
| 36 | 1ec24d7 | #697 | app | fixes #28 | ✅ #190 (the full screen takes the keys as it opens) |
| 37 | 2c12a71 | #697 | app | fixes #28 | ➖ the port keeps no window place (desktop#421, from before the pin, isn't ported) |
| 38 | c67436e | merge #699 | merge | 9d64c53, 5193abd, b923e0a, b342e5d, 71ac88a, ff395ea | ✅ #184 (#31), #186 (#29, #34, #35) and #188 (#30, #33) |
| 39 | 6471f10 | #700 | version | 1.2.8 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 40 | 0389990 | merge #701 | merge | 6471f10 | ✅ #184, with the version |
| 41 | c4038f8 | #697 | app | fixes #28 | ✅ #190 (the window's and the stage's drags end when they go) |
| 42 | 42ad3d9 | #697 | app | fixes #28 | ✅ #190 (a sign-out gives the window back) |
| 43 | b7f2f2d | merge in #697 | merge | dev into the branch: the call stage's height beside `tilesWithMenu`, `call_server_*` | ✅ with #28 (the call stage's height beside the tiles' menu) |
| 44 | dc29c9c | merge in #697 | merge | dev into the branch, no conflict | ✅ with #28 |
| 45 | 2e64ed9 | #703 | app | fixes #32 | ✅ #192 (the manifest kept an hour, asked again for a sticker it lacks, a sticker by its files' names) |
| 46 | d0e920e | #704 | CI | the web deploy builds on GitHub's runner | ➖ the port has no web build |
| 47 | f30b93e | merge #705 | merge | d0e920e | ➖ with #46 |
| 48 | 30c0bb3 | #706 | version | 1.2.9 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 49 | f5e590b | merge #707 | merge | 30c0bb3 | ✅ #184, with the version |
| 50 | 743d412 | merge #697 | merge | 55591bd and its fixes | ✅ with #28 |
| 51 | daf269d | #712 | version | 1.2.10 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 52 | efb935f | merge #713 | merge | daf269d | ✅ #184, with the version |
| 53 | 3c30a04 | #709 | app | the core pinned at 8896128 | ✅ #186: native/core at 8896128, the same bytes as the source's |
| 54 | 413f87a | #709 | app | a start takes the core's marks (finishes #53) | ✅ already: the port's start took another_groups from forgotten (take_back_forgotten), waiting for this core |
| 55 | f318e29 | merge #711 | merge | 3c30a04, 413f87a | ✅ with #53 |
| 56 | c8df875 | #714 | app | SPACE_UPDATE clears a description (finishes #31) | ✅ already: the port's SPACE_UPDATE took a null description as cleared |
| 57 | ce7564e | #716 | CI | the release's title is its version | ➖ already: the port's release.yml titles the release with its version |
| 58 | 36bdd86 | merge #717 | merge | c8df875, ce7564e | ✅ its commits as marked (nothing to port) |
| 59 | 4a26b49 | #718 | version | 1.2.11 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 60 | d68236d | merge #719 | merge | 4a26b49 | ✅ #184, with the version |
| 61 | 9069df4 | #703 | app | fixes #32 | ✅ #192 (keeps_sticker) |
| 62 | d941894 | #703 | app | fixes #32 | ✅ #192 (only_sticker) |
| 63 | 4ad1650 | merge in #703 | merge | dev into the branch, no conflict | ➖ |
| 64 | a9bdf3f | merge #703 | merge | 489a287 and its fixes | ✅ with #32 |
| 65 | 6652451 | #724 | version | 1.2.12 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 66 | 931bea2 | merge #725 | merge | 6652451 | ✅ #184, with the version |
| 67 | ccc6c41 | #722 | app | a thread leaves out the pin notice of its own messages | ✅ #184 |
| 68 | eacc21c | merge #727 | merge | ccc6c41 | ✅ #184 |
| 69 | 8bdb4c0 | #728 | version | 1.2.13 | ✅ #184 (`APP_VERSION` 1.2.13) |
| 70 | 4897190 | merge #729 | merge | 8bdb4c0 | ✅ #184, with the version |
| 71 | 52d9215 | #732 | app | the bio read and sent as `bio`, null when there's none (api#466) | ✅ #199 |
| 72 | dceeb98 | merge #733 | merge | 52d9215 | ✅ #199 |
| 73 | 2f37ba8 | #734 | version | 1.2.14 | ✅ #201 (`APP_VERSION` 1.2.14) |
| 74 | 0de2e86 | merge #735 | merge | 2f37ba8 | ✅ #201, with the version |
| 75 | 59855a4 | #458 | CI | the update signed and published in a job of its own, which installs nothing | ✅ #204 (the port's sign job, with a Bun signer the build checks against the Rust one) |
| 76 | 442cc04 | #458 | CI | every job's Bun downloaded, never Actions' cache (fixes #75) | ✅ #204 (`no-cache` in both jobs) |
| 77 | a5a6eab | merge #737 | merge | 59855a4, 442cc04 | ✅ #204 |
| 78 | 81c535f | #739 | version | 1.2.15 | ✅ #206 (`APP_VERSION` 1.2.15) |
| 79 | 8543e56 | merge #740 | merge | 81c535f | ✅ #206, with the version |
| 80 | 957dd68 | #738 | CI | the macOS build signed and notarized in a job of its own, which installs nothing, with Apple's secrets there alone | ➖ the port signs nothing with Apple: its macOS build ships unsigned, and none of its jobs holds an Apple secret |
| 81 | e2e69ec | #738 | CI | a link in what the build hands on refused; notarytool's exit and the payload the extractor opens checked (fixes #80) | ➖ with #80 |
| 82 | 71b0e9d | merge #743 | merge | 957dd68, e2e69ec | ➖ with #80 |
| 83 | 7572daa | #744 | version | 1.2.16 | ✅ #210 (`APP_VERSION` 1.2.16) |
| 84 | 16e9ccf | merge #745 | merge | 7572daa | ✅ #210, with the version |
| 85 | 4498081 | #445 | app | right-click menus for messages and their parts, voice and calls, popovers and the Friends view | ✅ #215 (➖ a bot's ephemeral message, and Duvet's link chips and cards, which the port doesn't draw) |
| 86 | 780b6f1 | merge #754 | merge | 4498081 | ✅ #215 |
| 87 | 700bd03 | #747 | app | a formatting key writes Markdown in the message box and in a message's edit box (#731) | ✅ #212 (➖ formatInput, a web view's own formatting command, which the GPUI box has none of) |
| 88 | ca96341 | #747 | app | fixes #87: the edit box keeps its own undo history, so Ctrl+Z after a formatting key takes it back in the box | ✅ #212 (➖ historyInput, a web view's own Undo and Redo) |
| 89 | ee43bef | merge #747 | merge | 700bd03, ca96341 | ✅ #212 |

## Open pull requests, ported before they reach `dev`

The source's pull requests that were ported while still open, at their heads, on `8543e56`. Each joins the list above, with its merge, once it's on `dev`.

| Commit | PR | Kind | What | Status |
|---|---|---|---|---|
| 08c5c3a3 | #746 | app | the bar's members button is the icon and the word, the last of a chat's actions; rows 48 px, the column 260 px | ✅ #211 |
| 797c3d84 | #746 | app | in a Space, its emojis under Recently used; up and down by the cells' places | ✅ #211; the arrows ➖, as the port's pickers take no arrow keys (grid-keys.ts) |
| f8992013 | #746 | app | a tab dragged along the strip moves; Alt on the drop joins; a room from the tree drops on the strip | ✅ #211; the drag's `dropEffect` and stale-element guard ➖ (the browser's) |
| d1714bbd | #746 | app, translations | mute and deafen are one voice button, with a panel | ✅ #211 |
| b264436e | #746 | app | rooms' and categories' controls under the pointer; a Space's arrow and … always shown, aligned | ✅ #211, with Collapse all; Join or create ➖ until AddSpaceModal is ported |
| 54630260 | #746 | app | no online friends for now; the profile row and the message box 48 px | ✅ #211; `--composer-h` ➖ (the box is under the list, not over it) |
| 06542813 | #746 | app, translations | no auto-hide; a hidden sidebar doesn't show over the chat on hover | ✅ #211 |
| 1edf5610 | #747 | app | a formatting key writes Markdown in the message box and in a message's edit box | ✅ #212; formatInput ➖ (no web view, no app menu) |
