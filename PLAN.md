# Port of desktop-electrobun to GPUI

Source: duvetchat/desktop-electrobun, branch `dev`, pinned at `b4d55c2c1422a01cc93ca24ce44ad3a5bd4b23df` (moved from `4844d6f` on 2026-11-30, every commit between them checked in SYNC.md). Every port decision reads that commit, never a later one (`git show b4d55c2c1422a01cc93ca24ce44ad3a5bd4b23df:<path>`).

## Phases

1. Shell: window, design tokens (app.css), fonts, text input, sign-in and sign-up against the API.
2. Session: tokens, refresh (keepSessionFresh), the gateway socket, READY, stores.
3. Spaces column, rooms, DMs, tabs and panes.
4. Chat: message list, markdown, composer, drafts, attachments, reactions, pins, search, threads.
5. Members, profiles, menus, status, friends, call history.
6. Settings and Space settings, every section.
7. Voice and video (WebRTC), calls, streams.
8. Notifications, activities, updates, licenses, E2E core.

Each phase lands as a pull request with screenshots of its views. A box is ticked once its behaviour matches the source.

## Notes

- GPUI is 0.2.2 from crates.io. Its `ImageFormat::Svg` hands premultiplied RGBA to a renderer that wants straight BGRA,
  so full-colour SVGs go through `ui::svg_image`, which rasters them itself.
- GPUI has no letter-spacing: the wordmark's `tracking-[-0.03em]` is set into a Fraunces instance's advances
  (`assets/fonts/fraunces-wordmark.ttf`).
