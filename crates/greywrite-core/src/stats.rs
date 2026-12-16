use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Stats {
    pub requests: u64,
    pub failures: u64,
    pub suggestions_shown: u64,
    pub accepted: u64,
    pub typo_fixes: u64,
}

impl Stats {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Stats>(&s).ok())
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

    pub fn summary(&self) -> String {
        format!(
            "Shown: {}   Accepted: {}   Typo fixes: {}   API calls: {} ({} failed)",
            self.suggestions_shown, self.accepted, self.typo_fixes, self.requests, self.failures
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_and_roundtrip() {
        let dir = std::env::temp_dir().join(format!("greywrite-stats-{}", std::process::id()));
        let path = dir.join("stats.json");
        let mut st = Stats::default();
        st.requests = 10;
        st.failures = 2;
        st.suggestions_shown = 7;
        st.accepted = 3;
        st.typo_fixes = 1;
        assert!(st.summary().contains("Accepted: 3"));
        st.save(&path).unwrap();
        assert_eq!(Stats::load(&path), st);
        let _ = fs::remove_dir_all(&dir);
    }
}
