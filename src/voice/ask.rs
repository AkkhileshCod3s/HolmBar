//! Bridges spoken questions to HolmBar's existing AI chat pipeline.
//! Reuses `ai::chat::keys`, `ai::chat::providers`, and `net::Net` directly —
//! no duplicate provider config, no hardcoded API keys.

use crate::ai::chat::keys;
use crate::ai::chat::providers;
use crate::ai::chat::{Message, Role};
use crate::i18n::tr;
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
    send(&prepared, choice.id == providers::OLLAMA && !has_saved_key, std::time::Duration::from_secs(14))
}

fn send(prepared: &providers::Prepared, local: bool, timeout: std::time::Duration) -> Result<String, String> {
    let client = Net::new().map_err(|_| tr("The provider couldn't be reached. Check the internet connection.").to_string())?;

    match client.post_json_with_timeout(&prepared.url, &prepared.headers, &prepared.body, timeout) {
        Ok(Some((status, reply))) => {
            providers::parse_reply(prepared.dialect, status, &reply)
        }
        Ok(None) => {
            providers::parse_reply(prepared.dialect, 200, "")
        }
        Err(_) => {
            if local {
                Err("Add an API key in Settings (or start Ollama) to answer questions.".into())
            } else {
                providers::parse_reply(prepared.dialect, 0, "")
            }
        }
    }
}

#[test]
#[ignore = "exercises Windows HTTP on loopback with a disposable local provider"]
fn voice_loopback_recovers_after_timeout_and_provider_failure() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let mut request = providers::Prepared {
        dialect: providers::Dialect::Ollama,
        url: String::new(),
        headers: Vec::new(),
        body: "{}".into(),
    };
    let normal = Duration::from_secs(5);
    // A local socket with no responder simulates a stalled chat provider.
    let stalled = TcpListener::bind("127.0.0.1:0").unwrap();
    request.url = format!("http://{}/chat", stalled.local_addr().unwrap());
    assert!(send(&request, false, Duration::from_millis(150)).is_err());
    drop(stalled);
    assert!(send(&request, true, normal).is_err());
    for (status, body) in [(503, "unavailable"), (200, "invalid"), (200, r#"{"message":{"content":"ready"}}"#)] {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        request.url = format!("http://{}/chat", server.local_addr().unwrap());
        let responder = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            socket.set_read_timeout(Some(normal)).unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n{}") {
                let mut chunk = [0; 1024];
                let n = socket.read(&mut chunk).unwrap();
                assert!(n > 0 && bytes.len() < 16384);
                bytes.extend_from_slice(&chunk[..n]);
            }
            write!(socket, "HTTP/1.1 {status} Test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        });
        let result = send(&request, false, normal);
        if body.starts_with('{') {
            assert_eq!(result.as_deref(), Ok("ready"));
        } else {
            assert!(result.is_err());
        }
        responder.join().unwrap();
    }
}
