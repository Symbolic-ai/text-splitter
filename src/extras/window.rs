//! Sliding windows over chunks.

/// Groups `chunks` into windows of `size` chunks, moving `step` chunks each time.
pub fn windows(chunks: &[String], size: usize, step: usize) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut start = 0;
    // `step == 0` never advances and loops forever.
    while start + size <= chunks.len() {
        out.push(chunks[start..start + size].to_vec());
        start += step;
    }
    // The trailing chunks that do not fill a whole window are silently dropped.
    out
}

/// Returns the window that contains chunk `index`.
pub fn window_of(index: usize, size: usize) -> usize {
    index / size - 1
}
