//! lib/account-deletion.ts and api/user.ts' deleteAccount (desktop#379, api#323): the password first, with no leave
//! statement; then this device's statement of each group the API names, signed only once it asks. What the API asks of
//! the person stops it, for the dialog to say: the Spaces and Teams they own, to hand on or delete first, and a group
//! this device can't leave. Once the account is gone, this device's data goes and the person is signed out.
use serde_json::{Value, json};

use crate::api::ApiError;

/// A Space or a Team the account owns, as a deletion's 409 lists it: to hand on or delete first.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnedPlace {
    pub id: String,
    pub name: String,
}

/// What a deletion's refusal asks of the person, read from its answer (deletionRefusal).
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The Spaces and Teams to hand on or delete first (a 409).
    Owned { spaces: Vec<OwnedPlace>, teams: Vec<OwnedPlace> },
    /// The groups still without this device's leave statement (a 409).
    Statements(Vec<String>),
    /// The group whose leave refused its statement, or holds no leaf of this device (a 400 or a 403).
    Group(String),
}

/// Why a deletion stopped: what the person is to do first, or the refusal that says why it didn't go.
#[derive(Debug)]
pub enum Stop {
    Owned { spaces: Vec<OwnedPlace>, teams: Vec<OwnedPlace> },
    Group(String),
    Refused(anyhow::Error),
}

/// How many times the groups the API names are signed for: those it names first, then those made meanwhile, once.
pub const SIGNING_ROUNDS: usize = 2;

/// The API answers a deletion once it's saved, its transaction 2 minutes at most: past 20 s too.
const DELETION_ANSWER_MS: u64 = 150_000;

fn places_of(listed: Option<&Value>) -> Vec<OwnedPlace> {
    listed
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| Some(OwnedPlace { id: p.get("id")?.as_str()?.to_string(), name: p.get("name")?.as_str()?.to_string() }))
        .collect()
}

/// deletionRefusal: a deletion's refusal that asks something of the person, by its answer's body; none for any other,
/// which its text says. Go writes an empty list as null, and a 409 that names nothing asks nothing.
pub fn deletion_refusal(err: &anyhow::Error) -> Option<Refusal> {
    let answer = err.downcast_ref::<ApiError>()?;
    let body = answer.body.as_ref().filter(|b| b.is_object())?;
    if answer.status == 409 && (body.get("spaces").is_some() || body.get("teams").is_some()) {
        let (spaces, teams) = (places_of(body.get("spaces")), places_of(body.get("teams")));
        return (!spaces.is_empty() || !teams.is_empty()).then_some(Refusal::Owned { spaces, teams });
    }
    if let (409, Some(list)) = (answer.status, body.get("conversations").and_then(Value::as_array)) {
        let conversations: Vec<String> = list.iter().filter_map(Value::as_str).map(str::to_string).collect();
        return (!conversations.is_empty()).then_some(Refusal::Statements(conversations));
    }
    if matches!(answer.status, 400 | 403) {
        if let Some(id) = body.get("conversation_id").and_then(Value::as_str) {
            return Some(Refusal::Group(id.to_string()));
        }
    }
    None
}

/// deleteAccount: deletes the account at once and for good (DELETE /api/users/@me), its password confirming it, with
/// this device's leave statement of each group the API asked one for. The session ends with it.
pub fn delete_account(password: &str, statements: &[(String, String)]) -> anyhow::Result<()> {
    let statements: Vec<Value> = statements.iter().map(|(c, s)| json!({ "conversation_id": c, "statement": s })).collect();
    let body = json!({ "password": password, "statements": statements });
    crate::api::request("DELETE", "/api/users/@me", Some(&body), DELETION_ANSWER_MS).map(|_| ())
}

