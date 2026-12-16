//! Turn raw model output into a safe inline continuation.

const MAX_SUGGESTION_CHARS: usize = 240;

/// Clean `raw` into at most `max_words` words that can be typed at the caret
/// between `before` and `after`. Returns `None` when nothing useful remains.
pub fn clean_completion(raw: &str, before: &str, after: &str, max_words: u32) -> Option<String> {
    let line = extract_line(raw)?;
    let mut text = line.trim().to_string();
    if text.is_empty() {
        return None;
    }

    // Word cap (also collapses internal runs of spaces).
    let cap = max_words.clamp(1, 64) as usize;
    let words: Vec<&str> = text.split_whitespace().take(cap).collect();
    if words.is_empty() {
        return None;
    }
    text = words.join(" ");

    // Drop a leading word repeated from the end of `before`
    // (e.g. before "I want to go " + "go home" -> "home").
    if let Some(s) = drop_repeated_first_word(&text, before) {
        text = s;
    }

    // If the model just restated the text that already follows the caret,
    // there is nothing safe to insert without replacing text.
    if restates_after(&text, after) {
        return None;
    }
    text = trim_overlap_with_after(&text, after);
    text = trim_repeated_tail(&text, before);
    if text.is_empty() {
        return None;
    }

    let lead = leading_space(before, &text);
    let mut out = String::with_capacity(lead.len() + text.len() + 1);
    out.push_str(lead);
    out.push_str(&text);
    if out.chars().count() > MAX_SUGGESTION_CHARS + 1 {
        let capped: String = out.chars().take(MAX_SUGGESTION_CHARS + 1).collect();
        out = capped.trim_end().to_string();
    }
    if out.trim().is_empty() || out == " " {
        None
    } else {
        Some(out)
    }
}

/// Pick the first meaningful line from raw model output, skipping markdown
/// fences, blank lines and a leading `Continuation:` label. Strips one pair
/// of wrapping quotes/backticks.
fn extract_line(raw: &str) -> Option<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut chosen: Option<String> = None;
    for raw_line in normalized.split('\n') {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("```") {
            continue;
        }
        if let Some(rest) = strip_label(line) {
            line = rest.trim();
            if line.is_empty() {
                continue;
            }
        }
        chosen = Some(line.to_string());
        break;
    }
    let mut line = chosen?;
    line = strip_wrapping_quotes(&line).trim().to_string();
    // A trailing closing fence glued to text, e.g. "hello```".
    if let Some(idx) = line.rfind("```") {
        if line[idx..].trim() == "```" {
            line = line[..idx].trim_end().to_string();
        }
    }
    if line.is_empty() {
        None
    } else {
        Some(line)
    }
}

fn strip_label(line: &str) -> Option<&str> {
    let lower = line.to_ascii_lowercase();
    for label in ["continuation:", "completion:", "output:", "suggestion:"] {
        if lower.starts_with(label) {
            return Some(&line[label.len()..]);
        }
    }
    None
}

fn strip_wrapping_quotes(s: &str) -> &str {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 2 {
        return s;
    }
    let first = chars[0];
    let last = chars[chars.len() - 1];
    let wrapped = (first == '"' && last == '"')
        || (first == '\'' && last == '\'')
        || (first == '`' && last == '`')
        || (first == '“' && last == '”');
    if !wrapped {
        return s;
    }
    let first_len = first.len_utf8();
    let last_len = last.len_utf8();
    &s[first_len..s.len() - last_len]
}

fn first_word(s: &str) -> &str {
    s.split_whitespace().next().unwrap_or("")
}

fn last_word(s: &str) -> &str {
    s.split_whitespace().last().unwrap_or("")
}

