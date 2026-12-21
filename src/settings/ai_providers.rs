//! Settings' "AI providers": one form per Chat provider, for its API key
//! (sealed, shown masked only), its model, and, for the custom server, its
//! name and base URL. The key box always starts empty: a saved key is never
//! put back on the screen in full, never logged, never copied out.

use super::widgets::{self, INSET, Pointer, R_CONTROL, WHITE, faint};
use crate::ai::chat::keys::{self, CUSTOM, KeyEntry};
use crate::ai::chat::providers::{self, OLLAMA, Provider};
use crate::config::Rgba;
use crate::i18n::tr;
use crate::layout::RectF;
use crate::ui::painter::{Align, Painter, TextStyle};
use crate::ui::textbox::TextBox;

const GOOD: Rgba = Rgba(0x5E, 0xD6, 0x7E, 0xFF);
const TROUBLE: Rgba = Rgba(0xFF, 0xC4, 0x4D, 0xFF);

/// From the row's top to the first provider, and the parts of a form.
const TOP: f32 = 58.0;
const NAME_H: f32 = 20.0;
const FIELD_H: f32 = 28.0;
const FIELD_GAP: f32 = 8.0;
const NOTE_H: f32 = 18.0;
const BUTTON_H: f32 = 30.0;
/// Between two providers; a hairline sits in the middle of it.
const FORM_GAP: f32 = 20.0;
/// Room left under the last form.
const BOTTOM: f32 = 20.0;

/// The one short sentence each outcome is reported with.
const SAVED: &str = k!("Saved.");
const REMOVED: &str = k!("Removed.");
const NEED_KEY: &str = k!("Add an API key.");
const NEED_MODEL: &str = k!("Add a model name.");
const NEED_NAME: &str = k!("Add a name for the custom provider.");
const NEED_URL: &str = k!("Use https://, or http://localhost or 127.0.0.1.");
const SAVE_FAILED: &str = k!("The provider couldn't be saved.");
const REMOVE_FAILED: &str = k!("The provider couldn't be removed.");
const NOTHING: &str = k!("There is nothing to remove.");
/// Said where Ollama's key box would be.
const NO_KEY_NOTE: &str = k!("Ollama runs on this PC and needs no key.");

/// Which box of a form a press or the keyboard means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Name,
    Url,
    Key,
    Model,
}

/// What a press does here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AiHit {
    Field(usize, FieldKind),
    Save(usize),
    Remove(usize),
}

/// The boxes a form shows, in the order they are drawn.
fn fields(p: &Provider) -> &'static [FieldKind] {
    if p.id == CUSTOM {
        &[FieldKind::Name, FieldKind::Url, FieldKind::Key, FieldKind::Model]
    } else if p.needs_key {
        &[FieldKind::Key, FieldKind::Model]
    } else {
        &[FieldKind::Model]
    }
}

/// What an empty box says in it.
fn hint(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Name => k!("Name"),
        FieldKind::Url => k!("Base URL"),
        FieldKind::Key => k!("API key"),
        FieldKind::Model => k!("Model name"),
    }
}

/// One provider's form: its boxes, what is saved (the key masked only),
/// and the values the boxes were filled with, to tell edits from.
pub struct Form {
    pub provider: &'static Provider,
    /// Whether an entry is on disk for it.
    saved: bool,
    /// Whether a key is sealed for it (never for Ollama).
    has_key: bool,
    /// The saved key as "••••abcd", for showing only.
    masked: String,
    name: TextBox,
    url: TextBox,
    /// Secret and one line; always starts empty.
    key: TextBox,
    model: TextBox,
    was_name: String,
    was_url: String,
    was_model: String,
    /// One short sentence about the last save or remove.
    pub status: Option<&'static str>,
}

/// A box that takes one line, empty or filled with `text`.
fn box_for(text: &str, secret: bool) -> TextBox {
    let mut b = TextBox::default();
    b.set_one_line(true);
    b.set_secret(secret);
    b.set(text);
    b
}