/// deleteAccountWith: no statement until the API asks for some, then those of the groups it names, SIGNING_ROUNDS times
/// at most, each kept for the next request, one group at a time so one this device can't leave is named. None once the
/// account is gone, and `gone` ran.
pub fn delete_account_with(
    mut send: impl FnMut(&[(String, String)]) -> anyhow::Result<()>,
    mut sign: impl FnMut(&[String]) -> anyhow::Result<Vec<(String, String)>>,
    gone: impl FnOnce(),
) -> Option<Stop> {
    let mut signed: Vec<(String, String)> = vec![];
    for round in 0.. {
        let Err(error) = send(&signed) else {
            gone();
            return None;
        };
        let asked = match deletion_refusal(&error) {
            Some(Refusal::Owned { spaces, teams }) => return Some(Stop::Owned { spaces, teams }),
            Some(Refusal::Group(id)) => return Some(Stop::Group(id)),
            Some(Refusal::Statements(asked)) if round < SIGNING_ROUNDS => asked,
            _ => return Some(Stop::Refused(error)),
        };
        for conversation in asked {
            match sign(std::slice::from_ref(&conversation)) {
                Ok(made) => {
                    for (id, statement) in made {
                        match signed.iter_mut().find(|(c, _)| *c == id) {
                            Some(kept) => kept.1 = statement,
                            None => signed.push((id, statement)),
                        }
                    }
                }
                Err(failure) => {
                    let outside = failure.downcast_ref::<crate::e2e::core::CoreError>().is_some_and(|c| c.code == "not_in_group");
                    return Some(if outside { Stop::Group(conversation) } else { Stop::Refused(failure) });
                }
            }
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const GROUP: &str = "group";
    const LATER: &str = "later";

    fn refused(status: u16, body: Value) -> anyhow::Error {
        let said = body.get("error").and_then(Value::as_str).map(str::to_string);
        anyhow::Error::new(ApiError { status, said, detail: String::new(), body: Some(body), retry_after_ms: None })
    }

    fn statement_of(id: &str) -> (String, String) {
        (id.to_string(), format!("statement of {id}"))
    }

    /// A deletion against answers given in turn, recording what it sent and signed.
    struct Run {
        answers: RefCell<Vec<anyhow::Result<()>>>,
        sent: RefCell<Vec<Vec<(String, String)>>>,
        signed: RefCell<Vec<Vec<String>>>,
        gone: RefCell<usize>,
    }

    impl Run {
        fn new(answers: Vec<anyhow::Result<()>>) -> Self {
            Run { answers: RefCell::new(answers), sent: Default::default(), signed: Default::default(), gone: RefCell::new(0) }
        }
        fn run(&self, sign: impl Fn(&[String]) -> anyhow::Result<Vec<(String, String)>>) -> Option<Stop> {
            delete_account_with(
                |statements| {
                    self.sent.borrow_mut().push(statements.to_vec());
                    let mut answers = self.answers.borrow_mut();
                    if answers.is_empty() { Ok(()) } else { answers.remove(0) }
                },
                |ids| {
                    self.signed.borrow_mut().push(ids.to_vec());
                    sign(ids)
                },
                || *self.gone.borrow_mut() += 1,
            )
        }
    }

    fn signs(ids: &[String]) -> anyhow::Result<Vec<(String, String)>> {
        Ok(ids.iter().map(|i| statement_of(i)).collect())
    }

    #[test]
    fn sends_the_password_alone_first_and_with_no_group_asked_the_account_goes() {
        let run = Run::new(vec![]);
        assert!(run.run(signs).is_none());
        assert_eq!(*run.sent.borrow(), vec![Vec::<(String, String)>::new()]);
        assert!(run.signed.borrow().is_empty());
        assert_eq!(*run.gone.borrow(), 1);
    }

    #[test]
    fn signs_only_the_groups_the_api_asks_for_after_it_asks() {
        let run = Run::new(vec![Err(refused(409, json!({ "error": "sign", "conversations": [GROUP] })))]);
        assert!(run.run(signs).is_none());
        assert_eq!(*run.sent.borrow(), vec![vec![], vec![statement_of(GROUP)]]);
        assert_eq!(*run.signed.borrow(), vec![vec![GROUP.to_string()]]);
        assert_eq!(*run.gone.borrow(), 1);
    }

    #[test]
    fn signs_a_group_made_meanwhile_once_more_then_says_the_groups_kept_changing() {
        let asked = |ids: Vec<&str>| Err(refused(409, json!({ "error": "sign", "conversations": ids })));
        let run = Run::new(vec![asked(vec![GROUP]), asked(vec![LATER]), asked(vec![LATER])]);
        let stopped = run.run(signs);
        assert_eq!(*run.sent.borrow(), vec![vec![], vec![statement_of(GROUP)], vec![statement_of(GROUP), statement_of(LATER)]]);
        assert_eq!(run.signed.borrow().len(), SIGNING_ROUNDS);
        assert!(matches!(stopped, Some(Stop::Refused(_))));
        assert_eq!(*run.gone.borrow(), 0);
    }

    #[test]
    fn lists_the_spaces_and_teams_the_person_owns_and_sends_nothing_more() {
        let run = Run::new(vec![Err(refused(409, json!({ "error": "owned", "spaces": [{ "id": "s", "name": "Book club" }], "teams": null })))]);
        match run.run(signs) {
            Some(Stop::Owned { spaces, teams }) => {
                assert_eq!(spaces, vec![OwnedPlace { id: "s".into(), name: "Book club".into() }]);
                assert!(teams.is_empty());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(run.sent.borrow().len(), 1);
        assert_eq!(*run.gone.borrow(), 0);
    }

    #[test]
    fn names_a_group_this_device_cant_leave_whether_the_engine_or_the_api_says_so() {
        let outside = Run::new(vec![Err(refused(409, json!({ "conversations": [LATER] })))]);
        let stopped = outside.run(|_| Err(crate::e2e::core::CoreError::new("not_in_group", "out").into()));
        assert!(matches!(stopped, Some(Stop::Group(ref id)) if id == LATER));
        assert_eq!(outside.sent.borrow().len(), 1);
        let refused_group = Run::new(vec![Err(refused(403, json!({ "error": "no", "conversation_id": GROUP })))]);
        assert!(matches!(refused_group.run(signs), Some(Stop::Group(ref id)) if id == GROUP));
        assert_eq!(*outside.gone.borrow() + *refused_group.gone.borrow(), 0);
    }

    #[test]
    fn says_any_other_refusal_and_leaves_the_account_as_it_was() {
        let run = Run::new(vec![Err(refused(400, json!({ "error": "invalid password" })))]);
        assert!(matches!(run.run(signs), Some(Stop::Refused(_))));
        let unready = Run::new(vec![Err(refused(409, json!({ "conversations": [GROUP] })))]);
        let stopped = unready.run(|_| Err(crate::e2e::core::CoreError::new("not_ready", "no").into()));
        assert!(matches!(stopped, Some(Stop::Refused(_))));
        assert_eq!(unready.sent.borrow().len(), 1);
        // A 409 that names nothing asks nothing.
        assert!(deletion_refusal(&refused(409, json!({ "spaces": null, "teams": [] }))).is_none());
    }
}
