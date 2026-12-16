use crate::config::Config;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub const MIN_LINE_CHARS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {

    Inline,

    Pill,
}

pub fn should_request(before: &str, after: &str, cfg: &Config) -> bool {
    if !cfg.enabled {
        return false;
    }
    let _ = after;
    let line = before.rsplit('\n').next().unwrap_or("");
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.chars().filter(|c| !c.is_whitespace()).count() < MIN_LINE_CHARS {
        return false;
    }

    if trimmed.ends_with("://") || trimmed.ends_with("\\\\") {
        return false;
    }
    true
}

pub fn should_request_manual(before: &str, cfg: &Config) -> bool {
    cfg.enabled && !before.trim().is_empty()
}

pub fn display_mode(after: &str) -> DisplayMode {
    let mut chars = after.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            ' ' | '\t' => {
                chars.next();
            }
            '\n' | '\r' => return DisplayMode::Inline,
            _ => return DisplayMode::Pill,
        }
    }
    DisplayMode::Inline
}

pub fn context_signature(before: &str, after: &str) -> u64 {
    let mut h = DefaultHasher::new();
    before.hash(&mut h);
    0xffu8.hash(&mut h);
    after.hash(&mut h);
    h.finish()
}

pub fn suffix_signature(before: &str) -> u64 {
    let mut h = DefaultHasher::new();
    before.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_config_never_requests() {
        let cfg = Config {
            enabled: false,
            ..Default::default()
        };
        assert!(!should_request("Hello world", "", &cfg));
        assert!(!should_request_manual("Hello world", &cfg));
    }

    #[test]
    fn short_or_empty_text_is_skipped() {
        let cfg = Config::default();
        assert!(!should_request("", "", &cfg));
        assert!(!should_request("Hi", "", &cfg));
        assert!(!should_request("Hello\n", "", &cfg));
        assert!(!should_request("Hello world\n  ", "", &cfg));
        assert!(should_request("The", "", &cfg));
        assert!(should_request("Hello world", "", &cfg));
        assert!(should_request("Line one\nNew line", "", &cfg));
    }

    #[test]
    fn urls_are_skipped() {
        let cfg = Config::default();
        assert!(!should_request("see https://", "", &cfg));
        assert!(should_request("see https://example.com", "", &cfg));
    }

    #[test]
    fn manual_trigger_allows_short_text() {
        let cfg = Config::default();
        assert!(should_request_manual("Hi", &cfg));
        assert!(!should_request_manual("   ", &cfg));
    }

    #[test]
    fn display_mode_depends_on_text_after_caret() {
        assert_eq!(display_mode(""), DisplayMode::Inline);
        assert_eq!(display_mode("   "), DisplayMode::Inline);
        assert_eq!(display_mode("\nnext"), DisplayMode::Inline);
        assert_eq!(display_mode(" \nnext"), DisplayMode::Inline);
        assert_eq!(display_mode("more"), DisplayMode::Pill);
        assert_eq!(display_mode(" , more"), DisplayMode::Pill);
    }

    #[test]
    fn signature_changes_with_context() {
        let a = context_signature("hello", "");
        let b = context_signature("hello ", "");
        let c = context_signature("hello", "x");
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a, context_signature("hello", ""));
    }
}
