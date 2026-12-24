//! Tokenising, light stemming, stop words and snippets.
//!
//! The index keeps the original tokens (so phrases and highlighting stay
//! faithful) *and* a stemmed token stream per field, which is what makes
//! "browsers" find "browser".  Everything here is deterministic and cheap.

use std::collections::HashSet;

pub const STOPWORDS: &[&str] = &[
    "a", "about", "above", "after", "again", "against", "all", "am", "an", "and", "any", "are",
    "as", "at", "be", "because", "been", "before", "being", "below", "between", "both", "but",
    "by", "can", "did", "do", "does", "doing", "down", "during", "each", "few", "for", "from",
    "further", "had", "has", "have", "having", "he", "her", "here", "hers", "herself", "him",
    "himself", "his", "how", "i", "if", "in", "into", "is", "it", "its", "itself", "just", "me",
    "more", "most", "my", "myself", "no", "nor", "not", "now", "of", "off", "on", "once", "only",
    "or", "other", "our", "ours", "ourselves", "out", "over", "own", "same", "she", "should", "so",
    "some", "such", "than", "that", "the", "their", "theirs", "them", "themselves", "then",
    "there", "these", "they", "this", "those", "through", "to", "too", "under", "until", "up",
    "very", "was", "we", "were", "what", "when", "where", "which", "while", "who", "whom", "why",
    "will", "with", "you", "your", "yours", "yourself", "yourselves", "s", "t", "don", "won",
];

pub fn is_stopword(word: &str) -> bool {
    STOPWORDS.binary_search(&word).is_ok()
}

