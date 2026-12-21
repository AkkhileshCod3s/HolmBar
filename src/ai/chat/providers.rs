//! AI chat providers, the requests they take and the answers they give.
//! Only `prepare` and `parse_reply` touch the wire format; keys stay in the
//! headers of a `Prepared` request and are never logged or shown.

use serde_json::{Value, json};

use super::keys::{CUSTOM, KeyEntry, NO_KEY};
use super::{Message, Role};
use crate::i18n::tr;
use crate::net::url_encode;

/// The provider id for the local server that needs no key.
pub const OLLAMA: &str = NO_KEY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    OpenAi,
    Anthropic,
    Gemini,
    Ollama,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub dialect: Dialect,
    pub default_model: &'static str,
    pub needs_key: bool,
    /// The endpoint, or for Gemini the model URL prefix.
    pub url: &'static str,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "openai",
        name: "OpenAI",
        dialect: Dialect::OpenAi,
        default_model: "gpt-4o-mini",
        needs_key: true,
        url: "https://api.openai.com/v1/chat/completions",
    },
    Provider {
        id: "anthropic",
        name: "Anthropic",
        dialect: Dialect::Anthropic,
        default_model: "claude-3-5-sonnet-latest",
        needs_key: true,
        url: "https://api.anthropic.com/v1/messages",
    },
    Provider {
        id: "gemini",
        name: "Google Gemini",
        dialect: Dialect::Gemini,
        default_model: "gemini-2.0-flash",
        needs_key: true,
        url: "https://generativelanguage.googleapis.com/v1beta/models/",
    },
    Provider {
        id: "deepseek",
        name: "DeepSeek",
        dialect: Dialect::OpenAi,
        default_model: "deepseek-chat",
        needs_key: true,
        url: "https://api.deepseek.com/chat/completions",
    },
    Provider {
        id: "mistral",
        name: "Mistral",
        dialect: Dialect::OpenAi,
        default_model: "mistral-small-latest",
        needs_key: true,
        url: "https://api.mistral.ai/v1/chat/completions",
    },
    Provider {
        id: "groq",
        name: "Groq",
        dialect: Dialect::OpenAi,
        default_model: "llama-3.3-70b-versatile",
        needs_key: true,
        url: "https://api.groq.com/openai/v1/chat/completions",
    },
    Provider {
        id: "openrouter",
        name: "OpenRouter",
        dialect: Dialect::OpenAi,
        default_model: "openai/gpt-4o-mini",
        needs_key: true,
        url: "https://openrouter.ai/api/v1/chat/completions",
    },
    Provider {
        id: CUSTOM,
        name: "Custom",
        dialect: Dialect::OpenAi,
        default_model: "",
        needs_key: true,
        url: "",
    },
    Provider {
        id: OLLAMA,
        name: "Ollama",
        dialect: Dialect::Ollama,
        default_model: "llama3.2",
        needs_key: false,
        url: "http://localhost:11434/api/chat",
    },
];

pub fn get(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id.eq_ignore_ascii_case(id))
}

/// One provider the Chat view may pick, with its model.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub model: String,
}

/// The providers to offer: the ones with a saved key, plus Ollama.
pub fn choices(entries: &[KeyEntry]) -> Vec<Choice> {
    let mut out = Vec::new();
    for provider in PROVIDERS {
        if provider.id == OLLAMA {
            let model = entries
                .iter()
                .find(|e| e.provider == provider.id)
                .map(|e| e.model.as_str())
                .filter(|m| !m.is_empty())
                .unwrap_or(provider.default_model);
            out.push(Choice { id: provider.id.into(), name: provider.name.into(), model: model.into() });
            continue;
        }
        let Some(entry) = entries.iter().find(|e| e.provider == provider.id) else { continue };
        let name = if provider.id == CUSTOM && !entry.display_name.is_empty() { entry.display_name.as_str() } else { provider.name };
        let model = if entry.model.is_empty() { provider.default_model } else { entry.model.as_str() };
        out.push(Choice { id: provider.id.into(), name: name.into(), model: model.into() });
    }
    out
}

