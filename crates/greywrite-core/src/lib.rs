//! Platform-free core for Greywrite: config, prompt building, output fitting,
//! trigger policy, local typo engine, acceptance splitting, style memory,
//! stats and the OpenAI-compatible HTTP client.

pub mod accept;
pub mod api;
pub mod config;
pub mod fit;
pub mod policy;
pub mod prompt;
pub mod stats;
pub mod style;
pub mod typo;

pub use api::{ApiError, OpenAiClient};
pub use config::Config;
pub use fit::clean_completion;
pub use prompt::{build_messages, ChatMessage};
pub use style::StyleStore;
pub use typo::{check_typo, TypoFix};

/// Quick self-check used by `greywrite --selftest` and CI smoke tests.
pub fn selftest() -> Result<(), String> {
    let cfg = Config::default();
    cfg.clone().sanitize();
    if cfg.base_url.is_empty() || cfg.max_words == 0 {
        return Err("config defaults invalid".into());
    }

    let msgs = build_messages("I saw teh ", "", "selftest.exe", cfg.max_words, &[]);
    if msgs.len() != 2 || !msgs[1].content.contains("I saw teh ") {
        return Err("prompt builder failed".into());
    }

    match clean_completion("world. How are you?", "Hello", "", cfg.max_words) {
        Some(s) if s == " world. How are you?" => {}
        other => return Err(format!("clean_completion unexpected: {other:?}")),
    }

    match check_typo("I saw teh ") {
        Some(f) if f.original == "teh" && f.replacement == "the" => {}
        other => return Err(format!("typo engine unexpected: {other:?}")),
    }

    let (chunk, rest) = accept::next_phrase(" world. Next");
    if chunk != " world." || rest != " Next" {
        return Err("phrase splitting failed".into());
    }
    let (word, rest) = accept::next_word("world. Next");
    if word != "world. " || rest != "Next" {
        return Err("word splitting failed".into());
    }

    if !policy::should_request("Hello world", "", &cfg) {
        return Err("policy rejected valid context".into());
    }
    if policy::should_request("Hi", "", &cfg) {
        return Err("policy accepted too-short context".into());
    }

    let ep = api::endpoint(&cfg.base_url, "chat/completions");
    if ep != "http://127.0.0.1:8399/v1/chat/completions" {
        return Err(format!("endpoint resolution failed: {ep}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn selftest_passes() {
        super::selftest().unwrap();
    }
}