- `vendor/xattr` is xattr 0.2.3 (pulled in by gpui_http_client) patched for libc's Linux `ENODATA`.
- `vendor/gpui` is gpui 0.2.2 and `vendor/blade-graphics` blade-graphics 0.7.1, without their examples (and gpui's
  `[[example]]` entries), patched as `vendor/gpui.patch` and `vendor/blade-graphics.patch` show (`patch -p1` onto a
  newer copy). An atlas gives a removed picture's space back to its texture three frames on (what the frames still on
  the GPU, or the scene being painted, draw); blade destroys a texture its last picture left three frames on, not at
  once, and drops what waited to be written to it; Metal's atlas drops a removed picture's key whatever its texture
  still holds (0.2.2 kept it, and a picture drawn again then took a texture it no longer counted in, which went while
  still in use); and blade gives a texture of 4 MiB or more (an atlas page) Vulkan memory of its own, which goes back to
  the system with it. A group name (`div().group(…)`) leaves GPUI's map of group hitboxes once its last hitbox is
  popped: 0.2.2 kept every name ever painted, so each message row's `row-<id>` stayed, about 11 MB per 100 rooms of
  1000 messages. On Windows a dead key's keystroke has an empty `key_char` (`translate_key`): 0.2.2 gave it the
  accent's spacing form, which a key typed outside the fields put in the message box, taking the key from
  TranslateMessage, so Windows made nothing of it with the next key (#323). `HitboxId::is_hovered_at` says, while
  painting, whether a hitbox would be hovered with the mouse at any point, as `is_hovered` says at the mouse's: a jump
  mark goes only where its row shows, not under what's drawn over it (#343). `Window::paint_moving` paints a surface
  moved (its opacity, a scale and a move, which the scene applies to each primitive as it's inserted), and keeps what
  it painted last: once a frame no longer paints it, that goes on showing over the frame for its exit, with no hitbox,
  listener or focus of its own (`motion::surface`, #400). A picture the window still shows stays in the atlas while it
  does: `Window::drop_image` holds the drop of one that the last frame, the one being drawn or a surface leaving shows,
  and takes it out once a frame shows it nowhere (`drop_held_images`). A surface's exit would otherwise draw a tile
  that's gone, and so would a cached view's last paint on a frame where another view drew: a shared screen's frame left
  the atlas while the chat's last paint still showed it, and the renderer ended the app (#501). A frame's pictures are those painted in it
  (`Frame::images`), a cached view's replayed included, and a surface's those painted in it; a change of the window's
  scale ends the exits, whose paint is in the old scale's pixels. `cargo test --manifest-path vendor/gpui/Cargo.toml
  --lib dropped_pictures` draws it: CI doesn't run the copy's tests, and the run leaves a `vendor/gpui/Cargo.lock` to
  delete. On Wayland a clipboard or primary selection request
  names the latest press's serial, of a key or of the pointer, and is skipped while there's none, as upstream's #61454
  does: 0.2.2 named the latest key press's, 0 before any, which the compositor refused, so a Copy clicked before any key
  copied nothing (#430). A frame's map and list of element states give back their room once it's four times what the
  frame used (`Frame::clear`): each state is kept by its element's whole id, a `SmallVec` of 32 `ElementId`s of about
  1.3 KB, and Settings → Attachments, its rows all laid out, kept over 15 MB in the two frames for the window's life
  (#448). A list's scroll by the wheel or the keys stops at the last row it measured, and its next layout measures on
  from there, at least what shows on each side (`StateInner::scroll_within_measured`): 0.2.2 counted a row not laid out
  yet as 0 px, so one scroll past the 800 px measured above the reader went over a page that had just come (#462). For
  the same reason `ListState::scroll_to_reveal_item` stopped short of an item past rows not laid out yet: it goes to the
  list's top now (#482).
- Screenshots: `tools/shot.sh <out.png> [seconds] [VAR=value…] [-- link]` runs the app in a headless sway:
  `target/debug/duvet-desktop`, or the binary `DUVET_BIN` names. Without a local build, CI's Linux build of a pull
  request (ci.yml's artifact `duvet-desktop-linux`, kept a day; the head merged into `main`, as CI builds it), which
  `tools/ci-build.sh` downloads into `target/ci/` with a signed-in `gh`:
  `DUVET_BIN=$(tools/ci-build.sh pr <number>) tools/shot.sh <out.png> 8` (`run <id>` for a run's).
- Open in AuthScene: the four stickers (lib/stickers, fun-isometric's canvas player) are still to port.

## Routes
- [x] src/mainview/src/routes/(auth)/change-email/+page.svelte
- [x] src/mainview/src/routes/(auth)/forgot-password/+page.svelte
- [x] src/mainview/src/routes/(auth)/reset-password/+page.svelte
- [x] src/mainview/src/routes/(auth)/sign-in/+page.svelte
- [x] src/mainview/src/routes/(auth)/sign-up/+page.svelte
- [x] src/mainview/src/routes/(auth)/verify/+page.svelte
- [ ] src/mainview/src/routes/+layout.svelte
- [ ] src/mainview/src/routes/+layout.ts
- [ ] src/mainview/src/routes/+page.svelte
- [ ] src/mainview/src/routes/app/+page.svelte
- [ ] src/mainview/src/routes/download/+page.svelte
- [ ] src/mainview/src/routes/invite/+page.svelte
- [x] src/mainview/src/routes/licenses/+page.svelte
- [ ] src/mainview/src/routes/link-preview.json/+server.ts
- [ ] src/mainview/src/routes/settings/+page.svelte
- [ ] src/mainview/src/routes/space-settings/+page.svelte
- [ ] src/mainview/src/routes/voice-controls/+page.svelte

## Components
- [ ] src/mainview/src/lib/components/ActivityList.svelte
- [x] src/mainview/src/lib/components/AddSpaceModal.svelte
- [ ] src/mainview/src/lib/components/AudioFilePlayer.svelte
- [ ] src/mainview/src/lib/components/AuthScene.svelte
- [x] src/mainview/src/lib/components/AuthorTag.svelte
- [x] src/mainview/src/lib/components/BanDialog.svelte
- [ ] src/mainview/src/lib/components/BotInviteEmbed.svelte
- [ ] src/mainview/src/lib/components/BotInviteModal.svelte
- [x] src/mainview/src/lib/components/BucketFilesDialog.svelte
- [ ] src/mainview/src/lib/components/CallCard.svelte
- [x] src/mainview/src/lib/components/CallHistory.svelte (a call's row opens its conversation, at its notice once conversations show their messages in phase 8; its Call button waits for calls in phase 7)
- [x] src/mainview/src/lib/components/CallHistoryPopover.svelte
- [x] src/mainview/src/lib/components/ChannelSettings.svelte
- [ ] src/mainview/src/lib/components/ChannelsSidebar.svelte (rows, menus, Create room, Delete room, Invite people, Room settings; dragging rooms and the voice people's menu to come)
- [ ] src/mainview/src/lib/components/Chat.svelte
- [ ] src/mainview/src/lib/components/ChatInput.svelte (field, chips, suggestions, pickers, + menu, files, commands; voice notes to come)
- [x] src/mainview/src/lib/components/ChatIntro.svelte
- [x] src/mainview/src/lib/components/CommandOptions.svelte
- [ ] src/mainview/src/lib/components/ComponentSelect.svelte (the closed field; its popover to come)
- [x] src/mainview/src/lib/components/ConfirmDialog.svelte
- [ ] src/mainview/src/lib/components/ConversationView.svelte (bar actions, members column and ConversationUnavailable on this platform; the messages come with the E2E core)
- [x] src/mainview/src/lib/components/CreateChooser.svelte
- [x] src/mainview/src/lib/components/DMSidebar.svelte
- [ ] src/mainview/src/lib/components/DefaultContextMenu.svelte
- [x] src/mainview/src/lib/components/DeferredResponse.svelte
- [ ] src/mainview/src/lib/components/DragRegion.svelte
- [ ] src/mainview/src/lib/components/ElapsedTime.svelte
- [ ] src/mainview/src/lib/components/EmbedCard.svelte (cards, bare media, TikTok, posters; a player opens in the browser, as the packaged app's unframed pages do)
- [ ] src/mainview/src/lib/components/EmbedPlayer.svelte
- [x] src/mainview/src/lib/components/EmojiPicker.svelte
- [ ] src/mainview/src/lib/components/EmptyPane.svelte
- [ ] src/mainview/src/lib/components/FaceStack.svelte
- [x] src/mainview/src/lib/components/FilePickerBar.svelte
- [x] src/mainview/src/lib/components/FriendsView.svelte (a new chat's conversation is made by the API alone, which answers 426 on this platform until phase 8's core)
- [x] src/mainview/src/lib/components/GhostMark.svelte
- [x] src/mainview/src/lib/components/GifPicker.svelte
- [ ] src/mainview/src/lib/components/GroupMark.svelte
- [ ] src/mainview/src/lib/components/Header.svelte
- [x] src/mainview/src/lib/components/ImageCropModal.svelte
- [x] src/mainview/src/lib/components/ImagePreview.svelte
- [x] src/mainview/src/lib/components/InlineMessageEditor.svelte
- [ ] src/mainview/src/lib/components/InteractionModal.svelte
- [ ] src/mainview/src/lib/components/InviteEmbed.svelte
- [x] src/mainview/src/lib/components/InviteModal.svelte
- [x] src/mainview/src/lib/components/JoinInviteModal.svelte
- [ ] src/mainview/src/lib/components/KeyboardLayer.svelte
- [x] src/mainview/src/lib/components/Licenses.svelte
- [x] src/mainview/src/lib/components/MascotPeek.svelte
- [ ] src/mainview/src/lib/components/MediaButton.svelte
- [ ] src/mainview/src/lib/components/MediaControls.svelte
- [ ] src/mainview/src/lib/components/MediaPanel.svelte
- [x] src/mainview/src/lib/components/MemberBanner.svelte (the members list's rows; the suggestions' and commands' rows to come)
- [x] src/mainview/src/lib/components/MemberList.svelte (the user's own typing on their row comes with the message box's notices)
- [x] src/mainview/src/lib/components/MemberMenu.svelte (Share history and Verify security number wait for phase 8)
- [x] src/mainview/src/lib/components/MemberPagesStatus.svelte
- [x] src/mainview/src/lib/components/MemberProfileCard.svelte
- [x] src/mainview/src/lib/components/MemberProfilePopover.svelte (Remove from group waits for phase 8: a group's members change through MLS commits)
- [x] src/mainview/src/lib/components/MembersButton.svelte
- [x] src/mainview/src/lib/components/MembersColumn.svelte
- [x] src/mainview/src/lib/components/MembersPanel.svelte
- [ ] src/mainview/src/lib/components/MentionNotices.svelte
- [x] src/mainview/src/lib/components/MentionProfile.svelte
- [ ] src/mainview/src/lib/components/MessageAttachments.svelte (media, tiles, files, spoilers, stickers; players draw, playback comes with the voice phase)
- [ ] src/mainview/src/lib/components/MessageCards.svelte
- [ ] src/mainview/src/lib/components/MessageComponents.svelte (all but the selects' popover: their closed field draws)
- [ ] src/mainview/src/lib/components/MessageLinkEmbed.svelte
- [ ] src/mainview/src/lib/components/MessageList.svelte
- [x] src/mainview/src/lib/components/MessagePreview.svelte
- [ ] src/mainview/src/lib/components/MessageReactions.svelte
- [ ] src/mainview/src/lib/components/MessageReference.svelte
- [x] src/mainview/src/lib/components/MessageSearch.svelte
- [ ] src/mainview/src/lib/components/MessageText.svelte
- [x] src/mainview/src/lib/components/MoveFilesDialog.svelte
- [ ] src/mainview/src/lib/components/Notice.svelte
- [ ] src/mainview/src/lib/components/NotificationPermissionBar.svelte
- [x] src/mainview/src/lib/components/NotificationSubmenu.svelte
- [ ] src/mainview/src/lib/components/NowSection.svelte
- [ ] src/mainview/src/lib/components/OnlineFriendFaces.svelte
- [ ] src/mainview/src/lib/components/OverlayLayer.svelte
- [ ] src/mainview/src/lib/components/PaneView.svelte
- [x] src/mainview/src/lib/components/PersonButton.svelte (the members column, the Friends rows; voice rooms' people come in phase 7)
- [x] src/mainview/src/lib/components/PickerSearch.svelte
- [x] src/mainview/src/lib/components/PinnedMessages.svelte
- [x] src/mainview/src/lib/components/ProfileBio.svelte (in the profile card; its code blocks' copy button comes with the message list's)
- [ ] src/mainview/src/lib/components/ProfileControls.svelte
- [x] src/mainview/src/lib/components/ProfileRow.svelte (the speaking ring comes with voice, phase 7)
- [x] src/mainview/src/lib/components/PromptDialog.svelte
- [ ] src/mainview/src/lib/components/QuickSwitcher.svelte
- [ ] src/mainview/src/lib/components/ReactionCount.svelte
- [ ] src/mainview/src/lib/components/ReactionEmoji.svelte
- [x] src/mainview/src/lib/components/ReactionsDialog.svelte
- [ ] src/mainview/src/lib/components/Rich.svelte
- [x] src/mainview/src/lib/components/ServerSettings.svelte
- [x] src/mainview/src/lib/components/SpaceBans.svelte
- [ ] src/mainview/src/lib/components/SpaceInviteModal.svelte
- [x] src/mainview/src/lib/components/SpaceMemberDetails.svelte
- [x] src/mainview/src/lib/components/SpaceMembers.svelte
- [ ] src/mainview/src/lib/components/SpaceNav.svelte (phase 2: header, switcher field, Chats, Spaces tree, folds, Quiet row, profile row, filter; menus, Now section, drag and pins UI to come)
- [x] src/mainview/src/lib/components/SpoilerCover.svelte
- [x] src/mainview/src/lib/components/StatusDot.svelte
- [x] src/mainview/src/lib/components/StatusMenu.svelte
- [ ] src/mainview/src/lib/components/Sticker.svelte
- [x] src/mainview/src/lib/components/StickerPicker.svelte
- [x] src/mainview/src/lib/components/StorageTransferCard.svelte
- [x] src/mainview/src/lib/components/StorageTransferFailures.svelte
- [ ] src/mainview/src/lib/components/StreamViewers.svelte
- [ ] src/mainview/src/lib/components/StreamWindow.svelte
- [ ] src/mainview/src/lib/components/TabBar.svelte
- [ ] src/mainview/src/lib/components/TabIcon.svelte
- [x] src/mainview/src/lib/components/TextFilePreview.svelte
- [ ] src/mainview/src/lib/components/TitleStrip.svelte (phase 2: Friends tab, New tab, show sidebar; tabs with the panes, update offer with updates)
- [x] src/mainview/src/lib/components/Toast.svelte (above the call card once phase 7 brings it)
- [ ] src/mainview/src/lib/components/TypingIndicator.svelte
- [ ] src/mainview/src/lib/components/TypingMark.svelte
- [x] src/mainview/src/lib/components/UserAvatar.svelte
- [x] src/mainview/src/lib/components/UserFlagsSheet.svelte
- [ ] src/mainview/src/lib/components/UserSettings.svelte
- [ ] src/mainview/src/lib/components/VoiceChannelView.svelte
- [ ] src/mainview/src/lib/components/VoiceChat.svelte
- [ ] src/mainview/src/lib/components/VoiceNoteBar.svelte
- [ ] src/mainview/src/lib/components/VoiceNotePlayer.svelte
- [ ] src/mainview/src/lib/components/VoiceStatus.svelte
- [ ] src/mainview/src/lib/components/VolumeControl.svelte
- [x] src/mainview/src/lib/components/Webhooks.svelte
- [ ] src/mainview/src/lib/components/WindowControls.svelte
- [x] src/mainview/src/lib/components/auth/AuthField.svelte
- [x] src/mainview/src/lib/components/auth/AuthMascot.svelte
- [x] src/mainview/src/lib/components/auth/AuthNote.svelte
- [x] src/mainview/src/lib/components/auth/AuthResult.svelte
- [x] src/mainview/src/lib/components/auth/AuthSubmit.svelte
- [x] src/mainview/src/lib/components/auth/PasswordEye.svelte
- [ ] src/mainview/src/lib/components/e2e/ApprovalNew.svelte
- [ ] src/mainview/src/lib/components/e2e/ApprovalPrompt.svelte
- [ ] src/mainview/src/lib/components/e2e/ConversationStart.svelte
- [ ] src/mainview/src/lib/components/e2e/ConversationState.svelte
- [ ] src/mainview/src/lib/components/e2e/ConversationUnavailable.svelte
- [ ] src/mainview/src/lib/components/e2e/DeviceSetupCard.svelte
- [ ] src/mainview/src/lib/components/e2e/EncryptionGate.svelte
- [ ] src/mainview/src/lib/components/e2e/KeyChangeNotice.svelte
- [ ] src/mainview/src/lib/components/e2e/QrCode.svelte
- [ ] src/mainview/src/lib/components/e2e/RecoveryKeyInput.svelte
- [ ] src/mainview/src/lib/components/e2e/RecoveryKeySheet.svelte
- [ ] src/mainview/src/lib/components/e2e/SafetyNumber.svelte
- [ ] src/mainview/src/lib/components/e2e/SafetyNumberDialog.svelte
- [ ] src/mainview/src/lib/components/e2e/SealedFile.svelte
- [ ] src/mainview/src/lib/components/e2e/ShareHistoryDialog.svelte
- [ ] src/mainview/src/lib/components/e2e/SharedHistoryOffer.svelte
- [ ] src/mainview/src/lib/components/e2e/UpdateNotice.svelte
- [ ] src/mainview/src/lib/components/e2e/VerifiedMark.svelte
- [ ] src/mainview/src/lib/components/e2e/WaitingMessage.svelte
- [x] src/mainview/src/lib/components/people/DuvetCode.svelte
- [ ] src/mainview/src/lib/components/settings/ChoiceCards.svelte
- [ ] src/mainview/src/lib/components/settings/DevicesSettings.svelte
- [ ] src/mainview/src/lib/components/settings/LanguageSelect.svelte
- [x] src/mainview/src/lib/components/settings/SettingsFrame.svelte
- [x] src/mainview/src/lib/components/settings/SettingsGroup.svelte
- [x] src/mainview/src/lib/components/settings/SettingsRow.svelte
- [ ] src/mainview/src/lib/components/settings/SettingsScreen.svelte (all but Audio and Voice and video, which come with phase 7, and Devices, with phase 8)
- [ ] src/mainview/src/lib/components/settings/Slider.svelte
- [x] src/mainview/src/lib/components/settings/SpaceSettingsScreen.svelte
- [ ] src/mainview/src/lib/components/settings/VoiceVideoSettings.svelte
- [x] src/mainview/src/lib/components/ui/Avatar.svelte
- [ ] src/mainview/src/lib/components/ui/Button.svelte
- [ ] src/mainview/src/lib/components/ui/ContextMenu.svelte
- [ ] src/mainview/src/lib/components/ui/Dialog.svelte
- [ ] src/mainview/src/lib/components/ui/Disclosure.svelte
- [ ] src/mainview/src/lib/components/ui/IconButton.svelte
- [ ] src/mainview/src/lib/components/ui/Kbd.svelte
- [ ] src/mainview/src/lib/components/ui/Menu.svelte
- [ ] src/mainview/src/lib/components/ui/MenuItem.svelte
- [ ] src/mainview/src/lib/components/ui/MenuSeparator.svelte
- [ ] src/mainview/src/lib/components/ui/MenuSub.svelte
- [ ] src/mainview/src/lib/components/ui/Pill.svelte
- [ ] src/mainview/src/lib/components/ui/Popover.svelte
- [ ] src/mainview/src/lib/components/ui/Segmented.svelte
- [x] src/mainview/src/lib/components/ui/Sheet.svelte
- [ ] src/mainview/src/lib/components/ui/SpaceIcon.svelte
- [ ] src/mainview/src/lib/components/ui/Toggle.svelte
- [x] src/mainview/src/lib/components/ui/Tooltip.svelte
- [ ] src/mainview/src/lib/components/ui/icons/CircleCheck.svelte
- [ ] src/mainview/src/lib/components/ui/icons/Smile.svelte
- [ ] src/mainview/src/lib/components/ui/icons/SmilePlus.svelte
- [ ] src/mainview/src/lib/components/ui/test-fixtures/OverlayStack.svelte
- [ ] src/mainview/src/lib/components/ui/test-fixtures/PortalInPlace.svelte

## Logic modules
- [x] src/mainview/src/lib/accounts.ts
- [ ] src/mainview/src/lib/activity-icons.ts
- [ ] src/mainview/src/lib/activity-thumbnail.ts
- [ ] src/mainview/src/lib/activity.ts
- [ ] src/mainview/src/lib/api/ack.ts
- [ ] src/mainview/src/lib/api/api.ts
- [ ] src/mainview/src/lib/api/auth.ts
- [ ] src/mainview/src/lib/api/conversations.ts
- [x] src/mainview/src/lib/api/developer.ts
- [ ] src/mainview/src/lib/api/e2e.ts
- [ ] src/mainview/src/lib/api/emojis.ts
- [ ] src/mainview/src/lib/api/error-wording.ts
- [ ] src/mainview/src/lib/api/friends.ts
- [ ] src/mainview/src/lib/api/interactions.ts
- [x] src/mainview/src/lib/api/invites.ts
- [ ] src/mainview/src/lib/api/messages.ts
- [x] src/mainview/src/lib/api/moderation.ts
- [ ] src/mainview/src/lib/api/notifications.ts
- [ ] src/mainview/src/lib/api/reactions.ts
- [x] src/mainview/src/lib/api/roles.ts
- [ ] src/mainview/src/lib/api/rooms.ts
- [ ] src/mainview/src/lib/api/space-buckets.ts
- [ ] src/mainview/src/lib/api/spaces.ts
- [x] src/mainview/src/lib/api/stickers.ts
- [ ] src/mainview/src/lib/api/user.ts
- [x] src/mainview/src/lib/api/webhooks.ts
- [ ] src/mainview/src/lib/api/ws/connection.ts
- [ ] src/mainview/src/lib/api/ws/identify.ts
- [ ] src/mainview/src/lib/app-menu.ts
- [ ] src/mainview/src/lib/app-update.ts
- [ ] src/mainview/src/lib/app-windows.ts
- [ ] src/mainview/src/lib/arrivals.ts
- [ ] src/mainview/src/lib/attachment-preview.ts
- [ ] src/mainview/src/lib/audio/noise-suppression.ts
- [ ] src/mainview/src/lib/audio/ogg.ts
- [ ] src/mainview/src/lib/audio/waveform.ts
- [x] src/mainview/src/lib/auth-form.ts
- [ ] src/mainview/src/lib/badges.ts
- [x] src/mainview/src/lib/bans.ts
- [x] src/mainview/src/lib/call-history.ts
- [x] src/mainview/src/lib/call-notices.ts (the history's sentences; the conversation's notices and read states come with phase 8)
- [ ] src/mainview/src/lib/calls.ts
- [ ] src/mainview/src/lib/camera-devices.ts
- [ ] src/mainview/src/lib/code-copy.ts
- [ ] src/mainview/src/lib/commands.ts
- [ ] src/mainview/src/lib/common/common.ts
- [ ] src/mainview/src/lib/copy-picture.ts
- [ ] src/mainview/src/lib/corner.ts
- [ ] src/mainview/src/lib/default-menu.ts
- [ ] src/mainview/src/lib/drafts.ts
- [ ] src/mainview/src/lib/duvet-code.ts
- [ ] src/mainview/src/lib/e2e/cbor.ts
- [ ] src/mainview/src/lib/e2e/client.ts
- [ ] src/mainview/src/lib/e2e/conventions.ts
- [ ] src/mainview/src/lib/e2e/conversation-content.svelte.ts
- [ ] src/mainview/src/lib/e2e/decrypted-files.svelte.ts
- [ ] src/mainview/src/lib/e2e/encryption.svelte.ts
- [ ] src/mainview/src/lib/e2e/engine.svelte.ts
- [ ] src/mainview/src/lib/e2e/engine/approval.ts
- [ ] src/mainview/src/lib/e2e/engine/backup.ts
- [ ] src/mainview/src/lib/e2e/engine/bootstrap.ts
- [ ] src/mainview/src/lib/e2e/engine/commits.ts
- [ ] src/mainview/src/lib/e2e/engine/contacts.ts
- [ ] src/mainview/src/lib/e2e/engine/content.ts
- [ ] src/mainview/src/lib/e2e/engine/deviceless.ts
- [ ] src/mainview/src/lib/e2e/engine/devices.ts
- [ ] src/mainview/src/lib/e2e/engine/engine.ts
- [ ] src/mainview/src/lib/e2e/engine/failures.ts
- [ ] src/mainview/src/lib/e2e/engine/files.ts
- [ ] src/mainview/src/lib/e2e/engine/groups.ts
- [ ] src/mainview/src/lib/e2e/engine/history.ts
- [ ] src/mainview/src/lib/e2e/engine/identity.ts
- [ ] src/mainview/src/lib/e2e/engine/inbox.ts
- [ ] src/mainview/src/lib/e2e/engine/key-packages.ts
- [ ] src/mainview/src/lib/e2e/engine/legacy.ts
- [ ] src/mainview/src/lib/e2e/engine/members.ts
- [ ] src/mainview/src/lib/e2e/engine/recover.ts
- [ ] src/mainview/src/lib/e2e/engine/search.ts
- [ ] src/mainview/src/lib/e2e/engine/send.ts
- [ ] src/mainview/src/lib/e2e/engine/start-over.ts
- [ ] src/mainview/src/lib/e2e/engine/store.ts
- [ ] src/mainview/src/lib/e2e/engine/sync.ts
- [ ] src/mainview/src/lib/e2e/errors.ts
- [ ] src/mainview/src/lib/e2e/events.ts
- [ ] src/mainview/src/lib/e2e/host-desktop.ts
- [ ] src/mainview/src/lib/e2e/host-web.ts
- [ ] src/mainview/src/lib/e2e/host.ts
- [ ] src/mainview/src/lib/e2e/member-changes.ts
- [ ] src/mainview/src/lib/e2e/notices.ts
- [ ] src/mainview/src/lib/e2e/parts.ts
- [ ] src/mainview/src/lib/e2e/secret-copy.ts
- [ ] src/mainview/src/lib/e2e/sharing.ts
- [ ] src/mainview/src/lib/e2e/thumbnails.ts
- [ ] src/mainview/src/lib/e2e/uuid.ts
- [ ] src/mainview/src/lib/e2e/web/keys.ts
- [ ] src/mainview/src/lib/e2e/web/pool.ts
- [ ] src/mainview/src/lib/e2e/web/support.ts
- [ ] src/mainview/src/lib/e2e/web/tabs.ts
- [ ] src/mainview/src/lib/e2e/web/worker.ts
- [ ] src/mainview/src/lib/edit-box.svelte.ts
- [ ] src/mainview/src/lib/electrobun-rpc.ts
- [ ] src/mainview/src/lib/emoji-data.ts
- [ ] src/mainview/src/lib/emoji-retry.ts
- [ ] src/mainview/src/lib/emoji.ts
- [ ] src/mainview/src/lib/external-links.ts
- [ ] src/mainview/src/lib/file-picker.svelte.ts
- [ ] src/mainview/src/lib/focus-wrap.ts
- [ ] src/mainview/src/lib/friend-requests.ts
- [ ] src/mainview/src/lib/friends.ts
- [x] src/mainview/src/lib/ghost.ts
- [ ] src/mainview/src/lib/gifs.ts
- [ ] src/mainview/src/lib/grid-keys.ts
- [ ] src/mainview/src/lib/groups.ts (newConversation done; groupActions' Rename and Leave come with phase 8's group commits)
- [ ] src/mainview/src/lib/head-order.ts
- [ ] src/mainview/src/lib/i18n.ts
- [ ] src/mainview/src/lib/i18n/bun-link.ts
- [ ] src/mainview/src/lib/i18n/format.ts
- [ ] src/mainview/src/lib/i18n/locale.ts
- [ ] src/mainview/src/lib/i18n/pseudo.ts
- [ ] src/mainview/src/lib/i18n/rich.ts
- [ ] src/mainview/src/lib/icons.ts
- [ ] src/mainview/src/lib/image-crop.ts
- [ ] src/mainview/src/lib/image-size.ts
- [ ] src/mainview/src/lib/index.ts
- [ ] src/mainview/src/lib/jumps.ts
- [ ] src/mainview/src/lib/kept-places.ts
- [ ] src/mainview/src/lib/keyboard.svelte.ts
- [ ] src/mainview/src/lib/keyboard.ts
- [ ] src/mainview/src/lib/layout-prefs.svelte.ts
- [ ] src/mainview/src/lib/layout-prefs.ts
- [ ] src/mainview/src/lib/lazy.ts
- [x] src/mainview/src/lib/licenses.ts
- [ ] src/mainview/src/lib/markdown.ts
- [ ] src/mainview/src/lib/media-popout.svelte.ts
- [ ] src/mainview/src/lib/media-source.ts
- [ ] src/mainview/src/lib/media-state.ts
- [ ] src/mainview/src/lib/media-window.ts
- [x] src/mainview/src/lib/member-actions.ts (shareHistoryRequest waits for phase 8)
- [x] src/mainview/src/lib/member-menu.ts
- [ ] src/mainview/src/lib/members.ts
- [ ] src/mainview/src/lib/mention-notices.ts
- [ ] src/mainview/src/lib/message-box.ts
- [ ] src/mainview/src/lib/message-focus.ts
- [ ] src/mainview/src/lib/message-groups.ts
- [ ] src/mainview/src/lib/message-layout.ts
- [ ] src/mainview/src/lib/message-rich.ts
- [ ] src/mainview/src/lib/message-styles.ts
- [ ] src/mainview/src/lib/mic-devices.ts
- [ ] src/mainview/src/lib/modals.ts
- [x] src/mainview/src/lib/moderation.ts
- [ ] src/mainview/src/lib/module-graph.ts
- [ ] src/mainview/src/lib/motion.ts
- [ ] src/mainview/src/lib/name-colors.ts
- [ ] src/mainview/src/lib/native-context-menu.ts
- [ ] src/mainview/src/lib/nav-prefs.svelte.ts
- [ ] src/mainview/src/lib/nav.ts
- [ ] src/mainview/src/lib/notice-place.ts
- [ ] src/mainview/src/lib/notification-levels.ts
- [ ] src/mainview/src/lib/notification-marks.ts
- [ ] src/mainview/src/lib/notifications.ts
- [ ] src/mainview/src/lib/now.ts
- [ ] src/mainview/src/lib/on-screen.ts
- [ ] src/mainview/src/lib/overlay-forms.ts
- [ ] src/mainview/src/lib/overlay-layers.ts
- [ ] src/mainview/src/lib/own-profile.ts
- [ ] src/mainview/src/lib/pane.ts
- [ ] src/mainview/src/lib/permissions.ts
- [ ] src/mainview/src/lib/platform.ts
- [ ] src/mainview/src/lib/player-relay.ts
- [ ] src/mainview/src/lib/press.ts
- [ ] src/mainview/src/lib/prism.ts
- [ ] src/mainview/src/lib/quotes.ts
- [ ] src/mainview/src/lib/reactions.ts
- [ ] src/mainview/src/lib/reactors.ts
- [ ] src/mainview/src/lib/recent-emoji.ts
- [ ] src/mainview/src/lib/resend.ts
- [x] src/mainview/src/lib/search.ts (searchEverywhere's Spaces; the device's search of conversations comes with phase 8)
- [ ] src/mainview/src/lib/seek-keys.ts
- [ ] src/mainview/src/lib/session.ts
- [ ] src/mainview/src/lib/settings-host.ts
- [ ] src/mainview/src/lib/settings-keys.ts
- [ ] src/mainview/src/lib/settings-sections.ts
- [ ] src/mainview/src/lib/settings-windows.ts
- [ ] src/mainview/src/lib/shell-layout.ts
- [ ] src/mainview/src/lib/sideways-scroll.ts
- [ ] src/mainview/src/lib/space-emojis.ts
- [x] src/mainview/src/lib/space-settings.ts
- [ ] src/mainview/src/lib/space-tree.ts
- [ ] src/mainview/src/lib/spoiler-specks.ts
- [ ] src/mainview/src/lib/spoilers.ts
- [ ] src/mainview/src/lib/staged-images.ts
- [ ] src/mainview/src/lib/startup-timing.ts
- [ ] src/mainview/src/lib/status.ts
- [ ] src/mainview/src/lib/stickers/duvet.ts
- [ ] src/mainview/src/lib/stickers/fun.ts
- [ ] src/mainview/src/lib/stickers/icons.ts
- [ ] src/mainview/src/lib/stickers/motions.ts
- [ ] src/mainview/src/lib/storage-transfers.ts
- [ ] src/mainview/src/lib/stores.svelte.ts
- [ ] src/mainview/src/lib/stores/audio.svelte.ts
- [ ] src/mainview/src/lib/stores/auth.ts
- [ ] src/mainview/src/lib/stores/chrome.svelte.ts
- [x] src/mainview/src/lib/stores/confirm.svelte.ts
- [ ] src/mainview/src/lib/stores/interactionModal.svelte.ts
- [x] src/mainview/src/lib/stores/member-pages.svelte.ts
- [ ] src/mainview/src/lib/stores/message-layout.svelte.ts
- [ ] src/mainview/src/lib/stores/notice-place.svelte.ts
- [x] src/mainview/src/lib/stores/prompt.svelte.ts
- [ ] src/mainview/src/lib/stores/settings-guest-link.svelte.ts
- [ ] src/mainview/src/lib/stores/settings-host-link.svelte.ts
- [ ] src/mainview/src/lib/stores/settings-shared.svelte.ts
- [ ] src/mainview/src/lib/stores/sidebar.svelte.ts
- [ ] src/mainview/src/lib/stores/space-tree.svelte.ts
- [ ] src/mainview/src/lib/stores/storage-transfers.svelte.ts
- [x] src/mainview/src/lib/stores/toast.svelte.ts
- [ ] src/mainview/src/lib/stores/voiceNotePlayer.svelte.ts
- [ ] src/mainview/src/lib/system-notifications.ts
- [ ] src/mainview/src/lib/tab-notifications.ts
- [x] src/mainview/src/lib/team-invites.ts
- [ ] src/mainview/src/lib/text-preview.ts
- [ ] src/mainview/src/lib/theme.svelte.ts
- [x] src/mainview/src/lib/theme.ts
- [ ] src/mainview/src/lib/threads.ts
- [ ] src/mainview/src/lib/types/index.ts
- [ ] src/mainview/src/lib/typing.ts
- [ ] src/mainview/src/lib/uploads.ts
- [ ] src/mainview/src/lib/urls.ts
- [ ] src/mainview/src/lib/utils/format.ts
- [ ] src/mainview/src/lib/utils/time.ts
- [ ] src/mainview/src/lib/vibrancy.ts
- [ ] src/mainview/src/lib/video.ts
- [ ] src/mainview/src/lib/voice-keys.ts
- [ ] src/mainview/src/lib/voice-place.ts
- [ ] src/mainview/src/lib/voice-stage.ts
- [ ] src/mainview/src/lib/voice.ts
- [ ] src/mainview/src/lib/watching.ts
- [ ] src/mainview/src/lib/window-commands.ts
- [ ] src/mainview/src/lib/window-controls.ts
- [ ] src/mainview/src/lib/window-hub.ts
- [ ] src/mainview/src/lib/window-link.ts
- [ ] src/mainview/src/lib/window-sync.ts

## Bun process
- [ ] src/bun/activities.ts
- [ ] src/bun/activity-images.ts
- [ ] src/bun/app-menu.ts
- [ ] src/bun/appkit.ts
- [ ] src/bun/bun-messages.ts
- [ ] src/bun/chromium-credits.ts
- [ ] src/bun/copy-image.ts
- [ ] src/bun/discord-ipc.ts
- [ ] src/bun/e2e/confirm.ts
- [ ] src/bun/e2e/core.ts
- [ ] src/bun/e2e/library.ts
- [ ] src/bun/e2e/notice-window.ts
- [ ] src/bun/e2e/rpc.ts
- [ ] src/bun/i18n.ts
- [ ] src/bun/index.ts
- [ ] src/bun/ipc.ts
- [ ] src/bun/lines.ts
- [ ] src/bun/liquid-glass.ts
- [ ] src/bun/main-window.ts
- [ ] src/bun/media-window-open.ts
- [ ] src/bun/media-window.ts
- [ ] src/bun/native-library.ts
- [ ] src/bun/navigation.ts
- [ ] src/bun/node-types.d.ts
- [ ] src/bun/notification-avatars.ts
- [ ] src/bun/notification-forwarder.ts
- [ ] src/bun/notification-icon.ts
- [ ] src/bun/notification-links.ts
- [ ] src/bun/notification-setup.ts
- [ ] src/bun/player-relay.ts
- [ ] src/bun/secret-clipboard.ts
- [ ] src/bun/settings-window-native.ts
- [ ] src/bun/settings-windows.ts
- [ ] src/bun/shell.ts
- [ ] src/bun/spotify.ts
- [ ] src/bun/startup.ts
- [ ] src/bun/system-languages.ts
- [ ] src/bun/text-imports.d.ts
- [ ] src/bun/toasts.ts
- [ ] src/bun/update-key.ts
- [ ] src/bun/update-manifest.ts
- [ ] src/bun/updates.ts
- [ ] src/bun/window-buttons.ts
- [ ] src/bun/window-frame.ts
- [ ] src/bun/window-keys.ts
- [ ] src/bun/window-relay.ts
- [ ] src/bun/window-snap.ts
