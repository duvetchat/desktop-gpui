//! lib/calls.ts: what a client does with a call's events, as pure decisions. The call this client shows (`ActiveCall`):
//! one ringing here, one it places, or one it's in. The gateway keeps calls in memory, and tells every member's
//! sessions of each answer, decline and end, so a user's devices follow one another.
use serde::Deserialize;

use crate::model::GatewayVoiceState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Calling,
    Ringing,
    Connected,
}

/// ActiveCallInfo.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveCall {
    pub conversation_id: String,
    pub initiator_id: String,
    pub initiator_name: String,
    pub initiator_avatar: Option<String>,
    pub state: CallState,
    pub member_ids: Vec<String>,
    /// Placed from here as a video call: its voice turns the camera on as it joins, once (takeVideoCall).
    pub video: bool,
}

/// A call READY lists (`active_calls`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ListedCall {
    pub conversation_id: String,
    pub initiator_id: String,
    pub initiator_name: Option<String>,
    pub initiator_avatar: Option<String>,
    pub voice_states: Option<Vec<GatewayVoiceState>>,
    pub ringing: Option<bool>,
    pub answered: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Join,
    Dismiss,
}

/// callAcceptedAction: the call this client placed joins; one ringing here that the user answered elsewhere goes.
pub fn accepted_action(call: Option<&ActiveCall>, conversation: &str, by: &str, me: Option<&str>) -> Option<Act> {
    let call = call.filter(|c| c.conversation_id == conversation)?;
    match call.state {
        CallState::Calling => Some(Act::Join),
        CallState::Ringing if Some(by) == me => Some(Act::Dismiss),
        _ => None,
    }
}

/// callDeclinedAction: one ringing here that the user declined on another device goes.
pub fn declined_action(call: Option<&ActiveCall>, conversation: &str, by: &str, me: Option<&str>) -> Option<Act> {
    let call = call.filter(|c| c.conversation_id == conversation)?;
    (call.state == CallState::Ringing && Some(by) == me).then_some(Act::Dismiss)
}

/// callDeclinedNotice: someone turned down the call this client places; nothing anywhere else.
pub fn declined_notice(call: Option<&ActiveCall>, conversation: &str, by: &str, me: Option<&str>, name: Option<&str>) -> Option<String> {
    let call = call?;
    if call.conversation_id != conversation || call.state != CallState::Calling || Some(by) == me {
        return None;
    }
    Some(match name {
        Some(name) => crate::i18n::tv("call_declined_by", &[("name", name.into())]),
        None => crate::i18n::t("call_declined_by_someone"),
    })
}

/// missedCallNotice: a call that came during another one this client shows.
pub fn missed_notice(call: Option<&ActiveCall>, conversation: &str, caller: &str) -> Option<String> {
    let call = call?;
    (call.conversation_id != conversation).then(|| crate::i18n::tv("call_missed_from", &[("name", caller.into())]))
}