/// A request ready to send. The headers may hold the key, so this is never
/// logged or printed.
pub struct Prepared {
    pub dialect: Dialect,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// The request for `messages`, or one short sentence saying what is missing.
pub fn prepare(provider: &Provider, key: &str, model: &str, base_url: &str, messages: &[Message]) -> Result<Prepared, String> {
    let model = model.trim();
    if model.is_empty() {
        return Err(tr("Pick a model first.").into());
    }
    let key = key.trim();
    if provider.needs_key && key.is_empty() {
        return Err(tr("Add an API key in Settings.").into());
    }
    let base = if provider.id == CUSTOM { custom_endpoint(base_url)? } else { provider.url.to_string() };
    let body = match provider.dialect {
        Dialect::OpenAi => {
            let items: Vec<Value> = messages.iter().map(|m| json!({ "role": m.role.api(), "content": m.text.as_str() })).collect();
            json!({ "model": model, "messages": items }).to_string()
        }
        Dialect::Ollama => {
            let items: Vec<Value> = messages.iter().map(|m| json!({ "role": m.role.api(), "content": m.text.as_str() })).collect();
            json!({ "model": model, "messages": items, "stream": false }).to_string()
        }
        Dialect::Anthropic => {
            let items: Vec<Value> = messages.iter().map(|m| json!({ "role": m.role.api(), "content": m.text.as_str() })).collect();
            json!({ "model": model, "max_tokens": 4096, "messages": items }).to_string()
        }
        Dialect::Gemini => {
            let items: Vec<Value> = messages
                .iter()
                .map(|m| {
                    let role = if m.role == Role::Assistant { "model" } else { "user" };
                    json!({ "role": role, "parts": [{ "text": m.text.as_str() }] })
                })
                .collect();
            json!({ "contents": items }).to_string()
        }
    };
    let (url, headers) = match provider.dialect {
        Dialect::OpenAi => (base, vec![("Authorization".to_string(), format!("Bearer {key}"))]),
        Dialect::Ollama => (provider.url.to_string(), Vec::new()),
        Dialect::Anthropic => (
            provider.url.to_string(),
            vec![("x-api-key".to_string(), key.to_string()), ("anthropic-version".to_string(), "2023-06-01".to_string())],
        ),
        Dialect::Gemini => {
            let m = model.trim_start_matches("models/");
            (format!("{}{}:generateContent", provider.url, url_encode(m)), vec![("x-goog-api-key".to_string(), key.to_string())])
        }
    };
    Ok(Prepared { dialect: provider.dialect, url, headers, body })
}

fn custom_endpoint(base_url: &str) -> Result<String, String> {
    let b = base_url.trim().trim_end_matches('/');
    let lower = b.to_ascii_lowercase();
    let Some((_, rest)) = lower.split_once("://") else {
        return Err(tr("Add a web address for the custom provider.").into());
    };
    let scheme_ok = lower.starts_with("https://") || lower.starts_with("http://");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if !scheme_ok || host.is_empty() {
        return Err(tr("Add a web address for the custom provider.").into());
    }
    if lower.ends_with("/chat/completions") {
        Ok(b.to_string())
    } else {
        Ok(format!("{b}/chat/completions"))
    }
}

/// The assistant's words from an answer, or one short plain sentence saying
/// what went wrong. Never the key, the request or the raw answer.
pub fn parse_reply(dialect: Dialect, status: u16, body: &str) -> Result<String, String> {
    if status == 0 {
        return Err(tr("The provider couldn't be reached. Check the internet connection.").into());
    }
    if !(200..300).contains(&status) {
        let sentence = match status {
            401 | 403 => tr("The provider refused the key. Check it in Settings."),
            429 => tr("The provider is busy right now. Try again in a moment."),
            500..=599 => tr("The provider had a problem. Try again later."),
            _ => tr("The provider couldn't answer that request. Check the model name."),
        };
        return Err(sentence.into());
    }
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Err(unreadable());
    };
    let text = match dialect {
        Dialect::OpenAi => value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|list| list.first())
            .and_then(|choice| choice.get("message"))
            .and_then(|message| message.get("content"))
            .and_then(Value::as_str)
            .map(str::to_string),
        Dialect::Ollama => value
            .get("message")
            .and_then(|message| message.get("content"))
            .and_then(Value::as_str)
            .map(str::to_string),
        Dialect::Anthropic => value.get("content").and_then(Value::as_array).map(|blocks| {
            blocks.iter().filter_map(|block| block.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n")
        }),
        Dialect::Gemini => value
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|list| list.first())
            .and_then(|candidate| candidate.get("content"))
            .and_then(|content| content.get("parts"))
            .and_then(Value::as_array)
            .map(|parts| parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("")),
    };
    match text.map(|t| t.trim().to_string()) {
        Some(t) if !t.is_empty() => Ok(t),
        _ => Err(unreadable()),
    }
}

