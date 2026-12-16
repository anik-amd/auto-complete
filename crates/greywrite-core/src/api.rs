//! Minimal OpenAI-compatible HTTP client (chat completions + models).

use crate::config::Config;
use crate::prompt::ChatMessage;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

#[derive(Debug)]
pub enum ApiError {
    Network(String),
    Http { status: u16, message: String },
    Decode(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Network(m) => write!(f, "network error: {m}"),
            ApiError::Http { status, message } => write!(f, "HTTP {status}: {message}"),
            ApiError::Decode(m) => write!(f, "unexpected response: {m}"),
        }
    }
}

impl std::error::Error for ApiError {}

/// Resolve an API path (`chat/completions` or `models`) against a base URL.
/// Accepts `http://host:port`, `http://host:port/v1`, or a copied endpoint URL.
pub fn endpoint(base_url: &str, path: &str) -> String {
    let mut base = base_url.trim().trim_end_matches('/').to_string();
    for suffix in ["/chat/completions", "/models", "/completions"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.trim_end_matches('/').to_string();
            break;
        }
    }
    let path = path.trim_start_matches('/');
    if base.ends_with("/v1") {
        format!("{base}/{path}")
    } else {
        format!("{base}/v1/{path}")
    }
}

pub struct OpenAiClient {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub timeout: Duration,
}

#[derive(Serialize)]
struct ChatBody<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    max_tokens: u32,
    temperature: f32,
    stream: bool,
    n: u8,
}

#[derive(Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Option<ResponseMessage>,
}

#[derive(Deserialize)]
struct ResponseMessage {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<ModelEntry>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: String,
}

impl OpenAiClient {
    pub fn new(base_url: &str, api_key: &str, model: &str, timeout_ms: u64) -> Self {
        Self {
            base_url: base_url.to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
            timeout: Duration::from_millis(timeout_ms.max(100)),
        }
    }

    pub fn from_config(cfg: &Config) -> Self {
        Self::new(
            &cfg.base_url,
            &cfg.api_key,
            &cfg.model,
            cfg.request_timeout_ms,
        )
    }

    fn http(&self) -> Result<reqwest::blocking::Client, ApiError> {
        let connect = self.timeout.min(Duration::from_millis(2500));
        reqwest::blocking::Client::builder()
            .timeout(self.timeout)
            .connect_timeout(connect)
            .build()
            .map_err(|e| ApiError::Network(e.to_string()))
    }

    /// Request a chat completion and return the raw first-choice content.
    pub fn complete(
        &self,
        messages: &[ChatMessage],
        max_tokens: u32,
        temperature: f32,
    ) -> Result<String, ApiError> {
        let url = endpoint(&self.base_url, "chat/completions");
        let body = ChatBody {
            model: &self.model,
            messages,
            max_tokens,
            temperature,
            stream: false,
            n: 1,
        };
        let client = self.http()?;
        let mut req = client.post(&url).json(&body);
        if !self.api_key.trim().is_empty() {
            req = req.bearer_auth(self.api_key.trim());
        }
        let resp = req.send().map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(ApiError::Http {
                status: status.as_u16(),
                message: short_body(&text),
            });
        }
        let parsed: ChatResponse = serde_json::from_str(&text)
            .map_err(|e| ApiError::Decode(format!("{e} ({})", short_body(&text))))?;
        let content = parsed
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message)
            .and_then(|m| m.content)
            .unwrap_or_default();
        Ok(content)
    }

    /// List model ids available at the configured endpoint.
    pub fn list_models(&self) -> Result<Vec<String>, ApiError> {
        let url = endpoint(&self.base_url, "models");
        let client = self.http()?;
        let mut req = client.get(&url);
        if !self.api_key.trim().is_empty() {
            req = req.bearer_auth(self.api_key.trim());
        }
        let resp = req.send().map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(ApiError::Http {
                status: status.as_u16(),
                message: short_body(&text),
            });
        }
        let parsed: ModelsResponse = serde_json::from_str(&text)
            .map_err(|e| ApiError::Decode(format!("{e} ({})", short_body(&text))))?;
        let mut ids: Vec<String> = parsed.data.into_iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        Ok(ids)
    }
}

