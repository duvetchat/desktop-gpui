//! stores/member-pages.svelte.ts: a Space's members, a page at a time, one pager per Space for every list that shows
//! them. A page lands in the Space (`Store::add_members`, withMemberPage), the next starts after its last member
//! (cursorAfter), and a page that came short is the last but for whoever joined while it was on its way. A list of
//! every member (the Members section) asks for the pages one after another, EVERY_PAGE_GAP apart. A page the API turns
//! away for its rate is asked again a few times; one that fails is said, and asked again only by Try again.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{AppContext, AsyncApp, Context, WeakEntity};
use serde_json::Value;

use super::Store;

/// The API's page of members.
pub const MEMBERS_PAGE_SIZE: usize = 100;
/// How long a list of every member leaves between its pages (the API's 50 requests a second, 64 a minute here).
pub const EVERY_PAGE_GAP: Duration = Duration::from_millis(100);
/// How many times a page is asked while the API turns it away for its rate (429).
pub const RATE_LIMIT_TRIES: u32 = 3;
/// LISTED_MEMBERS_MAX: how many of a Space's users the Members section loads at most.
pub const LISTED_MEMBERS_MAX: usize = 5000;

#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub id: String,
    pub pos: Option<i64>,
}

#[derive(Default)]
pub struct Pager {
    pub cursor: Option<Cursor>,
    pub has_more: bool,
    pub loading: bool,
    pub failed: bool,
    /// How many joined while its pages were followed, which a page on its way may lack.
    pub joins: u32,
    pub asked_at: Option<Instant>,
    /// Bumped when the pager is forgotten, so a page on its way lands nowhere.
    pub generation: u64,
}

#[derive(Default)]
pub struct MemberPages {
    pub pagers: HashMap<String, Pager>,
    /// The role changes of members whose page hasn't come, by Space and member ID, in order (withMemberRole).
    pub waiting_roles: HashMap<String, HashMap<String, Vec<(String, bool)>>>,
    next_generation: u64,
}

/// cursorAfter: where the page after this one starts, none once a page came short.
pub fn cursor_after(page: &[Value], page_size: usize) -> Option<Cursor> {
    let last = page.last()?;
    if page.len() < page_size {
        return None;
    }
    let pos = last.get("max_pos").and_then(Value::as_i64).filter(|p| *p != -1);
    Some(Cursor { id: last.get("id")?.as_str()?.to_string(), pos })
}

/// A page's address: the first page, or the one after a cursor.
pub fn page_path(space: &str, cursor: Option<&Cursor>) -> String {
    let mut path = format!("/api/spaces/{space}/members?count={MEMBERS_PAGE_SIZE}");
    if let Some(c) = cursor {
        path.push_str(&format!("&after_id={}", c.id));
        if let Some(p) = c.pos {
            path.push_str(&format!("&after_pos={p}"));
        }
    }
    path
}

impl Store {
    pub fn members_loading(&self, space: &str) -> bool {
        self.pages.pagers.get(space).is_some_and(|p| p.loading)
    }

    pub fn members_failed(&self, space: &str) -> bool {
        self.pages.pagers.get(space).is_some_and(|p| p.failed)
    }

    /// Whether the Space may have members left to load, as far as its pages tell.
    pub fn more_members(&self, space: &str) -> bool {
        self.pages.pagers.get(space).is_none_or(|p| p.has_more)
    }

    fn pager(&mut self, space: &str) -> &mut Pager {
        let generation = self.pages.next_generation;
        self.pages.pagers.entry(space.to_string()).or_insert_with(|| Pager { has_more: true, generation, ..Default::default() })
    }

