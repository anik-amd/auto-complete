use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Default OpenLapwing local gateway endpoint.
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8399/v1";
pub const DEFAULT_MODEL: &str = "auto";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// OpenAI-compatible base URL, e.g. `http://127.0.0.1:8399/v1`.
    pub base_url: String,
    /// Optional bearer token. Empty for keyless local gateways.
    pub api_key: String,
    /// Model id; `auto` lets OpenLapwing route.
    pub model: String,
    pub enabled: bool,
    pub fix_typos: bool,
    pub learn_style: bool,
    /// Mirrors the HKCU Run registry value; maintained by the app.
    pub autostart: bool,
    /// Pause after last edit before asking for a completion.
    pub debounce_ms: u64,
    /// Upper bound on words in a completion.
    pub max_words: u32,
    pub temperature: f32,
    /// Characters of text read before the caret.
    pub context_chars: usize,
    /// Characters of text read after the caret.
    pub after_chars: usize,
    /// HTTP timeout for completion requests.
    pub request_timeout_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            api_key: String::new(),
            model: DEFAULT_MODEL.to_string(),
            enabled: true,
            fix_typos: true,
            learn_style: true,
            autostart: false,
            debounce_ms: 350,
            max_words: 8,
            temperature: 0.3,
            context_chars: 1000,
            after_chars: 400,
            request_timeout_ms: 6000,
        }
    }
}

impl Config {
    /// Clamp values into sane ranges. Never trusts a hand-edited config file.
    pub fn sanitize(&mut self) {
        self.base_url = self.base_url.trim().to_string();
        if self.base_url.is_empty() {
            self.base_url = DEFAULT_BASE_URL.to_string();
        }
        self.api_key = self.api_key.trim().to_string();
        self.model = self.model.trim().to_string();
        if self.model.is_empty() {
            self.model = DEFAULT_MODEL.to_string();
        }
        self.debounce_ms = self.debounce_ms.clamp(80, 3000);
        self.max_words = self.max_words.clamp(1, 40);
        if !self.temperature.is_finite() {
            self.temperature = 0.3;
        }
        self.temperature = self.temperature.clamp(0.0, 1.5);
        self.context_chars = self.context_chars.clamp(200, 6000);
        self.after_chars = self.after_chars.clamp(50, 4000);
        self.request_timeout_ms = self.request_timeout_ms.clamp(500, 60_000);
    }

    pub fn max_tokens(&self) -> u32 {
        // Roughly 1.6 tokens per word plus a small margin for punctuation.
        ((self.max_words as f32 * 2.0).ceil() as u32 + 6).clamp(12, 128)
    }

    /// Load config from `path`. Returns `(config, existed)`. A corrupt file
    /// yields defaults, but `existed` stays true so it is not mistaken for a
    /// first run and overwritten without the user seeing Settings.
    pub fn load_or_default(path: &Path) -> (Config, bool) {
        match fs::read_to_string(path) {
            Ok(text) => {
                let mut cfg: Config = serde_json::from_str(&text).unwrap_or_default();
                cfg.sanitize();
                (cfg, true)
            }
            Err(_) => (Config::default(), false),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut clean = self.clone();
        clean.sanitize();
        let json = serde_json::to_string_pretty(&clean)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)
    }
}

/// Directory holding config, stats and style files.
pub fn data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("Greywrite");
        }
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("greywrite-data")
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let c = Config::default();
        assert_eq!(c.base_url, DEFAULT_BASE_URL);
        assert_eq!(c.model, "auto");
        assert!(c.enabled && c.fix_typos && c.learn_style);
        assert_eq!(c.max_tokens(), 22);
    }

    #[test]
    fn sanitize_clamps_and_fills() {
        let mut c = Config {
            base_url: "   ".into(),
            model: "  ".into(),
            debounce_ms: 1,
            max_words: 500,
            temperature: f32::NAN,
            context_chars: 5,
            after_chars: 999_999,
            request_timeout_ms: 1,
            ..Default::default()
        };
        c.sanitize();
        assert_eq!(c.base_url, DEFAULT_BASE_URL);
        assert_eq!(c.model, "auto");
        assert_eq!(c.debounce_ms, 80);
        assert_eq!(c.max_words, 40);
        assert_eq!(c.temperature, 0.3);
        assert_eq!(c.context_chars, 200);
        assert_eq!(c.after_chars, 4000);
        assert_eq!(c.request_timeout_ms, 500);
    }

    #[test]
    fn partial_json_uses_defaults_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!(
            "greywrite-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("config.json");
        let (cfg, existed) = Config::load_or_default(&path);
        assert!(!existed);
        assert_eq!(cfg, Config::default());
        cfg.save(&path).unwrap();
        let (loaded, existed) = Config::load_or_default(&path);
        assert!(existed);
        assert_eq!(loaded, cfg);
        fs::write(&path, r#"{"model":"gpt-x","max_words":9999}"#).unwrap();
        let (loaded, existed) = Config::load_or_default(&path);
        assert!(existed);
        assert_eq!(loaded.model, "gpt-x");
        assert_eq!(loaded.max_words, 40);
        assert_eq!(loaded.base_url, DEFAULT_BASE_URL);
        let _ = fs::remove_dir_all(&dir);
    }
}
