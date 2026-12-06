//! lib/pane.ts and the panes' half of lib/shell-layout.ts: the tree of panes, each with its tabs, kept as the source
//! keeps it (`duvet.openRooms.v1`: `{pane, activeSpaceId}`, the same JSON).
use serde::{Deserialize, Serialize};

use crate::i18n::t;
use crate::model::{Conversation, Space};
use crate::permissions::can_view_room;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    /// The room's ID, or the conversation's for a conversation's tab.
    pub channel_id: String,
    pub channel_name: String,
    /// A room's type ("text", "voice"); "conversation" for a conversation's tab.
    pub channel_type: String,
    /// The room's space; empty for a conversation's tab.
    pub space_id: String,
    /// "conversation", or none for a room (every tab saved before conversations had tabs is one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneLeaf {
    pub id: String,
    pub tabs: Vec<Tab>,
    pub active_channel_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PaneNode {
    Leaf(PaneLeaf),
    Split {
        id: String,
        /// "h" side by side, "v" top and bottom.
        direction: String,
        /// 0–1, child A's share.
        ratio: f32,
        a: Box<PaneNode>,
        b: Box<PaneNode>,
    },
}

fn uid() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..8).map(|_| CHARS[fastrand::usize(..CHARS.len())] as char).collect()
}

pub fn make_leaf(tabs: Vec<Tab>, active: Option<String>) -> PaneLeaf {
    PaneLeaf { id: uid(), tabs, active_channel_id: active }
}

pub fn make_split(a: PaneNode, b: PaneNode, direction: &str, ratio: f32) -> PaneNode {
    PaneNode::Split { id: uid(), direction: direction.into(), ratio, a: Box::new(a), b: Box::new(b) }
}

/// PaneTitle: a pane's bar as the window's title line, which it is while the tabs are hidden (#834): the line's corners
/// it holds, its start at the window's top left and its end at its top right. A bar under the window's top has none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneTitle<Corner> {
    pub start: Option<Corner>,
    pub end: Option<Corner>,
}

/// splitTitle: what a split hands its sides of the title line: side by side, both are at the window's top, the first
/// ("a") with the line's start and the second with its end; one above the other, the first has all of it and the second
/// none.
pub fn split_title<Corner>(title: Option<PaneTitle<Corner>>, direction: &str, side: &str) -> Option<PaneTitle<Corner>> {
    let title = title?;
    if direction == "v" {
        return (side == "a").then_some(title);
    }
    Some(if side == "a" { PaneTitle { start: title.start, end: None } } else { PaneTitle { start: None, end: title.end } })
}

impl PaneNode {
    pub fn id(&self) -> &str {
        match self {
            PaneNode::Leaf(l) => &l.id,
            PaneNode::Split { id, .. } => id,
        }
    }
}

impl Tab {
    pub fn is_conversation(&self) -> bool {
        self.kind.as_deref() == Some("conversation")
    }
}

pub fn update_leaf(root: &PaneNode, id: &str, updater: &dyn Fn(&PaneLeaf) -> PaneNode) -> PaneNode {
    match root {
        PaneNode::Leaf(l) => {
            if l.id == id {
                updater(l)
            } else {
                root.clone()
            }
        }
        PaneNode::Split { id: sid, direction, ratio, a, b } => PaneNode::Split {
            id: sid.clone(),
            direction: direction.clone(),
            ratio: *ratio,
            a: Box::new(update_leaf(a, id, updater)),
            b: Box::new(update_leaf(b, id, updater)),
        },
    }
}

pub fn remove_leaf(root: &PaneNode, id: &str) -> Option<PaneNode> {
    match root {
        PaneNode::Leaf(l) => (l.id != id).then(|| root.clone()),
        PaneNode::Split { id: sid, direction, ratio, a, b } => match (remove_leaf(a, id), remove_leaf(b, id)) {
            (None, b) => b,
            (a, None) => a,
            (Some(a), Some(b)) => Some(PaneNode::Split { id: sid.clone(), direction: direction.clone(), ratio: *ratio, a: Box::new(a), b: Box::new(b) }),
        },
    }
}

/// A leaf's tabs once these close, and its active one: when the active tab goes, the first tab left after it takes its
/// place, or else the last one before it.
pub fn close_tabs_in(leaf: &PaneLeaf, ids: &[String]) -> (Vec<Tab>, Option<String>) {
    let open = |t: &&Tab| !ids.contains(&t.channel_id);
    let tabs: Vec<Tab> = leaf.tabs.iter().filter(open).cloned().collect();
    let mut active = leaf.active_channel_id.clone();
    if let Some(a) = &active {
        if ids.contains(a) {
            let idx = leaf.tabs.iter().position(|t| &t.channel_id == a).unwrap_or(0);
            active = leaf.tabs[idx + 1..].iter().find(open).or_else(|| leaf.tabs[..idx].iter().rev().find(open)).map(|t| t.channel_id.clone());
        }
    }
    (tabs, active)
}

/// The tree's panes, in its order: left to right, top to bottom.
pub fn leaves_of(node: &PaneNode) -> Vec<&PaneLeaf> {
    match node {
        PaneNode::Leaf(l) => vec![l],
        PaneNode::Split { a, b, .. } => {
            let mut v = leaves_of(a);
            v.extend(leaves_of(b));
            v
        }
    }
}

