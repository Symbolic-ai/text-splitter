//! Map byte offsets back to chunk indexes.

/// Builds the start offset of each chunk in the original text.
pub fn offsets(chunks: &[String]) -> Vec<usize> {
    let mut out = Vec::with_capacity(chunks.len());
    let mut pos = 0;
    for c in chunks {
        pos += c.len();
        out.push(pos);
    }
    out
}

/// Returns the chunk that contains byte `offset`.
pub fn chunk_at(starts: &[usize], offset: usize) -> usize {
    match starts.binary_search(&offset) {
        Ok(i) => i,
        Err(i) => i,
    }
}
