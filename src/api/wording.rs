//! lib/api/error-wording.ts: the API's error texts in the app's words. The API's texts are Go's: lowercase, some in a
//! validator's or a decoder's own words, and they say "space", "user" and "conversation" where the app says Space,
//! person and chat. Only texts checked against the API are rewritten; any other keeps its words, with a capital first
//! letter.
//!   - "internal server error" gives way to what the app was doing;
//!   - a field the API's validator refused becomes a sentence about that field, and a body its decoder couldn't read
//!     gives way too;
//!   - "you don't have permission to …" is listed by what it refuses (PERMISSIONS);
//!   - the rest are listed text by text (KNOWN), and the texts that carry a value by pattern; an upload's failure by
//!     its cause (UPLOAD_CAUSES, FILE_TOO_LARGE).
use std::sync::LazyLock;

use regex::Regex;

use crate::i18n::{Arg, t, tv};

static INTERNAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^internal server error$").unwrap());
static PERMISSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^you don't have permission to ").unwrap());
/// go-playground/validator's line for one field: the struct's field, then the rule it broke.
static VALIDATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Key: '[^']*' Error:Field validation for '(\w+)' failed on the '(\w+)' tag").unwrap());
/// What encoding/json, strconv, io and mime say of a body they couldn't read: nothing a user can act on.
static DECODING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(json: |invalid character |unexpected end of JSON input$|unexpected EOF$|EOF$|strconv\.|parsing time |multipart: |mime: |http: )").unwrap()
});
/// An ID the API couldn't read, whichever handler says so. A user ID is the one the user types themselves.
static BAD_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^invalid (user|space|room|message|conversation|member|role|invite|bucket|target)(?:_id| id|Id)\b").unwrap()
});
/// The new group's member the user isn't friends with, named by ID.
static NOT_FRIENDS_WITH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^you must be friends with \S+$").unwrap());
/// An upload that failed, what it was, and why after the colon.
static UPLOAD_FAILED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^failed to upload (attachment|avatar|banner|icon): (.+)$").unwrap());
/// A file over the per-file limit where it goes, the user's or the bucket's, in bytes.
static FILE_TOO_LARGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^file is too large: (\d+) bytes, (your|the bucket's) limit is (\d+)$").unwrap());
/// An emoji's or a sticker's image over its size cap.
static IMAGE_OVER_KIB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^invalid image: (emoji|sticker) images can be (\d+) KiB at most$").unwrap());
/// A transfer's bucket that didn't take its probe, the target or the source, and why.
static BUCKET_UNREACHABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^storage bucket unreachable: the (target|source) (?:(refused) the credentials|(has no) such bucket|answered (\d+)|didn't answer)$").unwrap()
});
static CHANNELS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bchannels\b").unwrap());
static CHANNEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bchannel\b").unwrap());
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bspace\b").unwrap());
static CAMEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z0-9])([A-Z])").unwrap());

