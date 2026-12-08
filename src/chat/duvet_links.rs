//! Duvet's own links (lib/urls.ts's cardLink, parseDuvetLink and duvetLinkUrl, and lib/markdown.ts's duvetLinksIn):
//! the links on duvet.chat that the API leaves without a preview, as the clients draw them instead: in a message's text,
//! as MessageText takes their clicks (markdown.rs), and as cards under it (duvet_cards.rs). The port is the packaged
//! app, whose views:// origin has no web host: duvet.chat's are its only own.
use std::sync::LazyLock;

use regex::Regex;

use crate::chat::context_menus::MessageLink;
use crate::common::{DUVET_DOMAIN, is_uuid};

/// DUVET_HOST: DUVET_DOMAIN's host.
const DUVET_HOST: &str = "duvet.chat";

/// What one of Duvet's own links names, which a message shows as a card: a Space's invite by its code, a bot's by its
/// user's ID, or a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DuvetLink {
    Invite(String),
    Bot(String),
    Message(MessageLink),
}

/// cardLink: a link in a message's text as the mobile app reads it before it draws a card, and the API before it leaves
/// out the preview of one of Duvet's own links (mobileLink): up to a space or one of <>()[]"', and without the .,;:!? at
/// its end. So a link that ends a sentence, or sits in brackets, gets its card. It's always the start of raw.
pub fn card_link(raw: &str) -> &str {
    let end = raw.find(|c: char| c.is_whitespace() || "<>()[]\"'".contains(c)).unwrap_or(raw.len());
    raw[..end].trim_end_matches(['.', ',', ';', ':', '!', '?'])
}

/// parseDuvetLink: what a link (read as card_link reads it) names when it's one of Duvet's own, read as the API reads it:
/// http or https; on duvet.chat, in any case and with any port; its path decoded, without the slashes at its ends; its
/// query and fragment ignored but an invite's code and bot. Nothing otherwise.
/// - A Space's invite: /invite?code=<code> or /invite/<code>. A code holds no / ? # or \, as the mobile app has it.
/// - A bot's: /invite?bot=<id> or /invite.html?bot=<id>. A link that names both a bot and a code is the bot's, as the
///   app's invite page and the mobile app take it, so its card shows what the link opens.
/// - A message: /channels/<space>/<room>/<message> or /conversations/<conversation>/<message>.
///
/// IDs go into API paths, so they're UUIDs.
pub fn parse_duvet_link(url: &str) -> Option<DuvetLink> {
    // The API takes a link from its "http://" or "https://", as written (mobileLink).
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    // Not a URL, or a path with a bad escape, which the API's url.Parse refuses too.
    let parsed = gpui_http_client::Url::parse(url).ok()?;
    let path = crate::ui::clipboard_image::percent_decode(parsed.path())?;
    if parsed.host_str() != Some(DUVET_HOST) {
        return None;
    }
    let mut parts = path.trim_matches('/').split('/');
    let page = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    let query = |key: &str| parsed.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned());
    if rest.is_empty() && (page == "invite" || page == "invite.html") {
        if let Some(bot) = query("bot").filter(|b| is_uuid(b)) {
            return Some(DuvetLink::Bot(bot));
        }
        // No client draws a card for invite.html?code=.
        return if page == "invite" { invite_code(query("code")) } else { None };
    }
    if page == "invite" {
        return match rest.as_slice() {
            [code] => invite_code(Some(code.to_string())),
            _ => None,
        };
    }
    if !rest.iter().all(|id| is_uuid(id)) {
        return None;
    }
    match (page, rest.as_slice()) {
        ("channels", [space, room, message]) => Some(DuvetLink::Message(MessageLink { space: space.to_string(), room: room.to_string(), message: message.to_string(), conversation: None })),
        ("conversations", [conversation, message]) => Some(DuvetLink::Message(MessageLink { message: message.to_string(), conversation: Some(conversation.to_string()), ..Default::default() })),
        _ => None,
    }
}

/// inviteCode: a Space's invite by its code, unless it's empty or holds a / ? # or \ (the mobile app's rule).
fn invite_code(code: Option<String>) -> Option<DuvetLink> {
    code.filter(|c| !c.is_empty() && !c.contains(['/', '?', '#', '\\'])).map(DuvetLink::Invite)
}

/// duvetLinkUrl: one of Duvet's own links on duvet.chat, as a Copy link gives it: what parse_duvet_link reads back.
pub fn duvet_link_url(link: &DuvetLink) -> String {
    match link {
        DuvetLink::Invite(code) => format!("{DUVET_DOMAIN}/invite?code={}", crate::shell::invite::urlencoding(code)),
        DuvetLink::Bot(bot) => format!("{DUVET_DOMAIN}/invite?bot={bot}"),
        DuvetLink::Message(m) => crate::chat::context_menus::message_link_url(m),
    }
}

