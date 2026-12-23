//! Bridges spoken questions to HolmBar's existing AI chat pipeline.
//! Reuses `ai::chat::keys`, `ai::chat::providers`, and `net::Net` directly —
//! no duplicate provider config, no hardcoded API keys.

use crate::ai::chat::keys;
use crate::ai::chat::providers;
use crate::ai::chat::{Message, Role};
use crate::i18n::tr;
use crate::log;
use crate::net::Net;

/// Adaptive formatting guide appended to voice AI questions so responses are
/// clean, scannable, and well-structured inside the HolmBar notch across all
/// configured providers (OpenAI-compatible, Groq, Anthropic, Gemini, Ollama).
const NOTCH_FORMAT_GUIDE: &str = "\
Answer concisely and clearly for display in a compact desktop notch. \
Adapt your formatting naturally to the question (do not force one rigid template):
- For math problems: show the problem, step-by-step calculation, and clear final answer.
- For theoretical or educational questions: start with a short heading (# Heading), give a simple definition, list key points as concise bullets (- point), and include a brief example when helpful.
- For programming questions: briefly explain the approach, then provide clean, readable code in a fenced code block (```lang ... ```).
- For general questions: use short headings and bullet points where appropriate, avoiding long walls of text.
Keep important information intact and skip unnecessary filler.\n\nUser question: ";

/// Sends a single spoken question through the user's configured AI provider and
/// model, returning the assistant's response or a short error sentence.
///
/// Prefers the first saved provider that has an API key configured; falls back
/// to Ollama (no key required) when none are saved. Blocks on the network call;
/// call from a worker thread with COM initialised, never from the UI thread.
pub fn ask_ai(question: &str) -> Result<String, String> {
    let text = question.trim();
    if text.is_empty() {
        return Err(tr("I didn't catch that").into());
    }

    let entries = keys::load();
    let list = providers::choices(&entries);
    // Prefer a configured keyed provider over the default Ollama fallback.
    let choice = list
        .iter()
        .find(|c| c.id != providers::OLLAMA)
        .or_else(|| list.first())
        .ok_or_else(|| tr("Add an API key in Settings.").to_string())?;

    let provider = providers::get(&choice.id)
        .ok_or_else(|| tr("Add an API key in Settings.").to_string())?;
    let entry = entries.iter().find(|e| e.provider == choice.id);
    let key = entry.map(|e| e.key.as_str()).unwrap_or_default();
    let base_url = entry.map(|e| e.base_url.as_str()).unwrap_or_default();

    let messages = [Message {
        role: Role::User,
        text: format!("{NOTCH_FORMAT_GUIDE}{text}"),
    }];
    let prepared = providers::prepare(provider, key, &choice.model, base_url, &messages)?;
    let has_saved_key = entry.is_some_and(|e| !e.key.trim().is_empty());
    log::debug(&format!(
        "voice ai: sending request (provider={}, model={}, has_key={has_saved_key})",
        choice.id, choice.model
    ));

    let client = Net::new().map_err(|e| {
        log::debug(&format!("voice ai setup failed: {:#010x}", e.code().0));
        providers::parse_reply(prepared.dialect, 0, "").unwrap_err()
    })?;

    match client.post_json(&prepared.url, &prepared.headers, &prepared.body) {
        Ok(Some((status, reply))) => {
            log::debug(&format!("voice ai: completed (provider={}, status={status})", choice.id));
            providers::parse_reply(prepared.dialect, status, &reply)
        }
        Ok(None) => {
            log::debug(&format!("voice ai: empty/oversized reply (provider={})", choice.id));
            providers::parse_reply(prepared.dialect, 200, "")
        }
        Err(e) => {
            log::debug(&format!("voice ai request failed (provider={}): {:#010x}", choice.id, e.code().0));
            if choice.id == providers::OLLAMA && !has_saved_key {
                Err("Add an API key in Settings (or start Ollama) to answer questions.".into())
            } else {
                providers::parse_reply(prepared.dialect, 0, "")
            }
        }
    }
}

/// Optional TTS hook kept separate from ASR and AI response rendering so
/// `sherpa-onnx` speech synthesis can be enabled later without changing either.
pub fn speak_if_ready(text: &str, tts: Option<&crate::voice::sherpa::Tts>) {
    if let Some(engine) = tts {
        if let Err(e) = engine.generate_samples(text, 0, 1.0) {
            log::debug(&format!("voice tts failed: {e}"));
        }
    }
}