/// The API's texts a user can meet, in lower case, and the message that says each in the app's words.
static KNOWN: &[(&str, &str)] = &[
    ("invalid email or password", "error_wrong_credentials"),
    ("too many failed login attempts, try again later", "error_too_many_sign_in_attempts"),
    ("too many requests, try again later", "error_too_many_requests"),
    ("that username is taken", "error_username_taken"),
    ("email is already in use", "error_email_in_use"),
    ("email is already verified", "error_email_already_verified"),
    ("email isn't the address the link was sent to", "error_email_not_link_address"),
    ("invalid or expired token", "error_link_expired"),
    ("couldn't send the email, try again later", "error_email_not_sent"),
    ("user has no email set", "error_account_without_email"),
    ("password must not be empty", "error_password_empty"),
    ("password must be at least 8 characters long", "error_password_too_short"),
    ("password must be at most 72 characters long", "error_password_too_long"),
    ("this password is too common", "error_password_too_common"),
    ("email must be verified to access developer features", "error_developer_needs_verified_email"),
    ("username must not be empty", "error_username_empty"),
    ("email must be an address alone, without a name or angle brackets", "error_email_not_bare"),
    ("invalid password", "error_wrong_password"),
    ("too many password tries, try again later", "error_too_many_password_tries"),
    ("the account's places kept changing while it was being deleted: try again", "error_account_places_changing"),
    ("sign a leave statement for each of these groups with this session's device", "error_account_places_changing"),
    ("this device isn't on your device list", "error_device_not_set_up"),
    ("this session has no device", "error_device_not_set_up"),
    ("update duvet", "e2e_update"),
    ("username must be at most 32 characters", "error_username_too_long"),
    ("display name must be at most 32 characters", "error_display_name_too_long"),
    ("bio must be at most 190 characters", "error_bio_too_long"),
    ("avatar file too large (max 10mb)", "error_avatar_too_large"),
    ("banner file too large (max 10mb)", "error_banner_too_large"),
    ("image too large (max 10mb)", "error_image_too_large"),
    ("failed to read file", "error_file_unreadable"),
    ("failed to update profile", "error_profile_not_saved"),
    ("failed to fetch user", "error_account_not_loaded"),
    ("authentication required: no access token provided", "error_session_no_access_token"),
    ("authentication required: no session token provided", "error_session_no_session_token"),
    ("session expired", "error_session_expired"),
    ("user associated with this session no longer exists", "error_session_account_gone"),
    ("access token does not match session", "error_session_token_mismatch"),
    ("session invalid or expired", "error_session_invalid"),
    ("database error during authentication", "error_session_check_failed"),
    ("failed to retrieve user data", "error_session_account_not_loaded"),
    ("user not found", "error_person_not_found"),
    ("user_id is required", "error_user_id_missing"),
    ("name is required", "error_name_missing"),
    ("you are already friends with this user", "error_already_friends"),
    ("you must be friends with this user", "error_not_friends"),
    ("friend request already sent", "error_friend_request_already_sent"),
    ("friend request not found", "error_friend_request_gone"),
    ("you cannot send a friend request to yourself", "error_friend_request_to_self"),
    ("you are not the recipient of this friend request", "error_friend_request_not_to_you"),
    ("you are not a participant of this friend request", "error_friend_request_not_yours"),
    ("cannot send friend requests to bots", "error_friend_request_to_bot"),
    ("the specified user is not a bot", "error_not_a_bot"),
    ("conversation not found", "error_chat_not_found"),
    ("direct message not found", "error_direct_message_not_found"),
    ("you are not a member of this conversation", "error_not_in_chat"),
    ("user is already a member of this conversation", "error_already_in_group"),
    ("conversation member not found", "error_chat_member_not_found"),
    ("cannot add members to a direct message conversation", "error_direct_message_add_people"),
    ("direct messages can only have two members", "error_direct_message_two_people"),
    ("only the conversation owner can do this", "error_group_owner_only"),
    ("only group conversations can be renamed", "error_rename_groups_only"),
    ("cannot remove yourself", "error_remove_yourself"),
    ("cannot remove members from a dm", "error_direct_message_remove_people"),
    ("cannot create a dm with yourself", "error_direct_message_with_yourself"),
    ("user_ids is required for groups", "error_group_members_missing"),
    ("user_id is required for dms", "error_direct_message_recipient_missing"),
    ("space not found", "error_space_not_found"),
    ("you are already a member of this space", "error_already_space_member"),
    ("you are not a member of this space", "error_not_space_member"),
    ("you are banned from this space", "error_banned_from_space"),
    ("you cannot be in more than 100 spaces", "error_space_limit"),
    ("the owner cannot leave the space", "error_owner_cannot_leave"),
    ("only the space's owner can delete it", "error_space_delete_owner_only"),
    ("only the space's owner can transfer it", "error_space_transfer_owner_only"),
    ("the space's owner can't be kicked or banned", "error_owner_cannot_be_removed"),
    ("you can't kick or ban yourself: leave the space instead", "error_remove_yourself_from_space"),
    ("you can only kick or ban members whose highest role is below your highest role", "error_remove_higher_role"),
    ("you cannot manage a role higher than or equal to your highest role", "error_manage_higher_role"),
    ("you cannot grant or deny permissions you don't have", "error_permissions_not_yours"),
    ("overwrite target is not a role or member of this space", "error_overwrite_target_unknown"),
    ("invite link not found or has expired", "error_invite_gone"),
    ("this space already has 1000 invites that work; revoke some first", "error_invite_limit"),
    ("room not found or you're not a member of that space", "error_room_not_found"),
    ("no access to this room", "error_room_no_access"),
    ("replied message must be in the same room", "error_reply_other_room"),
    ("webhooks can only be created on text rooms", "error_webhook_text_rooms_only"),
    ("the person who used the interaction can no longer see its room", "error_interaction_room_hidden"),
    ("role not found", "error_role_not_found"),
    ("overwrite not found", "error_overwrite_not_found"),
    ("categories do not support permission overwrites", "error_category_overwrite"),
    ("parent_id must be a category of this space", "error_room_parent_not_category"),
    ("member not found", "error_member_not_found"),
    ("ban not found", "error_ban_not_found"),
    ("reason must be at most 512 characters", "error_ban_reason_too_long"),
    ("icon file too large (max 10mb)", "error_icon_too_large"),
    ("webhook not found", "error_webhook_not_found"),
    ("message not found", "error_message_not_found"),
    ("cannot edit someone else's message", "error_edit_not_yours"),
    ("referenced message not found", "error_reply_target_not_found"),
    ("forwarded message not found", "error_message_not_found"),
    ("this message is still being sent with this nonce: try again", "error_message_still_sending"),
    ("the message sent with this nonce has been deleted", "error_message_sent_then_deleted"),
    ("a value is longer than its field allows", "error_value_too_long"),
    ("text can't contain nul (u+0000) characters or invalid utf-8", "error_text_unstorable"),
    ("the request body is over 32 mib", "error_request_too_large"),
    ("attachment not found", "error_attachment_not_found"),
    ("failed to open file", "error_file_unopenable"),
    ("failed to fetch attachments", "error_attachments_not_loaded"),
    ("failed to get members", "error_reaction_people_not_loaded"),
    ("emoji not found", "error_emoji_not_found"),
    ("sticker not found", "error_sticker_not_found"),
    ("that sticker can't be sent here", "error_sticker_not_here"),
    ("search for some text or with a filter", "error_search_empty"),
    ("the search took too long, narrow it down", "error_search_timeout"),
    ("there are 250 pinned messages here already, unpin one first", "error_pin_limit"),
    ("a pin or call notice can't be pinned", "error_notice_not_pinnable"),
    ("a pin or call notice can't be edited", "error_notice_not_editable"),
    ("this bot is already a member of the space", "error_bot_already_in_space"),
    ("this bot is banned from this space", "error_bot_banned"),
    ("the application's bot is not in this space", "error_bot_not_in_space"),
    ("this bot is private — only team members can add it", "error_bot_private"),
    ("application not found", "error_application_not_found"),
    ("application already has a bot", "error_application_has_bot"),
    ("application has no bot", "error_application_without_bot"),
    ("failed to update bot profile", "error_bot_profile_not_saved"),
    ("you need an active storage bucket to upload bot images", "error_bot_images_need_bucket"),
    ("team not found", "error_team_not_found"),
    ("not a team member", "error_not_team_member"),
    ("not a team admin", "error_not_team_admin"),
    ("only the owner can edit the team", "error_team_edit_owner_only"),
    ("only the owner can delete the team", "error_team_delete_owner_only"),
    ("only the owner can transfer the team", "error_team_transfer_owner_only"),
    ("the new owner must verify their email first", "error_team_new_owner_unverified"),
    ("team member not found", "error_team_member_not_found"),
    ("the team's owner can't be removed", "error_team_owner_cannot_be_removed"),
    ("team invite not found", "error_team_invite_not_found"),
    ("cannot invite a bot to a team", "error_team_invite_bot"),
    ("the application did not respond", "error_interaction_no_response"),
    ("the application's response failed", "error_interaction_failed"),
    ("unknown command", "error_command_gone"),
    ("unknown modal", "error_modal_gone"),
    ("a space has no default storage", "error_space_no_default_storage"),
    ("this space does not have a storage bucket configured", "error_space_no_bucket"),
    ("bucket not found", "error_bucket_not_found"),
    ("bucket has files", "error_bucket_has_files"),
    ("bucket is in a transfer", "error_bucket_in_transfer"),
    ("bucket files are in use as images: change them first", "error_bucket_images_in_use"),
    ("invalid bucket", "error_bucket_invalid"),
    ("invalid storage configuration: the endpoint must be an https url, without user info, query or fragment", "error_bucket_endpoint_not_https"),
    ("invalid storage configuration: the endpoint must be on port 443", "error_bucket_endpoint_port"),
    ("invalid storage configuration: the bucket refused these credentials", "error_bucket_credentials_refused"),
    ("invalid storage configuration: no such bucket at this endpoint", "error_bucket_not_at_endpoint"),
    ("invalid storage configuration: could not reach the bucket at this endpoint", "error_bucket_endpoint_unreachable"),
    ("max_bytes must be a non-zero positive number", "error_bucket_max_bytes_invalid"),
    ("max_bytes is below what the bucket holds: move or delete files first", "error_bucket_max_below_usage"),
    ("upload_limit_bytes must be a non-zero positive number", "error_upload_limit_invalid"),
    ("failed to fetch buckets", "error_buckets_not_loaded"),
    ("failed to activate bucket", "error_bucket_not_activated"),
    ("failed to deactivate bucket", "error_bucket_not_deactivated"),
    ("failed to fetch storage status", "error_storage_status_not_loaded"),
    ("failed to delete attachments", "error_attachments_not_deleted"),
    ("transfer not found", "error_transfer_not_found"),
    ("a transfer is already running", "error_transfer_running"),
    ("the transfer has ended", "error_transfer_ended"),
    ("a bucket of the transfer changed while it began, try again", "error_transfer_bucket_changed"),
    ("source and target must differ", "error_transfer_same_storage"),
    ("keep_source needs a bucket as the source", "error_transfer_keep_source_needs_bucket"),
    ("source and target are \"default\" or a bucket id", "error_transfer_storage_invalid"),
    ("not enough room in the target", "error_transfer_no_room"),
];

