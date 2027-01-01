//! Translations: the Flutter app's JSON files, plus `assets/i18n/ext/` for the
//! strings only this app has.
//!
//! Lookups never fail. A string missing from a language, or one with a broken
//! `@:` link, is taken from English; an unknown key is shown as it is.

use localsend_core::engine::Snapshot;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

struct Locale {
    code: &'static str,
    upstream: &'static str,
    ext: Option<&'static str>,
}

macro_rules! upstream {
    ($code:literal) => {
        include_str!(concat!("../../../assets/i18n/", $code, ".json"))
    };
}

macro_rules! locale {
    ($code:literal) => {
        Locale {
            code: $code,
            upstream: upstream!($code),
            ext: None,
        }
    };
    ($code:literal, ext) => {
        Locale {
            code: $code,
            upstream: upstream!($code),
            ext: Some(include_str!(concat!(
                "../../../assets/i18n/ext/",
                $code,
                ".json"
            ))),
        }
    };
}

const LOCALES: &[Locale] = &[
    locale!("ar", ext),
    locale!("az"),
    locale!("be"),
    locale!("bg"),
    locale!("bn"),
    locale!("ca"),
    locale!("cs"),
    locale!("da"),
    locale!("de", ext),
    locale!("el"),
    locale!("en", ext),
    locale!("en-IN"),
    locale!("es-ES", ext),
    locale!("et"),
    locale!("eu"),
    locale!("fa"),
    locale!("fi"),
    locale!("fil-PH"),
    locale!("fr", ext),
    locale!("ga"),
    locale!("gl"),
    locale!("gu"),
    locale!("he", ext),
    locale!("hi"),
    locale!("hu"),
    locale!("hy"),
    locale!("id"),
    locale!("it"),
    locale!("ja"),
    locale!("km"),
    locale!("ko"),
    locale!("ky"),
    locale!("lo"),
    locale!("ml"),
    locale!("mn"),
    locale!("ms"),
    locale!("ne"),
    locale!("nl"),
    locale!("pl"),
    locale!("pt-BR"),
    locale!("pt-PT"),
    locale!("ro"),
    locale!("ru"),
    locale!("si"),
    locale!("sk"),
    locale!("sl"),
    locale!("sr"),
    locale!("sr-Cyrl"),
    locale!("sv"),
    locale!("ta"),
    locale!("th"),
    locale!("tr"),
    locale!("uk"),
    locale!("ur"),
    locale!("uz"),
    locale!("vi"),
    locale!("zh-CN", ext),
    locale!("zh-HK"),
    locale!("zh-TW"),
];

