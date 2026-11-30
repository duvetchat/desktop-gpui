//! markdown.ts' highlightCode: a code block in one of LANGS, coloured by Shiki's GitHub themes (github-dark-default,
//! github-light-default; a custom theme saved in Appearance replaces the dark one), as the source's Shiki draws it.
//!
//! The grammars are syntect's and bat's (two-face), which follow TextMate's scope names as Shiki's grammars do, and the
//! themes are Shiki's own JSON (`assets/code-themes`), read as VS Code reads a theme. The syntaxes load in the
//! background at the first block that needs them; until then a block draws plain, and the windows draw again once
//! they're in, as the source draws again once a language has loaded (redrawCode). A block without a language, or in one
//! the source doesn't highlight, shows plain and loads nothing.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use gpui::{App, FontStyle, FontWeight, HighlightStyle, Hsla, Rgba};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, FontStyle as TmFontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

/// LANGS: the languages the source highlights, each with the token syntect finds its grammar by.
const LANGS: &[(&str, &str)] = &[
    ("javascript", "js"),
    ("typescript", "ts"),
    ("python", "py"),
    ("go", "go"),
    ("rust", "rs"),
    ("cpp", "cpp"),
    ("c", "c"),
    ("csharp", "cs"),
    ("java", "java"),
    ("json", "json"),
    ("xml", "xml"),
    ("html", "html"),
    ("css", "css"),
    ("bash", "sh"),
    ("sql", "sql"),
    ("markdown", "md"),
    ("yaml", "yaml"),
    ("toml", "toml"),
    ("kotlin", "kt"),
    ("swift", "swift"),
    ("ruby", "rb"),
    ("php", "php"),
    ("svelte", "svelte"),
    // No JSX grammar of its own: TSX's reads JSX, as JavaScript is TypeScript's subset.
    ("jsx", "tsx"),
    ("tsx", "tsx"),
    ("lua", "lua"),
    ("zig", "zig"),
    ("dockerfile", "Dockerfile"),
    ("graphql", "graphql"),
];

/// LANG_ALIASES: the other names a block's language goes by.
const ALIASES: &[(&str, &str)] = &[
    ("js", "javascript"),
    ("ts", "typescript"),
    ("py", "python"),
    ("rs", "rust"),
    ("c++", "cpp"),
    ("cs", "csharp"),
    ("c#", "csharp"),
    ("sh", "bash"),
    ("shell", "bash"),
    ("yml", "yaml"),
    ("md", "markdown"),
    ("kt", "kotlin"),
    ("rb", "ruby"),
];

/// The language a block's tag names, resolved through the aliases, when the source highlights it.
pub fn language(tag: &str) -> Option<&'static str> {
    let resolved = ALIASES.iter().find(|(a, _)| *a == tag).map(|(_, l)| *l).unwrap_or(tag);
    LANGS.iter().find(|(l, _)| *l == resolved).map(|(l, _)| *l)
}

fn token_of(language: &str) -> Option<&'static str> {
    LANGS.iter().find(|(l, _)| *l == language).map(|(_, t)| *t)
}

/// A coloured piece of a block: its bytes, its colour, and its weight and slant when the theme gives one.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub color: Hsla,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

impl Run {
    pub fn style(&self) -> HighlightStyle {
        HighlightStyle {
            color: Some(self.color),
            font_weight: self.bold.then_some(FontWeight::BOLD),
            font_style: self.italic.then_some(FontStyle::Italic),
            underline: self.underline.then(|| gpui::UnderlineStyle { thickness: gpui::px(1.), color: Some(self.color), wavy: false }),
            ..Default::default()
        }
    }
}

