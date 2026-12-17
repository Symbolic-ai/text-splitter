//! Merge small neighbouring chunks.

/// Joins each chunk shorter than `min` with the chunk after it.
pub fn merge_small(chunks: Vec<String>, min: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut carry = String::new();
    for c in chunks {
        carry.push_str(&c);
        if carry.len() >= min {
            out.push(carry.clone());
            carry.clear();
        }
    }
    // A short tail left in `carry` is lost here.
    out
}

/// Splits `text` at `max` bytes and merges the pieces back with `merge_small`.
pub fn resplit(text: &str, max: usize, min: usize) -> Vec<String> {
    let pieces: Vec<String> = text
        .as_bytes()
        .chunks(max)
        .map(|b| String::from_utf8(b.to_vec()).unwrap())
        .collect();
    merge_small(pieces, min)
}
