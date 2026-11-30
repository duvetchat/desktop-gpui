//! The system's notifications on Windows (src/bun/toasts.ts, notification-setup.ts, notification-links.ts): a toast for a
//! message that notifies while Duvet hasn't the focus, under Duvet's own sender (its AUMID, registered with its name and
//! icon in the user's hive), with the author's photo, the text and the chat as its header. A click opens the message
//! through the `duvet://open/?…` link, whose handler, also registered there, is the app itself: a second start hands
//! the link to the running one over its pipe and ends. macOS and Linux have no system notification: Duvet's notice
//! shows there, as in the source.

/// A message a toast opens: a room's with its Space, or a conversation's; its message, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub space: String,
    pub room: String,
    pub conversation: Option<String>,
    pub message: Option<String>,
}

pub const SCHEME: &str = "duvet";
#[cfg_attr(not(windows), allow(dead_code))]
pub const AUMID: &str = "com.duvet.desktop";
#[cfg_attr(not(windows), allow(dead_code))]
pub const DISPLAY_NAME: &str = "Duvet";
/// The pipe a second start hands its link to.
#[cfg_attr(not(windows), allow(dead_code))]
pub const PIPE: &str = "duvet-open";

fn query_escape(s: &str) -> String {
    s.chars().flat_map(|c| if c.is_ascii_alphanumeric() || "-_.~".contains(c) { vec![c.to_string()] } else { c.to_string().bytes().map(|b| format!("%{b:02X}")).collect() }).collect()
}

/// openUrl: the link a toast opens, `duvet://open/?…`.
pub fn open_url(link: &Link) -> String {
    let mut q = match &link.conversation {
        Some(c) => format!("conversation={}", query_escape(c)),
        None => format!("space={}&room={}", query_escape(&link.space), query_escape(&link.room)),
    };
    if let Some(m) = &link.message {
        q.push_str(&format!("&message={}", query_escape(m)));
    }
    format!("{SCHEME}://open/?{q}")
}

/// parseOpenUrl: the message a link opens, or None. Any process can hand one to the app, so only the scheme's own open
/// link counts, with or without the slash Windows adds, and only with UUIDs: a room's with its Space, or a
/// conversation's, and a message or none.
pub fn parse_open_url(url: &str) -> Option<Link> {
    let rest = url.strip_prefix(&format!("{SCHEME}://open"))?;
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let query = if rest.is_empty() { "" } else { rest.strip_prefix('?')? };
    let mut space = None;
    let mut room = None;
    let mut conversation = None;
    let mut message = None;
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = v.to_string();
        match k {
            "space" => space = Some(v),
            "room" => room = Some(v),
            "conversation" => conversation = Some(v),
            "message" => message = Some(v),
            _ => {}
        }
    }
    if message.as_deref().is_some_and(|m| !crate::common::is_uuid(m)) {
        return None;
    }
    if let Some(c) = conversation {
        return crate::common::is_uuid(&c).then(|| Link { space: String::new(), room: String::new(), conversation: Some(c), message });
    }
    let (space, room) = (space.unwrap_or_default(), room.unwrap_or_default());
    (crate::common::is_uuid(&space) && crate::common::is_uuid(&room)).then_some(Link { space, room, conversation: None, message })
}

/// A message's toast, as the app asks for it.
#[derive(Clone, Debug, Default)]
pub struct ToastContent {
    /// The message's ID: the toast's tag.
    pub tag: String,
    /// The chat's ID: the toast's group, and its header's.
    pub group: String,
    /// Who wrote it.
    pub title: String,
    /// What they wrote, as plain text.
    pub text: String,
    /// Where: "#room · Space" or a group's name; none in a DM.
    pub place: Option<String>,
    /// The author's photo as a file; none without one.
    pub avatar_path: Option<String>,
    /// The link a click opens.
    pub launch: String,
    /// Silent while Duvet plays its own sound; otherwise Windows' message sound.
    pub silent: bool,
}

const TEXT_MAX: usize = 500;

