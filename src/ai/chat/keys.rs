//! The user's API keys for AI chat providers, one entry per provider, kept
//! sealed for this Windows user in `data\ai-keys.json` (see
//! `clipboard::secret`). Never in `config.toml`, never logged or shown in full.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::clipboard::secret;
use crate::config::data_dir;
use crate::events::{AppEvent, EventSender};
use crate::kept;
use crate::log;

thread_local! {
    /// The island's sender, so a saved key is noticed at once.
    static TO_APP: RefCell<Option<EventSender>> = const { RefCell::new(None) };
}

/// The provider id for a server the user points at.
pub const CUSTOM: &str = "custom";
/// The local provider that needs no key.
pub const NO_KEY: &str = "ollama";
/// The most provider entries kept.
pub const MOST: usize = 20;
/// The longest each field may be, in characters.
pub const MAX_PROVIDER: usize = 32;
pub const MAX_KEY: usize = 512;
pub const MAX_MODEL: usize = 120;
pub const MAX_BASE_URL: usize = 2048;
pub const MAX_DISPLAY_NAME: usize = 80;

/// One provider's saved settings. The key is hidden from `Debug`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct KeyEntry {
    pub provider: String,
    pub key: String,
    pub model: String,
    /// Kept for `CUSTOM` only.
    pub base_url: String,
    /// Kept for `CUSTOM` only.
    pub display_name: String,
}

impl std::fmt::Debug for KeyEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyEntry")
            .field("provider", &self.provider)
            .field("key", &mask(&self.key))
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("display_name", &self.display_name)
            .finish()
    }
}

/// One entry as kept on disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    provider: String,
    /// The key, sealed.
    key: String,
    model: String,
    base_url: String,
    display_name: String,
}

fn file() -> PathBuf {
    data_dir().join("ai-keys.json")
}

/// All saved entries, read from disk.
pub fn load() -> Vec<KeyEntry> {
    load_from(&file())
}

/// Keeps `tx` so a later change can tell the island and Settings.
pub fn watch(tx: &EventSender) {
    TO_APP.set(Some(tx.clone()));
}

fn changed() {
    TO_APP.with_borrow(|held| {
        if let Some(tx) = held {
            tx.send(AppEvent::AiKeysChanged);
        }
    });
}

/// Writes the entries, sealed, capped at `MOST` and to each field's length.
pub fn save(entries: &[KeyEntry]) -> bool {
    let wrote = save_to(&file(), entries);
    if wrote {
        changed();
    }
    wrote
}

/// Adds or replaces the entry for its provider. False when the provider id or
/// key is not one, or a new provider would be one too many.
pub fn set_key(entry: KeyEntry) -> bool {
    let wrote = set_in(&file(), entry);
    if wrote {
        changed();
    }
    wrote
}

/// Forgets the entry for `provider`; true when there was one and it was saved.
pub fn remove_key(provider: &str) -> bool {
    let removed = remove_in(&file(), provider);
    if removed {
        changed();
    }
    removed
}

/// The key saved for `provider`, unsealed.
pub fn get_key(provider: &str) -> Option<String> {
    get_in(&file(), provider)
}

/// All saved entries, for a list in the UI.
pub fn list() -> Vec<KeyEntry> {
    load()
}

