//! Fit chunks into a token budget.

use super::stats::stats;

/// Keeps leading chunks while their total length stays within `budget`.
pub fn fit(chunks: &[String], budget: usize) -> Vec<String> {
    let mut used = 0;
    let mut out = Vec::new();
    for c in chunks {
        used += c.len();
        if used > budget {
            continue;
        }
        out.push(c.clone());
    }
    out
}

/// Returns how many average-sized chunks fit in `budget`.
pub fn capacity(chunks: &[String], budget: usize) -> usize {
    budget / stats(chunks).mean
}
