//! Local typo engine: flags a misspelled word after a trailing space and
//! suggests the most frequent dictionary word one edit away (Damerau-Levenshtein
//! distance 1: transposition, substitution, deletion or insertion).

use std::collections::HashMap;
use std::sync::OnceLock;

/// Top-10k English words in frequency order (most frequent first).
const WORDS_TXT: &str = include_str!("../data/words.txt");

fn dictionary() -> &'static HashMap<&'static str, u32> {
    static DICT: OnceLock<HashMap<&'static str, u32>> = OnceLock::new();
    DICT.get_or_init(|| {
        let mut map = HashMap::with_capacity(10_000);
        for (rank, w) in WORDS_TXT.lines().enumerate() {
            let w = w.trim();
            if !w.is_empty() {
                map.entry(w).or_insert(rank as u32);
            }
        }
        map
    })
}

/// True when `word` (ASCII lowercase) is in the embedded dictionary.
pub fn is_known_word(word: &str) -> bool {
    dictionary().contains_key(word)
}

/// Common contractions missing from the plain-word list.
const CONTRACTIONS: &[(&str, &str)] = &[
    ("dont", "don't"),
    ("cant", "can't"),
    ("wont", "won't"),
    ("isnt", "isn't"),
    ("arent", "aren't"),
    ("wasnt", "wasn't"),
    ("werent", "weren't"),
    ("didnt", "didn't"),
    ("doesnt", "doesn't"),
    ("hasnt", "hasn't"),
    ("havent", "haven't"),
    ("hadnt", "hadn't"),
    ("wouldnt", "wouldn't"),
    ("couldnt", "couldn't"),
    ("shouldnt", "shouldn't"),
    ("youre", "you're"),
    ("theyre", "they're"),
    ("weve", "we've"),
    ("ive", "I've"),
    ("im", "I'm"),
    ("thats", "that's"),
    ("theres", "there's"),
    ("whats", "what's"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypoFix {
    /// The misspelled token as typed (case preserved).
    pub original: String,
    /// Suggested correction (case preserved).
    pub replacement: String,
}

/// Inspect text before the caret. A typo pill is produced only when the text
/// ends with exactly one space after an unknown alphabetic token.
pub fn check_typo(before: &str) -> Option<TypoFix> {
    let head = before.strip_suffix(' ')?;
    if head.is_empty() {
        return None;
    }
    // Double space or newline before the token: not a word just finished.
    if head
        .chars()
        .last()
        .map(|c| c.is_whitespace())
        .unwrap_or(true)
    {
        return None;
    }
    let bytes = head.as_bytes();
    let mut start = bytes.len();
    while start > 0 && bytes[start - 1].is_ascii_alphabetic() {
        start -= 1;
    }
    if start == bytes.len() {
        return None;
    }
    let token = &head[start..];
    if !(3..=20).contains(&token.len()) {
        return None;
    }
    // Token must start at a word boundary.
    if start > 0 {
        let prev = head[..start].chars().last().unwrap();
        if !(prev.is_whitespace() || matches!(prev, '(' | '[' | '{' | '"' | '\'')) {
            return None;
        }
    }
    // Skip ALL-CAPS acronyms ("NASA", "HELO").
    if token.chars().filter(|c| c.is_ascii_uppercase()).count() >= 2 {
        return None;
    }
    let lower = token.to_ascii_lowercase();
    let replacement = if let Some((_, fixed)) = CONTRACTIONS.iter().find(|(k, _)| *k == lower) {
        (*fixed).to_string()
    } else if is_known_word(&lower) {
        return None;
    } else {
        best_candidate(&lower)?
    };
    Some(TypoFix {
        original: token.to_string(),
        replacement: match_case(token, &replacement),
    })
}

fn match_case(original: &str, replacement: &str) -> String {
    let orig_first = original.chars().next();
    let mut chars = replacement.chars();
    match (orig_first, chars.next()) {
        (Some(o), Some(r)) if o.is_ascii_uppercase() && r.is_ascii_lowercase() => {
            let mut out = String::with_capacity(replacement.len());
            out.extend(r.to_uppercase());
            out.push_str(chars.as_str());
            out
        }
        _ => replacement.to_string(),
    }
}

/// All dictionary words at edit distance 1 from `word`, choosing the most
/// frequent one (lowest rank in the embedded frequency list).
fn best_candidate(word: &str) -> Option<String> {
    let dict = dictionary();
    let letters: Vec<u8> = word.bytes().collect();
    let n = letters.len();
    let mut best: Option<(u32, String)> = None;
    let mut consider = |cand: Vec<u8>| {
        if let Ok(s) = std::str::from_utf8(&cand) {
            if let Some(&rank) = dict.get(s) {
                let better = match &best {
                    None => true,
                    Some((r, b)) => rank < *r || (rank == *r && s < b.as_str()),
                };
                if better {
                    best = Some((rank, s.to_string()));
                }
            }
        }
    };

    // Transpositions (adjacent swap).
    for i in 0..n.saturating_sub(1) {
        if letters[i] == letters[i + 1] {
            continue;
        }
        let mut cand = letters.clone();
        cand.swap(i, i + 1);
        consider(cand);
    }
    // Substitutions.
    for i in 0..n {
        let orig = letters[i];
        for b in b'a'..=b'z' {
            if b == orig {
                continue;
            }
            let mut cand = letters.clone();
            cand[i] = b;
            consider(cand);
        }
    }
    // Deletions (typed an extra letter).
    if n >= 4 {
        for i in 0..n {
            let mut cand = letters.clone();
            cand.remove(i);
            consider(cand);
        }
    }
    // Insertions (missed a letter).
    for i in 0..=n {
        for b in b'a'..=b'z' {
            let mut cand = letters.clone();
            cand.insert(i, b);
            consider(cand);
        }
    }
    best.map(|(_, s)| s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(before: &str) -> Option<(String, String)> {
        check_typo(before).map(|f| (f.original, f.replacement))
    }

    #[test]
    fn dictionary_is_loaded() {
        assert!(is_known_word("the"));
        assert!(is_known_word("hello"));
        assert!(!is_known_word("teh"));
        assert!(dictionary().len() >= 9000);
    }

    #[test]
    fn fixes_common_transpositions_and_typos() {
        assert_eq!(fix("I saw teh "), Some(("teh".into(), "the".into())));
        assert_eq!(fix("adn "), Some(("adn".into(), "and".into())));
        assert_eq!(
            fix("I recieve "),
            Some(("recieve".into(), "receive".into()))
        );
        assert_eq!(fix("tge "), Some(("tge".into(), "the".into())));
    }

    #[test]
    fn preserves_capitalization_and_skips_acronyms() {
        assert_eq!(fix("Teh "), Some(("Teh".into(), "The".into())));
        assert_eq!(fix("HELO "), None);
        assert_eq!(fix("NASA "), None);
    }

    #[test]
    fn contractions_are_fixed() {
        assert_eq!(fix("I dont "), Some(("dont".into(), "don't".into())));
        assert_eq!(fix("Dont "), Some(("Dont".into(), "Don't".into())));
        assert_eq!(fix("its "), None);
    }

    #[test]
    fn known_words_and_non_boundaries_are_ignored() {
        assert_eq!(fix("the "), None);
        assert_eq!(fix("hello "), None);
        assert_eq!(fix("hello world"), None);
        assert_eq!(fix("teh  "), None);
        assert_eq!(fix("teh\n"), None);
        assert_eq!(fix("path/to/teh "), None);
        assert_eq!(fix("(teh "), Some(("teh".into(), "the".into())));
        assert_eq!(fix("zzzzq "), None);
    }
}