/// What an upload's failure says after its colon, and the message that says the whole sentence (a select on `what`).
static UPLOAD_CAUSES: &[(&str, &str)] = &[
    ("not enough storage space for this file", "error_upload_failed_storage_full"),
    ("the storage bucket was pointed elsewhere during the upload, try again", "error_upload_failed_bucket_moved"),
    ("the storage bucket was removed during the upload, try again", "error_upload_failed_bucket_removed"),
    ("the upload took too long and its file wasn't kept, try again", "error_upload_failed_too_slow"),
    ("the file's storage failed", "error_upload_failed_storage_error"),
    ("the file's storage didn't answer in time", "error_upload_failed_storage_no_answer"),
];

/// What "you don't have permission to …" says the user may not do, in lower case, and the message for the sentence.
static PERMISSIONS: &[(&str, &str)] = &[
    ("view this room", "error_no_permission_view_room"),
    // A forward's original (#375), whose room the user lost: gone, as far as they can tell.
    ("view the forwarded message", "error_message_not_found"),
    ("send messages in this room", "error_no_permission_send"),
    ("pin messages in this room", "error_no_permission_pin"),
    ("delete this message", "error_no_permission_delete_message"),
    ("manage rooms", "error_no_permission_manage_rooms"),
    ("manage roles", "error_no_permission_manage_roles"),
    ("manage permissions for this room", "error_no_permission_manage_room_permissions"),
    ("manage this space", "error_no_permission_manage_space"),
    ("manage space emojis", "error_no_permission_manage_emojis"),
    ("manage space stickers", "error_no_permission_manage_stickers"),
    ("manage space attachments", "error_no_permission_manage_attachments"),
    ("manage storage buckets for this space", "error_no_permission_manage_buckets"),
    ("manage webhooks in this space", "error_no_permission_manage_webhooks"),
    ("manage bots in this space", "error_no_permission_manage_bots"),
    ("manage invite links for this space", "error_no_permission_manage_invites"),
    ("create invite links for this space", "error_no_permission_create_invites"),
    ("kick members", "error_no_permission_kick"),
    ("ban members", "error_no_permission_ban"),
];

