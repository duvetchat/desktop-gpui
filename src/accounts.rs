//! lib/accounts.ts: the accounts signed in on this device, kept with their sessions so the app can switch between
//! them without signing in again.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, name: &str) -> StoredAccount {
        StoredAccount { id: id.into(), name: name.into(), username: name.into(), avatar: None, access_token: format!("t-{id}"), refresh_token: None }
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