/// Lowercase, split on anything that is not a letter or digit, drop empty
/// tokens and single characters (except digits, which are often meaningful).
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                cur.push(lower);
            }
        } else if !cur.is_empty() {
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn flush(cur: &mut String, out: &mut Vec<String>) {
    let token = std::mem::take(cur);
    if token.len() > 1 || token.chars().all(|c| c.is_ascii_digit()) && !token.is_empty() {
        out.push(token);
    } else if token.len() == 1 && token.chars().all(|c| c.is_ascii_digit()) {
        out.push(token);
    }
}

/// A deliberately small suffix stripper: it is not a full Porter stemmer but
/// it collapses the plural/gerund/past forms that dominate real queries.
pub fn stem(word: &str) -> String {
    let w = word;
    if w.len() < 3 || !w.chars().all(|c| c.is_ascii_alphabetic()) {
        return w.to_string();
    }
    let strip = |suffix: &str, min: usize| -> Option<String> {
        if w.len() > min + suffix.len() && w.ends_with(suffix) {
            Some(w[..w.len() - suffix.len()].to_string())
        } else {
            None
        }
    };
    if let Some(s) = strip("ies", 3) {
        return format!("{s}y");
    }
    // "searches" -> "search", "boxes" -> "box"
    if w.len() > 4 && w.ends_with("es") {
        let stem = &w[..w.len() - 2];
        if ["ch", "sh", "ss", "x", "z", "s"].iter().any(|suffix| stem.ends_with(suffix)) {
            return stem.to_string();
        }
    }
    for suffix in ["ing", "edly", "ings"] {
        if let Some(s) = strip(suffix, 4) {
            return s;
        }
    }
    for suffix in ["ed", "ly", "er", "est"] {
        if let Some(s) = strip(suffix, 4) {
            return s;
        }
    }
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// Content tokens: stop words removed, stemmed, de-duplicated, order kept.
pub fn content_terms(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    tokenize(text)
        .into_iter()
        .filter(|t| !is_stopword(t))
        .map(|t| stem(&t))
        .filter(|t| seen.insert(t.clone()))
        .collect()
}

pub fn stem_stream(text: &str) -> String {
    tokenize(text)
        .into_iter()
        .map(|t| if is_stopword(&t) { t } else { stem(&t) })
        .collect::<Vec<_>>()
        .join(" ")
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// A short excerpt around the best match, with the matching words marked.
/// Words are matched on their stems so "indexing" still highlights "index".
/// The scan is linear: every word is classified once and a sliding window
/// keeps the running score, which matters because bodies reach 40 KB.
pub fn snippet(body: &str, terms: &[String], max_chars: usize) -> String {
    if body.is_empty() {
        return String::new();
    }
    let wanted: HashSet<String> = terms.iter().map(|t| stem(t)).collect();
    let words: Vec<&str> = body.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }
    let marked: Vec<bool> = words
        .iter()
        .map(|word| tokenize(word).iter().any(|t| wanted.contains(&stem(t))))
        .collect();
    let lengths: Vec<usize> = words.iter().map(|w| w.chars().count() + 1).collect();

    // Sliding window: [start, end) covers at most max_chars characters.
    let mut best = (0usize, 0usize, 0i32); // start, end, score
    let mut end = 0usize;
    let mut used = 0usize;
    let mut score = 0i32;
    for start in 0..words.len() {
        if end < start {
            end = start;
            used = 0;
            score = 0;
        }
        while end < words.len() && used + lengths[end] <= max_chars {
            used += lengths[end];
            if marked[end] {
                score += 3;
            }
            end += 1;
        }
        if score > best.2 {
            best = (start, end, score);
        }
        if end == start {
            end += 1;
            continue;
        }
        used = used.saturating_sub(lengths[start]);
        if marked[start] {
            score -= 3;
        }
    }

    let (begin, stop, score) = best;
    if score == 0 {
        // No term occurs in the body at all: show its opening as-is.
        let mut plain = String::new();
        for word in words.iter() {
            if plain.chars().count() + word.chars().count() > max_chars {
                plain.push('…');
                break;
            }
            plain.push_str(&escape_html(word));
            plain.push(' ');
        }
        return plain.trim_end().to_string();
    }
    let mut out = String::new();
    if begin > 0 {
        out.push('…');
    }
    for (index, word) in words.iter().enumerate().take(stop).skip(begin) {
        if marked[index] {
            out.push_str("<mark>");
            out.push_str(&escape_html(word));
            out.push_str("</mark>");
        } else {
            out.push_str(&escape_html(word));
        }
        out.push(' ');
    }
    if stop < words.len() {
        out.push('…');
    }
    out.trim_end().to_string()
}

/// 64-bit SimHash of a document's shingle set, used for near-duplicate
/// detection without storing whole documents twice.
pub fn simhash(tokens: &[String]) -> i64 {
    if tokens.is_empty() {
        return 0;
    }
    let mut vector = [0i32; 64];
    for window in tokens.windows(3) {
        let joined = window.join(" ");
        let h = fnv1a(&joined);
        for (bit, slot) in vector.iter_mut().enumerate() {
            if h >> bit & 1 == 1 {
                *slot += 1;
            } else {
                *slot -= 1;
            }
        }
    }
    let mut out: u64 = 0;
    for (bit, slot) in vector.iter().enumerate() {
        if *slot > 0 {
            out |= 1 << bit;
        }
    }
    out as i64
}

pub fn hamming(a: i64, b: i64) -> u32 {
    ((a as u64) ^ (b as u64)).count_ones()
}

pub fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Damerau–Levenshtein distance with an early exit once `limit` is exceeded.
pub fn edit_distance(a: &str, b: &str, limit: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > limit {
        return limit + 1;
    }
    let mut prev_prev = vec![0usize; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut best = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(prev_prev[j - 2] + 1);
            }
            cur[j] = best;
            row_min = row_min.min(best);
        }
        if row_min > limit {
            return limit + 1;
        }
        std::mem::swap(&mut prev_prev, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems_collapse_plurals() {
        assert_eq!(stem("browsers"), "browser");
        assert_eq!(stem("indexing"), "index");
        assert_eq!(stem("policies"), "policy");
        assert_eq!(stem("searches"), "search");
    }

    #[test]
    fn tokenizer_keeps_digits() {
        assert_eq!(tokenize("Rust 1.85 is fast!"), vec!["rust", "1", "85", "is", "fast"]);
    }

    #[test]
    fn snippet_marks_matches() {
        let body = "The quick brown fox jumps over the lazy dog near the river bank today.";
        let s = snippet(body, &["fox".into()], 80);
        assert!(s.contains("<mark>fox</mark>"), "{s}");
    }

    #[test]
    fn hamming_detects_near_duplicates() {
        let a = simhash(&tokenize("the quick brown fox jumps over the lazy dog"));
        let b = simhash(&tokenize("the quick brown fox jumps over the lazy dog"));
        assert_eq!(hamming(a, b), 0);
    }

    #[test]
    fn distance_is_bounded() {
        assert_eq!(edit_distance("browser", "browsr", 2), 1);
        assert_eq!(edit_distance("browser", "zzzzzzz", 2), 3);
    }
}