/// The fields the API's validator can name, by their struct names, and the message that is each one's name.
static FIELDS: &[(&str, &str)] = &[
    ("AccessKeyID", "error_field_access_key_id"),
    ("After", "error_field_after"),
    ("AuthorIDs", "error_field_author_ids"),
    ("Before", "error_field_before"),
    ("BucketName", "error_field_bucket_name"),
    ("Content", "error_field_content"),
    ("Cursor", "error_field_cursor"),
    ("DefaultNotifications", "error_field_default_notifications"),
    ("Email", "error_field_email"),
    ("EmojiName", "error_field_emoji_name"),
    ("Endpoint", "error_field_endpoint"),
    ("FID", "error_field_fid"),
    ("Has", "error_field_has"),
    ("Level", "error_field_level"),
    ("Limit", "error_field_limit"),
    ("MaxAge", "error_field_max_age"),
    ("Mentions", "error_field_mentions"),
    ("MessageID", "error_field_message_id"),
    ("Name", "error_field_name"),
    ("Nonce", "error_field_nonce"),
    ("Password", "error_field_password"),
    ("Query", "error_field_query"),
    ("RoomIDs", "error_field_room_ids"),
    ("SecretAccessKey", "error_field_secret_access_key"),
    ("Source", "error_field_source"),
    ("StartedAt", "error_field_started_at"),
    ("Status", "error_field_status"),
    ("Target", "error_field_target"),
    ("TargetID", "error_field_target_id"),
    ("TargetType", "error_field_target_type"),
    ("Token", "error_field_token"),
    ("Type", "error_field_type"),
    ("UserID", "error_field_user_id"),
    ("Username", "error_field_username"),
];