/// Each language's own name for itself, in the order of `LOCALES`.
pub const LANGUAGES: [(&str, &str); LOCALES.len()] = [
    ("ar", "العربية"),
    ("az", "Azərbaycan"),
    ("be", "Беларуская"),
    ("bg", "Български"),
    ("bn", "বাংলা"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("en-IN", "English (India)"),
    ("es-ES", "Español"),
    ("et", "Eesti"),
    ("eu", "Euskara"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fil-PH", "Filipino"),
    ("fr", "Français"),
    ("ga", "Gaeilge"),
    ("gl", "Galego"),
    ("gu", "ગુજરાતી"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hu", "Magyar"),
    ("hy", "Հայերեն"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("km", "ខ្មែរ"),
    ("ko", "한국어"),
    ("ky", "Кыргызча"),
    ("lo", "ລາວ"),
    ("ml", "മലയാളം"),
    ("mn", "Монгол"),
    ("ms", "Bahasa Melayu"),
    ("ne", "नेपाली"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("pt-BR", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("si", "සිංහල"),
    ("sk", "Slovenčina"),
    ("sl", "Slovenščina"),
    ("sr", "Srpski"),
    ("sr-Cyrl", "Српски"),
    ("sv", "Svenska"),
    ("ta", "தமிழ்"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("uz", "Oʻzbekcha"),
    ("vi", "Tiếng Việt"),
    ("zh-CN", "简体中文"),
    ("zh-HK", "繁體中文 (香港)"),
    ("zh-TW", "繁體中文 (台灣)"),
];

/// The name shown to the user.
pub const APP_NAME: &str = "R&A Velocity Send";

/// How upstream's translations spell its name, including inflected forms.
/// A longer form comes before any shorter one that it starts with.
const UPSTREAM_NAMES: &[&str] = &[
    "LocalSend",
    "Localsend",
    "LocalSen ",
    "লোকালসেন্ড",
    "লোকাল সেন্ড",
    "લોકલસેન્ડ",
    "लोकलसेंड",
    "லோக்கல்சென்ட்",
    "ലോക്കൽസെൻഡിനെ",
    "ലോക്കൽസെന്റിന്\u{200c}",
    "ലോക്കൽസെൻഡ്\u{200c}",
    "ലോക്കൽസെൻഡ്",
    "ലോക്കൽ സെൻഡ്",
    "لوکال\u{200c}سند",
    "لوکل سینڈ",
];

fn rebrand(text: &str) -> String {
    UPSTREAM_NAMES.iter().fold(text.to_string(), |text, name| {
        // "LocalSen " is a misprint that takes its space with it.
        let new = if name.ends_with(' ') {
            format!("{APP_NAME} ")
        } else {
            APP_NAME.to_string()
        };
        text.replace(name, &new)
    })
}

type Bundle = HashMap<String, String>;

static BUNDLES: [OnceLock<Bundle>; LOCALES.len()] = [const { OnceLock::new() }; LOCALES.len()];

/// One of the bundled languages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lang(usize);

impl Lang {
    /// The language chosen in the settings, or else the system's.
    pub fn of(snapshot: &Snapshot) -> Self {
        match &snapshot.settings.locale {
            Some(tag) => Self::from_tag(tag),
            None => Self::system(),
        }
    }

    /// Read from the POSIX locale variables, once. English where they are not
    /// set, as is usual on Windows and in apps started from the macOS Finder.
    pub fn system() -> Self {
        static SYSTEM: OnceLock<Lang> = OnceLock::new();
        *SYSTEM.get_or_init(|| {
            ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
                .map_or_else(Self::english, |tag| Self::from_tag(&tag))
        })
    }

    pub fn english() -> Self {
        Self::exact("en").unwrap_or(Self(0))
    }

    /// Whether the language is written from right to left.
    pub fn is_rtl(self) -> bool {
        let language = LOCALES[self.0].code.split('-').next().unwrap_or_default();
        matches!(language, "he" | "ar" | "fa" | "ur")
    }

    fn exact(code: &str) -> Option<Self> {
        LOCALES
            .iter()
            .position(|l| l.code.eq_ignore_ascii_case(code))
            .map(Self)
    }

    /// Accepts `he`, `he-IL`, `he_IL.UTF-8` and the like.
    pub fn from_tag(tag: &str) -> Self {
        let tag = tag.split(['.', '@']).next().unwrap_or_default();
        let tag = tag.replace('_', "-");
        if let Some(found) = Self::exact(&tag) {
            return found;
        }
        let mut parts = tag.split('-').map(str::to_ascii_lowercase);
        let language = parts.next().unwrap_or_default();
        let rest: Vec<String> = parts.collect();
        let has = |part: &str| rest.iter().any(|p| p == part);
        let code = match language.as_str() {
            "zh" if has("hk") || has("mo") => "zh-HK",
            "zh" if has("tw") || has("hant") => "zh-TW",
            "zh" => "zh-CN",
            "pt" if has("pt") => "pt-PT",
            "pt" => "pt-BR",
            "es" => "es-ES",
            "fil" | "tl" => "fil-PH",
            "sr" if has("cyrl") => "sr-Cyrl",
            "iw" => "he",
            "in" => "id",
            other => other,
        };
        Self::exact(code).unwrap_or_else(Self::english)
    }

    fn bundle(self) -> &'static Bundle {
        BUNDLES[self.0].get_or_init(|| {
            let locale = &LOCALES[self.0];
            let mut raw = Bundle::new();
            let load = |json: &str, out: &mut Bundle| match serde_json::from_str::<Value>(json) {
                Ok(value) => flatten("", &value, out),
                Err(error) => tracing::error!("bad translation {}: {error}", locale.code),
            };
            load(locale.upstream, &mut raw);
            // Upstream's strings carry upstream's name. This app's own strings,
            // loaded next, say "LocalSend" only where they mean compatibility.
            for text in raw.values_mut() {
                *text = rebrand(text);
            }
            // Some languages translate the name instead of spelling it.
            raw.insert("appName".to_string(), APP_NAME.to_string());
            if let Some(ext) = locale.ext {
                load(ext, &mut raw);
            }
            let fallback = (self != Self::english()).then(|| Self::english().bundle());
            resolve_all(&raw, fallback)
        })
    }
}

/// The text for `key`.
pub fn tr(lang: Lang, key: &'static str) -> &'static str {
    lang.bundle()
        .get(key)
        .or_else(|| Lang::english().bundle().get(key))
        .map_or(key, String::as_str)
}

/// The text for `key` with each `{name}` replaced by its value.
pub fn trf(lang: Lang, key: &'static str, args: &[(&str, &str)]) -> String {
    substitute(tr(lang, key), args)
}

/// One pass, so that braces inside a value (a peer's name) stay as they are.
fn substitute(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let found = rest.find('}').and_then(|end| {
            let name = &rest[1..end];
            let value = args.iter().find(|(n, _)| *n == name)?.1;
            Some((end, value))
        });
        match found {
            Some((end, value)) => {
                out.push_str(value);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Nested objects become dotted keys. `@` keys are metadata, and a key's
/// `(…)` modifier is not part of its name.
fn flatten(prefix: &str, value: &Value, out: &mut Bundle) {
    let text = match value {
        Value::Object(map) => {
            for (key, value) in map {
                if key.starts_with('@') {
                    continue;
                }
                let name = key.split('(').next().unwrap_or_default();
                let path = match prefix {
                    "" => name.to_string(),
                    _ => format!("{prefix}.{name}"),
                };
                flatten(&path, value, out);
            }
            return;
        }
        Value::String(text) => text.clone(),
        // Paragraphs.
        Value::Array(list) => list
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return,
    };
    if !text.is_empty() {
        out.insert(prefix.to_string(), text);
    }
}

fn resolve_all(raw: &Bundle, fallback: Option<&Bundle>) -> Bundle {
    let mut out = fallback.cloned().unwrap_or_default();
    for key in raw.keys() {
        // A broken string leaves the English one in place.
        if let Some(text) = resolve(key, raw, fallback, &mut Vec::new()) {
            out.insert(key.clone(), text);
        }
    }
    out
}

/// Follows `@:path` links; `@:.name` means a neighbor of `key`. `None` if a link
/// leads nowhere or in a circle.
fn resolve<'a>(
    key: &'a str,
    raw: &'a Bundle,
    fallback: Option<&Bundle>,
    seen: &mut Vec<String>,
) -> Option<String> {
    let Some(text) = raw.get(key) else {
        return fallback?.get(key).cloned();
    };
    if seen.iter().any(|k| k == key) {
        return None;
    }
    seen.push(key.to_string());
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("@:") {
        out.push_str(&rest[..start]);
        rest = &rest[start + 2..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(rest.len());
        // A final dot ends the sentence, not the path.
        let link = rest[..end].trim_end_matches('.');
        rest = &rest[link.len()..];
        let target = match link.strip_prefix('.') {
            Some(name) => match key.rsplit_once('.') {
                Some((parent, _)) => format!("{parent}.{name}"),
                None => name.to_string(),
            },
            None => link.to_string(),
        };
        if link.is_empty() {
            return None;
        }
        // Plural forms are objects; the general one stands for them.
        let target = match raw.contains_key(&target) {
            true => target,
            false if raw.contains_key(&format!("{target}.other")) => format!("{target}.other"),
            false => target,
        };
        out.push_str(&resolve(&target, raw, fallback, seen)?);
    }
    out.push_str(rest);
    seen.pop();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXT: [&str; 6] = ["en", "he", "es-ES", "de", "fr", "zh-CN"];

    fn placeholders(text: &str) -> Vec<&str> {
        let mut found: Vec<_> = text
            .split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name))
            .collect();
        found.sort_unstable();
        found
    }

    fn flat(json: &str) -> Bundle {
        let mut out = Bundle::new();
        flatten("", &serde_json::from_str(json).unwrap(), &mut out);
        out
    }

    #[test]
    fn every_language_loads_and_has_no_links_left() {
        assert_eq!(LOCALES.len(), 59);
        for locale in LOCALES {
            assert!(!flat(locale.upstream).is_empty(), "{}", locale.code);
            let lang = Lang::exact(locale.code).unwrap();
            for (key, text) in lang.bundle() {
                assert!(!text.contains("@:"), "{} {key}: {text}", locale.code);
            }
        }
    }

    #[test]
    fn extra_strings_are_complete_and_keep_their_placeholders() {
        let ext = |code: &str| flat(LOCALES[Lang::exact(code).unwrap().0].ext.unwrap());
        let english = ext("en");
        for code in EXT {
            let other = ext(code);
            assert_eq!(other.len(), english.len(), "{code}");
            for (key, text) in &english {
                let translated = other.get(key).unwrap_or_else(|| panic!("{code} {key}"));
                assert_eq!(placeholders(translated), placeholders(text), "{code} {key}");
            }
        }
    }

    #[test]
    fn upstream_strings_carry_this_apps_name() {
        for (code, _) in LANGUAGES {
            let lang = Lang::exact(code).unwrap();
            assert_eq!(tr(lang, "appName"), APP_NAME, "{code}");
            for (key, text) in lang.bundle() {
                // Says which other apps can be used.
                if key != "app.noDevices" {
                    for name in UPSTREAM_NAMES {
                        assert!(!text.contains(name), "{code} {key}: {text}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_right_to_left_languages_are_rtl() {
        let rtl: Vec<_> = LANGUAGES
            .iter()
            .filter(|(code, _)| Lang::from_tag(code).is_rtl())
            .map(|(code, _)| *code)
            .collect();
        assert_eq!(rtl, ["ar", "fa", "he", "ur"]);
        assert!(Lang::from_tag("iw_IL.UTF-8").is_rtl());
    }

    #[test]
    fn every_language_has_a_name() {
        for (locale, (code, name)) in LOCALES.iter().zip(LANGUAGES) {
            assert_eq!(locale.code, code);
            assert!(!name.is_empty());
        }
    }

    #[test]
    fn every_key_in_the_sources_exists() {
        let sources = [
            include_str!("address.rs"),
            include_str!("app.rs"),
            include_str!("devices.rs"),
            include_str!("views/dialogs.rs"),
            include_str!("views/history.rs"),
            include_str!("views/receive.rs"),
            include_str!("views/send.rs"),
            include_str!("views/settings.rs"),
            include_str!("desktop.rs"),
            include_str!("views/shell.rs"),
            include_str!("views/transfers.rs"),
            include_str!("views/tailscale.rs"),
        ];
        let prefixes = [
            "app.",
            "general.",
            "receiveTab.",
            "sendTab.",
            "settingsTab.",
            "selectedFilesPage.",
            "receiveHistoryPage.",
            "dialogs.",
            "tray.",
        ];
        let english = Lang::english().bundle();
        let mut keys = 0;
        for source in sources {
            for literal in source.split('"') {
                let is_key = prefixes.iter().any(|p| literal.starts_with(p))
                    && literal.chars().all(|c| c.is_ascii_alphabetic() || c == '.');
                if is_key {
                    assert!(english.contains_key(literal), "{literal}");
                    keys += 1;
                }
            }
        }
        assert!(keys > 100, "{keys}");
    }

    #[test]
    fn links_are_followed_and_broken_ones_fall_back_to_english() {
        let english =
            flat(r#"{"a":"one","b":"@:a and @:a.","c":"fine","d":{"x":"@:.y!","y":"Y"}}"#);
        let english = resolve_all(&english, None);
        assert_eq!(english["b"], "one and one.");
        assert_eq!(english["d.x"], "Y!");

        let other = flat(r#"{"a":"eins","b":"@:missing","c":"@:c","@a":"meta"}"#);
        let other = resolve_all(&other, Some(&english));
        assert_eq!(other["a"], "eins");
        assert_eq!(other["b"], "one and one.");
        assert_eq!(other["c"], "fine");
        assert!(!other.contains_key("@a"));

        // Upstream's own broken links.
        let gu = Lang::from_tag("gu");
        assert!(!tr(gu, "general.cancel").is_empty());
    }

    #[test]
    fn placeholders_and_tags() {
        assert_eq!(
            substitute("{a} {b} {c}", &[("a", "{b}"), ("b", "2")]),
            "{b} 2 {c}"
        );
        assert_eq!(tr(Lang::from_tag("he_IL.UTF-8"), "app.sent"), "נשלח");
        assert_eq!(Lang::from_tag("zh-Hant-HK"), Lang::from_tag("zh-HK"));
        assert_eq!(Lang::from_tag("de-AT"), Lang::from_tag("de"));
        assert_eq!(Lang::from_tag("C"), Lang::english());
        assert_eq!(tr(Lang::english(), "no.such.key"), "no.such.key");
    }
}
