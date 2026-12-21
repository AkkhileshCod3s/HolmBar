//! Ai chat: providers, the user's own keys and the talk sent to them.

pub mod keys;
pub mod providers;

/// Who said a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    pub fn api(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub text: String,
}

/// The most messages one request sends: the last ones of the talk so far.
pub const MOST_SENT: usize = 20;

/// What came back for a request made from the Chat view.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    /// The assistant's answer, or one short sentence saying what went wrong.
    pub answer: Result<String, String>,
}

/// The messages to send: the last `limit`, starting with the user's, and
/// with turns by the same speaker put together so every provider takes them.
pub fn messages_to_send(history: &[Message], limit: usize) -> Vec<Message> {
    if limit == 0 {
        return Vec::new();
    }
    let start = history.len().saturating_sub(limit);
    let mut out: Vec<Message> = Vec::new();
    for message in &history[start..] {
        if out.is_empty() && message.role != Role::User {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.role == message.role => {
                if !last.text.is_empty() && !message.text.is_empty() {
                    last.text.push_str("\n\n");
                }
                last.text.push_str(&message.text);
            }
            _ => out.push(message.clone()),
        }
    }
    out
}

/// The text to send for what was typed; `None` when it is only spaces.
pub fn prompt(input: &str) -> Option<String> {
    let t = input.trim();
    (!t.is_empty()).then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(text: &str) -> Message {
        Message { role: Role::User, text: text.into() }
    }

    fn assistant(text: &str) -> Message {
        Message { role: Role::Assistant, text: text.into() }
    }

    #[test]
    fn history_sent_is_capped_to_the_last_messages() {
        let talk: Vec<Message> = (0..30).map(|i| if i % 2 == 0 { user(&format!("u{i}")) } else { assistant(&format!("a{i}")) }).collect();
        let sent = messages_to_send(&talk, 20);
        assert_eq!(sent.len(), 20);
        assert_eq!(sent[0], user("u10"));
        assert_eq!(sent.last().unwrap(), &assistant("a29"));
        assert!(messages_to_send(&talk, 0).is_empty());
    }

    #[test]
    fn a_trimmed_talk_starts_with_the_user_and_keeps_turns_alternating() {
        let talk = [assistant("old"), user("hi"), assistant("hello"), user("again")];
        let sent = messages_to_send(&talk, 2);
        assert_eq!(sent, [user("again")], "a leading assistant is dropped");
        let whole = messages_to_send(&talk, 4);
        assert_eq!(whole, [user("hi"), assistant("hello"), user("again")]);
        let trimmed = messages_to_send(&[assistant("old"), user("hi"), assistant("hello")], 3);
        assert_eq!(trimmed, [user("hi"), assistant("hello")]);

        let orphan = [user("one"), assistant("answer"), user("failed one"), user("retry")];
        let merged = messages_to_send(&orphan, 20);
        assert_eq!(merged, [user("one"), assistant("answer"), user("failed one\n\nretry")]);
        assert!(merged.windows(2).all(|pair| pair[0].role != pair[1].role));
        assert_eq!(merged[0].role, Role::User);
    }

    #[test]
    fn empty_input_is_not_sent() {
        assert_eq!(prompt("  hello \n"), Some("hello".to_string()));
        assert_eq!(prompt(" \t\n "), None);
        assert_eq!(prompt(""), None);
    }
}
