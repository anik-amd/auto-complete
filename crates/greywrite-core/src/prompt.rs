use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_string(),
            content: content.into(),
        }
    }
}

const MAX_EXAMPLES: usize = 6;
const MAX_EXAMPLE_CHARS: usize = 180;

/// Build the chat messages for an inline continuation request.
///
/// `examples` are previously accepted continuations used as lightweight
/// few-shot style hints (empty when style learning is off).
pub fn build_messages(
    before: &str,
    after: &str,
    app_name: &str,
    max_words: u32,
    examples: &[String],
) -> Vec<ChatMessage> {
    let system = format!(
        "You are the inline autocomplete engine inside a text field. \
Continue the user's text naturally from the caret. Rules:\n\
- Reply with ONLY the continuation text: no quotes, no explanations, no markdown, no newlines.\n\
- Start with a single leading space if the continuation starts a new word.\n\
- Use at most {max_words} words.\n\
- Match the language, tone, person, tense and formatting of the text before the caret.\n\
- Never repeat words that already appear immediately before or after the caret.\n\
- If the text before the caret ends mid-word, finish that word instead of restarting it.\n\
- If the text after the caret already begins with your continuation, stop before it.\n\
- If no useful continuation exists, reply with an empty string."
    );

    let mut user = String::new();
    user.push_str("Application: ");
    user.push_str(&sanitize_app_name(app_name));
    user.push('\n');

    let ex: Vec<String> = examples
        .iter()
        .map(|s| s.trim().replace(['\r', '\n'], " "))
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(&s, MAX_EXAMPLE_CHARS).to_string())
        .take(MAX_EXAMPLES)
        .collect();
    if !ex.is_empty() {
        user.push_str("Continuations the user accepted before (match this style):\n");
        for e in &ex {
            user.push_str("- ");
            user.push_str(e);
            user.push('\n');
        }
    }

    user.push_str("Text before caret:\n<<<\n");
    user.push_str(before);
    user.push_str("\n>>>\nText after caret:\n<<<\n");
    user.push_str(after);
    user.push_str("\n>>>\nContinuation:");

    vec![
        ChatMessage::new("system", system),
        ChatMessage::new("user", user),
    ]
}

fn sanitize_app_name(app: &str) -> String {
    let cleaned: String = app
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    if cleaned.trim().is_empty() {
        "unknown".to_string()
    } else {
        cleaned.trim().to_string()
    }
}

pub fn truncate_chars(s: &str, max: usize) -> &str {
    if s.chars().count() <= max {
        return s;
    }
    match s.char_indices().nth(max) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

/// Keep the last `max` characters of `s` (used for text before the caret).
pub fn tail_chars(s: &str, max: usize) -> &str {
    let count = s.chars().count();
    if count <= max {
        return s;
    }
    let skip = count - max;
    match s.char_indices().nth(skip) {
        Some((idx, _)) => &s[idx..],
        None => s,
    }
}

/// Keep the first `max` characters of `s` (used for text after the caret).
pub fn head_chars(s: &str, max: usize) -> &str {
    truncate_chars(s, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_include_context_and_limits() {
        let msgs = build_messages("I want to", "", "notepad.exe", 6, &[]);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "system");
        assert!(msgs[0].content.contains("at most 6 words"));
        assert_eq!(msgs[1].role, "user");
        assert!(msgs[1].content.contains("Application: notepad.exe"));
        assert!(msgs[1].content.contains("Text before caret:\n<<<\nI want to\n>>>"));
        assert!(msgs[1].content.contains("Text after caret:\n<<<\n\n>>>"));
        assert!(msgs[1].content.ends_with("Continuation:"));
    }

    #[test]
    fn examples_are_included_and_capped() {
        let examples: Vec<String> = (0..10).map(|i| format!("sample {i}")).collect();
        let msgs = build_messages("Hello ", "", "app", 8, &examples);
        let user = &msgs[1].content;
        assert!(user.contains("sample 9"));
        assert!(!user.contains("sample 3"));
        assert!(user.contains("match this style"));
    }

    #[test]
    fn app_name_is_sanitized() {
        assert_eq!(sanitize_app_name("bad\nname\r"), "badname");
        assert_eq!(sanitize_app_name("   "), "unknown");
    }

    #[test]
    fn char_truncation_is_utf8_safe() {
        let s = "héllo wörld";
        assert_eq!(truncate_chars(s, 3), "hé");
        assert_eq!(tail_chars(s, 4), "örld");
        assert_eq!(head_chars(s, 100), s);
        assert_eq!(tail_chars(s, 100), s);
    }
}