/// A VS Code theme's JSON (`colors`, `tokenColors`) as a syntect theme: its editor foreground as the default colour,
/// and each token rule's scopes with its foreground and font style.
pub fn theme_from_vscode(json: &serde_json::Value) -> Option<Theme> {
    let color = |v: &serde_json::Value| v.as_str().and_then(parse_color);
    let mut settings = ThemeSettings::default();
    settings.foreground = json["colors"]["editor.foreground"].as_str().and_then(parse_color).or_else(|| json["fg"].as_str().and_then(parse_color));
    settings.background = json["colors"]["editor.background"].as_str().and_then(parse_color);
    let mut scopes = vec![];
    for rule in json["tokenColors"].as_array()? {
        let s = &rule["settings"];
        let selectors = match &rule["scope"] {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
            // A rule without scopes sets the defaults.
            _ => {
                if let Some(fg) = color(&s["foreground"]) {
                    settings.foreground = Some(fg);
                }
                continue;
            }
        };
        let Ok(scope) = ScopeSelectors::from_str(&selectors) else { continue };
        let font_style = s["fontStyle"].as_str().map(|f| {
            let mut style = TmFontStyle::empty();
            for word in f.split_whitespace() {
                match word {
                    "bold" => style |= TmFontStyle::BOLD,
                    "italic" => style |= TmFontStyle::ITALIC,
                    "underline" => style |= TmFontStyle::UNDERLINE,
                    _ => {}
                }
            }
            style
        });
        scopes.push(ThemeItem { scope, style: StyleModifier { foreground: color(&s["foreground"]), background: None, font_style } });
    }
    Some(Theme { name: json["name"].as_str().map(str::to_string), author: None, settings, scopes })
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
fn parse_color(s: &str) -> Option<Color> {
    let hex = s.strip_prefix('#')?;
    let digit = |i: usize, len: usize| u8::from_str_radix(hex.get(i..i + len)?, 16).ok();
    let (r, g, b, a) = match hex.len() {
        3 | 4 => {
            let one = |i: usize| digit(i, 1).map(|d| d * 17);
            (one(0)?, one(1)?, one(2)?, if hex.len() == 4 { one(3)? } else { 255 })
        }
        6 | 8 => (digit(0, 2)?, digit(2, 2)?, digit(4, 2)?, if hex.len() == 8 { digit(6, 2)? } else { 255 }),
        _ => return None,
    };
    Some(Color { r, g, b, a })
}

/// Shiki's two GitHub themes, compiled in.
const GITHUB_DARK: &str = include_str!("../../assets/code-themes/github-dark-default.json");
const GITHUB_LIGHT: &str = include_str!("../../assets/code-themes/github-light-default.json");

fn embedded_theme(json: &str) -> Theme {
    serde_json::from_str::<serde_json::Value>(json).ok().and_then(|j| theme_from_vscode(&j)).unwrap_or_default()
}

struct Themes {
    dark: Theme,
    light: Theme,
    /// The theme saved in Appearance, which replaces the dark one.
    custom: Option<Theme>,
}

fn themes() -> &'static RwLock<Themes> {
    static THEMES: OnceLock<RwLock<Themes>> = OnceLock::new();
    THEMES.get_or_init(|| RwLock::new(Themes { dark: embedded_theme(GITHUB_DARK), light: embedded_theme(GITHUB_LIGHT), custom: None }))
}

/// The theme saved in Appearance (its JSON), or none: the dark theme's colours from then on.
pub fn set_custom_theme(json: Option<&serde_json::Value>) {
    let theme = json.and_then(theme_from_vscode);
    if let Ok(mut t) = themes().write() {
        t.custom = theme;
    }
    if let Ok(mut c) = cache().lock() {
        c.clear();
    }
}

enum Syntaxes {
    Loading,
    Ready(SyntaxSet),
}

fn syntaxes() -> &'static Mutex<Option<Arc<Syntaxes>>> {
    static SET: OnceLock<Mutex<Option<Arc<Syntaxes>>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(None))
}

/// What to call once the syntaxes are in: the windows draw again (set by `init`).
static REDRAW: OnceLock<std::sync::mpsc::Sender<()>> = OnceLock::new();

/// The syntaxes, or none while they load; the first ask starts loading them on a thread of its own.
fn syntax_set() -> Option<Arc<Syntaxes>> {
    let mut slot = syntaxes().lock().ok()?;
    match slot.as_ref() {
        Some(s) if matches!(**s, Syntaxes::Ready(_)) => Some(s.clone()),
        Some(_) => None,
        None => {
            *slot = Some(Arc::new(Syntaxes::Loading));
            std::thread::spawn(|| {
                let set = two_face::syntax::extra_newlines();
                if let Ok(mut slot) = syntaxes().lock() {
                    *slot = Some(Arc::new(Syntaxes::Ready(set)));
                }
                if let Some(tx) = REDRAW.get() {
                    let _ = tx.send(());
                }
            });
            None
        }
    }
}

