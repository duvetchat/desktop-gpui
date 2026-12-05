//! lib/accounts.ts: the accounts signed in on this device, kept with their sessions so Settings and the status menu
//! (#809) can switch between them without signing in again.
use serde::{Deserialize, Serialize};

use crate::storage::Storage;

pub const ACCOUNTS_KEY: &str = "duvet.accounts.v1";
const SESSION_KEY: &str = "duvet_session_token";
const REFRESH_KEY: &str = "duvet_refresh_token";
const REFRESHED_KEY: &str = "duvet_session_refreshed_at";

/// An account saved on this device: who it is, and the session that lets the app be it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAccount {
    pub id: String,
    /// The name the account shows: its alias, or its username.
    pub name: String,
    pub username: String,
    pub avatar: Option<String>,
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// The accounts in a saved list, those that read whole, in the order they were added.
pub fn parse_accounts(raw: Option<&str>) -> Vec<StoredAccount> {
    let Some(raw) = raw else { return vec![] };
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Array(entries)) => entries.into_iter().filter_map(|e| serde_json::from_value(e).ok()).collect(),
        _ => vec![],
    }
}

pub fn read_accounts() -> Vec<StoredAccount> {
    parse_accounts(Storage::shared().get(ACCOUNTS_KEY).as_deref())
}

fn write_accounts(accounts: &[StoredAccount]) {
    match serde_json::to_string(accounts) {
        Ok(s) => Storage::shared().set(ACCOUNTS_KEY, &s),
        Err(e) => log::warn!("[accounts] not saved: {e}"),
    }
}

/// The list with an account added, or with its latest name and tokens when it is there already.
pub fn remembered(mut accounts: Vec<StoredAccount>, account: StoredAccount) -> Vec<StoredAccount> {
    match accounts.iter().position(|a| a.id == account.id) {
        Some(at) => accounts[at] = account,
        None => accounts.push(account),
    }
    accounts
}

/// rememberAccount: adds an account, or takes its latest name and tokens.
pub fn remember_account(account: StoredAccount) -> Vec<StoredAccount> {
    let before = read_accounts();
    let next = remembered(before.clone(), account);
    if next != before {
        write_accounts(&next);
    }
    next
}

/// forgetAccount: its saved tokens go from this device; its session elsewhere is untouched.
pub fn forget_account(id: &str) -> Vec<StoredAccount> {
    let next: Vec<StoredAccount> = read_accounts().into_iter().filter(|a| a.id != id).collect();
    write_accounts(&next);
    next
}

/// accountForUser: the account in use, with the tokens in storage; none when no one is signed in.
pub fn account_for_user(user: &crate::model::GatewayUser) -> Option<StoredAccount> {
    let store = Storage::shared();
    let access_token = store.get(SESSION_KEY)?;
    Some(StoredAccount {
        id: user.id.clone(),
        name: user.alias.clone().unwrap_or_else(|| user.username.clone()),
        username: user.username.clone(),
        avatar: user.avatar.clone(),
        access_token,
        refresh_token: store.get(REFRESH_KEY),
    })
}

/// activateAccount: makes a saved account the one the app uses, from its next start.
pub fn activate_account(account: &StoredAccount) {
    let store = Storage::shared();
    store.set(SESSION_KEY, &account.access_token);
    match &account.refresh_token {
        Some(r) => store.set(REFRESH_KEY, r),
        None => store.remove(REFRESH_KEY),
    }
    store.set(REFRESHED_KEY, &crate::common::now_ms().to_string());
}

/// rememberCurrent: saves the account in use as it is now (its name, picture and tokens may have changed since it was
/// saved), then gives back the accounts saved on this device.
pub fn remember_current(user: &crate::model::GatewayUser) -> Vec<StoredAccount> {
    match account_for_user(user) {
        Some(account) => remember_account(account),
        None => read_accounts(),
    }
}