/// One form per provider, filled from what `entries` has saved.
pub fn forms_from(entries: &[KeyEntry]) -> Vec<Form> {
    providers::PROVIDERS
        .iter()
        .map(|p| {
            let e = entries.iter().find(|e| e.provider == p.id);
            let has_key = p.needs_key && e.is_some_and(|e| !e.key.is_empty());
            let masked = e.filter(|_| has_key).map_or(String::new(), |e| keys::mask(&e.key));
            let model = e.map(|e| e.model.as_str()).filter(|m| !m.is_empty()).unwrap_or(p.default_model);
            let custom = p.id == CUSTOM;
            let name = if custom { e.map_or("", |e| e.display_name.as_str()) } else { "" };
            let url = if custom { e.map_or("", |e| e.base_url.as_str()) } else { "" };
            Form {
                provider: p,
                saved: e.is_some(),
                has_key,
                masked,
                name: box_for(name, false),
                url: box_for(url, false),
                key: box_for("", true),
                model: box_for(model, false),
                was_name: name.to_string(),
                was_url: url.to_string(),
                was_model: model.to_string(),
                status: None,
            }
        })
        .collect()
}

/// One form per provider, from what is sealed on disk.
pub fn load_forms() -> Vec<Form> {
    forms_from(&keys::list())
}

impl Form {
    /// The box for `kind`, when this form shows one.
    pub fn field(&mut self, kind: FieldKind) -> Option<&mut TextBox> {
        if !fields(self.provider).contains(&kind) {
            return None;
        }
        Some(match kind {
            FieldKind::Name => &mut self.name,
            FieldKind::Url => &mut self.url,
            FieldKind::Key => &mut self.key,
            FieldKind::Model => &mut self.model,
        })
    }

    /// Which of its boxes has the keyboard, if any.
    fn active(&self) -> Option<FieldKind> {
        [FieldKind::Name, FieldKind::Url, FieldKind::Key, FieldKind::Model]
            .into_iter()
            .find(|k| match k {
                FieldKind::Name => self.name.keys.active(),
                FieldKind::Url => self.url.keys.active(),
                FieldKind::Key => self.key.keys.active(),
                FieldKind::Model => self.model.keys.active(),
            })
    }

    fn field_active(&self, kind: FieldKind) -> bool {
        self.active() == Some(kind)
    }

    /// Whether what is in the boxes differs from what was loaded.
    fn changed(&self) -> bool {
        !self.key.text().trim().is_empty()
            || self.name.text() != self.was_name
            || self.url.text() != self.was_url
            || self.model.text() != self.was_model
    }

    /// The entry to seal: everything the provider needs checked, `kept`
    /// (the key already on disk) standing in for an empty key box.
    fn entry_for(&self, kept: &str) -> Result<KeyEntry, &'static str> {
        let p = self.provider;
        let custom = p.id == CUSTOM;
        let display_name = self.name.text().trim();
        if custom && display_name.is_empty() {
            return Err(NEED_NAME);
        }
        let base_url = if custom { valid_url(self.url.text())? } else { String::new() };
        let typed = self.key.text().trim();
        let key = if !p.needs_key {
            ""
        } else if !typed.is_empty() {
            typed
        } else if self.has_key && !kept.trim().is_empty() {
            kept.trim()
        } else {
            return Err(NEED_KEY);
        };
        let model = self.model.text().trim();
        if model.is_empty() && (custom || p.id == OLLAMA) {
            return Err(NEED_MODEL);
        }
        Ok(KeyEntry { provider: p.id.to_string(), key: key.to_string(), model: model.to_string(), base_url, display_name: display_name.to_string() })
    }
}

/// The base address as it is kept: trimmed, without its last slash, https
/// with a host, or http only to this PC; its own case and path stay.
fn valid_url(raw: &str) -> Result<String, &'static str> {
    let t = raw.trim().trim_end_matches('/');
    if t.is_empty() || t.chars().count() > keys::MAX_BASE_URL {
        return Err(NEED_URL);
    }
    let lower = t.to_ascii_lowercase();
    let Some((scheme, rest)) = lower.split_once("://") else { return Err(NEED_URL) };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("");
    let ok = match scheme {
        "https" => !name.is_empty(),
        "http" => name == "localhost" || name == "127.0.0.1",
        _ => false,
    };
    ok.then(|| t.to_string()).ok_or(NEED_URL)
}

/// Seals what the form holds; the error, like the status left on the form,
/// is one short sentence. The key is never logged or shown.
pub fn save(form: &mut Form) -> Result<(), &'static str> {
    let kept = if form.has_key { keys::get_key(form.provider.id).unwrap_or_default() } else { String::new() };
    let done = form.entry_for(&kept).and_then(|entry| {
        let masked = if entry.key.is_empty() { String::new() } else { keys::mask(&entry.key) };
        if keys::set_key(entry) { Ok(masked) } else { Err(SAVE_FAILED) }
    });
    match done {
        Ok(masked) => {
            form.saved = true;
            form.has_key = form.provider.needs_key;
            form.masked = masked;
            form.key.set("");
            // The boxes show what was written, trimmed as it is kept.
            form.was_name = form.name.text().trim().to_string();
            form.was_url = form.url.text().trim().to_string();
            form.was_model = form.model.text().trim().to_string();
            form.name.set(&form.was_name);
            form.url.set(&form.was_url);
            form.model.set(&form.was_model);
            form.status = Some(SAVED);
            Ok(())
        }
        Err(said) => {
            form.status = Some(said);
            Err(said)
        }
    }
}