    /// loadMoreMembers: the Space's next page into the app's Space, after `wait`, unless one is on its way or none is
    /// left. A page that failed is the next one still: this asks for it again.
    pub fn load_more_members(&mut self, space: &str, wait: Duration, cx: &mut Context<Self>) {
        let pager = self.pager(space);
        if pager.loading || !pager.has_more {
            return;
        }
        pager.loading = true;
        pager.failed = false;
        let (joins, generation, cursor) = (pager.joins, pager.generation, pager.cursor.clone());
        let space = space.to_string();
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Store>, cx: &mut AsyncApp| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let mut tries = 0;
            let page = loop {
                tries += 1;
                let _ = this.update(cx, |this, _| {
                    if let Some(p) = this.pages.pagers.get_mut(&space) {
                        p.asked_at = Some(Instant::now());
                    }
                });
                let path = page_path(&space, cursor.as_ref());
                match cx.background_spawn(async move { crate::api::get::<Vec<Value>>(&path) }).await {
                    Ok(rows) => break Ok(rows),
                    Err(e) => {
                        let limited = e.downcast_ref::<crate::api::ApiError>().is_some_and(|a| a.status == 429);
                        if !limited || tries >= RATE_LIMIT_TRIES {
                            break Err(e);
                        }
                        // The wait the API asks for isn't read here: a second, as its own default is.
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                    }
                }
            };
            let _ = this.update(cx, |this, cx| {
                // A Space left, or a new session, forgot this pager: the page lands nowhere.
                if this.pages.pagers.get(&space).is_none_or(|p| p.generation != generation) {
                    return;
                }
                match page {
                    Ok(rows) => {
                        let next = cursor_after(&rows, MEMBERS_PAGE_SIZE);
                        this.add_members(&space, rows);
                        if let Some(p) = this.pages.pagers.get_mut(&space) {
                            match next {
                                Some(c) => p.cursor = Some(c),
                                // A page that came short is the last, but for whoever joined while it was on its way.
                                None if p.joins == joins => p.has_more = false,
                                None => {}
                            }
                        }
                    }
                    Err(e) => {
                        log::error!("[members] pagination error: {e}");
                        if let Some(p) = this.pages.pagers.get_mut(&space) {
                            p.failed = true;
                        }
                    }
                }
                if let Some(p) = this.pages.pagers.get_mut(&space) {
                    p.loading = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// loadEveryMember: the next page for a list of every member, EVERY_PAGE_GAP after the last was asked for, while
    /// the app holds fewer than `up_to` of the Space's users; a failed page waits for Try again.
    pub fn load_every_member(&mut self, space: &str, held: usize, up_to: usize, cx: &mut Context<Self>) {
        let Some(pager) = self.pages.pagers.get(space) else {
            self.load_more_members(space, Duration::ZERO, cx);
            return;
        };
        if pager.loading || pager.failed || held >= up_to || !pager.has_more {
            return;
        }
        let wait = pager.asked_at.map(|at| (at + EVERY_PAGE_GAP).saturating_duration_since(Instant::now())).unwrap_or_default();
        self.load_more_members(space, wait, cx);
    }

    /// memberJoined: a new member comes after everyone loaded, so a Space whose pages all came has more again.
    pub fn member_joined(&mut self, space: &str) {
        if let Some(p) = self.pages.pagers.get_mut(space) {
            p.joins += 1;
            p.has_more = true;
        }
    }

    /// forgetMemberPages: a Space left, or every Space for a new session, whose pages start over.
    pub fn forget_member_pages(&mut self, space: Option<&str>) {
        let ids: Vec<String> = match space {
            Some(s) => vec![s.to_string()],
            None => self.pages.pagers.keys().cloned().collect(),
        };
        for id in ids {
            self.pages.pagers.remove(&id);
        }
        // A page still on its way finds no pager of its generation: a new pager starts from the next generation.
        self.pages.next_generation += 1;
        match space {
            Some(s) => {
                self.pages.waiting_roles.remove(s);
            }
            None => self.pages.waiting_roles.clear(),
        }
    }

    /// withMemberRole for a member whose page hasn't come: their role change waits for it.
    pub fn wait_for_member_role(&mut self, space: &str, member: &str, role: &str, has: bool) {
        self.pages.waiting_roles.entry(space.to_string()).or_default().entry(member.to_string()).or_default().push((role.to_string(), has));
    }

    /// withWaitingRoles: the role changes that waited for these members, applied in order, each once.
    pub fn apply_waiting_roles(&mut self, space: &str, member: &str, user: &str) {
        let Some(changes) = self.pages.waiting_roles.get_mut(space).and_then(|w| w.remove(member)) else { return };
        let Some(sp) = self.state_mut().spaces.iter_mut().find(|s| s.id == space) else { return };
        let held = sp.member_roles.entry(user.to_string()).or_default();
        for (role, has) in changes {
            if has && !held.contains(&role) {
                held.push(role);
            } else if !has {
                held.retain(|r| r != &role);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_short_page_is_the_last() {
        let full: Vec<Value> = (0..100).map(|i| json!({ "id": format!("m{i}"), "max_pos": 3 })).collect();
        assert_eq!(cursor_after(&full, 100), Some(Cursor { id: "m99".into(), pos: Some(3) }));
        assert_eq!(cursor_after(&full[..40], 100), None);
        // A member holding no role but @everyone ranks at -1, which the next page takes as none.
        let roleless: Vec<Value> = (0..100).map(|i| json!({ "id": format!("m{i}"), "max_pos": -1 })).collect();
        assert_eq!(cursor_after(&roleless, 100).unwrap().pos, None);
    }

    #[test]
    fn a_page_after_a_cursor() {
        assert_eq!(page_path("s", None), "/api/spaces/s/members?count=100");
        assert_eq!(page_path("s", Some(&Cursor { id: "m9".into(), pos: Some(2) })), "/api/spaces/s/members?count=100&after_id=m9&after_pos=2");
        assert_eq!(page_path("s", Some(&Cursor { id: "m9".into(), pos: None })), "/api/spaces/s/members?count=100&after_id=m9");
    }
}