/// The Spaces of the rooms the panes show, each pane's active tab's, once each: their bars' members button loads each
/// one's first page of members as it shows (MembersButton's ensureMembers), the Friends view hiding the panes without
/// unmounting them.
pub fn spaces_shown(node: &PaneNode) -> Vec<String> {
    let mut spaces: Vec<String> = vec![];
    for leaf in leaves_of(node) {
        let active = leaf.tabs.iter().find(|t| leaf.active_channel_id.as_deref() == Some(t.channel_id.as_str()));
        if let Some(tab) = active.filter(|t| !t.is_conversation() && !t.space_id.is_empty())
            && !spaces.contains(&tab.space_id)
        {
            spaces.push(tab.space_id.clone());
        }
    }
    spaces
}

pub fn find_leaf<'a>(node: &'a PaneNode, id: &str) -> Option<&'a PaneLeaf> {
    leaves_of(node).into_iter().find(|l| l.id == id)
}

pub fn first_leaf(node: &PaneNode) -> &PaneLeaf {
    leaves_of(node)[0]
}

/// syncSidebarToLeaf's room: the Space and the room of a pane's active tab, which the sidebar follows and a click on
/// that Space goes back to (lastRoomBySpace). A conversation's tab has no Space, so it gives none, as a pane with no
/// tab does.
pub fn leaf_room(root: &PaneNode, leaf_id: &str) -> Option<(String, String)> {
    let leaf = find_leaf(root, leaf_id)?;
    let tab = leaf.tabs.iter().find(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref())?;
    (!tab.is_conversation()).then(|| (tab.space_id.clone(), tab.channel_id.clone()))
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpaceLanding {
    Tab { leaf_id: String, channel_id: String },
    Room(String),
}

/// Where a click on a Space takes the user: the tab of its room used last, where it is now, the focused pane's copy
/// first; or else the Space's first tab in the focused pane, then the others; or else its first room, in the focused
/// pane. A conversation's tab never counts.
pub fn space_landing(root: &PaneNode, focused: &str, space_id: &str, last_room: Option<&str>, first_room: Option<&str>) -> Option<SpaceLanding> {
    let leaves = leaves_of(root);
    let mut panes: Vec<&PaneLeaf> = leaves.iter().filter(|l| l.id == focused).copied().collect();
    panes.extend(leaves.iter().filter(|l| l.id != focused).copied());
    let pick = |m: &dyn Fn(&Tab) -> bool| {
        panes.iter().find_map(|l| l.tabs.iter().find(|t| m(t)).map(|t| SpaceLanding::Tab { leaf_id: l.id.clone(), channel_id: t.channel_id.clone() }))
    };
    let is_space_room = |t: &Tab| !t.is_conversation() && t.space_id == space_id;
    last_room
        .and_then(|r| pick(&|t| is_space_room(t) && t.channel_id == r))
        .or_else(|| pick(&is_space_room))
        .or_else(|| first_room.map(|r| SpaceLanding::Room(r.to_string())))
}

/// A DM's other member; a group has none.
pub fn other_member<'a>(conv: &'a Conversation, me: Option<&str>) -> Option<&'a crate::model::ConversationMember> {
    if conv.kind == 2 {
        return None;
    }
    conv.members.iter().find(|m| Some(m.user_id.as_str()) != me)
}

/// conversationTitle: a group's own name, or the other member's.
pub fn conversation_title(conv: &Conversation, me: Option<&str>) -> String {
    if conv.kind == 2 {
        return conv.name.clone().unwrap_or_else(|| t("shell_chat_group_untitled"));
    }
    other_member(conv, me)
        .and_then(|o| o.user.alias.clone().or_else(|| Some(o.user.username.clone()).filter(|u| !u.is_empty())))
        .unwrap_or_else(|| t("shell_chat_dm_untitled"))
}

pub fn conversation_tab(conv: &Conversation, me: Option<&str>) -> Tab {
    Tab {
        channel_id: conv.id.clone(),
        channel_name: conversation_title(conv, me),
        channel_type: "conversation".into(),
        space_id: String::new(),
        kind: Some("conversation".into()),
    }
}

/// The tree without the tabs `keep` turns down: a leaf left with none goes, a split left with one side becomes that
/// side, a leaf whose active tab went shows its first. None when no tab is left.
pub fn filter_pane_tree(node: &PaneNode, keep: &dyn Fn(&Tab) -> bool) -> Option<PaneNode> {
    match node {
        PaneNode::Leaf(l) => {
            let tabs: Vec<Tab> = l.tabs.iter().filter(|t| keep(t)).cloned().collect();
            if tabs.is_empty() {
                return None;
            }
            let active = if tabs.iter().any(|t| Some(&t.channel_id) == l.active_channel_id.as_ref()) { l.active_channel_id.clone() } else { Some(tabs[0].channel_id.clone()) };
            Some(PaneNode::Leaf(PaneLeaf { id: l.id.clone(), tabs, active_channel_id: active }))
        }
        PaneNode::Split { id, direction, ratio, a, b } => match (filter_pane_tree(a, keep), filter_pane_tree(b, keep)) {
            (None, None) => None,
            (None, b) => b,
            (a, None) => a,
            (Some(a), Some(b)) => Some(PaneNode::Split { id: id.clone(), direction: direction.clone(), ratio: *ratio, a: Box::new(a), b: Box::new(b) }),
        },
    }
}

/// A tab's name: a conversation's as it is now, a room's as opened.
pub fn tab_title(tab: &Tab, conversations: &[Conversation], me: Option<&str>) -> String {
    if !tab.is_conversation() {
        return tab.channel_name.clone();
    }
    conversations.iter().find(|c| c.id == tab.channel_id).map(|c| conversation_title(c, me)).unwrap_or_else(|| tab.channel_name.clone())
}