/// switchToAccount: leaves the account in use for a saved one, from Settings' list or the status menu (#809): the one in
/// use is saved first with its tokens as they are now (renewed, maybe, since the list was read; once another account
/// is named they're no longer the app's to read), then the saved one's are the session's, which `reload` loads.
/// Nothing for the one in use.
pub fn switch_to_account(account: &StoredAccount, user: Option<&crate::model::GatewayUser>, reload: impl FnOnce()) {
    if user.is_some_and(|u| u.id == account.id) {
        return;
    }
    if let Some(user) = user {
        remember_current(user);
    }
    activate_account(account);
    reload();
}

/// AccountSwitcherRow: a row of the status menu's account switcher (#809), a saved account, the one in use marked, or
/// Add account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountSwitcherRow {
    Account { account: StoredAccount, current: bool },
    Add,
}

/// accountSwitcher: the status menu's account switcher (#809), Add account alone while no account but the one in use is
/// saved on this device; with others, every saved account, in the order they were added, the one in use marked, then
/// Add account.
pub fn account_switcher(accounts: &[StoredAccount], current_id: Option<&str>) -> Vec<AccountSwitcherRow> {
    if accounts.iter().all(|a| Some(a.id.as_str()) == current_id) {
        return vec![AccountSwitcherRow::Add];
    }
    accounts
        .iter()
        .map(|a| AccountSwitcherRow::Account { account: a.clone(), current: Some(a.id.as_str()) == current_id })
        .chain([AccountSwitcherRow::Add])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, name: &str) -> StoredAccount {
        StoredAccount { id: id.into(), name: name.into(), username: name.into(), avatar: None, access_token: format!("t-{id}"), refresh_token: None }
    }

    // #809: right below the status menu's statuses, the accounts to switch between, or a way to add one.
    #[test]
    fn the_status_menus_switcher_is_add_account_alone_while_only_the_account_in_use_is_saved() {
        let (ana, ben) = (account("a", "Ana"), account("b", "Ben"));
        assert_eq!(account_switcher(&[], Some("a")), [AccountSwitcherRow::Add]);
        assert_eq!(account_switcher(std::slice::from_ref(&ana), Some("a")), [AccountSwitcherRow::Add]);
        // With more, every one as they were added, the one in use marked, then Add account.
        assert_eq!(
            account_switcher(&[ana.clone(), ben.clone()], Some("b")),
            [AccountSwitcherRow::Account { account: ana, current: false }, AccountSwitcherRow::Account { account: ben, current: true }, AccountSwitcherRow::Add]
        );
    }

    // Settings' list and the status menu switch the same way (#809): to the account in use, nothing, so nothing is
    // saved, no session changes and nothing loads again.
    #[test]
    fn switching_to_the_account_in_use_does_nothing() {
        let user = crate::model::GatewayUser { id: "a".into(), username: "ana".into(), ..Default::default() };
        let mut reloads = 0;
        switch_to_account(&account("a", "Ana"), Some(&user), || reloads += 1);
        assert_eq!(reloads, 0);
    }

    #[test]
    fn a_list_reads_the_entries_that_are_whole_and_keeps_their_order() {
        let raw = r#"[{"id":"a","name":"A","username":"a","avatar":null,"accessToken":"x","refreshToken":null},{"id":3},{"id":"b","name":"B","username":"b","avatar":"p.png","accessToken":"y","refreshToken":"r"}]"#;
        let got = parse_accounts(Some(raw));
        assert_eq!(got.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(got[1].refresh_token.as_deref(), Some("r"));
        assert!(parse_accounts(Some("{}")).is_empty());
        assert!(parse_accounts(None).is_empty());
    }

    #[test]
    fn remembering_an_account_again_takes_its_latest_tokens_in_its_place() {
        let list = remembered(vec![account("a", "A"), account("b", "B")], StoredAccount { access_token: "new".into(), ..account("a", "Ana") });
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Ana");
        assert_eq!(list[0].access_token, "new");
        assert_eq!(remembered(list, account("c", "C")).last().map(|a| a.id.as_str()), Some("c"));
    }
}
