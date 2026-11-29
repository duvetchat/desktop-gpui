//! lib/bans.ts: each Space's bans as far as they're loaded, in the order of the banned users' IDs as the API lists
//! them, kept current by SPACE_BAN_ADD and SPACE_BAN_REMOVE. A Space whose list isn't loaded has none, and its events
//! change nothing: the Bans section loads its list anew, from its first page, each time it opens.
use std::collections::{HashMap, HashSet};

use gpui::{AppContext, AsyncApp, Context, WeakEntity};
use serde::Deserialize;
use serde_json::Value;

use super::Store;

/// BANS_PAGE_SIZE.
pub const BANS_PAGE_SIZE: usize = 50;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct BannedUser {
    pub id: String,
    pub username: String,
    pub alias: Option<String>,
    pub avatar: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct SpaceBan {
    pub space_id: String,
    pub user_id: String,
    pub reason: Option<String>,
    pub banned_by: String,
    pub created_at: String,
    pub user: BannedUser,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadedBans {
    pub bans: Vec<SpaceBan>,
    /// The banned user ID the next page starts after; none before the first page.
    pub after: Option<String>,
    /// Whether the last page was full, so another may follow.
    pub more: bool,
}

impl Default for LoadedBans {
    fn default() -> Self {
        LoadedBans { bans: vec![], after: None, more: true }
    }
}

/// withBan: a ban in its place by the banned user's ID; one the list has stays as it is.
pub fn with_ban(list: &mut LoadedBans, ban: SpaceBan) {
    if list.bans.iter().any(|b| b.user_id == ban.user_id) {
        return;
    }
    let at = list.bans.iter().position(|b| b.user_id > ban.user_id).unwrap_or(list.bans.len());
    list.bans.insert(at, ban);
}

/// withPage: a page in, each ban in its place but those lifted while it was on its way; the next page starts after its
/// last ban, and there's one only when it was full.
pub fn with_page(list: &mut LoadedBans, page: Vec<SpaceBan>, count: usize, lifted: &HashSet<String>) {
    let full = page.len() >= count;
    if let Some(last) = page.last() {
        list.after = Some(last.user_id.clone());
    }
    for ban in page {
        if !lifted.contains(&ban.user_id) {
            with_ban(list, ban);
        }
    }
    list.more = full;
}

#[derive(Default)]
pub struct Bans {
    pub lists: HashMap<String, LoadedBans>,
    /// Each Space's loads: one that started before the list was forgotten or loaded anew lands nowhere.
    epochs: HashMap<String, u64>,
    /// The users whose ban was lifted while a page of their Space was on its way.
    lifted_on_the_way: HashMap<String, HashSet<String>>,
    on_the_way: HashMap<String, usize>,
}

impl Store {
    /// loadBans: the next page into the Space's list, or with `fresh` the first into a list anew. Answers whether it
    /// failed, for the section to say so.
    pub fn load_bans(&mut self, space: &str, fresh: bool, cx: &mut Context<Self>, done: impl FnOnce(&mut Store, Option<anyhow::Error>, &mut Context<Store>) + 'static) {
        if fresh {
            *self.bans.epochs.entry(space.to_string()).or_default() += 1;
            self.bans.lists.insert(space.to_string(), LoadedBans::default());
        }
        let Some(list) = self.bans.lists.get(space) else { return };
        let epoch = self.bans.epochs.get(space).copied().unwrap_or(0);
        let after = list.after.clone();
        *self.bans.on_the_way.entry(space.to_string()).or_default() += 1;
        let space = space.to_string();
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
            let mut path = format!("/api/spaces/{space}/bans?count={BANS_PAGE_SIZE}");
            if let Some(a) = &after {
                path.push_str(&format!("&after={a}"));
            }
            let res = cx.background_spawn(async move { crate::api::get::<Vec<SpaceBan>>(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                let left = this.bans.on_the_way.get_mut(&space).map(|n| {
                    *n = n.saturating_sub(1);
                    *n
                });
                let lifted = if left == Some(0) { this.bans.lifted_on_the_way.remove(&space).unwrap_or_default() } else { this.bans.lifted_on_the_way.get(&space).cloned().unwrap_or_default() };
                match res {
                    Ok(page) => {
                        if this.bans.epochs.get(&space).copied().unwrap_or(0) == epoch {
                            if let Some(list) = this.bans.lists.get_mut(&space) {
                                with_page(list, page, BANS_PAGE_SIZE, &lifted);
                            }
                        }
                        done(this, None, cx);
                    }
                    Err(e) => done(this, Some(e), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// banAdded: a user banned (SPACE_BAN_ADD, or the user's own ban), if the Space's list is loaded.
    pub fn ban_added(&mut self, ban: SpaceBan) {
        if let Some(list) = self.bans.lists.get_mut(&ban.space_id) {
            with_ban(list, ban);
        }
    }

    /// banLifted: a ban lifted, from the list and from the pages on their way.
    pub fn ban_lifted(&mut self, space: &str, user: &str) {
        if self.bans.on_the_way.get(space).is_some_and(|n| *n > 0) {
            self.bans.lifted_on_the_way.entry(space.to_string()).or_default().insert(user.to_string());
        }
        if let Some(list) = self.bans.lists.get_mut(space) {
            list.bans.retain(|b| b.user_id != user);
        }
    }

    /// forgetBans: a Space's list (deleted, or the user out of it), or every one (a new session).
    pub fn forget_bans(&mut self, space: Option<&str>) {
        let ids: Vec<String> = match space {
            Some(s) => vec![s.to_string()],
            None => self.bans.lists.keys().chain(self.bans.epochs.keys()).cloned().collect(),
        };
        for id in ids {
            *self.bans.epochs.entry(id.clone()).or_default() += 1;
            self.bans.lists.remove(&id);
        }
    }

    /// The bans' events, as the store takes them.
    pub(crate) fn bans_event(&mut self, kind: &str, data: &Value) {
        match kind {
            "SPACE_BAN_ADD" => {
                if let Ok(ban) = serde_json::from_value::<SpaceBan>(data.clone()) {
                    self.ban_added(ban);
                }
            }
            "SPACE_BAN_REMOVE" => {
                if let (Some(s), Some(u)) = (data.get("space_id").and_then(Value::as_str), data.get("user_id").and_then(Value::as_str)) {
                    self.ban_lifted(s, u);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ban(user: &str) -> SpaceBan {
        SpaceBan { space_id: "s".into(), user_id: user.into(), ..Default::default() }
    }

    #[test]
    fn bans_keep_the_order_of_their_users() {
        let mut list = LoadedBans::default();
        with_ban(&mut list, ban("b"));
        with_ban(&mut list, ban("a"));
        with_ban(&mut list, ban("c"));
        with_ban(&mut list, ban("b"));
        assert_eq!(list.bans.iter().map(|b| b.user_id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
    }

    #[test]
    fn a_page_leaves_out_what_was_lifted() {
        let mut list = LoadedBans::default();
        let lifted: HashSet<String> = ["b".to_string()].into();
        with_page(&mut list, vec![ban("a"), ban("b")], 2, &lifted);
        assert_eq!(list.bans.len(), 1);
        assert_eq!(list.after.as_deref(), Some("b"));
        assert!(list.more);
        with_page(&mut list, vec![ban("c")], 2, &HashSet::new());
        assert!(!list.more);
    }
}