fn find(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// A struct field's name as words: "Email" is "email", "BucketName" "bucket name", "UserID" "user ID".
fn field_words(field: &str) -> String {
    CAMEL
        .replace_all(field, "$1 $2")
        .split(' ')
        .map(|w| if matches!(w, "ID" | "IDs" | "FID" | "URL" | "IP" | "OS") { w.to_string() } else { w.to_lowercase() })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A field's name in the app's language, or in the API's words for one the app doesn't know.
fn field_name(field: &str) -> String {
    find(FIELDS, field).map(t).unwrap_or_else(|| field_words(field))
}

fn capital(text: &str) -> String {
    let mut c = text.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A sentence about one field: its case in the rule's select is the field's key without `error_field_`, and a field the
/// select has no case for says its name in the other case.
fn about_field(key: &str, field: &str) -> String {
    let case = find(FIELDS, field).map(|k| k.trim_start_matches("error_field_").to_string()).unwrap_or_else(|| "other".into());
    capital(&tv(key, &[("field", Arg::Text(case)), ("name", Arg::Text(field_name(field)))]))
}

/// Fields' names joined as a list, as the locale lists them; in English as the app always has: "a, b and c".
fn listed(names: &[String]) -> String {
    if crate::i18n::locale() != "en" {
        return crate::i18n::format_conjunction(names);
    }
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The fields that are the user's own, in the order the sign-up form has them.
const OWN: [&str; 3] = ["username", "email", "password"];

/// What the validator refused, as a sentence: the fields that are missing, together, else the first field's fault.
fn validation_words(refused: &[(String, String)]) -> String {
    let mut missing: Vec<&str> = vec![];
    for (field, rule) in refused {
        if rule == "required" && !missing.contains(&field.as_str()) {
            missing.push(field);
        }
    }
    if !missing.is_empty() {
        let words: Vec<String> = missing.iter().map(|f| field_words(f)).collect();
        if words.iter().all(|w| OWN.contains(&w.as_str())) {
            let fields = OWN.iter().filter(|f| words.iter().any(|w| w == *f)).copied().collect::<Vec<_>>().join("_");
            return tv("error_validation_enter_own", &[("fields", Arg::Text(fields))]);
        }
        if missing.len() == 1 {
            return about_field("error_validation_required_one", missing[0]);
        }
        let names: Vec<String> = missing.iter().map(|f| field_name(f)).collect();
        return capital(&tv("error_validation_required", &[("fields", Arg::Text(listed(&names)))]));
    }
    let (field, rule) = &refused[0];
    match rule.as_str() {
        "max" => about_field("error_validation_too_long", field),
        "min" => about_field("error_validation_too_short", field),
        "email" => t("error_validation_email"),
        "uuid" => about_field("error_validation_invalid_id", field),
        _ => about_field("error_validation_invalid", field),
    }
}

fn or_else(fallback: &str, key: &str) -> String {
    if fallback.is_empty() { t(key) } else { fallback.to_string() }
}

/// inAppWords: an API error's text in the app's words. One that tells the user nothing gives way to the caller's own
/// message (`fallback`) when there is one; any other comes back in the API's words, with a capital first letter.
pub fn in_app_words(text: &str, fallback: &str) -> String {
    let trimmed = text.trim();
    if INTERNAL.is_match(trimmed) {
        return or_else(fallback, "error_internal");
    }
    let refused: Vec<(String, String)> = VALIDATION.captures_iter(trimmed).map(|c| (c[1].to_string(), c[2].to_string())).collect();
    if !refused.is_empty() {
        return validation_words(&refused);
    }
    if DECODING.is_match(trimmed) {
        return or_else(fallback, "error_unreadable_request");
    }
    if PERMISSION.is_match(trimmed) {
        let what = PERMISSION.replace(trimmed, "").to_lowercase();
        let what = CHANNEL.replace_all(&CHANNELS.replace_all(&what, "rooms"), "room").into_owned();
        if let Some(key) = find(PERMISSIONS, &what) {
            return t(key);
        }
        // One the app doesn't know yet keeps the API's words, but for room and Space.
        let out = capital(trimmed);
        let out = CHANNEL.replace_all(&CHANNELS.replace_all(&out, "rooms"), "room").into_owned();
        return SPACE.replace_all(&out, "Space").into_owned();
    }
    if let Some(key) = find(KNOWN, &trimmed.to_lowercase()) {
        return t(key);
    }
    // An upload's failure whose cause the app knows: the whole sentence, with what was uploaded.
    if let Some(upload) = UPLOAD_FAILED.captures(trimmed) {
        let what = upload[1].to_lowercase();
        let cause = upload[2].to_lowercase();
        if let Some(key) = find(UPLOAD_CAUSES, &cause) {
            return tv(key, &[("what", Arg::Text(what))]);
        }
        if let Some(over) = FILE_TOO_LARGE.captures(&cause) {
            let num = |s: &str| Arg::Num(s.parse::<f64>().unwrap_or(0.));
            let whose = if &over[2] == "your" { "yours" } else { "bucket" };
            return tv(
                "error_upload_failed_file_too_large",
                &[("what", Arg::Text(what)), ("whose", whose.into()), ("size", num(&over[1])), ("limit", num(&over[3]))],
            );
        }
    }
    if let Some(heavy) = IMAGE_OVER_KIB.captures(trimmed) {
        let kib = heavy[2].parse::<f64>().unwrap_or(0.);
        return tv("error_image_over_kib", &[("kind", Arg::Text(heavy[1].to_lowercase())), ("kib", Arg::Num(kib))]);
    }
    if let Some(u) = BUCKET_UNREACHABLE.captures(trimmed) {
        let why = if u.get(2).is_some() {
            "refused"
        } else if u.get(3).is_some() {
            "missing"
        } else if u.get(4).is_some() {
            "status"
        } else {
            "other"
        };
        // An HTTP status: a code, not a quantity.
        let status = u.get(4).map(|m| m.as_str().to_string()).unwrap_or_default();
        return tv(
            "error_bucket_unreachable",
            &[("side", Arg::Text(u[1].to_lowercase())), ("why", why.into()), ("status", Arg::Text(status))],
        );
    }
    if NOT_FRIENDS_WITH.is_match(trimmed) {
        return t("error_not_friends_with_everyone");
    }
    if let Some(bad) = BAD_ID.captures(trimmed) {
        return if bad[1].eq_ignore_ascii_case("user") { t("error_invalid_user_id") } else { or_else(fallback, "error_invalid_id") };
    }
    // A text the app doesn't know keeps the API's words, but starts as every sentence on screen does.
    capital(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validation(fields: &[(&str, &str, &str)]) -> String {
        fields
            .iter()
            .map(|(s, f, r)| format!("Key: '{s}.{f}' Error:Field validation for '{f}' failed on the '{r}' tag"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// error-wording.test.ts's tables (KNOWN, IN_APP_WORDS, AS_THE_API_SAYS, UPLOADS, OVER_LIMIT, WITH_A_VALUE,
    /// PERMISSIONS), each text as the API sends it and as the app shows it, in English.
    #[test]
    fn the_sources_tables_read_as_the_source_shows_them() {
        let pairs: Vec<(String, String)> = serde_json::from_str(include_str!("testdata/error-wording.json")).unwrap();
        assert!(pairs.len() > 150);
        for (api, app) in pairs {
            assert_eq!(in_app_words(&api, "Failed"), app, "{api}");
        }
    }

    #[test]
    fn every_message_the_tables_name_is_in_english() {
        let en: std::collections::HashMap<String, String> = serde_json::from_str(include_str!("../../assets/messages/en.json")).unwrap();
        for (_, key) in KNOWN.iter().chain(UPLOAD_CAUSES).chain(PERMISSIONS).chain(FIELDS) {
            assert!(en.contains_key(*key), "{key}");
        }
    }

    #[test]
    fn permissions_say_room_and_space() {
        assert_eq!(in_app_words("You don't have permission to manage Channels", ""), "You don't have permission to manage rooms");
        assert_eq!(
            in_app_words("you don't have permission to archive this channel in this space", ""),
            "You don't have permission to archive this room in this Space"
        );
    }

    #[test]
    fn an_internal_error_gives_way() {
        assert_eq!(in_app_words("internal server error", "Failed to delete room"), "Failed to delete room");
        assert_eq!(in_app_words("Internal Server Error", "Couldn't load your calls"), "Couldn't load your calls");
        assert_eq!(in_app_words("internal server error", ""), "Something went wrong on Duvet's side");
    }

    #[test]
    fn however_the_api_cases_it() {
        assert_eq!(in_app_words("You are already a member of this space", ""), "You're already a member of this Space");
        assert_eq!(in_app_words("MESSAGE NOT FOUND", ""), "Message not found");
        // A forward's original (#375), deleted, or in a room the user lost: they're told the same.
        assert_eq!(in_app_words("forwarded message not found", ""), "Message not found");
        assert_eq!(in_app_words("you don't have permission to view the forwarded message", ""), "Message not found");
        assert_eq!(in_app_words("Failed to upload Avatar: The file's storage failed", ""), "Failed to upload avatar: the file's storage failed");
        assert_eq!(
            in_app_words("failed to upload attachment: the disk caught fire", "Failed"),
            "Failed to upload attachment: the disk caught fire"
        );
        assert_eq!(in_app_words("this password is too common", ""), "This password is too common. Pick another one.");
    }

    #[test]
    fn a_field_the_validator_refused_is_a_plain_sentence() {
        let log_in = validation(&[("AuthLogInPayload", "Email", "required"), ("AuthLogInPayload", "Password", "required")]);
        assert_eq!(in_app_words(&log_in, "Failed to log in"), "Enter your email and password");
        assert_eq!(in_app_words(&validation(&[("AuthLogInPayload", "Email", "required")]), ""), "Enter your email");
        let all = validation(&[("S", "Username", "required"), ("S", "Email", "required"), ("S", "Password", "required")]);
        assert_eq!(in_app_words(&all, ""), "Enter your username, email and password");
        assert_eq!(in_app_words(&validation(&[("CreateWebhookPayload", "Username", "required")]), ""), "Enter your username");
        assert_eq!(in_app_words(&validation(&[("CreateSpacePayload", "Name", "required")]), ""), "Name is required");
        let bucket = validation(&[("BucketPayload", "BucketName", "required"), ("BucketPayload", "AccessKeyID", "required")]);
        assert_eq!(in_app_words(&bucket, ""), "Bucket name and access key ID are required");
        assert_eq!(in_app_words(&validation(&[("S", "Username", "max")]), ""), "Username is too long");
        assert_eq!(in_app_words(&validation(&[("SearchQuery", "Limit", "min")]), ""), "Limit is too short");
        assert_eq!(in_app_words(&validation(&[("SearchQuery", "After", "uuid")]), ""), "After isn't a valid ID");
        assert_eq!(in_app_words(&validation(&[("StatusPayload", "Status", "oneof")]), ""), "Status isn't valid");
        assert_eq!(in_app_words(&validation(&[("BucketPayload", "SecretAccessKey", "max")]), ""), "Secret access key is too long");
        assert_eq!(in_app_words(&validation(&[("InvitePayload", "MaxAge", "max")]), ""), "Max age is too long");
        assert_eq!(in_app_words(&validation(&[("P", "MessageID", "uuid")]), ""), "Message ID isn't a valid ID");
        assert_eq!(in_app_words(&validation(&[("P", "ThemeURL", "max")]), ""), "Theme URL is too long");
        assert_eq!(in_app_words(&validation(&[("P", "ThemeURL", "required")]), ""), "Theme URL is required");
        let three = validation(&[("B", "Name", "required"), ("B", "Endpoint", "required"), ("B", "BucketName", "required")]);
        assert_eq!(in_app_words(&three, ""), "Name, endpoint and bucket name are required");
        let two = validation(&[("B", "Name", "required"), ("B", "Endpoint", "required")]);
        assert_eq!(in_app_words(&two, ""), "Name and endpoint are required");
    }

    #[test]
    fn a_body_or_an_id_it_couldnt_read_gives_way() {
        for text in [
            "json: cannot unmarshal number into Go struct field AuthLogInPayload.email of type string",
            "invalid character 'x' looking for beginning of value",
            "unexpected end of JSON input",
            "EOF",
            "strconv.ParseInt: parsing \"x\": invalid syntax",
        ] {
            assert_eq!(in_app_words(text, "Failed to save"), "Failed to save", "{text}");
            assert_eq!(in_app_words(text, ""), "That didn't go through. Try again.", "{text}");
        }
        assert_eq!(in_app_words("invalid space id", "Failed to join"), "Failed to join");
        assert_eq!(in_app_words("invalid room id", ""), "That ID isn't valid");
        assert_eq!(in_app_words("invalid user id", "Couldn't send the request"), "That isn't a valid user ID");
    }

    #[test]
    fn any_other_text_keeps_its_words_with_a_capital() {
        for (text, shown) in [
            ("poll not found", "Poll not found"),
            ("you are being rate limited", "You are being rate limited"),
            ("this channel is archived", "This channel is archived"),
            ("min_bytes must be a non-zero positive number", "Min_bytes must be a non-zero positive number"),
            ("2 files are still uploading", "2 files are still uploading"),
            ("invalid image: emoji images must be PNG, GIF, JPEG or WebP", "Invalid image: emoji images must be PNG, GIF, JPEG or WebP"),
            ("invalid image: sticker images can be 1024x1024 pixels at most", "Invalid image: sticker images can be 1024x1024 pixels at most"),
            ("  poll not found ", "Poll not found"),
            ("constructor", "Constructor"),
            ("", ""),
        ] {
            assert_eq!(in_app_words(text, "Failed"), shown, "{text}");
        }
    }
}