/// What a tab's room is for, as its space has it now; none when blank, and for a conversation.
pub fn tab_description(tab: Option<&Tab>, spaces: &[Space]) -> Option<String> {
    let tab = tab.filter(|t| !t.is_conversation())?;
    let space = spaces.iter().find(|s| s.id == tab.space_id)?;
    space.rooms.iter().find(|r| r.id == tab.channel_id)?.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(str::to_string)
}

/// A tab's tooltip: its name, its room's space, what the room is for, then who's typing there.
pub fn tab_tooltip(tab: &Tab, title: &str, spaces: &[Space], typing: Option<&str>) -> String {
    let space = if tab.is_conversation() { None } else { spaces.iter().find(|s| s.id == tab.space_id).map(|s| s.name.clone()) };
    [Some(title.to_string()), space, tab_description(Some(tab), spaces), typing.map(str::to_string)]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The tabs that can stay open: a room the user can still view, a conversation still in their list.
pub fn tab_stays_open(tab: &Tab, spaces: &[Space], conversations: &[Conversation]) -> bool {
    if tab.is_conversation() {
        return conversations.iter().any(|c| c.id == tab.channel_id);
    }
    spaces.iter().find(|s| s.id == tab.space_id).is_some_and(|s| s.rooms.iter().find(|r| r.id == tab.channel_id).is_some_and(|r| can_view_room(s, r)))
}

/// Here: in the current tab. Tab: in a new tab. Beside: in the pane beside, splitting a lone pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenHow {
    Here,
    Tab,
    Beside,
}

/// openHow: a click opens here; Ctrl-click (⌘ on the Mac) or a middle click in a new tab; Alt-click beside.
pub fn open_how(middle: bool, command: bool, alt: bool) -> OpenHow {
    if middle || command {
        OpenHow::Tab
    } else if alt {
        OpenHow::Beside
    } else {
        OpenHow::Here
    }
}

/// A pane once a chat opens in it: one it has only shows; otherwise `Here` takes the active tab's place and `Tab`
/// goes right after it; a pane with no active tab gets it at the end.
pub fn open_in_leaf(leaf: &PaneLeaf, tab: &Tab, how: OpenHow) -> PaneLeaf {
    let mut out = leaf.clone();
    out.active_channel_id = Some(tab.channel_id.clone());
    if leaf.tabs.iter().any(|t| t.channel_id == tab.channel_id) {
        return out;
    }
    match leaf.tabs.iter().position(|t| Some(&t.channel_id) == leaf.active_channel_id.as_ref()) {
        None => out.tabs.push(tab.clone()),
        Some(at) if how == OpenHow::Here => out.tabs[at] = tab.clone(),
        Some(at) => out.tabs.insert(at + 1, tab.clone()),
    }
    out
}

/// afterLeavingVoice: a pane showing the voice room the user left goes to the first of `choices`, opened after it.
pub fn after_leaving_voice(leaf: &PaneLeaf, room_id: &str, choices: &[Option<Tab>]) -> PaneLeaf {
    if leaf.active_channel_id.as_deref() != Some(room_id) {
        return leaf.clone();
    }
    match choices.iter().flatten().find(|t| t.channel_id != room_id) {
        Some(next) => open_in_leaf(leaf, next, OpenHow::Tab),
        None => leaf.clone(),
    }
}

/// A chat opened beside: a lone pane gets a pane on its right with it (an empty one takes it itself); in a split it
/// opens in the pane after the focused one. A chat the focused pane shows stays where it is.
pub fn open_beside(root: &PaneNode, focused_id: &str, tab: &Tab) -> (PaneNode, String) {
    let leaves = leaves_of(root);
    let focused = leaves.iter().find(|l| l.id == focused_id).copied().unwrap_or(leaves[0]);
    if focused.active_channel_id.as_deref() == Some(&tab.channel_id) {
        return (root.clone(), focused.id.clone());
    }
    if leaves.len() == 1 {
        if focused.tabs.is_empty() {
            let id = focused.id.clone();
            return (update_leaf(root, &id, &|l| PaneNode::Leaf(open_in_leaf(l, tab, OpenHow::Here))), id);
        }
        let beside = make_leaf(vec![tab.clone()], Some(tab.channel_id.clone()));
        let beside_id = beside.id.clone();
        let fid = focused.id.clone();
        return (update_leaf(root, &fid, &|l| make_split(PaneNode::Leaf(l.clone()), PaneNode::Leaf(beside.clone()), "h", 0.5)), beside_id);
    }
    let at = leaves.iter().position(|l| l.id == focused.id).unwrap_or(0);
    let other = leaves[(at + 1) % leaves.len()].id.clone();
    (update_leaf(root, &other, &|l| PaneNode::Leaf(open_in_leaf(l, tab, OpenHow::Here))), other)
}

/// The pane that has a chat among its tabs, shown or not.
pub fn leaf_with_tab<'a>(node: &'a PaneNode, channel_id: &str) -> Option<&'a PaneLeaf> {
    leaves_of(node).into_iter().find(|l| l.tabs.iter().any(|t| t.channel_id == channel_id))
}

/// openTabIn: a chat opened from the sidebar, the switcher or a notice. From the Friends page a click opens a new tab
/// rather than take over the one the page was hiding.
pub fn open_tab_in(root: &PaneNode, focused_id: &str, tab: &Tab, how: OpenHow, from_friends: bool) -> (PaneNode, String) {
    if how == OpenHow::Beside {
        return open_beside(root, focused_id, tab);
    }
    let into = if from_friends { OpenHow::Tab } else { how };
    (update_leaf(root, focused_id, &|l| PaneNode::Leaf(open_in_leaf(l, tab, into))), focused_id.to_string())
}