/// duvetLinksIn: the cards a message's text shows for Duvet's own links, in its order. Its links are found as the API
/// finds the ones it leaves without a preview: each up to a space or one of <>()[]"', so one glued after another link by
/// a < or a ) has its card, as it has its button in the text; each read as card_link reads it.
/// shortcut: the source then cuts the markers of emphasis that end the text's own link from there (linkSpans); the
/// port's text keeps them in its link, so the card reads the link as the text does. Cut them here once the text does.
pub fn duvet_links_in(content: &str) -> Vec<DuvetLink> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:https?|duvet)://[^\s<>()\[\]"']+"#).unwrap());
    LINK.find_iter(content).filter_map(|m| parse_duvet_link(card_link(m.as_str()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: &str = "01920000-0000-7000-8000-00000000000a";
    const ROOM: &str = "01920000-0000-7000-8000-00000000000b";
    const MESSAGE: &str = "01920000-0000-7000-8000-00000000000c";
    const BOT: &str = "01920000-0000-7000-8000-0000000000b0";

    fn invite(code: &str) -> Option<DuvetLink> {
        Some(DuvetLink::Invite(code.into()))
    }

    fn room_message() -> Option<DuvetLink> {
        Some(DuvetLink::Message(MessageLink { space: SPACE.into(), room: ROOM.into(), message: MESSAGE.into(), conversation: None }))
    }

    fn conversation_message() -> Option<DuvetLink> {
        Some(DuvetLink::Message(MessageLink { message: MESSAGE.into(), conversation: Some(ROOM.into()), ..Default::default() }))
    }

    // lib/urls.test.ts's parseDuvetLink: each of Duvet's own links, on duvet.chat in any case and with any port, http
    // or https, its path's slashes at its ends and its query and fragment aside.
    #[test]
    fn duvets_own_links_name_an_invite_a_bot_or_a_message() {
        assert_eq!(parse_duvet_link("https://duvet.chat/invite?code=abc"), invite("abc"));
        assert_eq!(parse_duvet_link("https://duvet.chat/invite/abc"), invite("abc"));
        assert_eq!(parse_duvet_link("http://DUVET.Chat:8443/invite/abc/"), invite("abc"));
        assert_eq!(parse_duvet_link("https://duvet.chat/invite/abc?utm=x#top"), invite("abc"));
        assert_eq!(parse_duvet_link("https://duvet.chat/invite?ref=x&code=abc#top"), invite("abc"));
        // The query's code is decoded as a form's (a + is a space), and the path's as decodeURIComponent decodes it.
        assert_eq!(parse_duvet_link("https://duvet.chat/invite?code=a+b%26c"), invite("a b&c"));
        assert_eq!(parse_duvet_link("https://duvet.chat/invite/caf%C3%A9"), invite("café"));
        // A bot's, by /invite or /invite.html; a bot beats a code, and one that isn't a UUID is no bot.
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/invite?bot={BOT}")), Some(DuvetLink::Bot(BOT.into())));
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/invite.html?bot={BOT}")), Some(DuvetLink::Bot(BOT.into())));
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/invite?code=abc&bot={BOT}")), Some(DuvetLink::Bot(BOT.into())));
        assert_eq!(parse_duvet_link("https://duvet.chat/invite?bot=nope&code=abc"), invite("abc"));
        // A message: a room's, in its Space, or a conversation's.
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/channels/{SPACE}/{ROOM}/{MESSAGE}")), room_message());
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/conversations/{ROOM}/{MESSAGE}/")), conversation_message());
    }

    // What isn't one of Duvet's own links, or names nothing a card can show, is nothing.
    #[test]
    fn anything_else_is_nothing() {
        for url in [
            // Another host, or duvet.chat's name in another's.
            "https://discord.com/invite/abc",
            "https://www.duvet.chat/invite/abc",
            "https://duvet.chat.evil.example/invite/abc",
            // Another scheme, or none.
            "duvet://invite/abc",
            "ftp://duvet.chat/invite/abc",
            "duvet.chat/invite/abc",
            // Not a URL, or a path with an escape that doesn't decode.
            "https://",
            "https://duvet.chat:99999/invite/abc",
            "https://duvet.chat/invite/%zz",
            "https://duvet.chat/invite/%E0%A4%A",
            // No code, an empty one, or one with a / ? # or \.
            "https://duvet.chat/invite",
            "https://duvet.chat/invite?code=",
            "https://duvet.chat/invite?code=a%2Fb",
            "https://duvet.chat/invite?code=a%3Fb",
            "https://duvet.chat/invite?code=a%23b",
            "https://duvet.chat/invite/a%5Cb",
            "https://duvet.chat/invite/a%2Fb",
            "https://duvet.chat/invite/abc/def",
            // No client draws a card for invite.html?code=.
            "https://duvet.chat/invite.html?code=abc",
            "https://duvet.chat/invite.html/abc",
            // A message's IDs are UUIDs, as many as its kind takes.
            "https://duvet.chat/channels/a/b/c",
            "https://duvet.chat/",
            "https://duvet.chat/somewhere/else",
        ] {
            assert_eq!(parse_duvet_link(url), None, "{url}");
        }
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/channels/{SPACE}/{ROOM}")), None);
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/channels/{SPACE}/{ROOM}/{MESSAGE}/{MESSAGE}")), None);
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/conversations/{ROOM}/{MESSAGE}/{MESSAGE}")), None);
        assert_eq!(parse_duvet_link(&format!("https://duvet.chat/conversations/{ROOM}/not-a-message")), None);
    }

    // cardLink: up to a space or one of <>()[]"', without the .,;:!? at its end.
    #[test]
    fn a_card_reads_its_link_as_the_api_does() {
        assert_eq!(card_link("https://duvet.chat/invite/abc"), "https://duvet.chat/invite/abc");
        assert_eq!(card_link("https://duvet.chat/invite/abc)."), "https://duvet.chat/invite/abc");
        assert_eq!(card_link(&format!("https://duvet.chat/invite?bot={BOT}.")), format!("https://duvet.chat/invite?bot={BOT}"));
        assert_eq!(card_link("https://duvet.chat/invite/abc...!? and more"), "https://duvet.chat/invite/abc");
        for stop in ['<', '>', '(', ')', '[', ']', '"', '\'', ' ', '\n'] {
            assert_eq!(card_link(&format!("https://duvet.chat/invite/abc{stop}x")), "https://duvet.chat/invite/abc", "{stop:?}");
        }
    }

    // duvetLinksIn: a text's cards in its order, each link up to a space or one of <>()[]"', so one in brackets, one
    // that ends a sentence and one glued after another link each get theirs; a duvet:// link names nothing.
    #[test]
    fn a_texts_cards_are_its_own_links_in_its_order() {
        let text = format!(
            "see (https://duvet.chat/invite/abc), https://a.example/x<https://duvet.chat/invite?bot={BOT}. and https://duvet.chat/channels/{SPACE}/{ROOM}/{MESSAGE}! duvet://https://duvet.chat/invite/xyz https://duvet.chat/conversations/{ROOM}/{MESSAGE}"
        );
        assert_eq!(duvet_links_in(&text), [invite("abc"), Some(DuvetLink::Bot(BOT.into())), room_message(), conversation_message()].into_iter().flatten().collect::<Vec<_>>());
        assert!(duvet_links_in("https://a.example/invite/abc and https://duvet.chat/invite.html?code=abc").is_empty());
    }

    // duvetLinkUrl: what a Copy link gives, which reads back as the link.
    #[test]
    fn a_links_url_reads_back_as_the_link() {
        let links = [DuvetLink::Invite("a b&c/?#é".into()), DuvetLink::Invite("abc".into()), DuvetLink::Bot(BOT.into()), room_message().unwrap(), conversation_message().unwrap()];
        assert_eq!(duvet_link_url(&links[1]), "https://duvet.chat/invite?code=abc");
        assert_eq!(duvet_link_url(&links[2]), format!("https://duvet.chat/invite?bot={BOT}"));
        assert_eq!(duvet_link_url(&links[3]), format!("https://duvet.chat/channels/{SPACE}/{ROOM}/{MESSAGE}"));
        assert_eq!(duvet_link_url(&links[4]), format!("https://duvet.chat/conversations/{ROOM}/{MESSAGE}"));
        // A code with a / ? or # is no card's, but its link reads back all the same.
        let code = duvet_link_url(&links[0]);
        let parsed = gpui_http_client::Url::parse(&code).unwrap();
        assert_eq!(parsed.query_pairs().find(|(k, _)| k == "code").map(|(_, v)| v.into_owned()).as_deref(), Some("a b&c/?#é"));
        for link in &links[1..] {
            assert_eq!(parse_duvet_link(&duvet_link_url(link)).as_ref(), Some(link));
        }
    }
}