/// The windows draw again once the syntaxes are in; and a custom theme saved in Appearance is read as the app starts.
pub fn init(cx: &mut App) {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let _ = REDRAW.set(tx);
    let (wake_tx, wake_rx) = futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        if rx.recv().is_ok() {
            let _ = wake_tx.send(());
        }
    });
    cx.spawn(async move |cx| {
        if wake_rx.await.is_ok() {
            let _ = cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
    if let Some(url) = crate::storage::Storage::shared().get(crate::settings::app_media::CODE_THEME_KEY).filter(|u| !u.is_empty()) {
        cx.spawn(async move |cx| {
            let got = cx
                .background_executor()
                .spawn(async move {
                    let text = ureq::get(&url).timeout(std::time::Duration::from_secs(20)).call().ok()?.into_string().ok()?;
                    serde_json::from_str::<serde_json::Value>(&strip_jsonc(&text)).ok()
                })
                .await;
            if let Some(json) = got {
                set_custom_theme(Some(&json));
                let _ = cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
    }
}

/// stripJsonc: a theme's comments (`//`, `/* */`) outside its strings, and commas before a `}` or `]`, taken out.
pub fn strip_jsonc(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            out.extend(&chars[start..i.min(chars.len())]);
        } else if chars[i] == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    // A comma with nothing but whitespace before a } or a ] goes.
    let mut cleaned = String::with_capacity(out.len());
    for (k, c) in out.iter().enumerate() {
        if *c == ',' && matches!(out[k + 1..].iter().find(|c| !c.is_whitespace()), Some('}') | Some(']')) {
            continue;
        }
        cleaned.push(*c);
    }
    cleaned
}

fn cache() -> &'static Mutex<HashMap<u64, Arc<Vec<Run>>>> {
    static CACHE: OnceLock<Mutex<HashMap<u64, Arc<Vec<Run>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A block's runs in the theme of the app's mode, or none: a language the source doesn't highlight, or the syntaxes
/// still loading. Kept per block, language and mode (512 blocks at most).
pub fn highlight(code: &str, tag: &str, dark: bool) -> Option<Arc<Vec<Run>>> {
    let language = language(tag)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (code, language, dark).hash(&mut h);
    let key = h.finish();
    if let Some(runs) = cache().lock().ok().and_then(|c| c.get(&key).cloned()) {
        return Some(runs);
    }
    let set = syntax_set()?;
    let Syntaxes::Ready(set) = &*set else { return None };
    let syntax = set.find_syntax_by_token(token_of(language)?)?;
    let themes = themes().read().ok()?;
    let theme = if dark { themes.custom.as_ref().unwrap_or(&themes.dark) } else { &themes.light };
    let mut lines = HighlightLines::new(syntax, theme);
    let mut runs = vec![];
    let mut at = 0;
    for line in LinesWithEndings::from(code) {
        let pieces = lines.highlight_line(line, set).ok()?;
        for (style, text) in pieces {
            let len = text.len();
            let c = style.foreground;
            runs.push(Run {
                range: at..at + len,
                color: Hsla::from(Rgba { r: c.r as f32 / 255., g: c.g as f32 / 255., b: c.b as f32 / 255., a: c.a as f32 / 255. }),
                bold: style.font_style.contains(TmFontStyle::BOLD),
                italic: style.font_style.contains(TmFontStyle::ITALIC),
                underline: style.font_style.contains(TmFontStyle::UNDERLINE),
            });
            at += len;
        }
    }
    let runs = Arc::new(runs);
    if let Ok(mut c) = cache().lock() {
        if c.len() >= 512 {
            c.clear();
        }
        c.insert(key, runs.clone());
    }
    Some(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_resolve_as_the_sources_aliases() {
        assert_eq!(language("rs"), Some("rust"));
        assert_eq!(language("c#"), Some("csharp"));
        assert_eq!(language("shell"), Some("bash"));
        assert_eq!(language("typescript"), Some("typescript"));
        assert_eq!(language("brainfuck"), None);
        assert_eq!(language(""), None);
    }

    #[test]
    fn every_language_has_a_grammar() {
        let set = two_face::syntax::extra_newlines();
        for (lang, token) in LANGS {
            assert!(set.find_syntax_by_token(token).is_some(), "{lang} ({token}) has no grammar");
        }
    }

    #[test]
    fn the_github_themes_read_as_vs_code_reads_them() {
        let json: serde_json::Value = serde_json::from_str(GITHUB_DARK).unwrap();
        let theme = theme_from_vscode(&json).unwrap();
        // github-dark-default: #e6edf3 text, keywords #ff7b72.
        assert_eq!(theme.settings.foreground, Some(Color { r: 0xe6, g: 0xed, b: 0xf3, a: 255 }));
        assert!(theme.scopes.iter().any(|i| i.style.foreground == Some(Color { r: 0xff, g: 0x7b, b: 0x72, a: 255 })));
    }

    #[test]
    fn a_rust_block_colours_its_keywords() {
        let set = two_face::syntax::extra_newlines();
        let json: serde_json::Value = serde_json::from_str(include_str!("../../assets/code-themes/github-dark-default.json")).unwrap();
        let theme = theme_from_vscode(&json).unwrap();
        let syntax = set.find_syntax_by_token("rs").unwrap();
        let mut h = HighlightLines::new(syntax, &theme);
        let pieces = h.highlight_line("fn main() {}\n", &set).unwrap();
        let (style, text) = pieces[0];
        assert_eq!(text, "fn");
        assert_eq!(style.foreground, Color { r: 0xff, g: 0x7b, b: 0x72, a: 255 });
    }

    #[test]
    fn jsonc_comments_and_trailing_commas_go() {
        let text = "{\n // a comment\n \"name\": \"x // not a comment\", /* block */\n \"a\": [1, 2,],\n}";
        let v: serde_json::Value = serde_json::from_str(&strip_jsonc(text)).unwrap();
        assert_eq!(v["name"], "x // not a comment");
        assert_eq!(v["a"], serde_json::json!([1, 2]));
    }
}
