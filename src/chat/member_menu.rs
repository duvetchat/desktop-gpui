//! MemberMenu, lib/member-menu.ts and lib/member-actions.ts: a person's menu, the same in every list of people (the
//! members column, a message's author on a right-click of their picture or under their name in the message's menu).
//! What it offers is worked out as the API allows it: an item the user can't use isn't there. Its groups, a line
//! before each one shown after another: who they are to the user (Profile, Mention, Message, Call), the friendship,
//! what's theirs or the user's own (Roles, Change display name), how loud they play for the user in voice (Volume, Mute
//! for me), what a moderator does to them there, what removes them (Kick, Ban), Copy user ID, and Duvet staff's editor.
//! UserFlagsSheet is that editor.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{AnyElement, AppContext, ClipboardItem, InteractiveElement, SharedString, StatefulInteractiveElement, Context, IntoElement, ParentElement, Pixels, Point, Styled, Window, div, px};

use crate::chat::moderation::{ModerationTarget, moderation_of};
use crate::i18n::{t, tv};
use crate::model::{GatewayRole, Space};
use crate::permissions::{can_manage_role_at, can_moderate, flag, has_space_permission};
use crate::shell::AppView;
use crate::store::{state::State, store};
use crate::theme::theme;
use crate::ui::{self, Size, Variant, menu, toast::Kind};

/// FLAG_STAFF: Duvet staff, who edit others' flags and badges.
pub const FLAG_STAFF: i64 = 1 << 0;

/// Whom a member's menu is about, as its list knows them.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuPerson {
    pub id: String,
    /// Their member ID in the Space, which a role and a kick go by; None where the list doesn't know it.
    pub member_id: Option<String>,
    /// Their name as the list shows it.
    pub name: String,
    pub is_bot: bool,
    /// Their flags and badges, where the list has their user (a Space's).
    pub flags: Option<(i64, i64)>,
}

/// Where the user stands with them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ties {
    pub friend: bool,
    pub asked_me: bool,
    pub asked_them: bool,
    pub dm: bool,
    pub shared: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FriendItem {
    Add,
    Accept,
    Remove,
}

/// What a member's menu offers, besides Copy user ID, which it always has.
#[derive(Clone, Debug, PartialEq)]
pub struct Items {
    pub profile: bool,
    pub mention: bool,
    pub message: bool,
    pub call: bool,
    pub friend: Option<FriendItem>,
    /// The roles the user may give them or take, the highest first, and whether they hold each.
    pub roles: Vec<(GatewayRole, bool)>,
    pub display_name: bool,
    /// Transfer ownership of the Space to them (canTransferSpace).
    pub transfer: bool,
    /// How loud they play for the user alone, and Mute for me (voice/people.rs).
    pub sound: bool,
    /// In a voice room of the Space, what the user may do to them there (voiceModerationOf).
    pub voice: Option<VoiceItems>,
    pub moderation: Option<(ModerationTarget, bool, bool)>,
    pub staff: bool,
}

/// personOf: a member of a list as its menu takes them. The gateway's own row for the user carries their user ID as
/// its member ID until a page of the Space's members brings theirs: no member ID, then.
pub fn person_of(user: &str, member_id: Option<&str>, name: &str, is_bot: bool, space: Option<&Space>) -> MenuPerson {
    let flags = space.and_then(|s| s.users.iter().find(|u| u.id == user)).map(|u| (u.flags, u.badges));
    MenuPerson {
        id: user.to_string(),
        member_id: space.and(member_id).filter(|m| *m != user).map(str::to_string),
        name: name.to_string(),
        is_bot,
        flags,
    }
}

/// tiesOf: where the user (`me`) stands with `user`, from the friends, the requests each way and the conversations.
pub fn ties_of(user: &str, me: &str, st: &State) -> Ties {
    Ties {
        friend: st.friends.iter().any(|f| (f.sender_id == me && f.recipient_id == user) || (f.sender_id == user && f.recipient_id == me)),
        asked_me: st.pending.iter().any(|r| r.sender_id == user),
        asked_them: st.sent.iter().any(|r| r.recipient_id == user),
        dm: st.conversations.iter().any(|c| c.kind == 1 && c.members.iter().any(|m| m.user_id == user)),
        shared: st.conversations.iter().any(|c| c.members.iter().any(|m| m.user_id == user)),
    }
}

/// canChatWith: someone else, a person, with whom the user has a direct conversation or can start one (a friend).
pub fn can_chat_with(me: Option<&str>, person: &MenuPerson, ties: Ties) -> bool {
    me.is_some_and(|me| me != person.id) && !person.is_bot && (ties.dm || ties.friend)
}

/// canVerify (Task 28): someone else, a person and not a bot, whose identity the API serves the user: a friend's, or
/// that of someone they share a conversation with.
pub fn can_verify(me: Option<&str>, person: &MenuPerson, ties: Ties) -> bool {
    me.is_some_and(|me| me != person.id) && !person.is_bot && (ties.friend || ties.shared)
}

/// canTransferSpace: whether the user (`me`) can hand the Space on to someone. Only its owner can, an Administrator
/// neither (the API's rule), to another member the Space has loaded (their member ID) who is a person, as a bot can't
/// own a Space. A member's menu offers it by this, and so do their details in Space settings → Members.
pub fn can_transfer_space(me: Option<&str>, space: &Space, person: &MenuPerson) -> bool {
    me.is_some_and(|me| space.owner_id == me && person.id != me) && person.member_id.is_some() && !person.is_bot
}

/// What a moderator may do to someone in a voice room of the Space, as the API lets them (canModerate).
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceItems {
    /// The voice room they're in.
    pub room: String,
    /// A moderator muted or deafened them: the items read Unmute and Undeafen.
    pub muted: bool,
    pub deafened: bool,
    /// Mute and Deafen (MuteMembers, one permission for both).
    pub mute: bool,
    /// The Space's other voice rooms both the user and they can join, in its column's order, by ID and name
    /// (MoveMembers).
    pub move_to: Vec<(String, String)>,
    /// Disconnect (MoveMembers).
    pub disconnect: bool,
}

