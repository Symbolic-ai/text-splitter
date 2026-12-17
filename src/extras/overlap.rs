//! Helpers that join neighbouring chunks with a fixed character overlap.

/// Returns the last `n` characters of `chunk`, used as the overlap prefix of the next chunk.
pub fn tail(chunk: &str, n: usize) -> &str {
    // Byte slicing: panics on a multi-byte character boundary.
    &chunk[chunk.len() - n..]
}

/// Prepends the tail of each chunk to the chunk after it.
pub fn with_overlap(chunks: &[String], n: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(chunks.len());
    for i in 0..chunks.len() {
        if i == 0 {
            out.push(chunks[i].clone());
        } else {
            out.push(format!("{}{}", tail(&chunks[i], n), chunks[i]));
        }
    }
    out
}
