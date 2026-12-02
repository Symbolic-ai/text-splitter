//! Long runs without a sentence, word or grapheme cluster boundary, at a fixed
//! capacity.
//!
//! Symbolic fork: the first fallback sections are sought within a window that
//! grows until it holds more than one chunk, so such a run is not segmented to
//! its end for every chunk. These tests pin that the chunks stay full: the
//! window never ends a chunk before the capacity does.
#[cfg(feature = "markdown")]
use text_splitter::MarkdownSplitter;
use text_splitter::{ChunkConfig, ChunkSizer, TextSplitter};

fn runs() -> Vec<String> {
    vec![
        // Punctuation: no sentence boundary and every character a word.
        "&,".repeat(20_000),
        // Non-ASCII letters: one word, which the ASCII word reuse does not cover.
        "é".repeat(20_000),
        "жизнь".repeat(5_000),
        // One grapheme cluster: a letter with combining marks, and a run of
        // Hangul leading consonants (jamo).
        format!("a{}", "\u{301}".repeat(20_000)),
        "\u{1100}".repeat(20_000),
        // A run that ends: the window must not cut the chunk before the break.
        format!("{} Then a sentence. And another one.", "ж".repeat(9_000)),
    ]
}

/// The chunks cover the text in order, each fits, and each chunk but the last
/// cannot take the next character, so the window did not shorten it.
fn assert_full_and_maximal<S: ChunkSizer>(
    text: &str,
    chunks: &[(usize, &str)],
    sizer: &S,
    capacity: usize,
) {
    let mut end = 0;
    for (index, &(offset, chunk)) in chunks.iter().enumerate() {
        assert_eq!(offset, end, "chunk {index} starts where the previous ended");
        assert!(sizer.size(chunk) <= capacity, "chunk {index} fits");
        end = offset + chunk.len();
        if let Some(next) = text[end..].chars().next() {
            let longer = &text[offset..end + next.len_utf8()];
            let uniform = !chunk.contains(' ') && !longer.ends_with(' ');
            if uniform {
                assert!(
                    sizer.size(longer) > capacity,
                    "chunk {index} could take one more character"
                );
            }
        }
    }
    assert_eq!(end, text.len(), "the chunks cover the text");
}

struct Characters;

impl ChunkSizer for Characters {
    fn size(&self, chunk: &str) -> usize {
        chunk.chars().count()
    }
}

#[test]
fn long_runs_split_into_full_chunks_with_text_splitter() {
    for text in runs() {
        for capacity in [7, 65, 300] {
            let splitter = TextSplitter::new(
                ChunkConfig::new(capacity)
                    .with_sizer(Characters)
                    .with_trim(false),
            );
            let chunks = splitter.chunk_indices(&text).collect::<Vec<_>>();
            assert_full_and_maximal(&text, &chunks, &Characters, capacity);
        }
    }
}

#[cfg(feature = "markdown")]
#[test]
fn long_runs_split_into_full_chunks_with_markdown_splitter() {
    for text in runs() {
        for capacity in [7, 65, 300] {
            let splitter = MarkdownSplitter::new(
                ChunkConfig::new(capacity)
                    .with_sizer(Characters)
                    .with_trim(false),
            );
            let chunks = splitter.chunk_indices(&text).collect::<Vec<_>>();
            assert_full_and_maximal(&text, &chunks, &Characters, capacity);
        }
    }
}

/// A sizer can charge less than one unit per byte (a dense tokenizer can fit
/// 128 bytes in a token). The first window then holds less than a chunk, and
/// it must grow rather than end the chunk early.
#[test]
fn the_window_grows_when_a_chunk_spans_more_bytes_than_it() {
    struct PerHundredBytes;

    impl ChunkSizer for PerHundredBytes {
        fn size(&self, chunk: &str) -> usize {
            chunk.len().div_ceil(100)
        }
    }

    let text = "&,".repeat(20_000);
    let splitter = TextSplitter::new(
        ChunkConfig::new(50)
            .with_sizer(PerHundredBytes)
            .with_trim(false),
    );
    let chunks = splitter.chunk_indices(&text).collect::<Vec<_>>();

    assert_eq!(chunks.len(), 8);
    assert!(chunks.iter().all(|(_, chunk)| chunk.len() == 5_000));
}