/// Forgets the form's provider; the sealed key goes with it.
pub fn remove(form: &mut Form) -> Result<(), &'static str> {
    let done = if !form.saved { Err(NOTHING) } else if keys::remove_key(form.provider.id) { Ok(()) } else { Err(REMOVE_FAILED) };
    match done {
        Ok(()) => {
            form.saved = false;
            form.has_key = false;
            form.masked.clear();
            form.key.set("");
            form.was_name.clear();
            form.was_url.clear();
            form.was_model = form.provider.default_model.to_string();
            form.name.set("");
            form.url.set("");
            form.model.set(&form.was_model);
            form.status = Some(REMOVED);
        }
        Err(said) => form.status = Some(said),
    }
    done
}

/// Which form has the keyboard, and which of its boxes.
pub fn active_index(forms: &[Form]) -> Option<(usize, FieldKind)> {
    forms.iter().enumerate().find_map(|(i, f)| f.active().map(|k| (i, k)))
}

/// Whether any form differs from what was loaded: a reload would lose it.
pub fn dirty(forms: &[Form]) -> bool {
    forms.iter().any(Form::changed)
}

/// Every box gives up the keyboard.
pub fn release_all(forms: &mut [Form]) {
    for f in forms {
        for kind in [FieldKind::Name, FieldKind::Url, FieldKind::Key, FieldKind::Model] {
            if let Some(t) = f.field(kind)
                && t.keys.active()
            {
                t.keys.release();
            }
        }
    }
}

/// How tall one form is.
fn form_h(p: &Provider) -> f32 {
    let note = if p.id == OLLAMA { FIELD_GAP + NOTE_H } else { 0.0 };
    NAME_H + note + fields(p).len() as f32 * (FIELD_GAP + FIELD_H) + FIELD_GAP + BUTTON_H
}

/// The row's height with a form for every provider.
pub fn height(_w: f32) -> f32 {
    let n = providers::PROVIDERS.len();
    TOP + providers::PROVIDERS.iter().map(form_h).sum::<f32>() + (n - 1) as f32 * FORM_GAP + BOTTOM
}

