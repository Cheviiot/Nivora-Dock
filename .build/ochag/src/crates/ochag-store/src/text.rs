//! Words for full-text search: Russian and English stems, so «сборки» finds «сборка».
//!
//! Matches the old Python server's `server/sota/text.py`, storing stems in an
//! FTS5 table with prefix queries.

use rust_stemmers::{Algorithm, Stemmer};
use std::cell::RefCell;

thread_local! {
    static RU: RefCell<Stemmer> = RefCell::new(Stemmer::create(Algorithm::Russian));
    static EN: RefCell<Stemmer> = RefCell::new(Stemmer::create(Algorithm::English));
}

pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            current.extend(c.to_lowercase());
        } else if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

pub fn stem(word: &str) -> String {
    let word = word.to_lowercase().replace('ё', "е");
    if word.chars().count() <= 3 || word.chars().all(|c| c.is_ascii_digit()) {
        return word;
    }
    if word.chars().any(|c| matches!(c, 'а'..='я')) {
        RU.with(|s| s.borrow().stem(&word).into_owned())
    } else if word.is_ascii() {
        EN.with(|s| s.borrow().stem(&word).into_owned())
    } else {
        word
    }
}

/// The text as space-separated stems: what the FTS index stores.
pub fn stems(text: &str) -> String {
    words(text)
        .iter()
        .map(|word| stem(word))
        .collect::<Vec<_>>()
        .join(" ")
}

/// An FTS5 query matching any stem of the query as a prefix; empty when it has no words.
pub fn fts_query(query: &str) -> String {
    let mut terms = Vec::new();
    for word in words(query) {
        if word.chars().count() < 2 {
            continue;
        }
        let term = stem(&word).replace('"', "");
        if !term.is_empty() && !terms.contains(&term) {
            terms.push(term);
        }
    }
    terms.truncate(32);
    terms
        .into_iter()
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// Estimate the token cost of a piece of text for context budgets.
pub fn estimate_tokens(text: &str) -> usize {
    (text.chars().count() / 3).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_stems_match_inflections() {
        assert_eq!(stem("сборки"), stem("сборка"));
        assert_eq!(stem("сервера"), stem("сервер"));
        assert!(fts_query("сборки сервера").contains('"'));
    }

    #[test]
    fn words_drop_punctuation_and_underscores() {
        assert_eq!(
            words("Привет, sota_status и file_name!"),
            vec!["привет", "sota", "status", "и", "file", "name"]
        );
    }

    #[test]
    fn empty_query_has_no_terms() {
        assert_eq!(fts_query("  !!! a  "), "");
    }
}