fn unreadable() -> String {
    tr("The provider sent an answer that couldn't be read.").into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::chat::Message;

    fn entry(provider: &str, model: &str, base_url: &str, display_name: &str) -> KeyEntry {
        KeyEntry {
            provider: provider.into(),
            key: "sk-test-secret".into(),
            model: model.into(),
            base_url: base_url.into(),
            display_name: display_name.into(),
        }
    }

    fn ask(text: &str) -> Message {
        Message { role: Role::User, text: text.into() }
    }

    fn header<'a>(prepared: &'a Prepared, name: &str) -> Option<&'a str> {
        prepared.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    #[test]
    fn only_saved_providers_and_ollama_are_offered() {
        let saved = [
            entry("openai", "gpt-4o", "", ""),
            entry("custom", "llama-3", "https://models.example.com/v1", "My server"),
            entry("unknown", "x", "", ""),
        ];
        let list = choices(&saved);
        assert_eq!(list.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["openai", "custom", "ollama"]);
        assert_eq!(list[0].model, "gpt-4o");
        assert_eq!(list[1].name, "My server");
        assert_eq!(list[1].model, "llama-3");
        assert_eq!(list[2].name, "Ollama");
        assert_eq!(list[2].model, "llama3.2");
        assert_eq!(choices(&[]).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["ollama"]);
    }

    #[test]
    fn default_models_fill_in_when_none_was_saved() {
        let saved = [entry("openai", "", "", ""), entry("custom", "", "https://x.example/v1", "")];
        let list = choices(&saved);
        assert_eq!(list[0].model, "gpt-4o-mini");
        assert_eq!(list[1].name, "Custom");
        assert_eq!(list[1].model, "", "a custom server has no known default model");
    }

    #[test]
    fn open_ai_requests_carry_the_key_header_and_messages() {
        let p = get("openai").unwrap();
        let prepared = prepare(p, "sk-test-secret", "gpt-4o", "", &[ask("hi")]).unwrap();
        assert_eq!(prepared.dialect, Dialect::OpenAi);
        assert_eq!(prepared.url, "https://api.openai.com/v1/chat/completions");
        assert_eq!(header(&prepared, "Authorization"), Some("Bearer sk-test-secret"));
        let body: Value = serde_json::from_str(&prepared.body).unwrap();
        assert_eq!(body["model"], "gpt-4o");
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "hi");
    }

    #[test]
    fn anthropic_and_gemini_use_their_own_wire_shapes() {
        let a = prepare(get("anthropic").unwrap(), "sk-test-secret", "claude-3-5-sonnet-latest", "", &[ask("hi")]).unwrap();
        assert_eq!(a.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(header(&a, "x-api-key"), Some("sk-test-secret"));
        assert_eq!(header(&a, "anthropic-version"), Some("2023-06-01"));
        let body: Value = serde_json::from_str(&a.body).unwrap();
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(body["messages"][0]["role"], "user");

        let g = prepare(get("gemini").unwrap(), "sk-test-secret", "models/gemini 2.0", "", &[ask("hi")]).unwrap();
        assert_eq!(g.url, "https://generativelanguage.googleapis.com/v1beta/models/gemini%202.0:generateContent");
        assert_eq!(header(&g, "x-goog-api-key"), Some("sk-test-secret"));
        let body: Value = serde_json::from_str(&g.body).unwrap();
        assert_eq!(body["contents"][0]["role"], "user");
        assert_eq!(body["contents"][0]["parts"][0]["text"], "hi");
    }

    #[test]
    fn ollama_needs_no_key_and_asks_for_a_plain_answer() {
        let prepared = prepare(get(OLLAMA).unwrap(), "", "llama3.2", "", &[ask("hi")]).unwrap();
        assert_eq!(prepared.url, "http://localhost:11434/api/chat");
        assert!(prepared.headers.is_empty());
        let body: Value = serde_json::from_str(&prepared.body).unwrap();
        assert_eq!(body["model"], "llama3.2");
        assert_eq!(body["stream"], false);
        assert_eq!(body["messages"][0]["content"], "hi");
    }

    #[test]
    fn a_custom_server_joins_the_chat_path_once() {
        let p = get(CUSTOM).unwrap();
        let base = prepare(p, "sk-test-secret", "m", "https://models.example.com/v1", &[ask("hi")]).unwrap();
        assert_eq!(base.url, "https://models.example.com/v1/chat/completions");
        let full = prepare(p, "sk-test-secret", "m", "https://models.example.com/v1/chat/completions/", &[ask("hi")]).unwrap();
        assert_eq!(full.url, "https://models.example.com/v1/chat/completions");
        for bad in ["", "models.example.com/v1", "ftp://x/y", "https://"] {
            assert!(prepare(p, "sk-test-secret", "m", bad, &[ask("hi")]).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_missing_key_or_model_is_refused_before_sending() {
        assert!(prepare(get("openai").unwrap(), " ", "gpt-4o", "", &[ask("hi")]).is_err());
        assert!(prepare(get("openai").unwrap(), "sk-test-secret", " ", "", &[ask("hi")]).is_err());
        assert!(prepare(get(OLLAMA).unwrap(), "", "", "", &[ask("hi")]).is_err());
    }

    #[test]
    fn answers_are_read_from_each_dialect() {
        let openai = r#"{"choices":[{"message":{"role":"assistant","content":"  Hello there  "}}]}"#;
        assert_eq!(parse_reply(Dialect::OpenAi, 200, openai), Ok("Hello there".to_string()));
        let ollama = r#"{"message":{"role":"assistant","content":"Hello there"}}"#;
        assert_eq!(parse_reply(Dialect::Ollama, 200, ollama), Ok("Hello there".to_string()));
        let anthropic = r#"{"content":[{"type":"text","text":"Hello"},{"type":"tool_use"},{"type":"text","text":"there"}]}"#;
        assert_eq!(parse_reply(Dialect::Anthropic, 200, anthropic), Ok("Hello\nthere".to_string()));
        let gemini = r#"{"candidates":[{"content":{"parts":[{"text":"Hello "},{"text":"there"}]}}]}"#;
        assert_eq!(parse_reply(Dialect::Gemini, 200, gemini), Ok("Hello there".to_string()));
    }

    #[test]
    fn failures_become_one_short_sentence_without_the_body_or_key() {
        let secret_body = r#"{"error":"bad key sk-test-secret"}"#;
        for (status, dialect) in [
            (401, Dialect::OpenAi),
            (403, Dialect::Anthropic),
            (429, Dialect::Gemini),
            (404, Dialect::Ollama),
            (500, Dialect::OpenAi),
            (0, Dialect::OpenAi),
        ] {
            let sentence = parse_reply(dialect, status, secret_body).unwrap_err();
            assert!(!sentence.is_empty() && !sentence.contains('\n'), "{sentence}");
            assert!(!sentence.contains("sk-test-secret") && !sentence.contains('{'), "{sentence}");
            assert!(sentence.ends_with('.'), "{sentence}");
        }
        assert_eq!(
            parse_reply(Dialect::OpenAi, 401, secret_body),
            parse_reply(Dialect::OpenAi, 403, "other"),
            "the same kind of failure gives the same plain sentence"
        );
        for body in ["not json", "{}", r#"{"choices":[]}"#, r#"{"choices":[{"message":{"content":"  "}}]}"#] {
            let sentence = parse_reply(Dialect::OpenAi, 200, body).unwrap_err();
            assert!(!sentence.is_empty() && !sentence.contains('{'), "{sentence}");
        }
        assert!(parse_reply(Dialect::Anthropic, 200, "{}").is_err());
        assert!(parse_reply(Dialect::Gemini, 200, r#"{"candidates":[]}"#).is_err());
        assert!(parse_reply(Dialect::Ollama, 200, "{}").is_err());
    }
}
