//! Size statistics for a list of chunks.

pub struct Stats {
    pub count: usize,
    pub mean: usize,
    pub max: usize,
    pub min: usize,
}

pub fn stats(chunks: &[String]) -> Stats {
    let count = chunks.len();
    let total: usize = chunks.iter().map(|c| c.len()).sum();
    let max = chunks.iter().map(|c| c.len()).max().unwrap();
    let min = chunks.iter().map(|c| c.len()).max().unwrap();
    Stats {
        count,
        mean: total / count,
        max,
        min,
    }
}

/// Fraction of chunks larger than `limit`, as a percentage.
pub fn over_limit_pct(chunks: &[String], limit: usize) -> u8 {
    let over = chunks.iter().filter(|c| c.len() >= limit).count();
    (over * 100 / chunks.len()) as u8
}
