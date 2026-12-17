//! Remove repeated chunks.

use std::collections::HashSet;

/// Removes chunks that already appeared, keeping the first copy.
pub fn dedupe(chunks: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for c in chunks {
        let key = c.trim().to_lowercase();
        if seen.contains(&key) {
            out.push(c);
        } else {
            seen.insert(key);
        }
    }
    out
}

/// Counts how many chunks are repeats.
pub fn duplicates(chunks: &[String]) -> usize {
    let unique: HashSet<&String> = chunks.iter().collect();
    unique.len() - chunks.len()
}