fn drop_repeated_first_word(suggestion: &str, before: &str) -> Option<String> {
    let prev = last_word(before.trim_end());
    let first = first_word(suggestion);
    if prev.len() < 2 || first.len() < 2 {
        return None;
    }
    if !prev.eq_ignore_ascii_case(first) {
        return None;
    }
    let mut parts = suggestion.split_whitespace();
    parts.next();
    let rest = parts.collect::<Vec<_>>().join(" ");
    if rest.is_empty() {
        None
    } else {
        Some(rest)
    }
}

fn after_words(after: &str) -> Vec<&str> {
    after.split_whitespace().collect()
}

fn restates_after(suggestion: &str, after: &str) -> bool {
    let a = after.trim_start();
    if a.is_empty() {
        return false;
    }
    let a_first = a.chars().next().unwrap_or(' ');
    if !(a_first.is_alphabetic() || a_first.is_numeric()) {
        // Punctuation right at the caret: the suggestion may legitimately
        // end right before it; only compare full textual overlap below.
        let s_trim = suggestion.trim_start();
        let a_compact: String = a.chars().filter(|c| !c.is_whitespace()).collect();
        let s_compact: String = s_trim
            .chars()
            .take(a_compact.chars().count() + 1)
            .filter(|c| !c.is_whitespace())
            .collect();
        return a_compact.chars().count() >= 2
            && s_compact.eq_ignore_ascii_case(a_compact.as_str());
    }
    let after_first = first_word(a);
    let sug_first = first_word(suggestion);
    if after_first.len() >= 2 && sug_first.len() >= 2 && after_first.eq_ignore_ascii_case(sug_first)
    {
        return true;
    }
    // Suggestion spans into the following text, e.g. after "go home now",
    // suggestion "go home now please".
    let a_compact: String = after.split_whitespace().collect::<Vec<_>>().join(" ");
    let s_compact = suggestion.trim();
    if a_compact.chars().count() >= 2 && s_compact.len() > a_compact.len() {
        if let Some(rest) = s_compact.strip_prefix(a_compact.as_str()) {
            if rest.starts_with(' ') {
                return true;
            }
        }
    }
    false
}

/// If the suggestion ends with the words that begin `after`, cut that tail so
/// accepting it does not duplicate the following text.
fn trim_overlap_with_after(suggestion: &str, after: &str) -> String {
    let a_words = after_words(after);
    if a_words.is_empty() {
        return suggestion.to_string();
    }
    let s_words: Vec<&str> = suggestion.split_whitespace().collect();
    let max_k = a_words.len().min(s_words.len().saturating_sub(1));
    if max_k == 0 {
        return suggestion.to_string();
    }
    let mut best: Option<usize> = None;
    for k in (2..=max_k).rev() {
        let tail = &s_words[s_words.len() - k..];
        let prefix = &a_words[..k];
        // Compare ignoring trailing punctuation on the words.
        let same = tail
            .iter()
            .zip(prefix)
            .all(|(x, y)| trim_word_punct(x).eq_ignore_ascii_case(trim_word_punct(y)));
        if same {
            best = Some(k);
            break;
        }
    }
    match best {
        Some(k) => {
            let kept = &s_words[..s_words.len() - k];
            kept.join(" ")
        }
        None => suggestion.to_string(),
    }
}

fn trim_word_punct(w: &str) -> &str {
    w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
}

/// If the cleaned suggestion ends with the final words of `before`, remove the
/// repeated tail (guards against "I want to want to").
fn trim_repeated_tail(suggestion: &str, before: &str) -> String {
    let b_words: Vec<&str> = before.split_whitespace().collect();
    let mut s_words: Vec<&str> = suggestion.split_whitespace().collect();
    if b_words.is_empty() || s_words.is_empty() {
        return suggestion.to_string();
    }
    loop {
        let last_b = b_words[b_words.len() - 1];
        if last_b.chars().count() < 2 || s_words.len() < 2 {
            break;
        }
        let last_s = s_words[s_words.len() - 1];
        if trim_word_punct(last_b).eq_ignore_ascii_case(trim_word_punct(last_s)) {
            // Only trim if the whole suggestion equals the sentence tail.
            let n = s_words.len();
            let b_tail = &b_words[b_words.len().saturating_sub(n)..];
            let same = b_tail
                .iter()
                .zip(&s_words)
                .all(|(x, y)| trim_word_punct(x).eq_ignore_ascii_case(trim_word_punct(y)));
            if same {
                s_words.clear();
                break;
            }
        }
        break;
    }
    if s_words.is_empty() {
        String::new()
    } else {
        s_words.join(" ")
    }
}

