//! A naive sentence counter, used for chunk summaries.

/// Counts sentences by their terminal punctuation.
pub fn count(text: &str) -> usize {
    text.matches(|c| c == '.' || c == '!' || c == '?').count()
}

/// Returns the first sentence of `text`.
pub fn first(text: &str) -> &str {
    let end = text.find('.').unwrap();
    &text[..end]
}

/// Average sentence length in words.
pub fn avg_words(text: &str) -> f32 {
    let words = text.split_whitespace().count();
    (words / count(text)) as f32
}