/// voiceModerationOf (desktop#672): only while they're in a voice room of the Space and the list knows their member ID,
/// which the API's route goes by. Mute and Deafen take MuteMembers, Move to… and Disconnect MoveMembers, each on someone
/// the user may act on (canModerate). Move to… lists the other voice rooms both of them can join (canJoinVoiceAs).
pub fn voice_moderation_of(me: &str, person: &MenuPerson, space: Option<&Space>) -> Option<VoiceItems> {
    let space = space?;
    let state = space.voice_states.iter().find(|v| v.user_id == person.id)?;
    person.member_id.as_ref()?;
    let mute = can_moderate(space, &person.id, flag::MUTE_MEMBERS);
    let moves = can_moderate(space, &person.id, flag::MOVE_MEMBERS);
    if !mute && !moves {
        return None;
    }
    let move_to = if moves {
        in_column_order(&space.rooms)
            .into_iter()
            .filter(|r| r.kind == 2 && r.id != state.room_id)
            .filter(|r| crate::permissions::can_join_voice_as(space, r, me) && crate::permissions::can_join_voice_as(space, r, &person.id))
            .map(|r| (r.id.clone(), r.name.clone()))
            .collect()
    } else {
        vec![]
    };
    Some(VoiceItems { room: state.room_id.clone(), muted: state.server_muted, deafened: state.server_deafened, mute, move_to, disconnect: moves })
}

/// A Space's rooms in the order its column lists them: those in no category, then each category's, each by position.
fn in_column_order(rooms: &[crate::model::GatewayRoom]) -> Vec<&crate::model::GatewayRoom> {
    let mut top: Vec<_> = rooms.iter().filter(|r| r.kind != 3 && r.parent_id.is_none()).collect();
    top.sort_by_key(|r| r.position);
    let mut categories: Vec<_> = rooms.iter().filter(|r| r.kind == 3).collect();
    categories.sort_by_key(|r| r.position);
    for c in categories {
        let mut inside: Vec<_> = rooms.iter().filter(|r| r.parent_id.as_deref() == Some(c.id.as_str())).collect();
        inside.sort_by_key(|r| r.position);
        top.extend(inside);
    }
    top
}

/// memberMenuItems. `in_my_voice`: they're in the voice the user is in, a voice room or a call, wherever the list is of,
/// which offers their volume and Mute for me on anyone else (desktop#696).
#[allow(clippy::too_many_arguments)]
pub fn member_menu_items(me: Option<(&str, bool)>, person: &MenuPerson, space: Option<&Space>, ties: Ties, busy: bool, in_my_voice: bool, profile: bool, mention: bool) -> Items {
    let me_id = me.map(|m| m.0);
    let own = me_id == Some(person.id.as_str());
    let other = me_id.is_some() && !own;
    let human = other && !person.is_bot;
    let chats = can_chat_with(me_id, person, ties);
    let roles = match space {
        Some(sp) if person.member_id.is_some() && has_space_permission(sp, flag::MANAGE_ROLES) => {
            let held: HashSet<&String> = sp.member_roles.get(&person.id).map(|v| v.iter().collect()).unwrap_or_default();
            let mut list: Vec<(GatewayRole, bool)> = sp.roles.iter().filter(|r| r.id != sp.id && can_manage_role_at(sp, r.position)).map(|r| (r.clone(), held.contains(&r.id))).collect();
            list.sort_by(|a, b| b.0.position.cmp(&a.0.position));
            list
        }
        _ => vec![],
    };
    Items {
        profile,
        mention,
        message: chats,
        call: chats && !busy,
        friend: if !human {
            None
        } else if ties.friend {
            Some(FriendItem::Remove)
        } else if ties.asked_me {
            Some(FriendItem::Accept)
        } else if ties.asked_them {
            None
        } else {
            Some(FriendItem::Add)
        },
        roles,
        display_name: own,
        transfer: space.is_some_and(|sp| can_transfer_space(me_id, sp, person)),
        sound: other && in_my_voice,
        voice: if other { me_id.and_then(|m| voice_moderation_of(m, person, space)) } else { None },
        moderation: if other { space.and_then(|sp| moderation_of(sp, &person.id, person.member_id.as_deref(), &person.name)) } else { None },
        staff: me.is_some_and(|m| m.1) && person.flags.is_some(),
    }
}

/// A member's menu, open: whom it's about and where it is, and the state its Roles submenu keeps.
pub struct MemberMenuState {
    pub person: MenuPerson,
    pub space: Option<String>,
    /// The text room whose box Mention writes in.
    pub room: Option<String>,
    /// The conversation the list is of, whose history the user may share with its members (MemberMenu's
    /// conversationId): the mention's room unless the list says otherwise.
    pub conversation: Option<String>,
    /// Remove from group, where the list takes a group's members out (MemberMenu's onRemoveFromGroup).
    pub remove_from_group: bool,
    /// The list's own items, after the person's (a voice tile's Focus and Watch stream, #445).
    pub extra: Option<crate::chat::context_menus::Items>,
    /// Profile, where the list knows them (MemberMenu's onProfile): a mention or a reaction of someone it doesn't has
    /// none.
    pub profile: bool,
    /// Where Profile opens their card, and on which side of it.
    pub profile_at: Point<Pixels>,
    pub profile_right: bool,
    pub roles_open: bool,
    /// The voice group's Move to… submenu, open.
    pub move_open: bool,
    /// What a role's tick was turned to, shown until the Space has it or the API refuses it.
    pub wanted: HashMap<String, bool>,
    pub changing: HashSet<String>,
    /// What Profile does instead of opening their card (MemberMenu's onProfile: their details in Space settings).
    pub on_profile: Option<Rc<dyn Fn(&mut AppView, &mut Context<AppView>)>>,
}

