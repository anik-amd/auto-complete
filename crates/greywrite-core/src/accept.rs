//! Split a suggestion into acceptance chunks.
//!
//! Tab accepts the next phrase; Ctrl+Right / Shift+Tab accepts one word.

fn is_phrase_boundary(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ',' | ';' | ':' | '…' | '\n')
}

fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | ')' | ']' | '}' | '»' | '”' | '’')
}

/// Returns `(chunk, rest)`. The chunk ends after the first clause/sentence
/// punctuation mark that is followed by whitespace or end of text (including
/// any closing quotes/brackets). If there is no boundary the whole text is
/// returned as one chunk.
pub fn next_phrase(text: &str) -> (&str, &str) {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (_, c) = chars[i];
        if is_phrase_boundary(c) {
            let mut end_i = i;
            // Absorb closing quotes/brackets directly after punctuation.
            while end_i + 1 < chars.len() && is_closer(chars[end_i + 1].1) {
                end_i += 1;
            }
            let next_is_break = end_i + 1 >= chars.len() || chars[end_i + 1].1.is_whitespace();
            if next_is_break {
                let end_byte = chars[end_i].0 + chars[end_i].1.len_utf8();
                return (&text[..end_byte], &text[end_byte..]);
            }
        }
        i += 1;
    }
    (text, "")
}

/// Returns `(chunk, rest)` for one word acceptance. Leading whitespace and
/// whitespace following the word are included in the chunk so the caret lands
/// at the start of the next word.
pub fn next_word(text: &str) -> (&str, &str) {
    let mut iter = text.char_indices().peekable();
    // Leading whitespace.
    let mut start_next: Option<usize> = None;
    while let Some(&(idx, c)) = iter.peek() {
        if c.is_whitespace() {
            iter.next();
        } else {
            start_next = Some(idx);
            break;
        }
    }
    let Some(word_start) = start_next else {
        return (text, "");
    };
    // Skip the word itself (non-whitespace run).
    let mut end = text.len();
    while let Some(&(idx, c)) = iter.peek() {
        if c.is_whitespace() {
            // Consume the whitespace run after the word.
            let mut ws_end = idx + c.len_utf8();
            iter.next();
            while let Some(&(next_idx, nc)) = iter.peek() {
                if nc.is_whitespace() {
                    ws_end = next_idx + nc.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            }
            end = ws_end;
            break;
        } else {
            iter.next();
        }
    }
    let _ = word_start;
    (&text[..end], &text[end..])
}

/// Number of Backspace presses needed to delete `word` plus the single
/// trailing space that triggered the typo pill.
pub fn backspaces_for_typo(word: &str) -> usize {
    word.chars().count() + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_splits_on_sentence_and_clause_breaks() {
        assert_eq!(
            next_phrase(" world. How are you?"),
            (" world.", " How are you?")
        );
        assert_eq!(next_phrase(" world. How are you?").1, " How are you?");
        assert_eq!(next_phrase("one, two, three"), ("one,", " two, three"));
        assert_eq!(next_phrase("plain words only"), ("plain words only", ""));
        assert_eq!(next_phrase(""), ("", ""));
    }

    #[test]
    fn phrase_keeps_decimals_and_closing_quotes_together() {
        assert_eq!(next_phrase(" is 3.14 today"), (" is 3.14 today", ""));
        assert_eq!(
            next_phrase(" said \"hi.\" Then left"),
            (" said \"hi.\"", " Then left")
        );
        assert_eq!(next_phrase(" end... next"), (" end...", " next"));
    }

    #[test]
    fn word_splits_include_surrounding_spaces() {
        assert_eq!(next_word(" world. How are"), (" world. ", "How are"));
        assert_eq!(next_word("How are you?"), ("How ", "are you?"));
        assert_eq!(next_word("  leading"), ("  leading", ""));
        assert_eq!(next_word(""), ("", ""));
        assert_eq!(next_word("   "), ("   ", ""));
    }

    #[test]
    fn chained_phrases_consume_everything() {
        let mut rest = " one. two! three?";
        let mut got = String::new();
        while !rest.is_empty() {
            let (chunk, r) = next_phrase(rest);
            assert!(!chunk.is_empty());
            got.push_str(chunk);
            rest = r;
        }
        assert_eq!(got, " one. two! three?");
    }

    #[test]
    fn typo_backspace_count() {
        assert_eq!(backspaces_for_typo("teh"), 4);
        assert_eq!(backspaces_for_typo("recieve"), 8);
    }
}