fn short_body(text: &str) -> String {
    let compact: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > 300 {
        let mut s: String = compact.chars().take(300).collect();
        s.push('…');
        s
    } else {
        compact
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    /// One-shot mock HTTP server. Returns `(base_url, handle)` where the handle
    /// yields the raw request (headers + body).
    fn spawn_mock(
        status: &'static str,
        body: &'static str,
    ) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            let mut header_end = None;
            let mut content_len = 0usize;
            loop {
                let n = match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        for line in head.lines() {
                            if let Some(v) =
                                line.to_ascii_lowercase().strip_prefix("content-length:")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                }
                if let Some(he) = header_end {
                    if buf.len() >= he + content_len {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            String::from_utf8_lossy(&buf).to_string()
        });
        (format!("http://{}", addr), handle)
    }

    #[test]
    fn endpoint_resolution() {
        assert_eq!(
            endpoint("http://127.0.0.1:8399/v1", "chat/completions"),
            "http://127.0.0.1:8399/v1/chat/completions"
        );
        assert_eq!(
            endpoint("http://127.0.0.1:8399/", "models"),
            "http://127.0.0.1:8399/v1/models"
        );
        assert_eq!(
            endpoint(
                "http://127.0.0.1:8399/v1/chat/completions",
                "chat/completions"
            ),
            "http://127.0.0.1:8399/v1/chat/completions"
        );
        assert_eq!(
            endpoint("https://router.example.com/openai/v1/", "chat/completions"),
            "https://router.example.com/openai/v1/chat/completions"
        );
    }

    #[test]
    fn complete_posts_openai_request_and_parses_content() {
        let (base, handle) = spawn_mock(
            "200 OK",
            r#"{"id":"x","choices":[{"index":0,"message":{"role":"assistant","content":" world"},"finish_reason":"stop"}]}"#,
        );
        let client = OpenAiClient::new(&base, "sk-test", "auto", 3000);
        let msgs = crate::prompt::build_messages("Hello", "", "test.exe", 8, &[]);
        let out = client.complete(&msgs, 22, 0.3).unwrap();
        assert_eq!(out, " world");
        let req = handle.join().unwrap();
        let head = req.split("\r\n\r\n").next().unwrap();
        assert!(
            head.starts_with("POST /v1/chat/completions HTTP/1.1"),
            "{head}"
        );
        assert!(head
            .to_ascii_lowercase()
            .contains("authorization: bearer sk-test"));
        assert!(req.contains("\"model\":\"auto\""));
        assert!(req.contains("\"stream\":false"));
        assert!(req.contains("\"max_tokens\":22"));
        assert!(req.contains("Text before caret"));
    }

    #[test]
    fn complete_without_key_omits_authorization() {
        let (base, handle) = spawn_mock("200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#);
        let client = OpenAiClient::new(&format!("{base}/v1"), "", "m", 3000);
        let msgs = crate::prompt::build_messages("Hello", "", "test.exe", 8, &[]);
        assert_eq!(client.complete(&msgs, 16, 0.2).unwrap(), "ok");
        let req = handle.join().unwrap();
        assert!(!req.to_ascii_lowercase().contains("authorization:"));
    }

    #[test]
    fn list_models_parses_and_sorts() {
        let (base, handle) = spawn_mock(
            "200 OK",
            r#"{"object":"list","data":[{"id":"zeta"},{"id":"alpha"},{"id":"auto"},{"id":"alpha"}]}"#,
        );
        let client = OpenAiClient::new(&base, "", "auto", 3000);
        let models = client.list_models().unwrap();
        assert_eq!(models, vec!["alpha", "auto", "zeta"]);
        let req = handle.join().unwrap();
        assert!(req.starts_with("GET /v1/models HTTP/1.1"), "{req}");
    }

    #[test]
    fn http_and_decode_errors_are_reported() {
        let (base, handle) = spawn_mock("500 Internal Server Error", r#"{"error":"boom"}"#);
        let client = OpenAiClient::new(&base, "", "m", 3000);
        let msgs = crate::prompt::build_messages("Hello", "", "t", 8, &[]);
        let err = client.complete(&msgs, 16, 0.2).unwrap_err();
        assert!(matches!(err, ApiError::Http { status: 500, .. }), "{err}");
        assert!(err.to_string().contains("boom"));
        handle.join().unwrap();

        let (base, handle) = spawn_mock("200 OK", "not json");
        let client = OpenAiClient::new(&base, "", "m", 3000);
        let err = client.complete(&msgs, 16, 0.2).unwrap_err();
        assert!(matches!(err, ApiError::Decode(_)), "{err}");
        handle.join().unwrap();
    }

    #[test]
    fn connection_refused_is_network_error() {
        // Bind then drop to get a port that is very likely closed.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let client = OpenAiClient::new(&format!("http://{addr}/v1"), "", "m", 2000);
        let msgs = crate::prompt::build_messages("Hello", "", "t", 8, &[]);
        let err = client.complete(&msgs, 16, 0.2).unwrap_err();
        assert!(matches!(err, ApiError::Network(_)), "{err}");
    }
}