/// conversationTarget: in the pane that has it open already, shown whatever the press, else the focused one.
pub fn conversation_target(root: &PaneNode, focused_id: &str, conversation_id: &str, how: OpenHow) -> (String, OpenHow) {
    match leaf_with_tab(root, conversation_id) {
        Some(holder) => (holder.id.clone(), OpenHow::Here),
        None => (focused_id.to_string(), how),
    }
}

/// mergedLeaf ("Separate split view"): the focused pane keeps its tabs and takes the others' after them, each once.
pub fn merged_leaf(root: &PaneNode, focused_id: &str) -> PaneLeaf {
    let leaves = leaves_of(root);
    let focused = leaves.iter().find(|l| l.id == focused_id).copied().unwrap_or(leaves[0]);
    let mut out = focused.clone();
    for l in &leaves {
        for t in &l.tabs {
            if !out.tabs.iter().any(|x| x.channel_id == t.channel_id) {
                out.tabs.push(t.clone());
            }
        }
    }
    out
}

/// One side of the strip's joined tab.
#[derive(Clone, Debug, PartialEq)]
pub struct StripHalf {
    pub leaf_id: String,
    pub tab: Option<Tab>,
    pub focused: bool,
}

/// stripHalves: each pane's chat, in the tree's order; empty for a lone pane.
pub fn strip_halves(root: &PaneNode, focused_id: &str) -> Vec<StripHalf> {
    let leaves = leaves_of(root);
    if leaves.len() < 2 {
        return vec![];
    }
    leaves
        .iter()
        .map(|l| StripHalf {
            leaf_id: l.id.clone(),
            tab: l.tabs.iter().find(|t| Some(&t.channel_id) == l.active_channel_id.as_ref()).cloned(),
            focused: l.id == focused_id,
        })
        .collect()
}

/// movedTabs: the tabs once one is dragged to gap `at` (counted before it left).
pub fn moved_tabs(tabs: &[Tab], from: usize, at: usize) -> Option<Vec<Tab>> {
    if from >= tabs.len() {
        return None;
    }
    let mut arr = tabs.to_vec();
    let moved = arr.remove(from);
    let insert = if at > from { at - 1 } else { at }.min(arr.len());
    arr.insert(insert, moved);
    Some(arr)
}

/// tabDropSide: over a tab, its first quarter drops before it, its last quarter after it, its middle joins it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabSide {
    Before,
    Join,
    After,
}

pub fn tab_drop_side(offset_x: f32, width: f32) -> TabSide {
    if width <= 0. {
        return TabSide::After;
    }
    let at = offset_x / width;
    if at < 0.25 {
        TabSide::Before
    } else if at > 0.75 {
        TabSide::After
    } else {
        TabSide::Join
    }
}

/// tabDropTarget: where something over the strip at `x` lands, from its tabs' left and right edges as drawn: on a
/// tab's middle it joins that tab, elsewhere it goes between two, before the first tab the pointer hasn't passed.
/// Without `join` a tab has no middle to join: what is dragged goes before it from its left half and after it from its
/// right, as a browser's tabs take one another's place. That is a tab of the strip dragged along it, which only moves
/// (half of every tab used to split the pane instead).
pub fn tab_drop_target(rects: &[(String, f32, f32)], x: f32, join: bool) -> (usize, Option<String>) {
    for (i, (id, left, right)) in rects.iter().enumerate() {
        if x > *right {
            continue;
        }
        if !join {
            return (if x < left + (right - left) / 2. { i } else { i + 1 }, None);
        }
        let side = if x < *left { TabSide::Before } else { tab_drop_side(x - left, right - left) };
        return match side {
            TabSide::Join => (i, Some(id.clone())),
            TabSide::Before => (i, None),
            TabSide::After => (i + 1, None),
        };
    }
    (rects.len(), None)
}

/// TabBar's handleBarDragOver: where a drag over the strip at `x` lands, as the gap it would go to (`at`) or the tab it
/// would join. The strip's own tab (`own`: its place and its chat) moves, as a browser's does, and joins the tab whose
/// middle it's on only with Alt held (`alt`), never itself; the gaps on either side of it are where it is already, so
/// no gap: no mark, and a drop there does nothing. A room or a conversation from the sidebar joins the tab whose
/// middle it's on, else goes between two.
pub fn strip_target(rects: &[(String, f32, f32)], x: f32, own: Option<(usize, &str)>, alt: bool) -> (Option<usize>, Option<String>) {
    let Some((from, own_id)) = own else {
        let (index, join) = tab_drop_target(rects, x, true);
        return (join.is_none().then_some(index), join);
    };
    let (index, join) = tab_drop_target(rects, x, alt);
    // A tab can't join itself.
    let join = join.filter(|j| j != own_id);
    let stays = index == from || index == from + 1;
    ((join.is_none() && !stays).then_some(index), join)
}

/// What a drop on the strip does (StripDrop).
#[derive(Clone, Debug, PartialEq)]
pub enum StripDrop {
    /// A tab of the strip dropped on another's middle, with Alt held: the two side by side. The first stays, shown,
    /// the second moves to a new pane on its right.
    Split { keep: String, moved: String },
    Reorder(Vec<Tab>),
    /// Opens beside the pane.
    Join(Tab),
    /// A tab of the pane at that gap (or the one it has already).
    Open { tab: Tab, at: Option<usize> },
}