/// The characters XML 1.0 holds; LoadXml refuses the others, and with them the toast.
fn xml(s: &str) -> String {
    s.chars()
        .filter(|&c| matches!(c as u32, 0x9 | 0xa | 0xd | 0x20..=0xd7ff | 0xe000..=0xfffd | 0x10000..))
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn cut(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > TEXT_MAX { format!("{}…", chars[..TEXT_MAX].iter().collect::<String>()) } else { text.to_string() }
}

/// A path as the file URL a toast's image takes: Windows reads its escapes in the ANSI code page, so only what a URL
/// can't hold as it is (%, #, ?, a space) is escaped.
fn file_url(path: &str) -> String {
    let p: String = path.replace('\\', "/").chars().map(|c| match c {
        '%' => "%25".to_string(),
        '#' => "%23".to_string(),
        '?' => "%3F".to_string(),
        ' ' => "%20".to_string(),
        c => c.to_string(),
    }).collect();
    format!("file:///{p}")
}

/// toastXml: the author, the text cut at 500 characters, the photo in a circle, the place as the header that gathers a
/// chat's toasts; silent while Duvet plays its own sound. A click opens its link through Duvet's protocol.
pub fn toast_xml(t: &ToastContent) -> String {
    let header = t.place.as_ref().map(|p| format!(r#"<header id="{}" title="{}" arguments="{}" activationType="protocol"/>"#, xml(&t.group), xml(p), xml(&t.launch))).unwrap_or_default();
    let image = t.avatar_path.as_ref().map(|p| format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, xml(&file_url(p)))).unwrap_or_default();
    let audio = if t.silent { r#"<audio silent="true"/>"#.to_string() } else { r#"<audio src="ms-winsoundevent:Notification.IM"/>"#.to_string() };
    format!(
        r#"<toast launch="{}" activationType="protocol">{header}<visual><binding template="ToastGeneric"><text>{}</text><text>{}</text>{image}</binding></visual>{audio}</toast>"#,
        xml(&t.launch),
        xml(&t.title),
        xml(&cut(&t.text))
    )
}

/// Whether toasts can show here: on Windows, once their sender is set up.
pub fn available() -> bool {
    #[cfg(windows)]
    {
        windows_toasts::ready()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Shows a toast; whether it showed (a failure shows Duvet's notice instead).
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn show(t: &ToastContent) -> bool {
    #[cfg(windows)]
    {
        windows_toasts::show(t)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// At start: a `duvet://open` link this start was given goes to the Duvet already running, when one is, and this one
/// ends; else the app sets toasts up and listens for the links of later starts, handed to `on_link`.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn start(link: Option<&str>, on_link: impl Fn(Link) + Send + 'static) -> bool {
    #[cfg(windows)]
    {
        windows_toasts::start(link, on_link)
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(windows)]
mod windows_toasts {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicBool, Ordering};

    use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream, ToNsName, prelude::*};

    use super::{AUMID, DISPLAY_NAME, Link, PIPE, SCHEME, ToastContent, parse_open_url, toast_xml};

    static READY: AtomicBool = AtomicBool::new(false);

    pub fn ready() -> bool {
        READY.load(Ordering::SeqCst)
    }

    /// The sender's name and icon, and the link's handler (this executable with the link), in the user's hive: no
    /// administrator is asked.
    fn set_up() -> windows::core::Result<()> {
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        let icon = crate::storage::data_dir().join("notification-icon.png");
        let _ = std::fs::write(&icon, include_bytes!("../assets/brand/icon.png"));
        let classes = windows_registry::CURRENT_USER.create(r"Software\Classes")?;
        let sender = classes.create(format!(r"AppUserModelId\{AUMID}"))?;
        sender.set_string("DisplayName", DISPLAY_NAME)?;
        sender.set_string("IconUri", icon.display().to_string())?;
        let scheme = classes.create(SCHEME)?;
        scheme.set_string("", format!("URL:{DISPLAY_NAME}"))?;
        scheme.set_string("URL Protocol", "")?;
        let command = classes.create(format!(r"{SCHEME}\shell\open\command"))?;
        command.set_string("", format!("\"{exe}\" \"%1\""))?;
        Ok(())
    }

    pub fn start(link: Option<&str>, on_link: impl Fn(Link) + Send + 'static) -> bool {
        let Ok(name) = PIPE.to_ns_name::<GenericNamespaced>() else { return true };
        // A Duvet runs already: it takes the link, and this start ends.
        if let Some(link) = link {
            if let Ok(mut stream) = Stream::connect(name.clone()) {
                let _ = writeln!(stream, "{link}");
                return false;
            }
        }
        // Another Duvet of this channel that runs keeps the pipe, as the IPC pipe, and so does one that didn't say in
        // time (desktop#188, #604). Listening first, so a click while the registry is written reaches this Duvet.
        let listened = if !crate::presence::ipc::free_to_listen(name.clone().into_owned(), false) {
            Err(std::io::Error::other("another Duvet holds it"))
        } else {
            ListenerOptions::new().name(name).create_sync()
        };
        match listened {
            Ok(listener) => {
                std::thread::spawn(move || {
                    for conn in listener.incoming().flatten() {
                        let mut line = String::new();
                        if BufReader::new(conn).read_line(&mut line).is_ok() {
                            if let Some(link) = parse_open_url(line.trim()) {
                                on_link(link);
                            }
                        }
                    }
                });
            }
            Err(e) => log::warn!("[toasts] the link's pipe didn't open: {e}"),
        }
        match set_up() {
            Ok(()) => READY.store(true, Ordering::SeqCst),
            Err(e) => log::warn!("[toasts] can't set them up: {e}"),
        }
        true
    }

    pub fn show(t: &ToastContent) -> bool {
        use windows::Data::Xml::Dom::XmlDocument;
        use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
        use windows::core::HSTRING;
        let shown = (|| -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(toast_xml(t)))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            toast.SetTag(&HSTRING::from(t.tag.chars().take(64).collect::<String>()))?;
            toast.SetGroup(&HSTRING::from(t.group.chars().take(64).collect::<String>()))?;
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
        })();
        if let Err(e) = &shown {
            log::warn!("[toasts] a toast didn't show: {e}");
        }
        shown.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "01a225c8-797e-7f70-a33a-a16f1e25f415";
    const R: &str = "01a225c8-797e-7f70-a33a-a16f1e25f416";
    const M: &str = "01a225c8-797e-7f70-a33a-a16f1e25f417";

    #[test]
    fn a_link_reads_back_as_it_was_written() {
        let room = Link { space: S.into(), room: R.into(), conversation: None, message: Some(M.into()) };
        assert_eq!(parse_open_url(&open_url(&room)), Some(room.clone()));
        let conv = Link { space: String::new(), room: String::new(), conversation: Some(R.into()), message: None };
        assert_eq!(parse_open_url(&open_url(&conv)), Some(conv));
        // Without the slash Windows adds, too; and only the scheme's open link, with UUIDs.
        assert_eq!(parse_open_url(&format!("duvet://open?space={S}&room={R}")).map(|l| l.room), Some(R.to_string()));
        assert_eq!(parse_open_url(&format!("duvet://verify?space={S}&room={R}")), None);
        assert_eq!(parse_open_url(&format!("duvet://open/?space={S}&room=x")), None);
        assert_eq!(parse_open_url(&format!("duvet://open/?conversation={S}&message=nope")), None);
    }

    #[test]
    fn a_toast_escapes_what_others_wrote_and_cuts_long_texts() {
        let t = ToastContent { tag: M.into(), group: R.into(), title: "Ana <3".into(), text: format!("a & b\u{1}{}", "x".repeat(600)), place: Some("#general · Club".into()), avatar_path: Some(r"C:\Users\José #1\a.png".into()), launch: "duvet://open/?a=1&b=2".into(), silent: true };
        let x = toast_xml(&t);
        assert!(x.contains("Ana &lt;3"));
        assert!(x.contains("a &amp; b"));
        assert!(!x.contains('\u{1}'));
        assert!(x.contains("…</text>"));
        assert!(x.contains("file:///C:/Users/José%20%231/a.png"));
        assert!(x.contains(r#"<audio silent="true"/>"#));
        assert!(x.contains(r#"launch="duvet://open/?a=1&amp;b=2""#));
    }
}
