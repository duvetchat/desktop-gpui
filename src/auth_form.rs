//! lib/auth-form.ts: what the sign-in pages decide before they ask the API.
pub const PASSWORD_MIN: usize = 8;

fn chars_ok(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Letters, numbers, dots and _, 2 to 32.
pub fn username_valid(username: &str) -> bool {
    let u = username.trim();
    (2..=32).contains(&u.chars().count()) && chars_ok(u)
}

/// Something, an @, something with a dot in it (`/^[^@\s]+@[^@\s]+\.[^@\s]+$/`).
pub fn email_valid(email: &str) -> bool {
    let e = email.trim();
    let Some((local, domain)) = e.split_once('@') else { return false };
    if local.is_empty() || local.chars().any(char::is_whitespace) || domain.contains('@') {
        return false;
    }
    if domain.chars().any(char::is_whitespace) {
        return false;
    }
    // A dot with something on each side, somewhere in the domain.
    domain.char_indices().any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len())
}

pub fn sign_in_missing(email: &str, password: &str) -> Option<&'static str> {
    let no_email = email.trim().is_empty();
    match (no_email, password.is_empty()) {
        (true, true) => Some("auth_sign_in_missing_both"),
        (true, false) => Some("auth_sign_in_missing_email"),
        (false, true) => Some("auth_sign_in_missing_password"),
        _ => None,
    }
}

/// How many of sign-up's steps show, 1 to 4.
pub fn sign_up_steps(username: &str, email: &str, password: &str) -> u8 {
    if !username_valid(username) {
        return 1;
    }
    if !email_valid(email) {
        return 2;
    }
    if password.chars().count() >= PASSWORD_MIN { 4 } else { 3 }
}

pub fn can_sign_up(username: &str, email: &str, password: &str, confirm: &str, terms: bool) -> bool {
    !username.trim().is_empty()
        && !email.trim().is_empty()
        && !password.is_empty()
        && !confirm.is_empty()
        && password == confirm
        && terms
}

pub fn can_reset_password(password: &str, confirm: &str) -> bool {
    password.chars().count() >= PASSWORD_MIN && password == confirm
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focused {
    Text,
    Secret,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Awake,
    Shy,
    Peek,
}

pub fn mascot_mood(focused: Option<Focused>, password_shown: bool) -> Mood {
    match focused {
        Some(Focused::Secret) => {
            if password_shown { Mood::Peek } else { Mood::Shy }
        }
        _ => Mood::Awake,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert!(username_valid("ana.b_1"));
        assert!(!username_valid("a"));
        assert!(email_valid("a@b.co"));
        assert!(!email_valid("a@b"));
        assert!(!email_valid("a b@c.d"));
        assert_eq!(sign_in_missing("", ""), Some("auth_sign_in_missing_both"));
        assert_eq!(sign_up_steps("ana", "a@b.co", "12345678"), 4);
        assert_eq!(mascot_mood(Some(Focused::Secret), true), Mood::Peek);
    }
}

/// Where the mascot looks, -1 to 1: along a text field as its text grows, up to 28 characters.
pub fn mascot_look(focused: Option<Focused>, typed: usize) -> f32 {
    if focused == Some(Focused::Text) { (typed.min(28) as f32) / 14.0 - 1.0 } else { 0.0 }
}