fn leading_space<'a>(before: &str, suggestion: &'a str) -> &'static str {
    if before.is_empty() || suggestion.is_empty() {
        return "";
    }
    let last = before.chars().last().unwrap();
    if last.is_whitespace() {
        return "";
    }
    if matches!(
        last,
        '(' | '[' | '{' | '/' | '`' | '"' | '\'' | '“' | '‘' | '@' | '#' | '-' | '–' | '—'
    ) {
        return "";
    }
    let first = suggestion.chars().next().unwrap();
    if matches!(
        first,
        ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '…' | '”' | '’'
    ) {
        return "";
    }
    " "
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_leading_space_at_word_boundary() {
        assert_eq!(
            clean_completion("world", "Hello", "", 8).as_deref(),
            Some(" world")
        );
    }

    #[test]
    fn keeps_single_space_after_trailing_space() {
        assert_eq!(
            clean_completion("  world  ", "Hello ", "", 8).as_deref(),
            Some("world")
        );
    }

    #[test]
    fn no_space_after_opening_bracket_or_before_punctuation() {
        assert_eq!(
            clean_completion("world", "Hello (", "", 8).as_deref(),
            Some("world")
        );
        assert_eq!(
            clean_completion(", world", "Hello", "", 8).as_deref(),
            Some(", world")
        );
    }

    #[test]
    fn strips_quotes_fences_labels_and_extra_lines() {
        assert_eq!(
            clean_completion("\"world\"\nsecond line", "Hi", "", 8).as_deref(),
            Some(" world")
        );
        assert_eq!(
            clean_completion("```\nworld\n```", "Hi ", "", 8).as_deref(),
            Some("world")
        );
        assert_eq!(
            clean_completion("Continuation: world", "Hi ", "", 8).as_deref(),
            Some("world")
        );
        assert_eq!(clean_completion("\n\n  \n", "Hi ", "", 8), None);
    }

    #[test]
    fn caps_words() {
        assert_eq!(
            clean_completion("one two three four five six", "x ", "", 3).as_deref(),
            Some("one two three")
        );
    }

    #[test]
    fn drops_repeated_first_word_and_tail() {
        assert_eq!(
            clean_completion("go home", "I want to go ", "", 8).as_deref(),
            Some("home")
        );
        assert_eq!(
            clean_completion("to be great", "I want to", "", 8).as_deref(),
            Some(" be great")
        );
        assert_eq!(clean_completion("go", "I want to go ", "", 8), None);
    }

    #[test]
    fn avoids_duplicating_text_after_caret() {
        // Restating the following words is rejected outright.
        assert_eq!(
            clean_completion("go home", "I want to ", "go home.", 8),
            None
        );
        assert_eq!(
            clean_completion("go home now", "I want to ", "go home.", 8),
            None
        );
        // Overlapping tail is trimmed.
        assert_eq!(
            clean_completion("quickly go home", "I will ", "go home.", 8).as_deref(),
            Some(" quickly")
        );
        // Normal insertion before punctuation is untouched.
        assert_eq!(
            clean_completion("quickly", "I will ", " go home.", 8).as_deref(),
            Some("quickly")
        );
    }

    #[test]
    fn empty_before_gets_no_leading_space() {
        assert_eq!(
            clean_completion("Once upon", "", "", 8).as_deref(),
            Some("Once upon")
        );
    }
}
