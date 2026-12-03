//! Word counts: a small crate in plain Rust, for `rim import` to convert.

use std::collections::BTreeMap;
use std::fmt;

/// How often each word occurs.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Tally {
    counts: BTreeMap<String, usize>,
    // Words shorter than this are skipped.
    min_len: usize,
}

#[derive(Debug, PartialEq)]
pub enum TallyError {
    Empty,
    TooShort { word: String, min: usize },
}

impl fmt::Display for TallyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TallyError::Empty => write!(f, "nothing to count"),
            TallyError::TooShort { word, min } => write!(f, "`{word}` is shorter than {min}"),
        }
    }
}

impl Tally {
    pub fn new(min_len: usize) -> Self {
        Tally { counts: BTreeMap::new(), min_len }
    }

    /// Count one word. A word that is too short is an error.
    pub fn add(&mut self, word: &str) -> Result<usize, TallyError> {
        if word.is_empty() {
            return Err(TallyError::Empty);
        }
        if word.len() < self.min_len {
            return Err(TallyError::TooShort { word: word.to_string(), min: self.min_len });
        }
        let count = self.counts.entry(word.to_lowercase()).or_insert(0);
        *count += 1;
        Ok(*count)
    }

    pub fn count(&self, word: &str) -> Option<usize> {
        self.counts.get(word).copied()
    }

    /// The words seen most often, the most frequent first.
    pub fn top(&self, n: usize) -> Vec<(&str, usize)> {
        let mut all: Vec<(&str, usize)> = self.counts.iter().map(|(w, c)| (w.as_str(), *c)).collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        all.truncate(n);
        all
    }

    // An attribute written inside a function has no Rustim spelling, so
    // this method stays as Rust.
    pub fn swap(&mut self, other: &mut Tally) {
        #![allow(clippy::swap_with_temporary)]
        ::std::mem::swap(self, other);
    }

    pub fn total(&self) -> usize {
        self.counts.values().sum()
    }
}

/// Count every word of a text, skipping the ones that are too short.
pub fn tally(text: &str, min_len: usize) -> Tally {
    let mut tally = Tally::new(min_len);
    for word in text.split_whitespace() {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        // Short words are not an error here.
        let _ = tally.add(word);
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_words_are_refused() {
        let mut t = Tally::new(3);
        assert_eq!(t.add("it"), Err(TallyError::TooShort { word: "it".to_string(), min: 3 }));
        assert_eq!(t.add(""), Err(TallyError::Empty));
        assert_eq!(t.add("The"), Ok(1));
        assert_eq!(t.add("the"), Ok(2));
    }
}
