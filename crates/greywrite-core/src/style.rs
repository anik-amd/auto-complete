//! Lightweight style memory: a capped ring of accepted continuation chunks
//! used as few-shot examples in the prompt.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

const MAX_SAMPLES: usize = 16;
const MAX_SAMPLE_CHARS: usize = 160;
const MIN_SAMPLE_CHARS: usize = 8;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StyleStore {
    /// Oldest first, newest last.
    pub samples: Vec<String>,
}

impl StyleStore {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<StyleStore>(&s).ok())
            .map(|mut st| {
                st.samples = st
                    .samples
                    .into_iter()
                    .filter_map(|s| normalize_sample(&s))
                    .collect();
                while st.samples.len() > MAX_SAMPLES {
                    st.samples.remove(0);
                }
                st
            })
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)
    }

    /// Record an accepted suggestion chunk. Returns true when stored.
    pub fn add_sample(&mut self, sample: &str) -> bool {
        let Some(clean) = normalize_sample(sample) else {
            return false;
        };
        self.samples.retain(|s| s != &clean);
        self.samples.push(clean);
        while self.samples.len() > MAX_SAMPLES {
            self.samples.remove(0);
        }
        true
    }

    /// Most recent `max` examples, oldest first.
    pub fn examples(&self, max: usize) -> Vec<String> {
        let n = max.min(self.samples.len());
        self.samples[self.samples.len() - n..].to_vec()
    }
}

fn normalize_sample(sample: &str) -> Option<String> {
    let cleaned: String = sample.split_whitespace().collect::<Vec<_>>().join(" ");
    let len = cleaned.chars().count();
    if len < MIN_SAMPLE_CHARS {
        return None;
    }
    Some(if len > MAX_SAMPLE_CHARS {
        cleaned
            .chars()
            .take(MAX_SAMPLE_CHARS)
            .collect::<String>()
            .trim_end()
            .to_string()
    } else {
        cleaned
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_dedupes_and_caps() {
        let mut st = StyleStore::default();
        assert!(!st.add_sample("tiny"));
        assert!(!st.add_sample("   \n  "));
        assert!(st.add_sample("  This is a complete sentence. "));
        assert!(st.add_sample("  This is a complete sentence. "));
        assert_eq!(st.samples.len(), 1);
        for i in 0..30 {
            st.add_sample(&format!("sample sentence number {i}"));
        }
        assert_eq!(st.samples.len(), 16);
        assert_eq!(st.samples.last().unwrap(), "sample sentence number 29");
        let ex = st.examples(6);
        assert_eq!(ex.len(), 6);
        assert_eq!(ex.first().unwrap(), "sample sentence number 24");
    }

    #[test]
    fn roundtrips_to_disk() {
        let dir = std::env::temp_dir().join(format!("greywrite-style-{}", std::process::id()));
        let path = dir.join("style.json");
        let mut st = StyleStore::default();
        st.add_sample("A learned continuation sample.");
        st.save(&path).unwrap();
        let loaded = StyleStore::load(&path);
        assert_eq!(loaded, st);
        let _ = fs::remove_dir_all(&dir);
    }
}