impl MemberMenuState {
    pub fn new(person: MenuPerson, space: Option<String>, room: Option<String>, profile_at: Point<Pixels>, profile_right: bool) -> Self {
        let conversation = room.clone();
        MemberMenuState { person, space, room, conversation, remove_from_group: true, extra: None, profile: true, profile_at, profile_right, roles_open: false, move_open: false, wanted: HashMap::new(), changing: HashSet::new(), on_profile: None }
    }
}

/// Which open menu a member's items are in: their own (a right-click), or the author's submenu of a message's menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Own,
    Author,
}

/// UserFlagsSheet's target and its switches.
pub struct FlagsEdit {
    pub user: String,
    pub flags: i64,
    pub badges: i64,
    pub saving: bool,
}

impl AppView {
    pub(crate) fn open_member_menu(&mut self, state: MemberMenuState, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.message_menu = None;
        self.context_menu = None;
        self.default_menu = None;
        self.sidebar_menu = None;
        self.member_menu = Some((state, at));
        cx.notify();
    }

    fn member_state(&mut self, holder: Holder) -> Option<&mut MemberMenuState> {
        match holder {
            Holder::Own => self.member_menu.as_mut().map(|(s, _)| s),
            Holder::Author => self.message_menu.as_mut().and_then(|m| m.author.as_mut()),
        }
    }

    fn close_menus(&mut self, cx: &mut Context<Self>) {
        self.member_menu = None;
        self.message_menu = None;
        cx.notify();
    }

    /// setRole: gives or takes the role, its tick turned at once, the menu left open for the next.
    fn set_member_role(&mut self, holder: Holder, role: GatewayRole, on: bool, cx: &mut Context<Self>) {
        let Some(s) = self.member_state(holder) else { return };
        let (Some(space), Some(member)) = (s.space.clone(), s.person.member_id.clone()) else { return };
        if s.changing.contains(&role.id) {
            return;
        }
        s.wanted.insert(role.id.clone(), on);
        s.changing.insert(role.id.clone());
        let name = s.person.name.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/spaces/{space}/members/{member}/roles/{}", role.id);
            let res = cx.background_spawn(async move { crate::api::request(if on { "PUT" } else { "DELETE" }, &path, None, crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(s) = this.member_state(holder) {
                    s.changing.remove(&role.id);
                    if res.is_err() {
                        s.wanted.remove(&role.id);
                    }
                }
                if let Err(e) = res {
                    let fallback = tv(if on { "people_role_give_failed" } else { "people_role_take_failed" }, &[("name", name.into()), ("role", role.name.clone().into())]);
                    this.toast(crate::api::api_error(&e, &fallback), Kind::Error, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_friend(&mut self, user: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::friends::send_friend_request(&user) }).await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(_) => this.toast(t("people_friend_request_sent"), Kind::Success, cx),
                Err(e) => this.toast(crate::api::api_error(&e, &t("people_friend_request_failed")), Kind::Error, cx),
            });
        })
        .detach();
    }

