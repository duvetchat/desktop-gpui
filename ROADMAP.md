# Roadmap

The port of [duvetchat/desktop-electrobun](https://github.com/duvetchat/desktop-electrobun) to GPUI, feature for feature, at the pinned commit `f5012a9` (see [PLAN.md](PLAN.md); [SYNC.md](SYNC.md) walks the commits since `4844d6f`). Each part lands as a pull request with screenshots of the port beside the source.

**Status:** ✅ done · 🚧 in a pull request · ⬜ to do

## 1. Shell and sign-in

- ✅ Window, design tokens, fonts, light and dark themes
- ✅ Sign in, sign up, verify, forgot and change password, change email
- ✅ Session, refresh, gateway socket, READY, stores

## 2. Spaces column, tabs and panes

- ✅ Spaces column: Chats, Spaces, folds, Quiet row, filter, pinned Spaces and chats
- ✅ Tabs and split panes, the folded edge, the quick switcher
- ✅ Now section, create room, invite people, room menus
- ✅ Room settings: overview, permissions, webhooks ([#61](https://github.com/duvetchat/desktop-gpui/pull/61))
- ✅ Dragging rooms and categories in the column ([#94](https://github.com/duvetchat/desktop-gpui/pull/94))
- ✅ Dragging a room, a conversation or a tab into a pane, or onto its edges to split it ([#96](https://github.com/duvetchat/desktop-gpui/pull/96))
- ✅ The tab strip's drop: a tab moves between two (shown there while it's dragged), splits with the one it's dropped on the middle of; a room or a conversation opens between two tabs or beside one ([#98](https://github.com/duvetchat/desktop-gpui/pull/98))
- ✅ The menu on a voice room's people, and their voice states as they change ([#92](https://github.com/duvetchat/desktop-gpui/pull/92))

## 3. Chat

- ✅ Message list, markdown, embeds, link cards, attachments, reactions, replies, pins, search, threads
- ✅ Custom emojis inline, at any size ([#59](https://github.com/duvetchat/desktop-gpui/pull/59))
- ✅ Message box: chips, suggestions, pickers, files, drafts, commands
- ✅ Select by word, paste pictures ([#63](https://github.com/duvetchat/desktop-gpui/pull/63))
- ✅ Bots' buttons and v2 layouts
- ✅ Bots' select menus ([#65](https://github.com/duvetchat/desktop-gpui/pull/65))
- ✅ Bots' modals, and "used" headers on their replies ([#67](https://github.com/duvetchat/desktop-gpui/pull/67))
- ✅ Emojis as Twemoji's pictures ([#75](https://github.com/duvetchat/desktop-gpui/pull/75))
- ✅ Code blocks: highlighting with Shiki's themes, line numbers, language, Copy ([#83](https://github.com/duvetchat/desktop-gpui/pull/83))
- ✅ The default right-click menu on links, pictures and videos ([#73](https://github.com/duvetchat/desktop-gpui/pull/73)); its selected-text items wait for text selection in messages
- ✅ Voice notes play in the app: their bars and length, one at a time, a speed per note at its own pitch, the playback bar with its volume ([#100](https://github.com/duvetchat/desktop-gpui/pull/100))
- ✅ Recording voice notes: the box's microphone, its row (discard, time, pause, send), the room told while it records ([#102](https://github.com/duvetchat/desktop-gpui/pull/102))
- ✅ Playing audio files in the app (MP3, AAC, FLAC, WAV, Ogg Vorbis and Opus), as voice notes play, with their speed and volume ([#104](https://github.com/duvetchat/desktop-gpui/pull/104))
- ✅ Playing videos in the app: MP4 (H.264, AAC) and WebM (VP8, Opus) in messages, embeds and components, an attachment's first picture as its poster, Chromium's controls (play, time, volume, full screen, ⋮ with Download and Playback speed, the timeline); other codecs go to the system's player ([#144](https://github.com/duvetchat/desktop-gpui/pull/144))

## 4. People

- ✅ Members list and column, profiles, member menu, kicks and bans
- ✅ Status, friends, new DMs and groups, call history

## 5. Settings

- ✅ My account, profile, appearance, notifications, app and media, language
- ✅ Attachments, S3 buckets, storage transfers, developer (teams, apps, bots), licenses
- ✅ Space settings: overview, roles, members, invites, bans, emojis, stickers, webhooks, storage, attachments
- ✅ Audio: each sound's volume, with preview ([#90](https://github.com/duvetchat/desktop-gpui/pull/90))
- ✅ Voice and video: the microphone and its level test, noise suppression, the camera's select and its live preview ([#138](https://github.com/duvetchat/desktop-gpui/pull/138))
- ✅ Devices (with end-to-end encryption) ([#168](https://github.com/duvetchat/desktop-gpui/pull/168))

## 6. Voice and video

- ✅ Voice rooms over WebRTC: the room's view, joining and leaving, the microphone sent and everyone's voices played, mute and deafen, who speaks ([#112](https://github.com/duvetchat/desktop-gpui/pull/112))
- ✅ Voice's panel at the sidebar's foot (where, who, Disconnect; mic, sound, noise suppression), RNNoise on the microphone, the sounds as people come and go ([#114](https://github.com/duvetchat/desktop-gpui/pull/114))
- ✅ Choosing the microphone: Settings' select and the panel's picker (the chevron, a right-click), switched while in voice ([#116](https://github.com/duvetchat/desktop-gpui/pull/116))
- ✅ The faces in voice: the mouth opens with the voice, the eyes look toward whoever speaks, the ring breathes, the tile glows; Faces in voice draws everyone's face ([#118](https://github.com/duvetchat/desktop-gpui/pull/118))
- ✅ The voice room's header (Connected, who's there), the camera's options (the camera picked, Incoming video), the camera button where Video allows it ([#120](https://github.com/duvetchat/desktop-gpui/pull/120))
- ✅ The profile row's microphone and deafen (the picker, the output volume), the folded edge's voice buttons, the speaking ring on the user's face, muted when Speak is lost ([#122](https://github.com/duvetchat/desktop-gpui/pull/122))
- ✅ The ping: the round trip to the API every 3 s while in voice, in the signal's colour, bars and tooltip; the Now section leaves out the room the user is in ([#124](https://github.com/duvetchat/desktop-gpui/pull/124))
- ✅ The voice controls' pop-out window (Keep on top, Put back, its frame kept), the sidebar's row while it's out, and the mute and deafen shortcuts (Ctrl Shift M, Ctrl Shift D; ⇧⌘ on macOS) ([#132](https://github.com/duvetchat/desktop-gpui/pull/132))
- ✅ Others' cameras and screens: VP8 decoded and drawn on the tiles, a share on the stage (a press on a tile stages it), Watch stream and Stop watching (`watching` in VOICE_SYNC), the eye's count, Incoming video off, the panel's live mark ([#136](https://github.com/duvetchat/desktop-gpui/pull/136))
- ✅ Sending the camera: captured (kessel-video) at 640x360 and 30 fps, VP8 at 500 kbit/s on a sendonly transceiver named by its mid, keyframes on the gateway's request, the user's own picture mirrored, switching cameras, VOICE_VIDEO_REFUSED, Settings' live preview ([#138](https://github.com/duvetchat/desktop-gpui/pull/138))
- ✅ Sharing the screen: Screen only and Screen and audio from the button's menu, the system's picker (the portal, Windows', macOS's) or X11's first display, VP8 on a track of its own with a renegotiation, Stop sharing, the user's own screen on its tile, the sounds, VOICE_VIDEO_REFUSED ([#140](https://github.com/duvetchat/desktop-gpui/pull/140))
- ✅ The stream window (the user's own screen or the last one watched, while its view isn't on screen: dragged, a click opens the place, ✕ stops), the eye's list of who's watching, and the watched streams' 60 s grace ([#142](https://github.com/duvetchat/desktop-gpui/pull/142))
- ✅ Calls: placing, ringing (looped, quiet in do not disturb), Accept, Decline and Cancel on the call card, joining a call going on (the chat's banner, the Now section), leaving it, the call's place in the panel and the edge, a decline or a missed call said, across devices and sessions ([#126](https://github.com/duvetchat/desktop-gpui/pull/126))
- ✅ A call's stage above its chat (its tiles, its controls with the camera's options, folding), and "In a call" on its chat's row ([#128](https://github.com/duvetchat/desktop-gpui/pull/128))
- ✅ Who's typing outside the open chat: the dots (or the microphone) on tabs and room rows, a chat row's second line, tabs' tooltips; lists joined in the app's language ([#130](https://github.com/duvetchat/desktop-gpui/pull/130))

## 7. Notifications, updates, encryption

- ✅ Notification levels per Space, room and chat
- ✅ Duvet's notices and the notification sound ([#86](https://github.com/duvetchat/desktop-gpui/pull/86))
- ✅ The system's notifications (Windows toasts): the sender and the `duvet://` handler in the user's hive, the toast with the author's photo, the text with its spoilers hidden and the chat as its header; a click opens the message, handed to the running Duvet over its pipe ([#134](https://github.com/duvetchat/desktop-gpui/pull/134))
- ✅ Activities: the IPC apps' (VS Code and the like), their images made inline, sent to the gateway; a profile's activities with their images, details and times ([#106](https://github.com/duvetchat/desktop-gpui/pull/106))
- ✅ Spotify's activity: what it plays here (playerctl, AppleScript, Windows' media controls), while Activity Privacy lets it ([#108](https://github.com/duvetchat/desktop-gpui/pull/108))
- ✅ Games' Rich Presence: Discord's pipe held while Activity Privacy lets it, relayed to Discord when it runs, answered as Discord would when it doesn't ([#110](https://github.com/duvetchat/desktop-gpui/pull/110))
- ✅ Updates: the stable channel's release workflow (each system built, its manifest signed and checked, published to the rolling desktop-gpui-stable release of duvetchat/releases), the app's check every 6 hours, its files downloaded and checked, and Restart to update ([#182](https://github.com/duvetchat/desktop-gpui/pull/182))
- ✅ End-to-end encryption, the start: the core (duvetchat/e2e's C library at the commit the source pins, vendored with its SHA-256s), the engine's start (this device made and bound, the identity it holds, the inbox, the key packages), a first device's identity with its recovery key, the gate's bar for every state, the identify's device ([#146](https://github.com/duvetchat/desktop-gpui/pull/146))
- ✅ End-to-end encryption, a new device's setup: the recovery key (checked, the identity recovered, the device's first signed list), starting over with new keys and finishing an interrupted reset ([#148](https://github.com/duvetchat/desktop-gpui/pull/148))
- ✅ End-to-end encryption, approval by another device: the new device's QR (made again before its ten minutes end) and its code's way (its commitment to the other listed devices, its fingerprint, the code typed); the approving device's «Is this device yours?», its code and Confirm, its changes held until the new device's list is up ([#154](https://github.com/duvetchat/desktop-gpui/pull/154))
- ✅ End-to-end encryption, conversations: each conversation's queue applied in order (its gaps read from the API), its group made, joined by welcome or external commit, restarted or let go as the API holds it; this device's commits kept until their answer; messages sent, edited and deleted through the core, drawn from what this device holds (loading, waiting, from before this device), call notices, members without a device and their catch-ups ([#158](https://github.com/duvetchat/desktop-gpui/pull/158))
- ✅ End-to-end encryption, a conversation's state over its box: blocked and its restart, waiting, members changed and the yes, no device ([#160](https://github.com/duvetchat/desktop-gpui/pull/160))
- ✅ Conversations: their start as the source draws it, ConversationStart (the cutover's day, from before joining) and Add people through the engine ([#162](https://github.com/duvetchat/desktop-gpui/pull/162))
- ✅ Groups: Rename, Leave and Remove from group, through the engine ([#166](https://github.com/duvetchat/desktop-gpui/pull/166))
- ✅ Settings → Devices: removing a device (with new keys for a lost one), changing the keys, deleting this device's data, and the device notices ([#168](https://github.com/duvetchat/desktop-gpui/pull/168))
- ✅ Contacts and security numbers: verifying a contact, a changed key's notice, the person's yes before sending after a verified contact's key changed; a conversation's edits, deletions, pins, reactions, threads and typing on its own routes ([#170](https://github.com/duvetchat/desktop-gpui/pull/170))
- ✅ Encrypted conversations' files: sealed as they go, each under a key of its own, opened by this device's core as they show ([#172](https://github.com/duvetchat/desktop-gpui/pull/172))
- ✅ Encrypted conversations' search: on this device, or through the API without words; search everywhere adds this device's conversations ([#174](https://github.com/duvetchat/desktop-gpui/pull/174))
- ✅ Shared histories: Share history from a member's menu, the packages offered (Add to this device, Dismiss) or taken in by themselves (catch-ups), the notice and «shared by» ([#176](https://github.com/duvetchat/desktop-gpui/pull/176))
- ✅ Encrypted conversations' pins: Pin message for every member, the pins' text from this device, a notice's Delete for a DM's members and a group's owner ([#180](https://github.com/duvetchat/desktop-gpui/pull/180))
- ✅ The encrypted backup: a pass once the app is quiet a minute (at the latest every 30 minutes, or as a UTC day ends), a new device's restore with its bar, each ended day up and confirmed, another device's copy taken in first, the move to a new key, a full storage's pause and a day too large set aside; Settings → Devices says how it is ([#178](https://github.com/duvetchat/desktop-gpui/pull/178))

## 8. Up to date with the source's `dev`

The source's commits from `4844d6f` to `f5012a9` (version 1.2.40), each checked 1:1 in [SYNC.md](SYNC.md).

- ✅ Version 1.2.13 in `X-Duvet-Client` and the identify; an SVG is a file, not a picture; Duvet's own pipes checked as Discord's, within a second; the German, French and Spanish informal you; a Space saved with a new image clears its description or locale; a thread leaves out the pin notices of its messages ([#184](https://github.com/duvetchat/desktop-gpui/pull/184))
- ✅ The API's errors in the app's words (error-wording.ts, which the port lacked); a common password's refusal, and the reset form kept for another try (desktop#377) ([#186](https://github.com/duvetchat/desktop-gpui/pull/186))
- ✅ Transfer a Space or a Team, and TEAM_UPDATE (desktop#680) ([#186](https://github.com/duvetchat/desktop-gpui/pull/186))
- ✅ Delete the account (desktop#379) ([#186](https://github.com/duvetchat/desktop-gpui/pull/186))
- ✅ Streams: someone else's stream fills the screen (the display too on Linux and macOS), the stream window sized by its top left corner and the call's stage by its bottom edge, both kept on the device (desktop#697) ([#190](https://github.com/duvetchat/desktop-gpui/pull/190))
- ✅ Custom status: a line and an emoji beside a person's name, set from the status menu (desktop#694) ([#186](https://github.com/duvetchat/desktop-gpui/pull/186))
- ✅ Voice moderation in the member menu (mute, deafen, move, disconnect, and on a voice tile's right-click), a moderator's mark, and their hold on the user's own buttons (desktop#672) ([#188](https://github.com/duvetchat/desktop-gpui/pull/188))
- ✅ Default stickers: the API's packs in the picker, sent and drawn in rooms and conversations, a conversation's only beside an empty envelope, a message's text beside its sticker (desktop#703; builds on yuzucchii's #84) ([#192](https://github.com/duvetchat/desktop-gpui/pull/192))
- ✅ The core at 8896128, and a start takes its marks of another group's welcome (desktop#709) ([#186](https://github.com/duvetchat/desktop-gpui/pull/186))
- ✅ The bio read and sent as `bio`, null when there's none, as the API names it since api#466 (desktop#733) ([#199](https://github.com/duvetchat/desktop-gpui/pull/199))
- ✅ Version 1.2.14 in `X-Duvet-Client` and the identify, and the port's own 0.2.1 ([#201](https://github.com/duvetchat/desktop-gpui/pull/201))
- ✅ The release signs and publishes in jobs of their own that compile and install nothing, each with its own Bun, never one from Actions' cache (desktop#458) ([#204](https://github.com/duvetchat/desktop-gpui/pull/204))
- ✅ Version 1.2.15 in `X-Duvet-Client` and the identify, and the port's own 0.2.2 ([#206](https://github.com/duvetchat/desktop-gpui/pull/206))
- ✅ Version 1.2.16 in `X-Duvet-Client` and the identify, and the port's own 0.2.3 ([#210](https://github.com/duvetchat/desktop-gpui/pull/210))
- ✅ Right-click menus for messages and their parts, voice and calls, popovers and the Friends view, and the quick switcher's menu key (desktop#445) ([#215](https://github.com/duvetchat/desktop-gpui/pull/215))
- ✅ A formatting key writes Markdown in the message box and in a message's edit box (Ctrl or ⌘ with B, I or U, and with Shift and X), and the edit box undoes and redoes from its own history (desktop#747) ([#212](https://github.com/duvetchat/desktop-gpui/pull/212))
- ✅ The design review (desktop#746): the members button is its icon and the word, the last of a chat's actions; a Space's emojis under Recently used; a tab dragged along the strip moves, and joins another with Alt; one voice button with its panel; the Spaces tree's controls under the pointer, and Collapse all; the profile row and the message box 48 px, the online friends off for now; no auto-hide ([#211](https://github.com/duvetchat/desktop-gpui/pull/211))
- ✅ The sidebar's All · Chats · Spaces in its title line, its dots by what the sidebar shows unread; New chat over the search field; Call history a row under Friends, or over the Spaces under the Spaces filter; the profile row level with the message box (desktop#748) ([#213](https://github.com/duvetchat/desktop-gpui/pull/213))
- ✅ Versions 1.2.17 and 1.2.18 in `X-Duvet-Client` and the identify, and the port's own 0.2.4 ([#225](https://github.com/duvetchat/desktop-gpui/pull/225))
- ✅ Right-click menus for the sidebar's Friends and the user's own row, the folded edge (Friends, an open chat's tab menu, a Space's icon, the user's avatar, the media controls), a pane's title, an empty pane's recent chats, the Now section's call, friend request, team invite and voice room, and the emoji picker's emojis (desktop#753) ([#248](https://github.com/duvetchat/desktop-gpui/pull/248))
- ✅ Version 1.2.19 in `X-Duvet-Client` and the identify, and the port's own 0.2.8 ([#253](https://github.com/duvetchat/desktop-gpui/pull/253))
- ✅ The sidebar: no Call history row under the Spaces filter, New chat is New group, and Hide sidebar hides all of it: the folded edge goes, with #248's menus on it, and a user who loses Speak while it's hidden is muted all the same (desktop#767) ([#226](https://github.com/duvetchat/desktop-gpui/pull/226))
- ✅ A members list's rows 44 px with a 1 px gap below each, outside the banner (desktop#784) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ The members button the members' icon alone, the size and look of the pins button (desktop#788) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ A mention's wash straight across its row, from the mention's violet to nothing, a lone mention's and a run's alike (desktop#789) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ A message that comes while its chat is on screen fades up into its place, and nothing else a list draws: not one's own sends, the messages a chat opens on, history's pages or a replay (desktop#790) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ Who's typing in a strip under the message box, the sidebar's foot level with it, and no focus ring on the box (desktop#783) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ Create in the sidebar's title line, a chooser of a chat or a group that ⌘N or Ctrl N opens too, in place of New group over the search field; the switch's picked option its icon alone under 272 px (desktop#785) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ Presence dots a third of their avatar, 8 px at least, the same wherever avatars of one size are, do not disturb's bar on each (desktop#786) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ The profile row keeps the custom status in Do not disturb, as when online (desktop#787) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ Mute, deafen and Settings three buttons again, the microphones on mute's right-click and the output volume on deafen's; the open chats' third mode, hidden, from a tab's menu, Settings or ⌃⌘T and Ctrl Shift T, and Show tabs (desktop#792) ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ Version 1.2.20 in `X-Duvet-Client` and the identify, and the port's own 0.2.9 ([#272](https://github.com/duvetchat/desktop-gpui/pull/272))
- ✅ The switch's picked option shows its words whole or its icon alone, by one rule at every width of the sidebar and in every language (desktop#796) ([#287](https://github.com/duvetchat/desktop-gpui/pull/287))
- ✅ Version 1.2.21 in `X-Duvet-Client` and the identify, and the port's own 0.2.11 ([#290](https://github.com/duvetchat/desktop-gpui/pull/290))
- ✅ Add a Space: create one, or join one with an invite's code or link, from Create's Space row, the Spaces heading's «+» and Join or create (desktop#785's Space, desktop#746's Join or create) ([#298](https://github.com/duvetchat/desktop-gpui/pull/298))
- ✅ A 1 px line round an element, or along one of its sides, is its border inside its box, as the source draws it, where it was a ring over its edge: glass, fields, outset rings, 0.5 px hairlines, lines along one side and media (desktop#801) ([#378](https://github.com/duvetchat/desktop-gpui/pull/378))
- ✅ Version 1.2.22 in `X-Duvet-Client` and the identify, and the port's own 0.2.20 ([#389](https://github.com/duvetchat/desktop-gpui/pull/389))
- ✅ The message box's field flush with the bar, with no card, a command's row and a recording in its place too; a press round its text goes into it (desktop#803) ([#390](https://github.com/duvetchat/desktop-gpui/pull/390))
- ✅ A held mute or deafen is a tint of the red under its red glyph, deeper under the pointer (desktop#807) ([#390](https://github.com/duvetchat/desktop-gpui/pull/390))
- ✅ The status dots' sizes from a table: 16 px on the profile row, 14 px in the members list and the status menu (desktop#773) ([#390](https://github.com/duvetchat/desktop-gpui/pull/390))
- ✅ The status menu switches between the accounts saved on this device, or adds one (desktop#809) ([#390](https://github.com/duvetchat/desktop-gpui/pull/390))
- ✅ What floats over the page is the opaque card, with no glass (desktop#808) ([#390](https://github.com/duvetchat/desktop-gpui/pull/390))
- ✅ Version 1.2.23 in `X-Duvet-Client` and the identify, and the port's own 0.2.21 ([#392](https://github.com/duvetchat/desktop-gpui/pull/392))
- ✅ The reply bar draws the message it replies to as its quote does, its emojis, mentions, rooms and markdown (desktop#819) ([#395](https://github.com/duvetchat/desktop-gpui/pull/395))
- ✅ A message of only a link shows the link above its preview, unless the preview is a picture, an image or a GIF (desktop#820) ([#395](https://github.com/duvetchat/desktop-gpui/pull/395))
- ✅ Version 1.2.24 in `X-Duvet-Client` and the identify, and the port's own 0.2.22 ([#398](https://github.com/duvetchat/desktop-gpui/pull/398))
- ✅ Appearance can reduce motion, as the system asks or on or off whatever it asks; with it reduced nothing moves, and a picture that moves keeps its first frame until the pointer is on it (desktop#821) ([#401](https://github.com/duvetchat/desktop-gpui/pull/401))
- ✅ What opens with an animation closes with one: menus, popovers, dialogs, sheets, the quick switcher, the image viewer, tooltips, toasts and notices come in as the source's do and leave as the mirror of their arrival, the page under them free at once (desktop#822) ([#401](https://github.com/duvetchat/desktop-gpui/pull/401))
- ✅ Version 1.2.25 in `X-Duvet-Client` and the identify, and the port's own 0.2.23 ([#404](https://github.com/duvetchat/desktop-gpui/pull/404))
- ✅ An offline dot is hollow wherever a dot is drawn, the members list leaves an offline member's dot out, the chats list's dot is the members list's 14 px, and a profile's dot is ringed in its card's colour (desktop#773) ([#407](https://github.com/duvetchat/desktop-gpui/pull/407))
- ✅ Version 1.2.26 in `X-Duvet-Client` and the identify, and the port's own 0.2.24 ([#410](https://github.com/duvetchat/desktop-gpui/pull/410))
- ✅ Hidden, the tabs take the title line with them: the chat's bar takes its place, the one at the window's top left leading with Show sidebar while the sidebar isn't docked and Show tabs, the one at its top right ending with Restart to update, and the Friends view's bar holding both (desktop#834) ([#412](https://github.com/duvetchat/desktop-gpui/pull/412))
- ✅ Version 1.2.27 in `X-Duvet-Client` and the identify, and the port's own 0.2.25 ([#415](https://github.com/duvetchat/desktop-gpui/pull/415))
- ✅ A profile's popover after the Duvet profiles frames: a 352 px card whose banner fades into it, round buttons over the banner (Edit profile on one's own; Verify, the friend request and Message on someone else's), a 100 px avatar whose own status dot opens the statuses to choose from, the custom status as a thought over the avatar, and About me, the activities and the roles in boxes (desktop#844) ([#417](https://github.com/duvetchat/desktop-gpui/pull/417))
- ✅ Version 1.2.28 in `X-Duvet-Client` and the identify, and the port's own 0.2.26 ([#419](https://github.com/duvetchat/desktop-gpui/pull/419))
- ✅ Version 1.2.29 in `X-Duvet-Client` and the identify, and the port's own 0.2.27 ([#425](https://github.com/duvetchat/desktop-gpui/pull/425))
- ✅ The statuses to choose from are Online, Do not disturb, Away and Invisible, each with its note: Away a moon, Invisible the offline ring where the user's own choice shows, and a 0 about the user while connected reads as Invisible (desktop#775) ([#422](https://github.com/duvetchat/desktop-gpui/pull/422))
- ✅ A custom status's emoji follows a person's name and its tags, with the whole status in its tooltip: on messages, in the members list, the chats list, the previews of threads, pins and search, the Friends page and the user's own row, whose lines keep the status's words (desktop#845) ([#423](https://github.com/duvetchat/desktop-gpui/pull/423))
- ✅ A message of the user's own, from another of their devices, leaves its chat read up to it, as the API now reads it for them: a room off screen loses its unread mark and its mentions unless a newer message is known there, and a conversation is read as a seen call's notice reads it (desktop#855) ([#434](https://github.com/duvetchat/desktop-gpui/pull/434))
- ✅ Version 1.2.30 in `X-Duvet-Client` and the identify, and the port's own 0.2.29 ([#436](https://github.com/duvetchat/desktop-gpui/pull/436))
- ✅ The jump to the newest message, which the port lacked, drawn above the rows' bars: shown 320 px or more above the newest message or while newer pages are left, with the unread count as a badge (desktop#860) ([#444](https://github.com/duvetchat/desktop-gpui/pull/444))
- ✅ Version 1.2.31 in `X-Duvet-Client` and the identify, and the port's own 0.2.30 ([#447](https://github.com/duvetchat/desktop-gpui/pull/447))
- ✅ A chat's list keeps the window its reader rests on, the messages in view and 25 more the way they were going, and loads the rest again with its loading rows as they come back to it; the app keeps the message lists of the 10 chats used last, rooms and conversations together (desktop#865, desktop#866) ([#458](https://github.com/duvetchat/desktop-gpui/pull/458))
- ✅ Version 1.2.32 in `X-Duvet-Client` and the identify, and the port's own 0.2.33 ([#460](https://github.com/duvetchat/desktop-gpui/pull/460))
- ✅ As each page of a chat's list lands, the rows behind its reader go, so a reader who scrolls on through the chat without resting no longer keeps every page they passed (desktop#871) ([#463](https://github.com/duvetchat/desktop-gpui/pull/463))
- ✅ Version 1.2.33 in `X-Duvet-Client` and the identify, and the port's own 0.2.34 ([#465](https://github.com/duvetchat/desktop-gpui/pull/465))
- ✅ Only the keyboard's focus keeps its message in the window, so a message pressed near the bottom no longer keeps the list whole on the way up (desktop#876) ([#467](https://github.com/duvetchat/desktop-gpui/pull/467))
- ✅ Version 1.2.34 in `X-Duvet-Client` and the identify, and the port's own 0.2.35 ([#469](https://github.com/duvetchat/desktop-gpui/pull/469))
- ✅ Discord is sent the activity of a game Duvet hands over to it, which the game may not send again (desktop#609) ([#476](https://github.com/duvetchat/desktop-gpui/pull/476))
- ✅ Version 1.2.35 in `X-Duvet-Client` and the identify, and the port's own 0.2.37 ([#478](https://github.com/duvetchat/desktop-gpui/pull/478))
- ✅ Messages that came while the window was away, or the Friends view over their chat, stay under their «new messages» line as its reader comes back, instead of going from the list and loading again (desktop#884, desktop#885) ([#491](https://github.com/duvetchat/desktop-gpui/pull/491))
- ✅ Version 1.2.36 in `X-Duvet-Client` and the identify, and the port's own 0.2.41 ([#494](https://github.com/duvetchat/desktop-gpui/pull/494))
- ✅ Version 1.2.37 in `X-Duvet-Client` and the identify, and the port's own 0.2.42 ([#497](https://github.com/duvetchat/desktop-gpui/pull/497))
- ✅ Version 1.2.38 in `X-Duvet-Client` and the identify, and the port's own 0.2.43 ([#499](https://github.com/duvetchat/desktop-gpui/pull/499))
- ✅ A voice recording's bars are one wave along the whole row, where a short one came four times (desktop#901) ([#513](https://github.com/duvetchat/desktop-gpui/pull/513))
- ✅ Version 1.2.39 in `X-Duvet-Client` and the identify, and the port's own 0.2.45 ([#516](https://github.com/duvetchat/desktop-gpui/pull/516))
- ✅ In a narrow window the Friends bar folds, its search to its icon and then Add friend to its own, where Add friend went past the window's edge (desktop#906) ([#518](https://github.com/duvetchat/desktop-gpui/pull/518))
- ✅ Version 1.2.40 in `X-Duvet-Client` and the identify, and the port's own 0.2.46 ([#520](https://github.com/duvetchat/desktop-gpui/pull/520))
- ✅ A volume, from 0 to 200%, and Mute for me in the menu of each person in voice, over their microphone and their screen's sound, kept on the device, with «Muted for you» on their tiles (desktop#696) ([#524](https://github.com/duvetchat/desktop-gpui/pull/524))
- ✅ On macOS 26 Duvet.app's icon is in Liquid Glass, in light, dark and tinted (desktop#373) ([#528](https://github.com/duvetchat/desktop-gpui/pull/528))
- ✅ Forward, in a message's bar and its menu: to several rooms, direct messages and groups at once, with a note after it, each chat saying how it went, and «Forwarded» over a room's copies (desktop#912, before the source's `dev` has it) ([#526](https://github.com/duvetchat/desktop-gpui/pull/526))

## Found by using it

Gaps reported or found along the way, each fixed in the pull request named:

- ✅ Low-quality avatars and pictures ([#44](https://github.com/duvetchat/desktop-gpui/pull/44))
- ✅ Animated avatars taking seconds to appear ([#59](https://github.com/duvetchat/desktop-gpui/pull/59))
- ✅ Offline members' photos tinted by the default face under them ([#71](https://github.com/duvetchat/desktop-gpui/pull/71))
- ✅ Reactions showing custom emojis' names, cropped card pictures, a lone link shown over its card, animated pictures stuck on their first frame ([#77](https://github.com/duvetchat/desktop-gpui/pull/77))
- ✅ Shift+Home/End in one-line fields, Ctrl+Delete, Ctrl+Home/End in the message box, macOS's own text keys ([#79](https://github.com/duvetchat/desktop-gpui/pull/79))
- ✅ Pasting a file copied in the file manager ([#79](https://github.com/duvetchat/desktop-gpui/pull/79))
- ✅ A thread's box as the chat's; right-click on a message; the More menu's place; a quote's markdown ([#81](https://github.com/duvetchat/desktop-gpui/pull/81))
- ✅ The sign-in pages' submit button spinning whenever it was disabled; the reset page's devices note running off the window ([#186](https://github.com/duvetchat/desktop-gpui/pull/186))
- ✅ A voice room's people read «Unknown» until a page of the Space's members loads (the source loads the first page for them: keepVoicePeopleKnown) ([#194](https://github.com/duvetchat/desktop-gpui/pull/194))
- ✅ The window's place kept between starts (desktop#421, from before the pin) ([#194](https://github.com/duvetchat/desktop-gpui/pull/194))
- ✅ The on-device search of a conversation draws no sticker message: the source shows one whose row the device holds as an empty envelope with its sticker (search.ts' shownRow) ([#194](https://github.com/duvetchat/desktop-gpui/pull/194))
- ✅ The titles and the wordmark in Segoe UI on Windows: DirectWrite named the Fraunces files from their `STAT` table, now dropped ([#195](https://github.com/duvetchat/desktop-gpui/pull/195))
- ✅ On macOS, the shell's keys with ⌘, as the source's desktop app takes them there: ⌘K, ⌘T, ⌘W and ⌃⌘S ([#266](https://github.com/duvetchat/desktop-gpui/pull/266))
- ✅ Ctrl W under the Friends view; the shell's keys acting behind a chat's search panel and behind a stream that fills the window ([#298](https://github.com/duvetchat/desktop-gpui/pull/298))
- ✅ A hover's underline never shown; the rename checks grey, not green; a tab's × not lit under the pointer ([#298](https://github.com/duvetchat/desktop-gpui/pull/298))
- ✅ A focused pane with no chat had no tab in the strip; the voice room the user is in drawn as any other ([#298](https://github.com/duvetchat/desktop-gpui/pull/298))
- ✅ Central European, Cyrillic, Greek and Vietnamese letters, and ℃, in the system's fallback; the italics' accents and colons standing upright ([#298](https://github.com/duvetchat/desktop-gpui/pull/298))
- ✅ Ctrl ↑ and Ctrl ↓ pick the message the box replies to, and with Shift one of the user's own to edit; a character typed while no field has the focus goes into the focused pane's message box ([#320](https://github.com/duvetchat/desktop-gpui/pull/320))
- ✅ Ctrl 1 to Ctrl 9 (⌘ on macOS, where each tab shows its digit) open the focused pane's tabs; Alt ↑ and Alt ↓ step through them, and Alt Shift ↓ opens the next chat with unread messages ([#320](https://github.com/duvetchat/desktop-gpui/pull/320))
- ✅ The sheet of the keyboard shortcuts (Ctrl / or ⌘/), and keyboard navigation's single keys once Esc leaves the message box: j, k, r, e, J, K, 1 to 9, u, and f's jump marks ([#320](https://github.com/duvetchat/desktop-gpui/pull/320))
- ✅ One message of a list is a Tab stop: the arrows, Home and End move between messages, the focused one shows its bar, and Enter, the menu key or Shift F10 opens its menu ([#320](https://github.com/duvetchat/desktop-gpui/pull/320))
- ✅ ⌘, or Ctrl , opens Settings; Ctrl Enter (⌘Enter on macOS) saves a message's edit ([#320](https://github.com/duvetchat/desktop-gpui/pull/320))
- ✅ On Windows the app opens no console beside it, its exe carries the app's icon, which Explorer, the taskbar and Alt+Tab show, and Task Manager names it Duvet; on every system its window is titled Duvet ([#352](https://github.com/duvetchat/desktop-gpui/pull/352))
- ✅ The message the box replies to is lit and brought to the list's middle, and the reply bar shows the reply icon, whom it replies to in bold and their message's text ([#355](https://github.com/duvetchat/desktop-gpui/pull/355))
- ✅ An edit is its chat's: two panes each keep their own, leaving a chat ends its edit and its command, Reply and Mention end the open edit, and a conversation edit's save holds its box until its answer ([#355](https://github.com/duvetchat/desktop-gpui/pull/355))
- ✅ Shift ↑ (⌘↑ on macOS) in the empty box, a double click on one's own message and Enter on its text edit it; «(edited)» follows the text and says when; a dead key on Windows composes its letter in the box ([#355](https://github.com/duvetchat/desktop-gpui/pull/355))
- ✅ One download per system named Duvet, with its encryption library: a `.zip` on Windows, `Duvet.app` on macOS, a `.tar.gz` on Linux ([#358](https://github.com/duvetchat/desktop-gpui/pull/358))
- ✅ Each pane keeps its own list of the chat it shows; a jump mark goes only where its row shows, and the cursor's hint is drawn over the rows ([#367](https://github.com/duvetchat/desktop-gpui/pull/367))
- ✅ A bot's ephemeral messages show in their room's list, with Dismiss; the open chats can be a vertical list in the spaces column ([#367](https://github.com/duvetchat/desktop-gpui/pull/367))
- ✅ A menu or popover with no room on its side opens on the other side, as the source's floating layer places it ([#367](https://github.com/duvetchat/desktop-gpui/pull/367))
- ✅ The hover bar follows the row under a resting pointer, stays while its reaction picker is open and keeps its quick reactions' order while it shows; a notice shows its Delete ([#367](https://github.com/duvetchat/desktop-gpui/pull/367))
- ✅ Fraunces holds every subset the source ships and its titles at weight 500 find a medium face; Inter's, Roboto's and Fira Mono's medium and semibold weights draw as such ([#374](https://github.com/duvetchat/desktop-gpui/pull/374))
- ✅ The icon buttons light as the source's under the pointer: an active one keeps its tint, a removal turns red, an app's visibility and a webhook's reset take their own colours ([#374](https://github.com/duvetchat/desktop-gpui/pull/374))
- ✅ A message's text: a link and a known member's mention underline under the pointer, a member's mention is their name in bold, a quote is a filled block, a spoiler shows its text under the pointer, and one's own bubble takes its own tone ([#374](https://github.com/duvetchat/desktop-gpui/pull/374))
- ✅ A pane focused by a click becomes its Space's last room, the joined tab names its halves, a one-line field scrolls to its caret, and a long author's name ends in «…» ([#374](https://github.com/duvetchat/desktop-gpui/pull/374))
- ✅ More shows picked while its menu is open, the pointer on a row's bar stays on its row, and a call's notice has the notices' box ([#374](https://github.com/duvetchat/desktop-gpui/pull/374))
- ✅ Tab and Shift+Tab walk the window's stops, its fields, the message box and list and the recording's buttons among them, with the accent's ring for the keyboard's focus; Tab out of the list reaches what stands in the box's place, and PgUp, PgDn and the arrows on a bar button scroll the list ([#379](https://github.com/duvetchat/desktop-gpui/pull/379))
- ✅ A profile popover's status dot ringed in the page's colour, as the source's ([#390](https://github.com/duvetchat/desktop-gpui/pull/390))
- ✅ Tab reaches the shared buttons, the sidebar's rows with Settings at its foot, the open chats' rows and every tab's Close, a row's ring inside its edge; the Spaces tree, the tab strip and the All · Chats · Spaces switch are one stop each, and a row's right-click menu opens from the menu key too ([#396](https://github.com/duvetchat/desktop-gpui/pull/396))
- ✅ Tab reaches the rest of what the source can focus, each with the source's mark: links, checkboxes, switches, selects and the settings' slider, the message box's buttons and suggestions, the pickers, command mode, the pins, the search, profiles and threads, a conversation's call buttons and calls, the voice room with its tiles and the call stage's edge, the sidebar's edge, the call panel, Now, Friends, the notices, the stream window, the voice note's bar and the settings; a radio group is one stop, a separator or a seek line takes the arrows, and a card's or a row's menu opens from the menu key on its buttons ([#402](https://github.com/duvetchat/desktop-gpui/pull/402))
- ✅ Dialogs and popovers keep the focus as the source's: the sheets and alerts, the settings, the quick switcher, the image viewer, a stream's full screen, the emoji picker, the pins, a profile, the members and the call history take it as they open, Tab goes round their own stops, and it goes back as they close; every menu takes the arrows, Home and End, Enter and Space, a typed letter, → and ← for a submenu, and Esc and Tab, its focused item lit with the accent's tint ([#405](https://github.com/duvetchat/desktop-gpui/pull/405))
- ✅ Mute and deafen are stops, while they can't act too, and the menu key or Shift+F10 opens their menus as a right-click does: mute's on its first microphone, deafen's with its bar taking the keys, the focus going back to the button as they close ([#408](https://github.com/duvetchat/desktop-gpui/pull/408))
- ✅ The selects and the radio groups take the source's keys: a closed select opens on Alt+↓, Alt+↑ and F4 as Chromium's does, the language's on ↓ and ↑ too, and its list opens on its chosen option, which ↓ and ↑, Page Up and Page Down, Home and End move from between its ends, Esc, Alt+↑ and Alt+↓ closing it; the media menu opens on its first item and steps with ↓, ↑, Tab and Shift+Tab; a message's select and a command's options keep the focus as a Popover does, their arrows walking the options; and the radio groups' arrows, Home and End move the focus and the check, going round ([#413](https://github.com/duvetchat/desktop-gpui/pull/413))
- ✅ Unread marks, the «new messages» line and acks as the source keeps them: every pane the panes show reads its chat, the Friends view none; an unread chat opens at its line; it's read only at the bottom of a list that reaches its newest message with the window focused; what comes while the reader is up the list or away puts the line after what they saw; a chat left above its line stays unread; a conversation's line; a seen call's notice leaves its conversation read ([#427](https://github.com/duvetchat/desktop-gpui/pull/427))
- ✅ On Wayland, Copy puts its text on the clipboard before any key was pressed, and after another app copied: GPUI takes the selection with the latest press's serial, a key's or the pointer's, as Zed's own fix does ([#434](https://github.com/duvetchat/desktop-gpui/pull/434))
- ✅ A callout whose only content is its text wraps it inside its box: the key kept in a file and no encryption here in Settings → Devices, the core's missing notices, and the errors of Account, Files, Transfers and a Space's files ([#434](https://github.com/duvetchat/desktop-gpui/pull/434))
- ✅ The open Space keeps the group it was in when it was selected while its rooms are read, and Spaces are grouped by unread or mentioned text rooms alone, as the source's `frozenNews` and `spaceNews` have them ([#434](https://github.com/duvetchat/desktop-gpui/pull/434))
- ✅ In a wide pane, a long message, a link that wraps and the editor are measured at the width they're drawn at, so none runs over the rows under it; the pins list opens under the chat's pins button, whoever asks; Settings → Attachments clips each thumbnail to its tile; the message box's bar has its line; the custom status editor centres an emoji alone ([#444](https://github.com/duvetchat/desktop-gpui/pull/444))
- ✅ Duvet's own links as the source draws them: a message link as a chip and an invite or a bot's invite as a button in the text, their cards under it, and the Space invite and Add a bot to a Space sheets ([#445](https://github.com/duvetchat/desktop-gpui/pull/445))
- ✅ Settings' and a Space's attachments lists lay out only the rows in view and let go of each thumbnail, its frames and its file's bytes, once it's out of view, so a list left gives back what it took ([#449](https://github.com/duvetchat/desktop-gpui/pull/449))
- ✅ An activity's SVG images, the VS Code extension's icons among them, and the «?» of one without a large image draw as the source's: an SVG's bytes are rastered through resvg, its text in Inter ([#471](https://github.com/duvetchat/desktop-gpui/pull/471))
- ✅ On Windows every game's connection to `discord-ipc-0` ended as it began, and an answer over 512 bytes never went ([#476](https://github.com/duvetchat/desktop-gpui/pull/476))
- ✅ A scroll over a page of messages that had just come went past every one of them to its other end ([#479](https://github.com/duvetchat/desktop-gpui/pull/479))
- ✅ Going to a message far below what shows, by a jump or the keys, stopped a screen down, short of it ([#483](https://github.com/duvetchat/desktop-gpui/pull/483))
- ✅ A room opened at its «new messages» line let go of the messages under it after a second, and fetched them again as its reader went down ([#487](https://github.com/duvetchat/desktop-gpui/pull/487))
- ✅ On screen without the focus, a chat ran on past its «new messages» line, and all that came counted as read as the focus came back ([#495](https://github.com/duvetchat/desktop-gpui/pull/495))
- ✅ The texts of Add friend's two cards ran past the cards' edge: they were laid out at the page's whole width, not at the card's 512 px ([#513](https://github.com/duvetchat/desktop-gpui/pull/513))
- ✅ The message box draws a custom emoji as its picture, where its name showed on a chip, and the keyboard's emojis at a message's size; Ctrl+← and Ctrl+→ take a mention whole, where they went inside its ID and the next key replaced it ([#513](https://github.com/duvetchat/desktop-gpui/pull/513))
- ✅ An emoji the line break puts first on a line is drawn there, in a message and in the message box, where it was drawn at the end of the line before ([#513](https://github.com/duvetchat/desktop-gpui/pull/513))
- ✅ The members list shows the user's own typing and recording on their own row, and its typing bubble moves as the source's; a tab's and a row's typing dots hop 4 px, where they hopped 2 ([#513](https://github.com/duvetchat/desktop-gpui/pull/513))
- ✅ A conversation's search is its icon in a pane narrower than 768 px, as a room's, where it kept its 192 px ([#518](https://github.com/duvetchat/desktop-gpui/pull/518))