/// Draws the forms under the row's label; `hits` collects what a press does.
pub fn draw(p: &mut Painter, ptr: &Pointer, r: RectF, forms: &mut [Form], hits: &mut Vec<(RectF, AiHit)>) {
    let x0 = r.x + INSET;
    let w = r.w - 2.0 * INSET;
    let mut y = r.y + TOP;
    for (i, f) in forms.iter_mut().enumerate() {
        if i > 0 {
            widgets::hairline(p, x0, y - FORM_GAP / 2.0, w);
        }
        let prov = f.provider;
        let name = TextStyle { size: 12.5, weight: 600, color: WHITE, ..TextStyle::default() };
        p.text(prov.name, RectF { x: x0, y, w: w * 0.5, h: NAME_H }, &name);
        if !f.masked.is_empty() {
            let masked = TextStyle { size: 12.0, color: faint(0x9E), align: Align::Right, mono: true, ..TextStyle::default() };
            p.text(&f.masked, RectF { x: x0 + w * 0.5, y, w: w * 0.5, h: NAME_H }, &masked);
        }
        y += NAME_H;
        if prov.id == OLLAMA {
            y += FIELD_GAP;
            let note = TextStyle { size: 12.0, color: faint(0x80), ..TextStyle::default() };
            p.text(tr(NO_KEY_NOTE), RectF { x: x0, y, w, h: NOTE_H }, &note);
            y += NOTE_H;
        }
        for kind in fields(prov) {
            y += FIELD_GAP;
            let b = RectF { x: x0, y, w, h: FIELD_H };
            p.round_rect(b, R_CONTROL, faint(0x0B));
            if f.field_active(*kind) {
                p.round_rect_stroke(b, R_CONTROL, 1.5, p.theme.accent);
            } else {
                p.round_rect_stroke(b, R_CONTROL, 1.0, faint(0x18));
            }
            if let Some(t) = f.field(*kind) {
                t.draw(p, RectF { x: b.x + 10.0, y: b.y + 4.0, w: b.w - 20.0, h: b.h - 8.0 }, tr(hint(*kind)), 12.5);
            }
            hits.push((b, AiHit::Field(i, *kind)));
            y += FIELD_H;
        }
        y += FIELD_GAP;
        let save = widgets::button(p, ptr, x0, y, tr("Save"));
        hits.push((save, AiHit::Save(i)));
        let off = widgets::button(p, ptr, save.x + save.w + 10.0, y, tr("Remove"));
        hits.push((off, AiHit::Remove(i)));
        if let Some(said) = f.status {
            let good = said == SAVED || said == REMOVED;
            let st = TextStyle { size: 12.0, color: if good { GOOD } else { TROUBLE }, ..TextStyle::default() };
            let sx = off.x + off.w + 12.0;
            p.text(tr(said), RectF { x: sx, y: y + 5.0, w: (x0 + w - sx).max(0.0), h: BUTTON_H - 10.0 }, &st);
        }
        y += BUTTON_H + FORM_GAP;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(provider: &str, key: &str, model: &str, base_url: &str, display_name: &str) -> KeyEntry {
        KeyEntry { provider: provider.into(), key: key.into(), model: model.into(), base_url: base_url.into(), display_name: display_name.into() }
    }

    fn form<'a>(forms: &'a mut [Form], id: &str) -> &'a mut Form {
        forms.iter_mut().find(|f| f.provider.id == id).expect("provider")
    }

    #[test]
    fn urls_are_https_with_a_host_or_the_loopback() {
        assert_eq!(valid_url("  https://models.example.com/v1/  ").unwrap(), "https://models.example.com/v1");
        assert_eq!(valid_url("https://x.example:8443/a/b?c=1").unwrap(), "https://x.example:8443/a/b?c=1");
        assert_eq!(valid_url("http://localhost:11434/api/").unwrap(), "http://localhost:11434/api");
        assert_eq!(valid_url("http://127.0.0.1").unwrap(), "http://127.0.0.1");
        assert_eq!(valid_url("HTTP://LocalHost/x").unwrap(), "HTTP://LocalHost/x", "an accepted address keeps its case and path");
        for bad in [
            "",
            "   ",
            "/",
            "models.example.com/v1",
            "ftp://x/y",
            "https://",
            "http://",
            "http://example.com/v1",
            "http://192.168.0.1/",
            "http://localhost.evil.com",
            "http://127.0.0.2",
        ] {
            assert_eq!(valid_url(bad), Err(NEED_URL), "{bad}");
        }
        let too_long = format!("https://x.example/{}", "p".repeat(keys::MAX_BASE_URL));
        assert_eq!(valid_url(&too_long), Err(NEED_URL), "over the limit");
    }

    #[test]
    fn forms_show_the_saved_state_without_the_key() {
        let forms = forms_from(&[
            entry("openai", "sk-openai-secret-abcd", "gpt-4o", "", ""),
            entry("custom", "sk-custom-secret-1234", "llama-3", "https://models.example.com/v1", "My server"),
        ]);
        assert_eq!(forms.len(), providers::PROVIDERS.len(), "one form per provider");
        let openai = &forms[0];
        assert_eq!(openai.provider.id, "openai");
        assert!(openai.saved && openai.has_key);
        assert_eq!(openai.masked, "••••abcd");
        assert_eq!(openai.model.text(), "gpt-4o");
        assert_eq!(openai.key.text(), "", "the key box starts empty");
        let custom = forms.iter().find(|f| f.provider.id == CUSTOM).unwrap();
        assert_eq!(custom.name.text(), "My server");
        assert_eq!(custom.url.text(), "https://models.example.com/v1");
        assert_eq!(custom.key.text(), "");
        let empty = forms_from(&[]);
        let gemini = empty.iter().find(|f| f.provider.id == "gemini").unwrap();
        assert!(!gemini.saved && !gemini.has_key && gemini.masked.is_empty());
        assert_eq!(gemini.model.text(), "gemini-2.0-flash", "the default model shows");
        let ollama = empty.iter().find(|f| f.provider.id == OLLAMA).unwrap();
        assert!(!ollama.has_key && ollama.masked.is_empty());
        // No box of any form holds a plaintext key.
        for f in &forms {
            for t in [f.name.text(), f.url.text(), f.key.text(), f.model.text(), &f.masked] {
                assert!(!t.contains("secret"), "{t}");
            }
        }
    }

    #[test]
    fn an_empty_key_box_keeps_the_saved_key() {
        let mut forms = forms_from(&[entry("openai", "sk-old-key-1234", "", "", "")]);
        let openai = &mut forms[0];
        assert_eq!(openai.entry_for("sk-old-key-1234").unwrap().key, "sk-old-key-1234");
        assert_eq!(openai.entry_for("sk-old-key-1234").unwrap().model, "gpt-4o-mini", "the default model fills in");
        openai.key.set("  sk-new-key-5678  ");
        let e = openai.entry_for("sk-old-key-1234").unwrap();
        assert_eq!(e.key, "sk-new-key-5678", "a typed key replaces the saved one, trimmed");
        let none = forms_from(&[]);
        assert_eq!(none[0].entry_for(""), Err(NEED_KEY), "without a saved key one is needed");
        assert_eq!(none[0].entry_for("sk-ignored"), Err(NEED_KEY), "nothing was saved, so nothing is kept");
    }

    #[test]
    fn custom_needs_every_field_and_ollama_just_the_model() {
        let mut forms = forms_from(&[]);
        let custom = form(&mut forms, CUSTOM);
        assert_eq!(custom.entry_for(""), Err(NEED_NAME));
        custom.name.set("My server");
        assert_eq!(custom.entry_for(""), Err(NEED_URL));
        custom.url.set("https://models.example.com/v1");
        assert_eq!(custom.entry_for(""), Err(NEED_KEY));
        custom.key.set("sk-custom-1234");
        assert_eq!(custom.entry_for(""), Err(NEED_MODEL));
        custom.model.set("llama-3");
        let e = custom.entry_for("").unwrap();
        assert_eq!((e.provider.as_str(), e.key.as_str(), e.model.as_str()), (CUSTOM, "sk-custom-1234", "llama-3"));
        assert_eq!((e.display_name.as_str(), e.base_url.as_str()), ("My server", "https://models.example.com/v1"));

        let ollama = form(&mut forms, OLLAMA);
        ollama.model.set(" ");
        assert_eq!(ollama.entry_for(""), Err(NEED_MODEL));
        ollama.model.set("llama3.2");
        let e = ollama.entry_for("").unwrap();
        assert_eq!(e.key, "", "Ollama is saved without a key");
        assert_eq!(e.model, "llama3.2");
    }

    #[test]
    fn only_edited_forms_are_dirty() {
        let mut forms = forms_from(&[entry("openai", "sk-old-key-1234", "gpt-4o", "", "")]);
        assert!(!dirty(&forms) && active_index(&forms).is_none());
        forms[0].model.set("gpt-4o-mini");
        assert!(dirty(&forms), "another model is an edit");
        forms[0].model.set("gpt-4o");
        assert!(!dirty(&forms), "back to what was loaded");
        forms[0].key.set("x");
        assert!(dirty(&forms), "a typed key is an edit");
        forms[0].key.set("");
        assert!(!dirty(&forms));
        // A preset has no name or URL box; the custom form has all four.
        assert!(forms[0].field(FieldKind::Url).is_none());
        assert!(forms[0].field(FieldKind::Key).is_some());
        let custom = form(&mut forms, CUSTOM);
        for kind in [FieldKind::Name, FieldKind::Url, FieldKind::Key, FieldKind::Model] {
            assert!(custom.field(kind).is_some());
        }
        release_all(&mut forms);
        assert_eq!(active_index(&forms), None);
    }

    #[test]
    fn each_form_shows_its_fields_and_the_row_holds_them_all() {
        let openai = providers::get("openai").unwrap();
        let custom = providers::get(CUSTOM).unwrap();
        let ollama = providers::get(OLLAMA).unwrap();
        assert_eq!(fields(openai), [FieldKind::Key, FieldKind::Model]);
        assert_eq!(fields(custom), [FieldKind::Name, FieldKind::Url, FieldKind::Key, FieldKind::Model]);
        assert_eq!(fields(ollama), [FieldKind::Model]);
        assert_eq!(form_h(ollama), form_h(openai) - (FIELD_GAP + FIELD_H) + (FIELD_GAP + NOTE_H));
        let h = height(640.0);
        let forms = TOP + providers::PROVIDERS.iter().map(|p| form_h(p)).sum::<f32>() + 8.0 * FORM_GAP + BOTTOM;
        assert_eq!(h, forms);
        assert!(h > TOP + NAME_H + FIELD_GAP + BUTTON_H + BOTTOM);
    }
}