/// callOngoingAction: one ringing here stops, and shows as a call going on.
pub fn ongoing_action(call: Option<&ActiveCall>, conversation: &str) -> Option<Act> {
    let call = call.filter(|c| c.conversation_id == conversation)?;
    (call.state == CallState::Ringing).then_some(Act::Dismiss)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnReady {
    End,
    Keep,
    Dismiss,
    Join,
}

/// callOnReady: a call READY doesn't list is over (unless this client sent its call on READY's own connection); one
/// ringing here that no longer rings goes; one this client places that someone answered joins, or after a long silence
/// stops calling.
pub fn on_ready(call: Option<&ActiveCall>, listed: &[ListedCall], silent_ms: u128, sent_on_this_connection: bool) -> Option<OnReady> {
    let call = call?;
    let Some(same) = listed.iter().find(|c| c.conversation_id == call.conversation_id) else {
        return Some(if sent_on_this_connection { OnReady::Keep } else { OnReady::End });
    };
    if call.state == CallState::Ringing && same.ringing == Some(false) {
        return Some(OnReady::Dismiss);
    }
    if call.state == CallState::Calling && same.answered == Some(true) && !sent_on_this_connection {
        return Some(if silent_ms > REJOIN_WINDOW_MS { OnReady::Dismiss } else { OnReady::Join });
    }
    None
}

/// REJOIN_WINDOW_MS (lib/resend.ts): after a longer silence, READY leaves voice rather than reopen the mic.
pub const REJOIN_WINDOW_MS: u128 = 3 * 60 * 1000;

/// callToRingOnReady: the first call READY says still rings the user.
pub fn to_ring_on_ready(listed: &[ListedCall]) -> Option<&ListedCall> {
    listed.iter().find(|c| c.ringing == Some(true))
}

/// ownCallsRingingOnReady: the user's own calls nobody has answered yet.
pub fn own_ringing_on_ready(listed: &[ListedCall], me: &str) -> Vec<String> {
    listed.iter().filter(|c| c.initiator_id == me && c.answered == Some(false)).map(|c| c.conversation_id.clone()).collect()
}

/// callingFromAnotherDevice: the user's own call there still rings the others, and this client doesn't show it.
pub fn calling_from_another_device(conversation: &str, own_ringing: &std::collections::HashSet<String>, call: Option<&ActiveCall>) -> bool {
    own_ringing.contains(conversation) && call.map(|c| c.conversation_id.as_str()) != Some(conversation)
}

/// offersJoin: a call going on there, which this client doesn't show.
pub fn offers_join(conversation: &str, ongoing: bool, call: Option<&ActiveCall>) -> bool {
    ongoing && call.map(|c| c.conversation_id.as_str()) != Some(conversation)
}

/// callRings: a call this client places rings; one coming in rings, unless in do not disturb.
pub fn rings(state: CallState, status: Option<u8>) -> bool {
    state == CallState::Calling || (state == CallState::Ringing && status != Some(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(state: CallState) -> ActiveCall {
        ActiveCall { conversation_id: "c".into(), initiator_id: "a".into(), initiator_name: "Ana".into(), initiator_avatar: None, state, member_ids: vec![], video: false }
    }

    #[test]
    fn an_answer_joins_the_call_placed_and_stops_one_ringing_that_the_user_answered() {
        assert_eq!(accepted_action(Some(&call(CallState::Calling)), "c", "b", Some("me")), Some(Act::Join));
        assert_eq!(accepted_action(Some(&call(CallState::Ringing)), "c", "me", Some("me")), Some(Act::Dismiss));
        assert_eq!(accepted_action(Some(&call(CallState::Ringing)), "c", "b", Some("me")), None);
        assert_eq!(accepted_action(Some(&call(CallState::Calling)), "other", "b", Some("me")), None);
        assert_eq!(accepted_action(None, "c", "b", Some("me")), None);
    }

    #[test]
    fn a_decline_is_said_only_on_the_device_placing_the_call() {
        assert!(declined_notice(Some(&call(CallState::Calling)), "c", "b", Some("me"), Some("Bob")).is_some());
        assert!(declined_notice(Some(&call(CallState::Calling)), "c", "me", Some("me"), Some("Bob")).is_none());
        assert!(declined_notice(Some(&call(CallState::Ringing)), "c", "b", Some("me"), Some("Bob")).is_none());
        assert_eq!(declined_action(Some(&call(CallState::Ringing)), "c", "me", Some("me")), Some(Act::Dismiss));
    }

    #[test]
    fn ready_ends_keeps_dismisses_or_joins() {
        let listed = |ringing: Option<bool>, answered: Option<bool>| vec![ListedCall { conversation_id: "c".into(), ringing, answered, ..Default::default() }];
        assert_eq!(on_ready(Some(&call(CallState::Connected)), &[], 0, false), Some(OnReady::End));
        assert_eq!(on_ready(Some(&call(CallState::Connected)), &[], 0, true), Some(OnReady::Keep));
        assert_eq!(on_ready(Some(&call(CallState::Ringing)), &listed(Some(false), None), 0, false), Some(OnReady::Dismiss));
        assert_eq!(on_ready(Some(&call(CallState::Calling)), &listed(None, Some(true)), 1000, false), Some(OnReady::Join));
        assert_eq!(on_ready(Some(&call(CallState::Calling)), &listed(None, Some(true)), REJOIN_WINDOW_MS + 1, false), Some(OnReady::Dismiss));
        assert_eq!(on_ready(Some(&call(CallState::Ringing)), &listed(None, None), 0, false), None);
    }

    #[test]
    fn calls_ring_unless_one_comes_in_during_do_not_disturb() {
        assert!(rings(CallState::Calling, Some(2)));
        assert!(rings(CallState::Ringing, Some(1)));
        assert!(!rings(CallState::Ringing, Some(2)));
        assert!(!rings(CallState::Connected, None));
    }

    #[test]
    fn join_is_offered_for_a_call_this_client_doesnt_show() {
        assert!(offers_join("c", true, None));
        assert!(!offers_join("c", true, Some(&call(CallState::Ringing))));
        assert!(!offers_join("c", false, None));
        let own: std::collections::HashSet<String> = ["c".to_string()].into();
        assert!(calling_from_another_device("c", &own, None));
        assert!(!calling_from_another_device("c", &own, Some(&call(CallState::Calling))));
    }
}