/// stripDrop: a tab of this strip (`from`, where it is now) dropped on another's middle with Alt held splits with it,
/// between two moves there; a room, a conversation or another pane's tab joins beside a tab whose middle it's on, else
/// opens between two.
pub fn strip_drop(tabs: &[Tab], dropped: &Tab, from: Option<usize>, at: Option<usize>, join: Option<&str>) -> Option<StripDrop> {
    if let Some(from) = from {
        if let Some(keep) = join {
            return Some(StripDrop::Split { keep: keep.to_string(), moved: dropped.channel_id.clone() });
        }
        return moved_tabs(tabs, from, at?).map(StripDrop::Reorder);
    }
    Some(match join {
        Some(_) => StripDrop::Join(dropped.clone()),
        None => StripDrop::Open { tab: dropped.clone(), at },
    })
}

/// dropInStrip: a room or a conversation as a tab at a gap of the pane's, shown; one it has already is shown where it is.
pub fn with_tab_at(leaf: &PaneLeaf, tab: &Tab, at: Option<usize>) -> PaneLeaf {
    let mut leaf = leaf.clone();
    if !leaf.tabs.iter().any(|t| t.channel_id == tab.channel_id) {
        let i = at.unwrap_or(leaf.tabs.len()).min(leaf.tabs.len());
        leaf.tabs.insert(i, tab.clone());
    }
    leaf.active_channel_id = Some(tab.channel_id.clone());
    leaf
}

/// steppedTab: the tab a step from the active one lands on, going round.
pub fn stepped_tab(ids: &[String], active: Option<&str>, step: i32) -> Option<String> {
    if ids.is_empty() {
        return None;
    }
    let n = ids.len() as i32;
    match active.and_then(|a| ids.iter().position(|i| i == a)) {
        None => Some(ids[if step == 1 { 0 } else { ids.len() - 1 }].clone()),
        Some(at) => Some(ids[((at as i32 + step + n) % n) as usize].clone()),
    }
}

/// A pane's edge a dragged chat is over (splitZone): its outer quarter on each side; none in its middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Left,
    Right,
    Top,
    Bottom,
}

/// splitZone: the zone at a point given as fractions of the pane's width and height.
pub fn zone_at(x: f32, y: f32) -> Option<Zone> {
    const MARGIN: f32 = 0.25;
    if x < MARGIN {
        Some(Zone::Left)
    } else if x > 1. - MARGIN {
        Some(Zone::Right)
    } else if y < MARGIN {
        Some(Zone::Top)
    } else if y > 1. - MARGIN {
        Some(Zone::Bottom)
    } else {
        None
    }
}

/// A pane split by a new one on a zone's side.
fn split_at(node: PaneNode, new: PaneNode, zone: Zone) -> PaneNode {
    match zone {
        Zone::Left => make_split(new, node, "h", 0.5),
        Zone::Right => make_split(node, new, "h", 0.5),
        Zone::Top => make_split(new, node, "v", 0.5),
        Zone::Bottom => make_split(node, new, "v", 0.5),
    }
}

/// A leaf without a tab: the first tab left after it takes the active one's place, or else the last before it.
fn without_tab(leaf: &PaneLeaf, channel_id: &str) -> PaneLeaf {
    let at = leaf.tabs.iter().position(|t| t.channel_id == channel_id);
    let tabs: Vec<Tab> = leaf.tabs.iter().filter(|t| t.channel_id != channel_id).cloned().collect();
    let active = if leaf.active_channel_id.as_deref() == Some(channel_id) {
        at.and_then(|i| tabs.get(i).or_else(|| i.checked_sub(1).and_then(|j| tabs.get(j)))).map(|t| t.channel_id.clone())
    } else {
        leaf.active_channel_id.clone()
    };
    PaneLeaf { id: leaf.id.clone(), tabs, active_channel_id: active }
}

