# Sync with desktop-electrobun `dev`

The port followed desktop-electrobun at `4844d6f`. This file walks every commit from there to `f5012a9` (dev,
2026-12-26, version 1.2.40): 274 in all, the 99 merges into `dev`, the 28 merges inside a pull request, and the 147
commits they bring. Each one is checked against the port 1:1 and marked here, and its entry in ROADMAP.md with it. Past
`f5012a9`, #918's (282 to 284) are ported ahead of 275 to 281, which have no rows yet: #914, #915 and #917.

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
| 7a99d0f (#746) | acc1230: a hidden column leaves the user's profile row to the folded edge |
| f5c1940 (#746) | acc1230: the sidebar store's comment no longer names the spaces column's removed mode |
| 42ce5a2 (#748) | ea28808: the switch's unread dot is in its option's name |
| 819296f (#748) | afd0e90: Call history has its row under every filter |
| 16159e2 (#790) | 20c873a: one's own sends show at once, with no fade the API's copy cuts short |
| 85484e1 (#785) | db709aa: `shell_new_chat`'s description names the one item it's left on, Friends' menu's |
| 0d06f39 (#785) | db709aa: in a sidebar under 272 px, the switch's picked option is its icon alone |
| 407b0d4 (#787) | bb4f0c4: its test finds the do-not-disturb dot by its colour alone, as a0cb37f draws it |

## Ported before `dev` has them

Commits of the source's open pull requests. Once one is merged into `dev`, its commits and its merge get their rows in
the list below, with the mark here; whatever its branch got after them is still to check.

| Commit | PR | What | Status |
|---|---|---|---|
| 1db20e1 | #912 (#375) | a message forwarded to several rooms, direct messages and groups at once, with a note, and «Forwarded» over a room's copies | ✅ #526 (➖ `long-labels.json`, which the port doesn't keep) |
| 999f5ee | #912 (#375) | the engine holds a message that goes only when asked: no READY, pause's end or other message sends it, its conversation doesn't list it, and the next start lets go of it | ✅ #526; one that fails is let go of in the same turn, unless its answer may have been lost |
| fcf150d | #912 (#375) | a forward that failed goes only by Try again, Cancel and Close answer at once and say which chats it still went to, a conversation gets the message as it is by then, a pause has its own words, and no file's name is logged | ✅ #526 |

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
| 85 | 4498081 | #445 | app | right-click menus for messages and their parts, voice and calls, popovers and the Friends view | ✅ #215, a bot's ephemeral message's with #367 (➖ Duvet's link chips and cards, which the port doesn't draw) |
| 86 | 780b6f1 | merge #754 | merge | 4498081 | ✅ #215 |
| 87 | 700bd03 | #747 | app | a formatting key writes Markdown in the message box and in a message's edit box (#731) | ✅ #212 (➖ formatInput, a web view's own formatting command, which the GPUI box has none of) |
| 88 | ca96341 | #747 | app | fixes #87: the edit box keeps its own undo history, so Ctrl+Z after a formatting key takes it back in the box | ✅ #212 (➖ historyInput, a web view's own Undo and Redo) |
| 89 | ee43bef | merge #747 | merge | 700bd03, ca96341 | ✅ #212 |
| 90 | 9b0a4a0 | #746 | app | the bar's members button is the icon and the word, the last of a chat's actions; a member's row 48 px with a 35 px avatar, the column 260 px | ✅ #211 |
| 91 | 19bf81f | #746 | app | in a Space, its emojis show under Recently used as the picker opens; up and down go by where the cells are | ✅ #211 (➖ up and down: the port's pickers take no arrow keys yet, grid-keys.ts) |
| 92 | 721543e | #746 | app | a tab dragged along the strip moves, as a browser's does; Alt on a tab's middle joins the two; a room from the tree drops on the strip | ✅ #211 (➖ the drop effects and the stale tab elements, which GPUI's drags don't have) |
| 93 | 517296d | #746 | app, translations | the profile row's mute and deafen are one voice button, with a panel | ✅ #211 |
| 94 | 41fd187 | #746 | app | the Spaces tree: rooms' and categories' controls under the pointer; a Space's arrow and … always shown, aligned | ✅ #211, with Collapse all; Join or create with #298 |
| 95 | c866f8c | #746 | app | no online friends for now; the profile row and the message box's field 48 px | ✅ #211 (➖ `--composer-h`: the port lays the box out under the list, not over it) |
| 96 | acc1230 | #746 | app, translations | no auto-hide, and a hidden sidebar no longer shows over the chat on hover | ✅ #211 |
| 97 | 7a99d0f | #746 | app | fixes #96: a hidden column leaves the user's profile row to the folded edge | ➖ the port draws the column only while it's there: hidden, it has no second profile row; Settings' shortcut, ⌘, or Ctrl , (#320), is the shell's, so it opens Settings with the sidebar hidden too, and the port has no menu bar's Settings… |
| 98 | f5c1940 | #746 | app | fixes #96: the sidebar store's comment no longer names the removed mode | ✅ #211 (the folded edge's comment, which still told of the auto-hide) |
| 99 | 6f165b7 | merge in #746 | merge | dev into the branch: #747, and #754's `shell_menu_view` beside the voice panel's descriptions | ✅ #211 (its merges of `main` and of #212's branch) |
| 100 | 5b60775 | merge #746 | merge | 9b0a4a0 to acc1230, 7a99d0f, f5c1940 | ✅ #211 |
| 101 | 269d726 | #748 | app | New chat is a button over the search field | ✅ #213 |
| 102 | afd0e90 | #748 | app | Call history is a row under Friends | ✅ #213 |
| 103 | ea28808 | #748 | app | All · Chats · Spaces in the title line, its dots on the options; the profile row ends the foot, level with the message box | ✅ #213 (the dots go by what the sidebar shows unread, as they didn't in the port's foot) |
| 104 | 78ad170 | merge in #748 | merge | the reviewed #746 branch into it: the hidden column's foot leaves the user out, around this branch's foot | ✅ #213 (its merge of #211's branch; the foot's guard ➖ with #97) |
| 105 | 42ce5a2 | #748 | app | fixes #103: the switch's unread dot is in its option's name, for a screen reader | ➖ the port has no accessible names (GPUI 0.2.2 has no accessibility tree): the dot is drawn, and the option's tooltip, which this leaves as it was, says what it shows |
| 106 | 819296f | #748 | app | fixes #102: Call history has its row under every filter: over the Spaces under the Spaces filter | ✅ #213 |
| 107 | 5820881 | merge in #748 | merge | dev into the branch, no conflict | ✅ #213 |
| 108 | 2194184 | merge #748 | merge | 269d726, afd0e90, ea28808, 42ce5a2, 819296f | ✅ #213 |
| 109 | 028bc56 | #755 | version | 1.2.17 | ✅ #225 (`APP_VERSION` 1.2.18, with #113) |
| 110 | c9b33c8 | merge #756 | merge | 028bc56 | ✅ #225, with the version |
| 111 | 5395638 | #758 | app | a right-click menu's target carries no bits-ui trigger mark, so a left press on it inside a popover or dialog doesn't close it | ➖ bits-ui's layers alone: the port's popovers and dialogs never take a press inside them for one outside |
| 112 | 77a800c | merge #759 | merge | 5395638 | ➖ with #111 |
| 113 | 020a72e | #760 | version | 1.2.18 | ✅ #225 (`APP_VERSION` 1.2.18) |
| 114 | 683ce03 | merge #761 | merge | 020a72e | ✅ #225, with the version |
| 115 | d6ddd49 | #753 | app | right-click menus for the sidebar, the folded edge, a pane's title, an empty pane, the Now section and the emoji picker | ✅ #248, the open chats' list's with #367, Shift+F10 and the context-menu key on Friends, the user's row and an open chat with #396, and on an empty pane's recent chats, the Now section and the emoji picker with #402 (a pane's title takes no focus, as the source's: `withoutFocus`) |
| 116 | ac63b82 | merge #763 | merge | d6ddd49 | ✅ #248 |
| 117 | f434a68 | #764 | version | 1.2.19 | ✅ #253 (`APP_VERSION` 1.2.19) |
| 118 | f948686 | merge #765 | merge | f434a68 | ✅ #253, with the version |
| 119 | 5da7a53 | #638 | tests | the boundary's tests close the databases a real core opened before they remove their folders, and other tests compare paths, dates and notices as Windows writes them | ➖ the desktop's own tests (Bun's and the page's); no app code changes |
| 120 | 972f35d | merge #768 | merge | 5da7a53 | ➖ with #119 |
| 121 | 4c8fc22 | #767 | app | takes back #106: no Call history row under the Spaces filter, which leaves it out with the rest of the Chats; it stays a row under Friends, under All and Chats | ✅ #226 |
| 122 | 06783d0 | #767 | app, translations | New chat is New group, in every language: the button over the search field and Friends' menu item; the key keeps its name | ✅ #226 (➖ `long-labels.json`, which the port doesn't keep) |
| 123 | 807d82b | #767 | app | Hide sidebar hides all of it, with no folded edge: the column 0 px wide, and no left border on the main column; the hidden column stays mounted, so its foot still answers Settings and its media controls mute a user who loses Speak | ✅ #226 (the edge's menus from #248 go with it; the port draws no hidden column, so its app mutes the user while the sidebar is hidden; Settings' shortcut with #320, the shell's, which a hidden sidebar doesn't change; ➖ the menu bar's Settings…, which the port doesn't have) |
| 124 | f9c871c | merge in #767 | merge | dev into the branch, no conflict | ✅ #226 (its merge of `main`) |
| 125 | 71218bd | merge #767 | merge | 4c8fc22, 06783d0, 807d82b | ✅ #226 |
| 126 | 9e61db7 | #784 | app | a members list's rows are 44 px with a 1 px gap below each, outside the banner, so one member's row and banner read apart from the next; the rows in view and the spacers go by the 45 px stride | ✅ #266 |
| 127 | 4cfcdf7 | merge in #784 | merge | dev into the branch (#767), no conflict | ✅ #266 |
| 128 | 2d14de1 | merge #784 | merge | 9e61db7 | ✅ #266 |
| 129 | 68f3d12 | #788 | app, translations | the members button in a chat's bar is the members' icon alone, the size and look of the pins button beside it, picked while its column or popover is open; where it opens the popover, its name is its tooltip | ✅ #266 |
| 130 | 9b87310 | merge in #788 | merge | dev into the branch (#767), no conflict | ✅ #266 |
| 131 | 2c27a1f | merge in #788 | merge | dev into the branch (#784), no conflict | ✅ #266 |
| 132 | 9bff047 | merge #788 | merge | 68f3d12 | ✅ #266 |
| 133 | 23e17f2 | #789 | app | a flat row that mentions the user is washed straight across, from the mention's violet at its left to nothing at its right, a lone mention and a run alike | ✅ #266 |
| 134 | 11bb40e | merge in #789 | merge | dev into the branch (#767), no conflict | ✅ #266 |
| 135 | eec604e | merge in #789 | merge | dev into the branch (#784, #788), no conflict | ✅ #266 |
| 136 | 309461b | merge #789 | merge | 23e17f2 | ✅ #266 |
| 137 | 20c873a | #790 | app | a message that comes while its chat is on screen fades up into its place, 4 px in 180 ms, once; nothing else a list draws fades: the messages a chat opens on, a page of history, a jump's pages, a resumed session's replay | ✅ #266 (➖ a bot's message to the user alone, which the port doesn't show, and reduced motion, which the port doesn't read; the port's Prism bubble is lit as it's drawn, so its light fades up with it) |
| 138 | 5ae1e2e | merge in #790 | merge | dev into the branch (#767), no conflict | ✅ #266 |
| 139 | 16159e2 | #790 | app | fixes #137: one's own sends show at once, with no fade the API's copy cuts short | ✅ #266 |
| 140 | b4ca608 | merge in #790 | merge | dev into the branch (#784, #788, #789), no conflict | ✅ #266 |
| 141 | b39e504 | merge #790 | merge | 20c873a, 16159e2 | ✅ #266 |
| 142 | 2539855 | #783 | app | who's typing is a strip under the message box, 20 px whether or not anyone types, never under the pane's title; the sidebar's foot keeps 20 px under the profile row, level with the field; the message box shows no focus ring | ✅ #266 (➖ the screen reader's live region: the port has no accessible names) |
| 143 | 98aff4d | merge in #783 | merge | dev into the branch (#767): the sidebar foot's comment, its 20 px beside the hidden sidebar's | ✅ #266 |
| 144 | 695ba90 | merge in #783 | merge | dev into the branch (#784, #788, #789, #790), no conflict | ✅ #266 |
| 145 | 0db94a6 | merge #783 | merge | 2539855 | ✅ #266 |
| 146 | db709aa | #785 | app, translations | the sidebar's title line has Create, a chooser of a chat, a group or a Space, which ⌘N or Ctrl N opens too, not over a dialog; the New group button over the search field goes | ✅ #266, its Space with #298 |
| 147 | ffe867f | merge in #785 | merge | dev into the branch (#767): New group beside Create, in Friends' menu, the new group dialog's opener and their tests | ✅ #266 |
| 148 | 85484e1 | #785 | translations | `shell_new_chat`'s description names the one item it's left on, Friends' menu's (finishes #146) | ✅ #266 (the port's `descriptions.json`) |
| 149 | 0d06f39 | #785 | app | fixes #146: in a sidebar under 272 px, the switch's picked option is its icon alone | ✅ #266 |
| 150 | 349a129 | merge in #785 | merge | dev into the branch (#784, #788, #789, #790, #783), no conflict | ✅ #266 |
| 151 | a3a88b3 | merge #785 | merge | db709aa, 85484e1, 0d06f39 | ✅ #266 |
| 152 | a0cb37f | #786 | app, docs | a presence dot and its ring are a third of their avatar, the dot 8 px at least, so avatars of one size have one dot; beside a status's name it's the 8 px dot with no ring; do not disturb's bar on every dot | ✅ #266 (➖ the design map's row, which the port doesn't carry) |
| 153 | 0e1fc62 | merge in #786 | merge | dev into the branch (#767): StatusDot's test counts its dots | ✅ #266 |
| 154 | f5f21c3 | merge in #786 | merge | dev into the branch (#784, #788, #789, #790, #783, #785), no conflict | ✅ #266 |
| 155 | 429bb86 | merge #786 | merge | a0cb37f | ✅ #266 |
| 156 | bb4f0c4 | #787 | app, translations | the profile row keeps the custom status in Do not disturb, as when online, the avatar's dot saying which; the status menu's label says Do not disturb before it, in every language | ✅ #266 (the label is carried, not shown: the port has no accessible names) |
| 157 | ec5abd9 | merge in #787 | merge | dev into the branch (#767): ProfileRow's comment beside #767's | ✅ #266 |
| 158 | 407b0d4 | #787 | tests | fixes #156's test: it finds the do-not-disturb dot by its colour alone, as #152 draws it | ➖ the desktop's own test; no app code changes |
| 159 | 6c36812 | merge in #787 | merge | dev into the branch (#784, #788, #789, #790, #783, #785, #786), no conflict | ✅ #266 |
| 160 | 3a3cefd | merge #787 | merge | bb4f0c4, 407b0d4 | ✅ #266 |
| 161 | a423e48 | #792 | app, translations | takes back #93: mute, deafen and Settings are three buttons of their own again; mute's right-click lists the microphones, the one in use checked, and deafen's holds the output volume's bar; `shell_voice_button` goes from every language | ✅ #266, #270 for the bar's focus as the menu opens, and #408 for Shift+F10 and the context-menu key on mute and deafen |
| 162 | 2933ed7 | merge in #792 | merge | dev into the branch (#783, #785), no conflict | ✅ #266 |
| 163 | f2135c0 | #792 | app, translations | the open chats' third mode, hidden: Hide tabs in a tab's menu, Hidden in Settings → Appearance, ⌃⌘T or Ctrl Shift T; Show tabs brings them back where they were hidden from | ✅ #266 (➖ `long-labels.json`, and the macOS menu bar's comment and test, which the port doesn't have) |
| 164 | dfbdd50 | merge in #792 | merge | dev into the branch (#786, #787): ProfileRow's comment beside #787's | ✅ #266 |
| 165 | 215e70b | merge #792 | merge | a423e48, f2135c0 | ✅ #266 |
| 166 | 93a3b37 | #793 | version | 1.2.20 | ✅ #272 (`APP_VERSION` 1.2.20) |
| 167 | 3bc8f88 | merge #794 | merge | 93a3b37 | ✅ #272, with the version |
| 168 | 27e5252 | #796 | app | since #146 put Create beside the switch, its picked option's words were cut in some languages at the default 288 px: they show whole or not at all, by one measured rule at every width, in place of #149's container query | ✅ #287 (the room is the sidebar's width less the title line's other parts, worked out as it's drawn: GPUI can't try the words before a frame is painted) |
| 169 | 54f4b6a | merge #796 | merge | 27e5252 | ✅ #287 |
| 170 | d22ab60 | #797 | version | 1.2.21 | ✅ #290 (`APP_VERSION` 1.2.21) |
| 171 | 30fcbfc | merge #798 | merge | d22ab60 | ✅ #290, with the version |
| 172 | 8c0cfb6 | #801 | app | every 1 px line round an element, or along one of its sides, is its border, of the same colour and width, inside its box, where it was a box-shadow or a ring over what's next to it: the glass's edge, each glass surface with padding taking 1 px less of it; the fields' hairline, the accent inside a 3 px tint while focused, the danger's while wrong, the fill stopping at it; the lines that came with the focus, always there and clear until then; the outset rings (the message box, the edit box, the open tab, the choice cards, the swatch, the danger cards, the checkbox), each box 2 px bigger and pulled back by as much, its corners 1 px rounder; the 0.5 px hairlines; the lines along one side (the message box's bar, read under its border, the sidebar's foot, Now, a key cap); and the media's edges, which now frame them; the focused pane keeps its ring | ✅ #378 (a fill that stops at its border is the element's first child, as GPUI paints a background under the whole box; a profile card's edge is a line of its own under its banner, as GPUI paints an element's border over its children; the glass's fill is the glass over the page as one colour, under its border; the glass surfaces that had no edge in the port have it now; a 0.5 px line is drawn at half a device pixel's strength at 100%, where Chromium draws a whole pixel; ➖ the message box bar's line and its height under it, the jump button's badge, a failed message's glass bar, the notifications' permission bar, the online friends' tooltip and the invite link's focus line, which the port doesn't draw, and the picker search's focus line, which its field doesn't show) |
| 173 | 846c12e | merge #801 | merge | 8c0cfb6 | ✅ #378 |
| 174 | 55ab03e | #804 | version | 1.2.22 | ✅ #389 (`APP_VERSION` 1.2.22) |
| 175 | c16c0a9 | merge #805 | merge | 55ab03e | ✅ #389, with the version |
| 176 | 73adc9f | #803 | app | the message box's field has no card: no fill, no well's shadow and no line round it, nor has a command's row in its place, keeping its 48 px and its place; a press round its text (the bar's padding round the field, the strip under it, the field's own room by its buttons, a thread's box's padding) goes into it, the caret to the place in the text nearest the press, or to its end for a press under the box | ✅ #390 (#383: the recording's row in the field's place loses its card too, as it lives in the same field; the bar and a thread's box take the presses in their own padding, as GPUI can't tell a press on an element from one on its children; a press beside a chip puts the caret at the chip's nearer end by its characters; ➖ the 8 px over the field, which the port's bar doesn't have) |
| 177 | f0aba26 | merge #811 | merge | 73adc9f | ✅ #390 |
| 178 | 291776b | #807 | app, tests | a held mute or deafen is a tint of the red under its red glyph, with no shadow: the destructive colour at 15 % (25 % under the pointer) in the sidebar's foot, the call panel and a voice room's bar, and on the call stage the call red's tint behind its light ink (the red at 35 % under the pointer); a disabled held button keeps the look, faded, and doesn't deepen | ✅ #390 (#382; ➖ contrast.test.ts's pairs: the port has no contrast test, and its colours are app.css's) |
| 179 | 60e7715 | merge in #810 | merge | dev into the branch (#811), no conflict | ✅ #390 |
| 180 | 5b3bc12 | merge #810 | merge | 291776b | ✅ #390 |
| 181 | bdd83ce | #773 | app, tests | every status dot's size from a table of classes (`PRESENCE_DOTS` by the avatar it sits on, `PRESENCE_DOTS_ALONE` for a dot alone): the profile row's 16 px and the members list's 14 px, ringed 2 px, the status menu's 14 px with no ring, centred on each status's two lines; the others keep their sizes | ✅ #390 (#385) |
| 182 | 2066549 | merge #813 | merge | bdd83ce | ✅ #390 |
| 183 | 73ce72c | #809 | app, translations | the status menu's account switcher, right below its statuses: the accounts saved on the device, the one in use checked, then Add account, alone while only that one is saved; a pick switches as Settings' switch does, both through one `switchToAccount`; Add account opens Settings on My account with its form shown; `status_add_account` in every language | ✅ #390 (#386; ➖ the menu's keys on its rows, as the port's menus take none yet, #329) |
| 184 | a579b3e | merge in #814 | merge | dev into the branch (#813), no conflict | ✅ #390 |
| 185 | e4daaad | merge #814 | merge | 73ce72c | ✅ #390 |
| 186 | 735839b | #808 | app, tests | what floats over the page is the opaque card, with no glass and no blur (`FLOATING_CARD`: `bg-duvet-card border-duvet-line border shadow-duvet-float`), each surface keeping its radius, padding and shadow; a voice room's bars the card's colour, the message box's bar the page's, the drop zone's box the card; the pop ring the card's colour; `GLASS`, `GLASS_STRONG`, `ui/Glass.svelte` and the glass tokens gone | ✅ #390 (#384; ➖ the drop zone, the jump button and the notifications' permission bar, which the port doesn't draw, and the message box's bar, which has no fill in the port) |
| 187 | 263ee43 | #808 | tests | the contrast test's held mute and deafen on a voice room's bar are on the card | ➖ the desktop's own test; no app code changes |
| 188 | 45e4b5c | merge in #812 | merge | dev into the branch (#813, #814): StatusMenu's comment beside #773's | ✅ #390 |
| 189 | 500dda8 | merge #812 | merge | 735839b, 263ee43 | ✅ #390 |
| 190 | 6c66a54 | #815 | version | 1.2.23 | ✅ #392 (`APP_VERSION` 1.2.23) |
| 191 | d2e5e73 | merge #816 | merge | 6c66a54 | ✅ #392, with the version |
| 192 | 8e4915a | #819 | app, tests | the reply bar draws the message it replies to as a reply's quote draws it: `renderMarkdownLine` with the chat's members' names, every emoji of the user's Spaces and the rooms they can view, in the message text's classes, on one truncated line, where it showed the raw text (`<:id:>`, `<@id>`, `<#id>`, markdown's markers); a thread's box shares the bar | ✅ #395 |
| 193 | 0ce4311 | #820 | app, tests | a message of only a link shows the link above its preview unless every preview is a picture, an image or a GIF (`previewReplacesText`), in the list, the pins, the search results and a thread | ✅ #395 |
| 194 | 662ef86 | merge #823 | merge | 8e4915a, 0ce4311 | ✅ #395 |
| 195 | 7639ff3 | #824 | version | 1.2.24 | ✅ #398 (`APP_VERSION` 1.2.24) |
| 196 | 1bb4574 | merge #825 | merge | 7639ff3 | ✅ #398, with the version |
| 197 | 3c9573f | #821 | app, tests | Appearance's Accessibility group: Reduce motion, Same as system (the default), On or Off, saved on this device (`duvet.motion.v1`); with motion reduced nothing moves (the animations rest, a message that comes is simply there, a face's eyes stay open and look ahead), and a picture that moves (an avatar, a banner, an emoji, a sticker, a GIF) keeps its first frame until the pointer is on it or the keyboard's focus is in what holds it; a default sticker draws its still picture, its animated WebP under the pointer; the image viewer and the cropper keep their own motion | ✅ #401 (the system's setting is read as the app starts and as its window comes forward) |
| 198 | c86ae5a | merge #827 | merge | 3c9573f | ✅ #401 |
| 199 | 9507f6a | #822 | app, tests | what opens with an animation closes with one: the menus and their submenus, the popovers (the members, the pins, the search's results, a profile, call history, a bot's select and a command's, the volume, who's watching, the app's language), a dialog's or a sheet's card and its scrim, Settings, the quick switcher, the image viewer, the tooltips, the toasts and the encryption bar, the notices and the call card, the keyboard's help, the Now section's calls and a room's add-role menu come in as app.css has them and leave as the mirror of their arrival, in less time and accelerating away (`motion::Surface`); what a surface painted last goes on showing for its exit and takes no input (`Window::paint_moving`, vendor/gpui.patch), so the page under it takes presses at once and the focus goes where it went; reduced motion stills both | ✅ #401 (a popover scales about its middle, as GPUI places no origin by side; ➖ NotificationPermissionBar, the web's alone, and the message list's jump button, which the port doesn't have yet) |
| 200 | 3a3651e | merge #828 | merge | 9507f6a | ✅ #401 |
| 201 | cf54ddf | #831 | tests | the macOS signing test, which compiles and signs a bundle of real binaries, takes 60 s, as the other tests that run real tools do | ➖ the desktop's own test; no app code changes |
| 202 | 9b4deb4 | merge #832 | merge | cf54ddf | ➖ with #201 |
| 203 | 00a75cd | #829 | version | 1.2.25 | ✅ #404 (`APP_VERSION` 1.2.25) |
| 204 | 72b67b6 | merge #830 | merge | 00a75cd | ✅ #404, with the version |
| 205 | 81de1fe | #773 | app, tests | an offline dot is hollow wherever a dot is drawn: inside its ring, a line of the second ink a quarter of its colour across round a hole of what's behind it (`PRESENCE_HOLLOW`, `PRESENCE_HOLLOW_ALONE`); the members list leaves an offline member's dot out (`PersonButton`'s `offlineDot`), and the Friends page keeps its own; the chats list's dot is the members list's 14 px; a profile's dot, in its popover and in Settings' preview, is ringed in its card's colour (`text-duvet-pop-ring`) | ✅ #407 |
| 206 | 7f5aa3f | merge #835 | merge | 81de1fe | ✅ #407 |
| 207 | f4aaa46 | #836 | version | 1.2.26 | ✅ #410 (`APP_VERSION` 1.2.26) |
| 208 | 38ba8ae | merge #837 | merge | f4aaa46 | ✅ #410, with the version |
| 209 | 6c2ff21 | #834 | app, tests | hidden, the tabs take the title line with them: no strip, and the chat's bar goes up into its place, level with the sidebar's header; the bar at the window's top left leads with the line's start (the lights' corner and Show sidebar while the sidebar isn't docked, then Show tabs) and the one at its top right ends with its end (Restart to update, the window's buttons), each corner with its own room from the window's edge (`TitleCorner`, `UpdateOffer`); side by side the first pane holds the start and the second the end, one above the other the top pane holds both (`splitTitle`); the Friends view's bar holds both; the room after the chat's title drags the window, and an empty box keeps the line's place for the notices | ✅ #412 (the port's window has the system's title bar, which drags it and holds its buttons; its notices sit at fixed offsets from the window's top) |
| 210 | 1764fe5 | merge #839 | merge | 6c2ff21 | ✅ #412 |
| 211 | 819690f | #840 | version | 1.2.27 | ✅ #415 (`APP_VERSION` 1.2.27) |
| 212 | 922e697 | merge #841 | merge | 819690f | ✅ #415, with the version |
| 213 | f413c87 | #844 | app, tests, translations | a profile's popover after the Duvet profiles frames: the card 352 px with 20 px corners, its banner 132 px fading into it from 45% of its height down; round buttons over the banner's top right, the user's own Edit profile (Settings' My account) and someone else's Verify security number, friend request and Message, in place of View permissions and the wide Send direct message button; the avatar 100 px in a 5 px ring, its dot 34 px in a 4 px ring (`PRESENCE_DOTS[100]`), the user's own dot opening the statuses to choose from in a pill over the avatar (`PRESENCE_DOTS_ALONE.pick`, `chooseMyStatus`) while the rest of the card dims; the custom status a thought over the avatar, one line cut with «…» and whole in its tooltip, the user's own opening Edit custom status; the name 24 px with its badges after it, the @username 15 px; About me at 11 px, each activity (its pictures 65 px, Spotify's song, artist and progress, no heading and no album) and the roles in boxes of their own; About me's heading reads as such in German, Finnish and Italian | ✅ #417 (the dimming and the thought's hover come at once, as GPUI has no transitions, and the name has no letter spacing, which GPUI doesn't draw) |
| 214 | 339185b | merge #846 | merge | f413c87 | ✅ #417 |
| 215 | 4a6a934 | #847 | version | 1.2.28 | ✅ #419 (`APP_VERSION` 1.2.28) |
| 216 | b1e05d3 | merge #848 | merge | 4a6a934 | ✅ #419, with the version |
| 217 | e8d7894 | #775 | app, tests, translations | the statuses to choose from: Online, Do not disturb, Away (3, the API's «idle») and Invisible (4), in that order, each with its note, in the status menu, the user's own right-click menu and a profile's status pill; Away drawn as a moon, the warning colour less a circle of what's behind the dot moved right by 44% of its width, and Invisible as the offline ring wherever the user's own choice shows; a 0 about the user while connected read as Invisible (`ownStatus`); Away online under a conversation's Online, on the Now section's faces and under a DM's start; the pill's four dots 6 px apart in its 145 px; both words and their notes in every language, Ukrainian's Away «Не на місці» | ✅ #422 (the moon is a path GPUI fills, as it clips to rectangles only) |
| 218 | f61b238 | merge #850 | merge | e8d7894 | ✅ #422 |
| 219 | d80aa5a | #845 | app, tests | a custom status's emoji right after a person's name and its tags, at the name's text size, with the whole status as its tooltip: on a message's author line, flat and over a group's first bubble, in the members list and on a direct message's row of the chats list, whose lines under the name keep the status's text alone, so an emoji alone leaves them to what shows without one; each place goes by a Space's or a conversation's members, else by the status the author's message brought, which USER_UPDATE now keeps current; after a name, a custom emoji that's gone goes | ✅ #423 (the source's chats list puts the emoji before a row's pinned and muted marks, which the port's rows don't draw) |
| 220 | 7a3bf04 | #845 | app, tests | the emoji after names in the rest of the places beside messages and people: the previews of a thread's messages, of pins and of search results (the chat's member's status, else the message's), the Friends page's friends and requests, and the user's own row, whose line keeps the status's words, or the status chosen for an emoji alone | ✅ #423 |
| 221 | 50745fc | merge #851 | merge | 7a3bf04 | ✅ #423 |
| 222 | 32522cd | #852 | version | 1.2.29 | ✅ #425 (`APP_VERSION` 1.2.29) |
| 223 | 82a3030 | merge #853 | merge | 32522cd | ✅ #425, with the version |
| 224 | 3b800ba | #855 | app, tests | a message of the user's own, from any of their devices, leaves its chat read up to it, as the API reads it for them (api#473): a room off screen has its read position moved to it, only forward, and loses its unread mark and mentions, unless a newer message is known there (`readOwnRoomMessage`); a conversation goes through what a seen call's notice takes, now `readConversationUpTo`; someone else's message is news as before | ✅ #434 (`read_own_room_message`, `read_conversation_up_to`) |
| 225 | e01592a | merge #856 | merge | 3b800ba | ✅ #434 |
| 226 | 28f7dbe | #857 | version | 1.2.30 | ✅ #436 (`APP_VERSION` 1.2.30) |
| 227 | f89dd7c | merge #858 | merge | 28f7dbe | ✅ #436, with the version |
| 228 | 144e2f7 | #860 | app, tests | the jump to the newest message drawn above the rows' bars, at `z-11` over their `z-10`, so a hovered row's bar behind it no longer covers it | ✅ #444 (#443: the port had no such button; it's drawn after the rows' bars, which it occludes) |
| 229 | 2609a8d | merge #861 | merge | 144e2f7 | ✅ #444 |
| 230 | 50f81f7 | #862 | version | 1.2.31 | ✅ #447 (`APP_VERSION` 1.2.31) |
| 231 | b4d55c2 | merge #863 | merge | 50f81f7 | ✅ #447, with the version |
| 232 | 5316272 | #866 | app, tests | the message lists of the 10 chats used last kept, rooms and conversations together in one order of use (`capLists`), where each of the two stores kept 50: a list a view holds never goes, a view letting go of a list counts as a use, and a chat whose list went loads its newest page again as it's shown | ✅ #458 (the port keeps both kinds of chat in one map: `LISTS_MAX` goes from 50 to 10) |
| 233 | f358778 | #865 | app, tests | a chat's list keeps the window its reader rests on: a second after its last scroll or change, the messages in view, 25 more the way the reader was going (from the wheel, a key, a finger, the scrollbar) and the one past them the other way, which keeps the loading row out of view; at its bottom, all of the bottom and 25 above; the rest leaves the list (`MessageListsStore.cut`) and loads again with the loading rows, older messages above and newer ones below as a jump's pages load; nothing goes while a page loads, an edit or a thread is open, text is selected in the list, before the visit is placed, while the list is hidden or another view holds it; a row whose player plays or that holds the focus stays with the rows between it and the window, and so do messages being sent and ephemeral ones; the reader's place kept by measuring; another view of the chat goes on from the window (`keepJump`); a conversation lets go of the decrypted rows it no longer has; the divider's count holds its most until the line moves; Arrow Up on a list that doesn't reach the present takes it there first and edits there | ✅ #458 (the port keeps two rows above the view where the source keeps one, as it asks for the older page once an item within 2 of its start shows; it has no finger, scrollbar or text selection in the list to go by; GPUI keeps the reader's place as rows go, and another pane on the chat goes on from the window already, as it lists the store's list; a conversation's rows now go as its list is cut back too, which the port missed) |
| 234 | af9b6e4 | merge #867 | merge | f358778 | ✅ #458 |
| 235 | c359fe1 | #868 | version | 1.2.32 | ✅ #460 (`APP_VERSION` 1.2.32) |
| 236 | 8261884 | merge #869 | merge | c359fe1 | ✅ #460, with the version |
| 237 | 4c79712 | #871 | app, tests | as each page of a chat's list lands (a page no longer on its way), the rows behind its reader go at once, two frames on, all those ahead (the page among them) staying until the rest, which keeps 25 of them as before (`rest(Infinity)`, `windowRows`' new `ahead`): a reader who scrolls on through the chat without resting no longer keeps every page they passed | ✅ #463 (the port cuts on a later frame that laid the page out, its items unchanged since, as `in_view` goes by the last layout, with a frame 50 ms on when nothing else draws one; the source's two frames are for Chrome's scroll anchoring, which GPUI's splice doesn't go through) |
| 238 | ae3a911 | merge #872 | merge | 4c79712 | ✅ #463 |
| 239 | ca56a1d | #873 | version | 1.2.33 | ✅ #465 (`APP_VERSION` 1.2.33) |
| 240 | 15ab057 | merge #874 | merge | ca56a1d | ✅ #465, with the version |
| 241 | abc44cf | #876 | app, tests | only the keyboard's focus keeps its message in the window (`mustStay` goes by `focusedMessageId`, a `:focus-visible` focus): a click gives a message's row the focus, and the window kept that row and every row between it and the reader, so a message clicked near the bottom kept the list whole on the way up and the way back down asked for nothing until it passed it; the page takes the focus back as the clicked row goes | ✅ #467 (the port's list takes the focus on any press, its stop the pressed message or, once that one is gone, the newest one the list holds: only `keyed`, the keyboard's focus, keeps its row now) |
| 242 | 037b5fd | merge #877 | merge | abc44cf | ✅ #467 |
| 243 | 1312177 | #878 | version | 1.2.34 | ✅ #469 (`APP_VERSION` 1.2.34) |
| 244 | 4f715d3 | merge #879 | merge | 1312177 | ✅ #469, with the version |
| 245 | 71e0bad | #609 | app, tests | the activity of a game Duvet hands over to Discord is sent there once, on the game's next connection, as the game may not send it again: after Discord's READY, between two frames each way, under a nonce of Duvet's own, whose answer is kept from the game (`AnswerFilter`); not one the game sent anew, one Discord didn't take, nor one longer than a game's frame may be | ✅ #476 |
| 246 | 033c6df | #609 | tests | the tests' game sends a long frame whole, whatever its socket takes at once | ✅ #476 (`game_sends`, a piece at a time) |
| 247 | 822d81e | merge in #802 | merge | dev into the branch, no conflict | ➖ |
| 248 | eb6be97 | merge #802 | merge | 71e0bad and 033c6df | ✅ #476 |
| 249 | c827418 | #881 | version | 1.2.35 | ✅ #478 (`APP_VERSION` 1.2.35) |
| 250 | 339979a | merge #882 | merge | c827418 | ✅ #478, with the version |
| 251 | 09551b4 | #884, #885 | app, tests | a line placed later in the visit (messages that came while the window was away) is gone to as a visit opens on one: nothing counts as read, and the window lets go of nothing, until the list is there, and from there its reader goes down. It waits for a hidden page to show, whose last message read stays in the list meanwhile; and what comes to a reader at the bottom without taking them down to it turns them down | ✅ #491 (`read_after_rows`, the Friends view's return too). A window that's away draws nothing here, so nothing goes from its list, nor counts as read, until it's back at the line; and on screen without the focus the port's list follows its end, where nothing is left under its reader to go, only while the line stays in view since #495 |
| 252 | a7e12f6 | merge #886 | merge | 09551b4 | ✅ #491 |
| 253 | 7cfaadd | #887 | version | 1.2.36 | ✅ #494 (`APP_VERSION` 1.2.36) |
| 254 | 4199e99 | merge #888 | merge | 7cfaadd | ✅ #494, with the version |
| 255 | 372c179 | #890 | app, tests | a conversation's group is opened once a view, as it's mounted: an effect read its ID off an object each message, presence and profile replaces, so each opened it again, with two requests for its members' identities | ➖ the port opens a conversation in the engine once an engine session (`open_in_engine`) |
| 256 | 92c9975 | merge #891 | merge | 372c179 | ➖ |
| 257 | 92179d2 | #892 | version | 1.2.37 | ✅ #497 (`APP_VERSION` 1.2.37) |
| 258 | 95517f8 | merge #893 | merge | 92179d2 | ✅ #497, with the version |
| 259 | 823a500 | #895 | app, tests | a chat on screen without the focus stays at its new messages line while what came fits under it, and what doesn't waits below it, unread: at its very bottom the browser followed what came past the line, and all of it was read as the focus came back | ➖ the port does it since #495 |
| 260 | 5f20d38 | merge #896 | merge | 823a500 | ➖ |
| 261 | 2dbe6f8 | #897 | version | 1.2.38 | ✅ #499 (`APP_VERSION` 1.2.38) |
| 262 | bdaf092 | merge #898 | merge | 2dbe6f8 | ✅ #499, with the version |
| 263 | db66202 | #900 | app, tests | on the web, a page the browser brings back from its back/forward cache goes on showing what comes: it stops following its focus as it's left, and joins the other tabs again as it comes back | ➖ the port is no page of a browser |
| 264 | e44333f | #901 | app, tests | a voice recording's 36 bars share out one turn of theirs, one wave along the whole row, where nine delays came four times over | ✅ #513 |
| 265 | 26e2115 | merge #902 | merge | db66202, e44333f | ✅ #513 |
| 266 | 5660d3c | #903 | version | 1.2.39 | ✅ #516 (`APP_VERSION` 1.2.39) |
| 267 | e0775f9 | merge #904 | merge | 5660d3c | ✅ #516, with the version |
| 268 | 58f3b1e | #906 | app, tests | in a narrow window the Friends bar folds between the window's corners: its search to its icon, then Add friend to its own, then the title's words, and past that the lists scroll, where Add friend, and with the tabs hidden the window's own buttons, went past the edge | ✅ #518 |
| 269 | 7121ec5 | merge #907 | merge | 58f3b1e | ✅ #518 |
| 270 | 28b2854 | #908 | version | 1.2.40 | ✅ #520 (`APP_VERSION` 1.2.40) |
| 271 | e008bae | merge #909 | merge | 28b2854 | ✅ #520, with the version |
| 272 | 60c916e | #696 | app, tests | a menu item kept open by a press (`closeOnSelect={false}`) tells a screen reader its own check | ➖ the port has no accessibility tree, and its items that stay open are drawn again with their check |
| 273 | ce0484a | #696 | app, translations, tests | a volume, 0 to 200%, and Mute for me in the menu of each person in the user's voice, kept on the device; «Muted for you» on their tiles | ✅ #524 |
| 274 | f5012a9 | merge #911 | merge | 60c916e, ce0484a | ✅ #524 |
| 282 | 627c365 | #373 | app, CI, tests | the macOS app's icon in Liquid Glass: `AppIcon.icon`, compiled by Xcode's `actool` into the bundle's `Assets.car` before it's signed, and CI's check of it | ✅ #528, the same `AppIcon.icon`, compiled in `scripts/package.sh` |
| 283 | 6ca50e9 | #373 | app, tests | that icon's ghost at the logo's full size, as the iconset's | ✅ #528 |
| 284 | b0c68cc | merge #918 | merge | 627c365, 6ca50e9 | ✅ #528 |