    /// acceptFriend: the request they sent, as the Friends view accepts it; the accept's event brings the friendship.
    fn accept_friend(&mut self, user: &str, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        let Some(request) = st.pending.iter().find(|r| r.sender_id == user).map(|r| r.id.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::friends::accept_friend_request(&request) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = res {
                    this.toast(crate::api::api_error(&e, &t("people_friend_accept_failed")), Kind::Error, cx);
                }
            });
        })
        .detach();
    }

    /// removeFriend: asks first; a refusal shows in the confirmation.
    fn ask_remove_friend(&mut self, user: String, name: String, cx: &mut Context<Self>) {
        let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::api::friends::remove_friend(&user).map(|_| None).map_err(|e| crate::api::api_error(&e, &t("dialog_error_fallback"))));
        self.confirm_action(tv("people_friend_remove_confirm", &[("name", name.into())]), t("people_remove_action"), t("people_remove_busy"), run, cx);
    }

    /// changeDisplayName: asked for, starting from the user's alias; an empty or unchanged name changes nothing.
    pub(crate) fn change_display_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let st = store(cx).read(cx).state.clone();
        let Some(me) = st.current_user.clone() else { return };
        let alias = me.alias.clone().unwrap_or_default();
        let answer: crate::shell::prompt::Answer = Rc::new(move |_, name, cx| {
            let Some(name) = name.filter(|n| *n != alias) else { return };
            cx.spawn(async move |this, cx| {
                let body = serde_json::json!({ "alias": name });
                let res = cx.background_spawn(async move { crate::api::request("PATCH", "/api/users/@me", Some(&body), crate::api::ANSWER_MS) }).await;
                let _ = this.update(cx, |this, cx| match res {
                    // applyOwnProfile: the name saved shows at once, as the USER_UPDATE that follows would show it.
                    Ok(saved) => store(cx).update(cx, |s, cx| {
                        s.state_mut().apply("USER_UPDATE", &saved);
                        cx.notify();
                    }),
                    Err(e) => this.toast(crate::api::api_error(&e, &t("people_display_name_failed")), Kind::Error, cx),
                });
            })
            .detach();
        });
        self.prompt_dialog(t("people_display_name_prompt"), me.username.clone(), me.alias.clone().unwrap_or_default(), answer, window, cx);
    }

    /// Mention: their mention at the end of the room's box, which takes the focus. The edit open in the chat gives the box
    /// back first, unless its save waits (Chat's mention, #327).
    fn mention_in_room(&mut self, room: &str, user: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_edit(room, cx);
        let Some(view) = self.room_views.get(room) else { return };
        let input = view.input.clone();
        input.update(cx, |b, cx| {
            let raw = b.text().to_string();
            let lead = if raw.is_empty() || raw.ends_with(char::is_whitespace) { "" } else { " " };
            b.insert_at_end(&format!("{lead}<@{user}> "), cx);
        });
        let handle = gpui::Focusable::focus_handle(input.read(cx), cx);
        window.focus(&handle);
    }

    /// The items of a member's menu (MemberMenu), for the menu that holds them.
    pub(crate) fn member_items(&mut self, holder: Holder, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(s) = self.member_state(holder) else { return vec![] };
        let (person, space_id, room, profile_at, profile_right, roles_open) = (s.person.clone(), s.space.clone(), s.room.clone(), s.profile_at, s.profile_right, s.roles_open);
        let (conversation, remove_from_group, known) = (s.conversation.clone(), s.remove_from_group, s.profile);
        let on_profile = s.on_profile.clone();
        let wanted = s.wanted.clone();
        let st = store(cx).read(cx).state.clone();
        let space = space_id.as_ref().and_then(|id| st.space(id)).cloned();
        let me = st.current_user.as_ref().map(|u| (u.id.clone(), u.flags & FLAG_STAFF != 0));
        let ties = me.as_ref().map(|(id, _)| ties_of(&person.id, id, &st)).unwrap_or_default();
        // A profile beside them only for a member the Space has loaded; Mention only into a text room's box.
        let profile = known && space.as_ref().is_none_or(|sp| sp.users.iter().any(|u| u.id == person.id));
        let in_my_voice = crate::shell::stream_window::voice_place(&st).is_some_and(|p| p.states.iter().any(|(id, _, _)| *id == person.id));
        let items = member_menu_items(me.as_ref().map(|(id, staff)| (id.as_str(), *staff)), &person, space.as_ref(), ties, false, in_my_voice, profile, room.is_some());
        let e = cx.entity().downgrade();
        let mut groups: Vec<Vec<AnyElement>> = (0..6).map(|_| vec![]).collect();
        // Hovering any other item closes the Roles submenu.
        let close_sub = |e: &gpui::WeakEntity<AppView>| {
            let e = e.clone();
            move |on: &bool, _: &mut Window, cx: &mut gpui::App| {
                if *on {
                    let _ = e.update(cx, |this, cx| {
                        if let Some(s) = this.member_state(holder).filter(|s| s.roles_open || s.move_open) {
                            s.roles_open = false;
                            s.move_open = false;
                            cx.notify();
                        }
                    });
                }
            }
        };
        let item = |id: &str, icon: &str, label: String, danger: bool, run: Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)>, cx: &mut Context<AppView>| -> AnyElement {
            let e2 = e.clone();
            let hover = close_sub(&e);
            div()
                .w_full()
                .child(menu::menu_item(SharedString::from(format!("mm-{id}")), Some(icon), label, None, danger, false, move |_, window, cx| {
                    let run = run.clone();
                    let _ = e2.update(cx, |this, cx| run(this, window, cx));
                }, cx))
                .id(SharedString::from(format!("mmh-{id}")))
                .on_hover(hover)
                .into_any_element()
        };
        if items.profile {
            let user = person.id.clone();
            let sp = space_id.clone();
            let on_profile = on_profile.clone();
            groups[0].push(item("profile", "user", t("people_menu_profile"), false, Rc::new(move |this, _, cx| {
                this.close_menus(cx);
                match &on_profile {
                    Some(f) => f(this, cx),
                    None => this.open_profile(&user, sp.clone(), profile_at, profile_right, cx),
                }
            }), cx));
        }
        if let (true, Some(room)) = (items.mention, room.clone()) {
            let user = person.id.clone();
            groups[0].push(item("mention", "at-sign", t("people_menu_mention"), false, Rc::new(move |this, window, cx| {
                this.close_menus(cx);
                // What opens elsewhere closes the members popover first (onOpenElsewhere), as Mention's focus does, and Who
                // reacted closes before its box takes the focus (#445).
                this.members_popover = None;
                this.reactors = None;
                this.mention_in_room(&room, &user, window, cx);
            }), cx));
        }
        if items.message {
            let user = person.id.clone();
            groups[0].push(item("message", "message-circle", t("people_menu_message"), false, Rc::new(move |this, _, cx| {
                this.close_menus(cx);
                this.members_popover = None;
                this.open_friend_dm(&user, crate::shell::pane::OpenHow::Here, cx);
            }), cx));
        }
        if items.call {
            let user = person.id.clone();
            groups[0].push(item("call", "phone", t("people_menu_call"), false, Rc::new(move |this, _, cx| {
                this.close_menus(cx);
                this.members_popover = None;
                this.open_friend_dm(&user, crate::shell::pane::OpenHow::Here, cx);
                let conv = store(cx).read(cx).state.conversations.iter().find(|c| c.kind == 1 && c.members.iter().any(|m| m.user_id == user)).map(|c| c.id.clone());
                if let Some(conv) = conv {
                    this.start_conversation_call(&conv, false, cx);
                }
            }), cx));
        }
        // Share history: with a person who's a member of the conversation the menu opened in (Task 30).
        let in_conversation = conversation.as_ref().and_then(|r| st.conversations.iter().find(|c| &c.id == r && c.members.iter().any(|m| m.user_id == person.id)));
        if let (Some(conv), Some((me_id, _))) = (in_conversation, me.as_ref()) {
            if person.id != *me_id && !person.is_bot {
                let (conv, user, name) = (conv.id.clone(), person.id.clone(), person.name.clone());
                groups[0].push(item("share-history", "history", t("e2e_share_history"), false, Rc::new(move |this, _, cx| {
                    this.close_menus(cx);
                    this.members_popover = None;
                    this.open_share_history(&conv, &user, &name, cx);
                }), cx));
            }
        }
        // Their security number, to compare and verify, while this device's encrypted conversations are ready.
        if crate::e2e::app::state().name() == "ready" && can_verify(me.as_ref().map(|(id, _)| id.as_str()), &person, ties) {
            let (user, name) = (person.id.clone(), person.name.clone());
            groups[0].push(item("verify", "shield-check", t("e2e_verify_number"), false, Rc::new(move |this, _, cx| {
                this.close_menus(cx);
                this.open_safety_number(&user, &name, cx);
            }), cx));
        }
        match items.friend {
            Some(FriendItem::Add) => {
                let user = person.id.clone();
                groups[1].push(item("add-friend", "user-plus", t("people_menu_add_friend"), false, Rc::new(move |this, _, cx| {
                    this.close_menus(cx);
                    this.add_friend(user.clone(), cx);
                }), cx));
            }
            Some(FriendItem::Accept) => {
                let user = person.id.clone();
                groups[1].push(item("accept-friend", "user-check", t("people_menu_accept_friend"), false, Rc::new(move |this, _, cx| {
                    this.close_menus(cx);
                    this.accept_friend(&user, cx);
                }), cx));
            }
            Some(FriendItem::Remove) => {
                let (user, name) = (person.id.clone(), person.name.clone());
                groups[1].push(item("remove-friend", "user-x", t("people_menu_remove_friend"), false, Rc::new(move |this, _, cx| {
                    this.close_menus(cx);
                    this.ask_remove_friend(user.clone(), name.clone(), cx);
                }), cx));
            }
            None => {}
        }
        if !items.roles.is_empty() {
            let mut panel = vec![];
            for (role, held) in &items.roles {
                let on = wanted.get(&role.id).copied().unwrap_or(*held);
                let (e2, role2) = (e.clone(), role.clone());
                panel.push(menu::check_item(SharedString::from(format!("mm-role-{}", role.id)), None, role.name.clone(), on, move |_, _, cx| {
                    let role = role2.clone();
                    let _ = e2.update(cx, |this, cx| this.set_member_role(holder, role, !on, cx));
                }, cx));
            }
            let (e2, e3) = (e.clone(), e.clone());
            groups[2].push(menu::sub_trigger(SharedString::from("mm-roles"), Some("shield"), t("people_menu_roles"), roles_open, panel, move |_, cx| {
                let _ = e2.update(cx, |this, cx| {
                    if let Some(s) = this.member_state(holder).filter(|s| !s.roles_open) {
                        s.roles_open = true;
                        s.move_open = false;
                        cx.notify();
                    }
                });
            }, move |_, cx| {
                let _ = e3.update(cx, |this, cx| {
                    if let Some(s) = this.member_state(holder).filter(|s| s.roles_open) {
                        s.roles_open = false;
                        cx.notify();
                    }
                });
            }, cx));
        }
        if items.display_name {
            groups[2].push(item("display-name", "pencil", t("people_menu_display_name"), false, Rc::new(move |this, window, cx| {
                this.close_menus(cx);
                this.change_display_name(window, cx);
            }), cx));
        }
        // Remove from group: a group's owner takes another member out, from the group's members (#423).
        let group = conversation.as_ref().filter(|_| remove_from_group).and_then(|r| st.conversations.iter().find(|c| &c.id == r && c.kind == 2));
        if let (Some(conv), Some((me_id, _))) = (group, me.as_ref()) {
            if &conv.owner_id == me_id && person.id != *me_id {
                let (conv, user, name) = (conv.id.clone(), person.id.clone(), person.name.clone());
                groups[3].push(item("remove-from-group", "user-round-minus", t("people_remove_from_group"), true, Rc::new(move |this, _, cx| {
                    this.close_menus(cx);
                    let (conv, user) = (conv.clone(), user.clone());
                    let run: crate::chat::actions::ConfirmRun = std::sync::Arc::new(move || crate::e2e::app::remove_member(&conv, &user).map(|_| None));
                    this.confirm_action(tv("people_group_remove_confirm", &[("name", name.clone().into())]), t("people_remove_action"), t("people_remove_busy"), run, cx);
                }), cx));
            }
        }
        // How loud they play for the user alone (desktop#696): neither closes the menu.
        let mut sound_group: Vec<AnyElement> = vec![];
        if items.sound {
            use crate::voice::people::{PERSON_VOLUME_MAX, PERSON_VOLUME_STEP, person_sound, set_person_muted, set_person_volume};
            let sound = person_sound(&person.id);
            let (e2, user) = (e.clone(), person.id.clone());
            let volume = menu::menu_slider("mm-volume", t("people_menu_volume"), sound.volume, PERSON_VOLUME_MAX, PERSON_VOLUME_STEP, Rc::new(move |v, _, cx| {
                set_person_volume(&user, v);
                let _ = e2.update(cx, |_, cx| cx.notify());
            }), window, cx);
            let (e2, user) = (e.clone(), person.id.clone());
            let mute = menu::check_item("mm-mute-for-me", Some("volume-x"), t("people_menu_mute_for_me"), sound.muted, move |_, _, cx| {
                set_person_muted(&user, !sound.muted);
                let _ = e2.update(cx, |_, cx| cx.notify());
            }, cx);
            for (id, el) in [("mmh-volume", volume), ("mmh-mute-for-me", mute)] {
                sound_group.push(div().w_full().child(el).id(id).on_hover(close_sub(&e)).into_any_element());
            }
        }
        // Their voice, as a moderator changes it (desktop#672): the gateway's VOICE_STATE_UPDATE shows it, and a refusal
        // the API's reason.
        let mut voice_group: Vec<AnyElement> = vec![];
        if let (Some(voice), Some(sp), Some(member)) = (items.voice.clone(), space.as_ref(), person.member_id.clone()) {
            let change = |body: serde_json::Value| {
                let (space_id, member, name) = (sp.id.clone(), member.clone(), person.name.clone());
                Rc::new(move |this: &mut AppView, _: &mut Window, cx: &mut Context<AppView>| {
                    this.close_menus(cx);
                    let (path, body, name) = (format!("/api/spaces/{space_id}/members/{member}/voice"), body.clone(), name.clone());
                    cx.spawn(async move |this, cx| {
                        let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
                        if let Err(e) = res {
                            let _ = this.update(cx, |this, cx| this.toast(crate::api::api_error(&e, &tv("people_voice_failed", &[("name", name.into())])), Kind::Error, cx));
                        }
                    })
                    .detach();
                }) as Rc<dyn Fn(&mut AppView, &mut Window, &mut Context<AppView>)>
            };
            if voice.mute {
                let state = |held: bool| if held { "held" } else { "free" };
                voice_group.push(item("voice-mute", if voice.muted { "mic" } else { "mic-off" }, tv("people_menu_voice_mute", &[("state", state(voice.muted).into())]), false, change(serde_json::json!({ "muted": !voice.muted })), cx));
                voice_group.push(item("voice-deafen", if voice.deafened { "headphones" } else { "headphone-off" }, tv("people_menu_voice_deafen", &[("state", state(voice.deafened).into())]), false, change(serde_json::json!({ "deafened": !voice.deafened })), cx));
            }
            if !voice.move_to.is_empty() {
                let move_open = self.member_state(holder).is_some_and(|s| s.move_open);
                let mut panel = vec![];
                for (room, name) in &voice.move_to {
                    let run = change(serde_json::json!({ "room_id": room }));
                    let e2 = e.clone();
                    panel.push(menu::menu_item(SharedString::from(format!("mm-move-{room}")), Some("volume-2"), name.clone(), None, false, false, move |_, window, cx| {
                        let run = run.clone();
                        let _ = e2.update(cx, |this, cx| run(this, window, cx));
                    }, cx));
                }
                let (e2, e3) = (e.clone(), e.clone());
                voice_group.push(menu::sub_trigger(SharedString::from("mm-voice-move"), Some("arrow-right-left"), t("people_menu_voice_move"), move_open, panel, move |_, cx| {
                    let _ = e2.update(cx, |this, cx| {
                        if let Some(s) = this.member_state(holder).filter(|s| !s.move_open) {
                            s.move_open = true;
                            s.roles_open = false;
                            cx.notify();
                        }
                    });
                }, move |_, cx| {
                    let _ = e3.update(cx, |this, cx| {
                        if let Some(s) = this.member_state(holder).filter(|s| s.move_open) {
                            s.move_open = false;
                            cx.notify();
                        }
                    });
                }, cx));
            }
            if voice.disconnect {
                voice_group.push(item("voice-disconnect", "phone-off", t("people_menu_voice_disconnect"), true, change(serde_json::json!({ "room_id": null })), cx));
            }
        }
        if let (true, Some(sp)) = (items.transfer, space.as_ref()) {
            let (space_id, space_name, user, name) = (sp.id.clone(), sp.name.clone(), person.id.clone(), person.name.clone());
            groups[3].push(item("transfer", "crown", t("space_transfer"), false, Rc::new(move |this, _, cx| {
                this.close_menus(cx);
                this.transfer_space(space_id.clone(), space_name.clone(), user.clone(), name.clone(), cx);
            }), cx));
        }
        if let Some((target, kick, ban)) = items.moderation.clone() {
            if kick {
                let target = target.clone();
                groups[3].push(item("kick", "user-minus", tv("people_kick_member", &[("name", person.name.clone().into())]), true, Rc::new(move |this, _, cx| {
                    this.close_menus(cx);
                    this.kick_from_space(target.clone(), cx);
                }), cx));
            }
            if ban {
                groups[3].push(item("ban", "ban", tv("people_ban_member", &[("name", person.name.clone().into())]), true, Rc::new(move |this, window, cx| {
                    this.close_menus(cx);
                    this.ask_ban(target.clone(), window, cx);
                }), cx));
            }
        }
        let user = person.id.clone();
        groups[4].push(item("copy-id", "copy", t("people_menu_copy_id"), false, Rc::new(move |this, _, cx| {
            this.close_menus(cx);
            cx.write_to_clipboard(ClipboardItem::new_string(user.clone()));
        }), cx));
        if let (true, Some((flags, badges))) = (items.staff, person.flags) {
            let user = person.id.clone();
            groups[5].push(item("flags", "badge-check", t("people_menu_edit_flags"), false, Rc::new(move |this, _, cx| {
                this.close_menus(cx);
                this.flags_edit = Some(FlagsEdit { user: user.clone(), flags, badges, saving: false });
                cx.notify();
            }), cx));
        }
        groups.insert(3, voice_group);
        groups.insert(3, sound_group);
        let mut out = vec![];
        for group in groups.into_iter().filter(|g| !g.is_empty()) {
            if !out.is_empty() {
                out.push(menu::menu_separator(cx));
            }
            out.extend(group);
        }
        out
    }

    /// A member's own menu, from a right-click: at the pointer, with the list's own items after the person's.
    pub(crate) fn member_menu_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (at, extra) = self.member_menu.as_ref().map(|(s, at)| (*at, s.extra.clone()))?;
        let mut items = self.member_items(Holder::Own, window, cx);
        if let Some(extra) = extra {
            let groups = extra(self, window, cx);
            items.extend(crate::chat::context_menus::member_extra(groups, &cx.entity().downgrade(), cx));
        }
        Some(
            menu::menu_panel(crate::ui::floating::Anchor::pointer(at), items, {
                let e = cx.entity().downgrade();
                move |_, cx| {
                    let _ = e.update(cx, |this, cx| {
                        this.member_menu = None;
                        cx.notify();
                    });
                }
            }, cx)
            .into_any_element(),
        )
    }

    fn save_flags(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.flags_edit.as_mut() else { return };
        if f.saving {
            return;
        }
        f.saving = true;
        let (user, flags, badges) = (f.user.clone(), f.flags, f.badges);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/internal/users/{user}/flags-badges");
            let body = serde_json::json!({ "flags": flags, "badges": badges });
            let res = cx.background_spawn(async move { crate::api::request("PATCH", &path, Some(&body), crate::api::ANSWER_MS) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => this.flags_edit = None,
                    Err(e) => {
                        if let Some(f) = this.flags_edit.as_mut() {
                            f.saving = false;
                        }
                        this.toast(crate::api::api_error(&e, &t("people_flags_failed")), Kind::Error, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// UserFlagsSheet: their flags and badges as checkboxes, saved together.
    pub(crate) fn flags_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.flags_edit.as_ref()?;
        let th = theme(cx).clone();
        let row = |id: &str, label: String, on: bool, cx: &mut Context<Self>, toggle: Rc<dyn Fn(&mut FlagsEdit)>| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(14.))
                .child(ui::checkbox(SharedString::from(id.to_string()), on, cx).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.flags_edit.as_mut() {
                        toggle(f);
                    }
                    cx.notify();
                })))
                .child(label)
                .into_any_element()
        };
        let legend = |s: String| div().mb(px(8.)).text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(th.c.ink2).child(s);
        let flags = div().flex().flex_col().gap(px(8.)).child(legend(t("people_flags_flags"))).child(row("flag-staff", t("shell_flag_staff"), f.flags & FLAG_STAFF != 0, cx, Rc::new(|f| f.flags ^= FLAG_STAFF)));
        let badges = div().flex().flex_col().gap(px(8.)).child(legend(t("people_flags_badges"))).child(row("badge-silly", t("shell_badge_silly"), f.badges & 1 != 0, cx, Rc::new(|f| f.badges ^= 1)));
        let saving = f.saving;
        let cancel = ui::button("flags-cancel", t("dialog_cancel"), Variant::Quiet, Size::Md, false, cx).on_click(cx.listener(|this, _, _, cx| {
            this.flags_edit = None;
            cx.notify();
        }));
        let save = ui::button("flags-save", if saving { t("dialog_saving") } else { t("dialog_save") }, Variant::Primary, Size::Md, saving, cx).on_click(cx.listener(|this, _, _, cx| this.save_flags(cx)));
        let view = cx.entity().downgrade();
        Some(
            ui::sheet::sheet(
                ui::sheet::SheetParts {
                    title: t("people_flags_title").into(),
                    description: Some(tv("people_flags_user", &[("id", f.user.clone().into())]).into()),
                    body: vec![flags.into_any_element(), badges.into_any_element()],
                    foot: vec![div().flex_1().into_any_element(), cancel.into_any_element(), save.into_any_element()],
                    width: 384.,
                    lead: None,
                    close_outside: true,
                },
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.flags_edit = None;
                        cx.notify();
                    });
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, bot: bool) -> MenuPerson {
        MenuPerson { id: id.into(), member_id: Some(format!("m-{id}")), name: id.into(), is_bot: bot, flags: Some((0, 0)) }
    }

    #[test]
    fn someone_elses_menu_offers_a_chat_only_to_a_friend_or_a_dm() {
        let p = person("bob", false);
        let stranger = member_menu_items(Some(("me", false)), &p, None, Ties::default(), false, false, true, false);
        assert!(!stranger.message && !stranger.call);
        assert_eq!(stranger.friend, Some(FriendItem::Add));
        let friend = member_menu_items(Some(("me", false)), &p, None, Ties { friend: true, ..Ties::default() }, false, false, true, false);
        assert!(friend.message && friend.call);
        assert_eq!(friend.friend, Some(FriendItem::Remove));
        let busy = member_menu_items(Some(("me", false)), &p, None, Ties { dm: true, ..Ties::default() }, true, false, true, false);
        assert!(busy.message && !busy.call);
    }

    #[test]
    fn a_request_either_way_changes_the_friend_item() {
        let p = person("bob", false);
        assert_eq!(member_menu_items(Some(("me", false)), &p, None, Ties { asked_me: true, ..Ties::default() }, false, false, true, false).friend, Some(FriendItem::Accept));
        assert_eq!(member_menu_items(Some(("me", false)), &p, None, Ties { asked_them: true, ..Ties::default() }, false, false, true, false).friend, None);
    }

    #[test]
    fn a_bot_takes_no_friendship_nor_call_and_ones_own_row_the_display_name() {
        let bot = member_menu_items(Some(("me", false)), &person("helper", true), None, Ties { friend: true, ..Ties::default() }, false, false, true, false);
        assert!(bot.friend.is_none() && !bot.call && !bot.message);
        let own = member_menu_items(Some(("me", false)), &person("me", false), None, Ties::default(), false, false, true, false);
        assert!(own.display_name && own.friend.is_none() && own.moderation.is_none());
    }

    #[test]
    fn only_the_spaces_owner_hands_it_on_to_another_person_it_has_loaded() {
        let space = Space { id: "s".into(), owner_id: "me".into(), ..Default::default() };
        let bob = person("bob", false);
        assert!(can_transfer_space(Some("me"), &space, &bob));
        assert!(member_menu_items(Some(("me", false)), &bob, Some(&space), Ties::default(), false, false, true, false).transfer);
        // Not to themselves, a bot, or someone whose member ID the list doesn't know; nor by anyone but the owner.
        assert!(!can_transfer_space(Some("me"), &space, &person("me", false)));
        assert!(!can_transfer_space(Some("me"), &space, &person("helper", true)));
        assert!(!can_transfer_space(Some("me"), &space, &MenuPerson { member_id: None, ..bob.clone() }));
        assert!(!can_transfer_space(Some("carol"), &space, &bob));
        assert!(!can_transfer_space(None, &space, &bob));
        assert!(!member_menu_items(Some(("me", false)), &bob, None, Ties::default(), false, false, true, false).transfer);
    }

    // desktop#696: how loud someone plays for the user alone, which nobody needs a permission, a friendship or a Space for.
    #[test]
    fn a_volume_and_mute_for_me_are_on_anyone_else_in_the_users_voice_in_any_list() {
        let sound = |me: Option<&str>, p: &MenuPerson, space: Option<&Space>, in_my_voice: bool| member_menu_items(me.map(|m| (m, false)), p, space, Ties::default(), false, in_my_voice, true, false).sound;
        let bob = person("bob", false);
        assert!(sound(Some("me"), &bob, Some(&voice_space("me", "owner")), true));
        assert!(sound(Some("me"), &bob, None, true));
        assert!(sound(Some("me"), &person("helper", true), None, true));
        // Not someone who's elsewhere, nor the user, whose own voice doesn't play here.
        assert!(!sound(Some("me"), &bob, None, false));
        assert!(!sound(Some("me"), &person("me", false), None, true));
        assert!(!sound(None, &bob, None, true));
    }

    // Their group comes after what's theirs and before what a moderator does to them in voice: the slider, then the check
    // with VolumeX, and neither closes the menu.
    #[test]
    fn the_sound_group_is_the_slider_and_the_check_before_the_moderators_voice() {
        let source = include_str!("member_menu.rs").replace("\r\n", "\n");
        let code = &source[..source.find("mod tests {").unwrap()];
        assert!(code.contains("groups.insert(3, voice_group);\n        groups.insert(3, sound_group);"));
        let group = &code[code.find("if items.sound {").unwrap()..code.find("// Their voice, as a moderator changes it").unwrap()];
        assert!(group.contains("menu::menu_slider(\"mm-volume\", t(\"people_menu_volume\"), sound.volume, PERSON_VOLUME_MAX, PERSON_VOLUME_STEP,"));
        assert!(group.contains("menu::check_item(\"mm-mute-for-me\", Some(\"volume-x\"), t(\"people_menu_mute_for_me\"), sound.muted,"));
        assert!(group.contains("[(\"mmh-volume\", volume), (\"mmh-mute-for-me\", mute)]"));
        assert!(!group.contains("close_menus"));
    }

    /// A Space the user `me` is in, with three voice rooms and bob in the first: `me` owns it unless `owner` says else.
    fn voice_space(me: &str, owner: &str) -> Space {
        use crate::model::{GatewayMember, GatewayRoom, GatewayVoiceState};
        let room = |id: &str, kind: u8, position: i64| GatewayRoom { id: id.into(), kind, name: id.into(), position, ..Default::default() };
        Space {
            id: "s".into(),
            owner_id: owner.into(),
            member: Some(GatewayMember { id: format!("m-{me}"), space_id: "s".into(), user_id: me.into(), ..Default::default() }),
            roles: vec![GatewayRole { id: "s".into(), permissions: (flag::VIEW_CHANNELS | flag::JOIN_VOICE) as i64, ..Default::default() }],
            rooms: vec![room("lounge", 2, 1), room("general", 1, 0), room("stage", 2, 0), room("afk", 2, 2)],
            voice_states: vec![GatewayVoiceState { room_id: "lounge".into(), user_id: "bob".into(), server_muted: true, ..Default::default() }],
            // Everyone holds @everyone, its ID the Space's.
            member_roles: [(me.to_string(), vec!["s".to_string()]), ("bob".to_string(), vec!["s".to_string()])].into_iter().collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_voice_items_are_a_moderators_on_someone_in_voice() {
        let space = voice_space("me", "me");
        let items = voice_moderation_of("me", &person("bob", false), Some(&space)).unwrap();
        assert_eq!(items.room, "lounge");
        assert!(items.mute && items.disconnect && items.muted && !items.deafened);
        // The other voice rooms, in the column's order: no text room, not the one they're in.
        assert_eq!(items.move_to.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), vec!["stage", "afk"]);
        // Someone not in voice, or whose member ID the list doesn't know, has none.
        assert!(voice_moderation_of("me", &person("carol", false), Some(&space)).is_none());
        assert!(voice_moderation_of("me", &MenuPerson { member_id: None, ..person("bob", false) }, Some(&space)).is_none());
        // Nor does anyone without Mute or Move Members.
        assert!(voice_moderation_of("dave", &person("bob", false), Some(&voice_space("dave", "owner"))).is_none());
    }

    #[test]
    fn move_to_leaves_out_a_room_either_of_them_cant_join() {
        use crate::model::GatewayRoomOverwrite;
        let mut space = voice_space("me", "me");
        // bob can't join afk: a member overwrite denies him Join Voice there.
        space.room_overwrites.push(GatewayRoomOverwrite { room_id: "afk".into(), target_id: "bob".into(), target_type: 1, deny_flags: flag::JOIN_VOICE as i64, ..Default::default() });
        let items = voice_moderation_of("me", &person("bob", false), Some(&space)).unwrap();
        assert_eq!(items.move_to.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), vec!["stage"]);
    }

    #[test]
    fn staff_edit_only_whom_the_list_has_flags_for() {
        let mut p = person("bob", false);
        assert!(member_menu_items(Some(("me", true)), &p, None, Ties::default(), false, false, true, false).staff);
        p.flags = None;
        assert!(!member_menu_items(Some(("me", true)), &p, None, Ties::default(), false, false, true, false).staff);
        assert!(!member_menu_items(Some(("me", false)), &person("bob", false), None, Ties::default(), false, false, true, false).staff);
    }

    #[test]
    fn the_users_own_gateway_row_has_no_member_id() {
        let p = person_of("me", Some("me"), "Me", false, None);
        assert_eq!(p.member_id, None);
    }
}