/// The key with all but its last four characters hidden: "••••abcd".
/// A key of four characters or fewer is hidden completely.
pub fn mask(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 4 {
        return "••••".into();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("••••{tail}")
}

fn load_from(file: &Path) -> Vec<KeyEntry> {
    let kept: Vec<Kept> = kept::load(file);
    let mut out: Vec<KeyEntry> = Vec::new();
    for k in kept {
        let Some(key) = secret::unseal(&k.key) else {
            // Never the sealed key or the provider's other fields.
            log::debug("a stored AI key couldn't be read: it isn't kept");
            continue;
        };
        let Some(entry) = clean(KeyEntry { provider: k.provider, key, model: k.model, base_url: k.base_url, display_name: k.display_name }) else {
            continue;
        };
        if out.iter().any(|e| e.provider == entry.provider) {
            continue;
        }
        out.push(entry);
        if out.len() >= MOST {
            break;
        }
    }
    out
}

fn save_to(file: &Path, entries: &[KeyEntry]) -> bool {
    let mut kept: Vec<Kept> = Vec::with_capacity(entries.len().min(MOST));
    for e in entries {
        let Some(entry) = clean(e.clone()) else { continue };
        if kept.iter().any(|k| k.provider == entry.provider) {
            continue;
        }
        let Some(key) = secret::seal(&entry.key) else {
            // Never the key itself.
            log::debug(&format!("sealing the key of provider {} failed: it isn't kept", entry.provider));
            continue;
        };
        kept.push(Kept { provider: entry.provider, key, model: entry.model, base_url: entry.base_url, display_name: entry.display_name });
        if kept.len() >= MOST {
            break;
        }
    }
    match kept::save(file, &kept) {
        Ok(()) => true,
        Err(e) => {
            log::debug(&format!("keeping the AI keys failed: {e}"));
            false
        }
    }
}

fn set_in(file: &Path, entry: KeyEntry) -> bool {
    let Some(entry) = clean(entry) else { return false };
    let mut entries = load_from(file);
    match entries.iter().position(|e| e.provider == entry.provider) {
        Some(i) => entries[i] = entry,
        None if entries.len() >= MOST => return false,
        None => entries.push(entry),
    }
    save_to(file, &entries)
}

fn remove_in(file: &Path, provider: &str) -> bool {
    let Some(id) = provider_id(provider) else { return false };
    let mut entries = load_from(file);
    let before = entries.len();
    entries.retain(|e| e.provider != id);
    entries.len() < before && save_to(file, &entries)
}

fn get_in(file: &Path, provider: &str) -> Option<String> {
    let id = provider_id(provider)?;
    load_from(file).into_iter().find(|e| e.provider == id).map(|e| e.key)
}

/// The entry as kept: provider lower case, fields trimmed and cut to their
/// limits, and base_url and display_name only for `CUSTOM`.
fn clean(mut e: KeyEntry) -> Option<KeyEntry> {
    e.provider = provider_id(&e.provider)?;
    e.key = cut(e.key.trim(), MAX_KEY);
    if e.key.is_empty() && e.provider != NO_KEY {
        return None;
    }
    e.model = cut(e.model.trim(), MAX_MODEL);
    if e.provider == CUSTOM {
        e.base_url = cut(e.base_url.trim(), MAX_BASE_URL);
        e.display_name = cut(e.display_name.trim(), MAX_DISPLAY_NAME);
    } else {
        e.base_url.clear();
        e.display_name.clear();
    }
    Some(e)
}

/// A provider id: trimmed, lower case, letters, digits, '-', '_' and '.', and
/// not longer than `MAX_PROVIDER`.
fn provider_id(raw: &str) -> Option<String> {
    let t = raw.trim();
    let ok = !t.is_empty()
        && t.chars().count() <= MAX_PROVIDER
        && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    ok.then(|| t.to_ascii_lowercase())
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("holmbar-ai-keys-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(file.with_extension("bad"));
        file
    }

    fn entry(provider: &str, key: &str) -> KeyEntry {
        KeyEntry { provider: provider.into(), key: key.into(), model: "m".into(), ..Default::default() }
    }

    #[test]
    fn keys_are_sealed_and_saved_entries_load_back() {
        let file = temp("roundtrip");
        let entries = vec![
            KeyEntry { provider: " OpenAI ".into(), key: "sk-openai-secret-abcd".into(), model: "gpt-4o".into(), base_url: "https://ignored.example".into(), display_name: "Ignored".into() },
            KeyEntry {
                provider: " Custom ".into(),
                key: "sk-custom-secret-1234".into(),
                model: "llama-3".into(),
                base_url: "https://models.example.com/v1".into(),
                display_name: "My server".into(),
            },
        ];
        assert!(save_to(&file, &entries));
        // Store seals the whole file, so the bytes need not be valid UTF-8.
        let raw = std::fs::read(&file).unwrap();
        for entry in &entries {
            assert!(!raw.windows(entry.key.len()).any(|w| w == entry.key.as_bytes()), "keys are sealed on disk");
        }
        let got = load_from(&file);
        assert_eq!(
            got,
            [
                KeyEntry { provider: "openai".into(), key: "sk-openai-secret-abcd".into(), model: "gpt-4o".into(), base_url: String::new(), display_name: String::new() },
                KeyEntry {
                    provider: "custom".into(),
                    key: "sk-custom-secret-1234".into(),
                    model: "llama-3".into(),
                    base_url: "https://models.example.com/v1".into(),
                    display_name: "My server".into(),
                },
            ]
        );
        assert_eq!(get_in(&file, "OPENAI").as_deref(), Some("sk-openai-secret-abcd"));
        assert!(remove_in(&file, "openai"));
        assert!(!remove_in(&file, "openai"));
        assert_eq!(load_from(&file).len(), 1);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_local_provider_can_be_saved_without_a_key() {
        let file = temp("no-key");
        let entry = KeyEntry { provider: NO_KEY.into(), key: String::new(), model: "llama3.2".into(), ..Default::default() };
        assert!(save_to(&file, &[entry]));
        let got = load_from(&file);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].provider, NO_KEY);
        assert_eq!(got[0].key, "");
        assert_eq!(got[0].model, "llama3.2");
        assert_eq!(get_in(&file, NO_KEY).as_deref(), Some(""));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn mask_shows_at_most_the_last_four_characters() {
        assert_eq!(mask("sk-1234567890abcdef"), "••••cdef");
        for key in ["a", "ab", "abc", "abcd"] {
            assert_eq!(mask(key), "••••", "a short key is never shown in full: {key}");
        }
        assert_eq!(mask("abcde"), "••••bcde");
        assert_eq!(mask(""), "••••");
        let shown = mask("sk-very-secret-9876");
        assert!(shown.chars().filter(|c| *c != '•').count() <= 4);
        assert!(!shown.contains("very-secret"));
        let printed = format!("{:?}", entry("openai", "sk-very-secret-9876"));
        assert!(!printed.contains("sk-very-secret-9876") && printed.contains("9876"), "{printed}");
    }

    #[test]
    fn entry_count_and_field_lengths_are_limited() {
        let file = temp("limits");
        let entries: Vec<KeyEntry> = (0..MOST + 5).map(|i| entry(&format!("p{i}"), &format!("k{i}"))).collect();
        assert!(save_to(&file, &entries));
        let got = load_from(&file);
        assert_eq!(got.len(), MOST, "only the first entries are kept");
        assert_eq!(got.last().unwrap().provider, format!("p{}", MOST - 1));
        assert!(!set_in(&file, entry("one-more", "key")), "a new provider over the limit is refused");
        assert!(set_in(&file, entry("p3", "new-key")), "an existing provider can still change");
        assert_eq!(get_in(&file, "p3").as_deref(), Some("new-key"));

        let custom = KeyEntry {
            provider: "custom".into(),
            key: "k".repeat(MAX_KEY + 100),
            model: "m".repeat(MAX_MODEL + 100),
            base_url: "u".repeat(MAX_BASE_URL + 100),
            display_name: "d".repeat(MAX_DISPLAY_NAME + 100),
        };
        let over = KeyEntry { provider: "p".repeat(MAX_PROVIDER + 1), key: "k".into(), ..Default::default() };
        assert!(save_to(&file, &[custom, over]));
        let got = load_from(&file);
        assert_eq!(got.len(), 1, "the over-long provider id is left out");
        assert_eq!(got[0].provider, "custom");
        assert_eq!(got[0].key.chars().count(), MAX_KEY);
        assert_eq!(got[0].model.chars().count(), MAX_MODEL);
        assert_eq!(got[0].base_url.chars().count(), MAX_BASE_URL);
        assert_eq!(got[0].display_name.chars().count(), MAX_DISPLAY_NAME);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_does_not_crash() {
        let file = temp("damaged");
        std::fs::write(&file, "{\"not\": ").unwrap();
        assert!(load_from(&file).is_empty());
        let bad = file.with_extension("bad");
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "{\"not\": ");
        std::fs::remove_file(&bad).unwrap();

        let sealed_trouble = Kept { provider: "openai".into(), key: "dpapi:zz".into(), ..Default::default() };
        kept::save(&file, &[sealed_trouble]).unwrap();
        assert!(load_from(&file).is_empty(), "a key that can't be unsealed is left out");
        let _ = std::fs::remove_file(&file);
    }
}