/// handleContentDrop and moveTabBetweenLeaves: the tree once a chat is dropped on a pane, and the pane to focus (none:
/// the focus stays). A tab of the pane: its middle shows it, an edge moves it to a new pane on that side. A tab of
/// another pane: it leaves that pane (which goes when it's left empty in a split), then joins this one or a new pane on
/// the edge. A room or a conversation from the column: an edge opens it in a new pane there, the middle in this pane.
pub fn drop_in_pane(root: &PaneNode, target: &str, tab: &Tab, source: Option<&str>, zone: Option<Zone>) -> Option<(PaneNode, Option<String>)> {
    let leaf = find_leaf(root, target)?.clone();
    match source {
        Some(src) if src == target => {
            leaf.tabs.iter().find(|t| t.channel_id == tab.channel_id)?;
            match zone {
                None => {
                    let shown = PaneLeaf { active_channel_id: Some(tab.channel_id.clone()), ..leaf };
                    Some((update_leaf(root, target, &|_| PaneNode::Leaf(shown.clone())), Some(target.to_string())))
                }
                Some(z) => {
                    let rest = without_tab(&leaf, &tab.channel_id);
                    let new = make_leaf(vec![tab.clone()], Some(tab.channel_id.clone()));
                    let new_id = new.id.clone();
                    Some((update_leaf(root, target, &|_| split_at(PaneNode::Leaf(rest.clone()), PaneNode::Leaf(new.clone()), z)), Some(new_id)))
                }
            }
        }
        Some(src) => {
            let mut next = update_leaf(root, src, &|l| PaneNode::Leaf(without_tab(l, &tab.channel_id)));
            if find_leaf(&next, src).is_some_and(|l| l.tabs.is_empty()) && matches!(next, PaneNode::Split { .. }) {
                next = remove_leaf(&next, src).unwrap_or_else(|| PaneNode::Leaf(make_leaf(vec![], None)));
            }
            match zone {
                None => {
                    let next = update_leaf(&next, target, &|l| {
                        let mut l = l.clone();
                        if !l.tabs.iter().any(|t| t.channel_id == tab.channel_id) {
                            l.tabs.push(tab.clone());
                        }
                        l.active_channel_id = Some(tab.channel_id.clone());
                        PaneNode::Leaf(l)
                    });
                    Some((next, Some(target.to_string())))
                }
                Some(z) => {
                    let new = make_leaf(vec![tab.clone()], Some(tab.channel_id.clone()));
                    let new_id = new.id.clone();
                    Some((update_leaf(&next, target, &|l| split_at(PaneNode::Leaf(l.clone()), PaneNode::Leaf(new.clone()), z)), Some(new_id)))
                }
            }
        }
        None => match zone {
            Some(z) => {
                let new = make_leaf(vec![tab.clone()], Some(tab.channel_id.clone()));
                Some((update_leaf(root, target, &|l| split_at(PaneNode::Leaf(l.clone()), PaneNode::Leaf(new.clone()), z)), None))
            }
            None => {
                let next = update_leaf(root, target, &|l| {
                    let mut l = l.clone();
                    if !l.tabs.iter().any(|t| t.channel_id == tab.channel_id) {
                        l.tabs.push(tab.clone());
                    }
                    l.active_channel_id = Some(tab.channel_id.clone());
                    PaneNode::Leaf(l)
                });
                Some((next, None))
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: &str) -> Tab {
        Tab { channel_id: id.into(), channel_name: id.into(), channel_type: "text".into(), space_id: "s".into(), kind: None }
    }

    #[test]
    fn each_panes_room_has_its_space_load_its_members_once() {
        let room = |id: &str, space: &str| Tab { space_id: space.into(), ..tab(id) };
        let dm = Tab { channel_type: "conversation".into(), space_id: String::new(), kind: Some("conversation".into()), ..tab("dm") };
        // #general's pane, with the DM behind it; the DM's, with a room of another Space behind it; another room of
        // #general's Space; a room of a third Space; and a pane that shows no tab.
        let panes = [
            make_leaf(vec![room("general", "s1"), dm.clone()], Some("general".into())),
            make_leaf(vec![room("news", "s2"), dm.clone()], Some("dm".into())),
            make_leaf(vec![room("voice", "s1")], Some("voice".into())),
            make_leaf(vec![room("lobby", "s3")], Some("lobby".into())),
            make_leaf(vec![room("hidden", "s4")], None),
        ];
        let tree = panes.into_iter().map(PaneNode::Leaf).reduce(|a, b| make_split(a, b, "h", 0.5)).unwrap();
        assert_eq!(spaces_shown(&tree), ["s1", "s3"]);
    }

    #[test]
    fn opening_here_replaces_and_tab_inserts() {
        let leaf = make_leaf(vec![tab("a"), tab("b")], Some("a".into()));
        let here = open_in_leaf(&leaf, &tab("c"), OpenHow::Here);
        assert_eq!(here.tabs.iter().map(|t| t.channel_id.as_str()).collect::<Vec<_>>(), ["c", "b"]);
        let new = open_in_leaf(&leaf, &tab("c"), OpenHow::Tab);
        assert_eq!(new.tabs.iter().map(|t| t.channel_id.as_str()).collect::<Vec<_>>(), ["a", "c", "b"]);
        assert_eq!(open_in_leaf(&leaf, &tab("b"), OpenHow::Here).tabs.len(), 2);
    }

    #[test]
    fn closing_the_active_tab_shows_the_next() {
        let leaf = make_leaf(vec![tab("a"), tab("b"), tab("c")], Some("b".into()));
        assert_eq!(close_tabs_in(&leaf, &["b".into()]).1.as_deref(), Some("c"));
        assert_eq!(close_tabs_in(&leaf, &["b".into(), "c".into()]).1.as_deref(), Some("a"));
    }

    #[test]
    fn beside_splits_a_lone_pane_and_the_tree_round_trips() {
        let root = PaneNode::Leaf(make_leaf(vec![tab("a")], Some("a".into())));
        let (split, focus) = open_beside(&root, root.id(), &tab("b"));
        assert_eq!(leaves_of(&split).len(), 2);
        assert_eq!(find_leaf(&split, &focus).unwrap().active_channel_id.as_deref(), Some("b"));
        let json = serde_json::to_string(&split).unwrap();
        assert!(json.contains("\"kind\":\"split\"") && json.contains("\"activeChannelId\""));
        assert_eq!(serde_json::from_str::<PaneNode>(&json).unwrap(), split);
        let kept = filter_pane_tree(&split, &|t| t.channel_id == "a").unwrap();
        assert!(matches!(kept, PaneNode::Leaf(_)));
    }

    // splitTitle (#834): side by side, both panes are at the window's top, the first with the title line's start and the
    // second with its end; one above the other, the first has all of it and the second none.
    #[test]
    fn a_split_hands_its_sides_the_title_lines_corners() {
        let line = Some(PaneTitle { start: Some("start"), end: Some("end") });
        assert_eq!(split_title(line, "h", "a"), Some(PaneTitle { start: Some("start"), end: None }));
        assert_eq!(split_title(line, "h", "b"), Some(PaneTitle { start: None, end: Some("end") }));
        assert_eq!(split_title(line, "v", "a"), line);
        assert_eq!(split_title(line, "v", "b"), None);
        assert_eq!(split_title::<&str>(None, "h", "a"), None);
        // A side split again: its top pane keeps the side's corner, the one under it has none.
        let right = split_title(line, "h", "b");
        assert_eq!(split_title(right, "v", "a"), right);
        assert_eq!(split_title(right, "v", "b"), None);
    }

    #[test]
    fn landing_prefers_the_last_room_then_a_tab_then_the_first_room() {
        let root = PaneNode::Leaf(make_leaf(vec![tab("a"), tab("b")], Some("a".into())));
        let id = root.id().to_string();
        assert_eq!(space_landing(&root, &id, "s", Some("b"), Some("z")), Some(SpaceLanding::Tab { leaf_id: id.clone(), channel_id: "b".into() }));
        assert_eq!(space_landing(&root, &id, "s", None, Some("z")), Some(SpaceLanding::Tab { leaf_id: id.clone(), channel_id: "a".into() }));
        assert_eq!(space_landing(&root, &id, "t", None, Some("z")), Some(SpaceLanding::Room("z".into())));
    }

    // handleFocusChange (#299): a pane focused by a click records the room it shows as its Space's last, which a click
    // on that Space goes back to; a pane showing a conversation, or nothing, records nothing.
    #[test]
    fn a_focused_panes_room_is_the_one_its_space_goes_back_to() {
        let dm = Tab { channel_type: "conversation".into(), space_id: String::new(), kind: Some("conversation".into()), ..tab("dm") };
        let room = make_leaf(vec![tab("a"), tab("b")], Some("b".into()));
        let chat = make_leaf(vec![tab("a"), dm], Some("dm".into()));
        let empty = make_leaf(vec![], None);
        let (room_id, chat_id, empty_id) = (room.id.clone(), chat.id.clone(), empty.id.clone());
        let root = make_split(make_split(PaneNode::Leaf(room), PaneNode::Leaf(chat), "h", 0.5), PaneNode::Leaf(empty), "v", 0.5);
        assert_eq!(leaf_room(&root, &room_id), Some(("s".into(), "b".into())));
        assert_eq!(leaf_room(&root, &chat_id), None);
        assert_eq!(leaf_room(&root, &empty_id), None);
        assert_eq!(leaf_room(&root, "gone"), None);
        // From the other pane, the Space's click goes back to that room where it is, before the focused pane's own tab
        // of the Space.
        assert_eq!(space_landing(&root, &chat_id, "s", Some("b"), None), Some(SpaceLanding::Tab { leaf_id: room_id, channel_id: "b".into() }));
    }

    #[test]
    fn moving_and_stepping_tabs() {
        let tabs = vec![tab("a"), tab("b"), tab("c")];
        let moved = moved_tabs(&tabs, 0, 3).unwrap();
        assert_eq!(moved.iter().map(|t| t.channel_id.as_str()).collect::<Vec<_>>(), ["b", "c", "a"]);
        let ids: Vec<String> = ["a", "b"].map(String::from).to_vec();
        assert_eq!(stepped_tab(&ids, Some("b"), 1).as_deref(), Some("a"));
        assert_eq!(stepped_tab(&ids, None, -1).as_deref(), Some("b"));
    }

    fn tab_of(id: &str) -> Tab {
        Tab { channel_id: id.into(), space_id: "s".into(), channel_name: id.into(), channel_type: "text".into(), kind: None }
    }

    #[test]
    fn zones_are_the_outer_quarters() {
        assert_eq!(zone_at(0.1, 0.5), Some(Zone::Left));
        assert_eq!(zone_at(0.9, 0.5), Some(Zone::Right));
        assert_eq!(zone_at(0.5, 0.1), Some(Zone::Top));
        assert_eq!(zone_at(0.5, 0.9), Some(Zone::Bottom));
        assert_eq!(zone_at(0.5, 0.5), None);
    }

    #[test]
    fn dropping_a_chat_on_a_pane() {
        let leaf = make_leaf(vec![tab_of("a"), tab_of("b")], Some("a".into()));
        let root = PaneNode::Leaf(leaf.clone());
        // A room from the column in the middle: a tab of this pane, shown.
        let (next, focus) = drop_in_pane(&root, &leaf.id, &tab_of("c"), None, None).unwrap();
        let l = find_leaf(&next, &leaf.id).unwrap();
        assert_eq!(l.tabs.len(), 3);
        assert_eq!(l.active_channel_id.as_deref(), Some("c"));
        assert_eq!(focus, None);
        // On the right edge: a new pane on that side.
        let (next, _) = drop_in_pane(&root, &leaf.id, &tab_of("c"), None, Some(Zone::Right)).unwrap();
        let leaves = leaves_of(&next);
        assert_eq!(leaves.len(), 2);
        assert_eq!(leaves[0].id, leaf.id);
        assert_eq!(leaves[1].tabs[0].channel_id, "c");
        // Its own tab on its left edge: it moves to a new pane on the left, the next tab showing here.
        let (next, focus) = drop_in_pane(&root, &leaf.id, &tab_of("a"), Some(&leaf.id), Some(Zone::Left)).unwrap();
        let leaves = leaves_of(&next);
        assert_eq!(leaves[0].tabs[0].channel_id, "a");
        assert_eq!(leaves[1].active_channel_id.as_deref(), Some("b"));
        assert_eq!(focus.as_deref(), Some(leaves[0].id.as_str()));
    }

    #[test]
    fn a_tab_moved_to_another_pane_leaves_its_own_which_goes_when_empty() {
        let one = make_leaf(vec![tab_of("a")], Some("a".into()));
        let two = make_leaf(vec![tab_of("b")], Some("b".into()));
        let root = make_split(PaneNode::Leaf(one.clone()), PaneNode::Leaf(two.clone()), "h", 0.5);
        let (next, focus) = drop_in_pane(&root, &two.id, &tab_of("a"), Some(&one.id), None).unwrap();
        // The emptied pane is gone; the tab is the target's active one.
        let leaves = leaves_of(&next);
        assert_eq!(leaves.len(), 1);
        assert_eq!(leaves[0].tabs.iter().map(|t| t.channel_id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(leaves[0].active_channel_id.as_deref(), Some("a"));
        assert_eq!(focus.as_deref(), Some(two.id.as_str()));
    }

    #[test]
    fn the_strip_takes_a_drop_as_the_sources() {
        // Tabs at 0-200, 204-404: the first quarter before, the middle joins, the last quarter after.
        let rects = vec![("a".to_string(), 0., 200.), ("b".to_string(), 204., 404.)];
        assert_eq!(tab_drop_target(&rects, 20., true), (0, None));
        assert_eq!(tab_drop_target(&rects, 100., true), (0, Some("a".into())));
        assert_eq!(tab_drop_target(&rects, 190., true), (1, None));
        assert_eq!(tab_drop_target(&rects, 202., true), (1, None));
        assert_eq!(tab_drop_target(&rects, 500., true), (2, None));
        let tabs = vec![tab_of("a"), tab_of("b"), tab_of("c")];
        // Its own tab: on another's middle it splits with it, between two it moves there.
        assert_eq!(strip_drop(&tabs, &tab_of("c"), Some(2), None, Some("a")), Some(StripDrop::Split { keep: "a".into(), moved: "c".into() }));
        let Some(StripDrop::Reorder(t)) = strip_drop(&tabs, &tab_of("c"), Some(2), Some(0), None) else { panic!() };
        assert_eq!(t.iter().map(|t| t.channel_id.as_str()).collect::<Vec<_>>(), ["c", "a", "b"]);
        // A room: beside on a middle, else a tab at the gap.
        assert_eq!(strip_drop(&tabs, &tab_of("r"), None, None, Some("a")), Some(StripDrop::Join(tab_of("r"))));
        let leaf = make_leaf(tabs.clone(), Some("a".into()));
        let l = with_tab_at(&leaf, &tab_of("r"), Some(1));
        assert_eq!(l.tabs.iter().map(|t| t.channel_id.as_str()).collect::<Vec<_>>(), ["a", "r", "b", "c"]);
        assert_eq!(l.active_channel_id.as_deref(), Some("r"));
        // One it has stays where it is, shown.
        let l = with_tab_at(&leaf, &tab_of("c"), Some(0));
        assert_eq!(l.tabs.len(), 3);
        assert_eq!(l.active_channel_id.as_deref(), Some("c"));
    }

    // Three tabs, each 100 wide, with a gap of 4 between them: a at 0-100, b at 104-204, c at 208-308.
    fn three() -> Vec<(String, f32, f32)> {
        ["a", "b", "c"].iter().enumerate().map(|(i, id)| (id.to_string(), i as f32 * 104., i as f32 * 104. + 100.)).collect()
    }

    // shell-layout.test.ts: a tab of the strip dragged along it only moves, as a browser's does: half of every tab was a
    // join, so a tab dragged to another place split the pane more often than it moved.
    #[test]
    fn without_a_join_a_drop_lands_before_a_tab_from_its_left_half_and_after_it_from_its_right() {
        let rects = three();
        assert_eq!(tab_drop_target(&rects, 10., false), (0, None));
        assert_eq!(tab_drop_target(&rects, 49., false), (0, None));
        assert_eq!(tab_drop_target(&rects, 51., false), (1, None));
        assert_eq!(tab_drop_target(&rects, 104. + 50. - 1., false), (1, None));
        assert_eq!(tab_drop_target(&rects, 104. + 50. + 1., false), (2, None));
        assert_eq!(tab_drop_target(&rects, 102., false), (1, None));
        assert_eq!(tab_drop_target(&rects, 900., false), (3, None));
    }

    // TabBar's handleBarDragOver: the strip's own tab moves, and joins another only with Alt held.
    #[test]
    fn the_strips_own_tab_moves_and_joins_only_with_alt() {
        let rects = three();
        let own = Some((0, "a"));
        // Without Alt, b's middle is no join: from its right half the tab goes after b, from its left half before b,
        // which is where it is already.
        assert_eq!(strip_target(&rects, 180., own, false), (Some(2), None));
        assert_eq!(strip_target(&rects, 160., own, false), (Some(2), None));
        assert_eq!(strip_target(&rects, 140., own, false), (None, None));
        assert_eq!(strip_target(&rects, 900., own, false), (Some(3), None));
        // With Alt held, b's middle joins the two; its own middle joins nothing.
        assert_eq!(strip_target(&rects, 154., own, true), (None, Some("b".into())));
        assert_eq!(strip_target(&rects, 50., own, true), (None, None));
        assert_eq!(strip_target(&rects, 298., own, true), (Some(3), None));
        // The gaps on either side of the middle tab are where it is already.
        assert_eq!(strip_target(&rects, 70., Some((1, "b")), false), (None, None));
        assert_eq!(strip_target(&rects, 230., Some((1, "b")), false), (None, None));
        assert_eq!(strip_target(&rects, 30., Some((1, "b")), false), (Some(0), None));
        assert_eq!(strip_target(&rects, 290., Some((1, "b")), false), (Some(3), None));
    }

    #[test]
    fn a_chat_from_the_sidebar_joins_a_tab_on_its_middle_else_goes_between_two() {
        let rects = three();
        assert_eq!(strip_target(&rects, 154., None, false), (None, Some("b".into())));
        assert_eq!(strip_target(&rects, 102., None, false), (Some(1), None));
        assert_eq!(strip_target(&rects, 10., None, false), (Some(0), None));
        assert_eq!(strip_target(&rects, 900., None, false), (Some(3), None));
    }
}
