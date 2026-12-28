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

/// Breaks after ". " outside a quotation, pairing quotation marks from the start of
/// the text it is given, as `sentencex` does. Where a suffix starts changes
/// which marks pair, so a sentence end depends on every quote after it.
/// Counts the bytes it segments.
#[derive(Default)]
struct PairedQuotes {
    segmented: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl text_splitter::SentenceSegmenter for PairedQuotes {
    fn boundaries(&self, text: &str) -> Vec<usize> {
        self.segmented
            .fetch_add(text.len(), std::sync::atomic::Ordering::Relaxed);
        // The Markdown splitter segments its visible text, with smart quotes.
        let marks = text
            .match_indices(['"', '“', '”'])
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let spans = marks
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[open, close]| open..close)
            .collect::<Vec<_>>();
        let mut points = vec![0];
        points.extend(
            text.match_indices(". ")
                .map(|(i, _)| i + 2)
                .filter(|end| !spans.iter().any(|span| span.contains(end))),
        );
        points.push(text.len());
        points
    }
}

/// One long paragraph where a quotation spans more than a chunk (OCR text,
/// SYM-9863). Chunks that start inside a quotation see a different pairing of
/// the marks after them, so the old confirm segmented the rest of the
/// paragraph for each of them. The confirm now reads the boundaries of a
/// suffix it segmented once, so the segmenter sees each byte a bounded number
/// of times, not once per chunk.
fn long_quoted_paragraph() -> String {
    let mut text = String::new();
    for i in 0..4_000 {
        // A quotation spans about twenty sentences, more than a chunk.
        text.push_str(match i % 41 {
            0 => "He said \"we left the town early. ",
            20 => "It rained all day. The road was long\" and wet. ",
            _ => "The road went on past the river and the mill. ",
        });
    }
    text
}

const LONG_PARAGRAPH_CAPACITY: usize = 300;

fn assert_bounded_segmentation<'a>(
    text: &str,
    chunks: impl Iterator<Item = (usize, &'a str)>,
    segmented: &std::sync::atomic::AtomicUsize,
) {
    let mut end = 0;
    for (offset, chunk) in chunks {
        assert_eq!(offset, end);
        assert!(Characters.size(chunk) <= LONG_PARAGRAPH_CAPACITY);
        end = offset + chunk.len();
    }
    assert_eq!(end, text.len());
    // Segmenting the rest of the paragraph for each chunk reads about
    // chunks × text / 2 bytes, here more than 100 times the text.
    let segmented = segmented.load(std::sync::atomic::Ordering::Relaxed);
    assert!(
        segmented < 20 * text.len(),
        "segmented {segmented} bytes of a {} byte text",
        text.len()
    );
}

#[test]
fn a_replaced_segmenter_segments_a_long_text_paragraph_a_bounded_number_of_times() {
    let text = long_quoted_paragraph();
    let segmenter = PairedQuotes::default();
    let bytes_read = std::sync::Arc::clone(&segmenter.segmented);
    let splitter = TextSplitter::new(
        ChunkConfig::new(LONG_PARAGRAPH_CAPACITY)
            .with_sizer(Characters)
            .with_trim(false),
    )
    .with_sentences(segmenter);
    assert_bounded_segmentation(&text, splitter.chunk_indices(&text), &bytes_read);
}

#[cfg(feature = "markdown")]
#[test]
fn a_replaced_segmenter_segments_a_long_paragraph_a_bounded_number_of_times() {
    let text = long_quoted_paragraph();
    let segmenter = PairedQuotes::default();
    let bytes_read = std::sync::Arc::clone(&segmenter.segmented);
    let splitter = MarkdownSplitter::new(
        ChunkConfig::new(LONG_PARAGRAPH_CAPACITY)
            .with_sizer(Characters)
            .with_trim(false),
    )
    .with_sentences(segmenter);
    assert_bounded_segmentation(&text, splitter.chunk_indices(&text), &bytes_read);
}

/// A short text whose quotation marks pair differently from different starts.
/// The chunks are pinned, so a cache that moves or drops a sentence end fails
/// here even though every chunk still fits.
const QUOTED: &str = "Ann said \"go home. We wait. Then we eat\" and left. \
    Bo ran. Cy \"sat down. Di sang. Ed hid. Fay \"wept. Gus came. \
    Hal said \"no. Ida left\" too. Jo stayed. Kim went. Lu ate. Mo slept. \
    Ned read \"the long letter out loud. It was cold. We had no wood. \
    The roof leaked. The dog barked all night\" and stopped. Oz nodded.";

fn pinned_offsets<'a>(chunks: impl Iterator<Item = (usize, &'a str)>) -> Vec<(usize, usize)> {
    chunks
        .map(|(offset, chunk)| (offset, chunk.len()))
        .collect()
}

#[test]
fn a_replaced_segmenter_gives_pinned_text_chunks() {
    let fixed = TextSplitter::new(ChunkConfig::new(20).with_sizer(Characters).with_trim(false))
        .with_sentences(PairedQuotes::default());
    let ranged = TextSplitter::new(
        ChunkConfig::new(12..20)
            .with_sizer(Characters)
            .with_trim(false),
    )
    .with_sentences(PairedQuotes::default());
    assert_eq!(pinned_offsets(fixed.chunk_indices(QUOTED)), TEXT_FIXED);
    assert_eq!(pinned_offsets(ranged.chunk_indices(QUOTED)), TEXT_RANGED);
}

#[cfg(feature = "markdown")]
#[test]
fn a_replaced_segmenter_gives_pinned_markdown_chunks() {
    let fixed = MarkdownSplitter::new(ChunkConfig::new(20).with_sizer(Characters).with_trim(false))
        .with_sentences(PairedQuotes::default());
    let ranged = MarkdownSplitter::new(
        ChunkConfig::new(12..20)
            .with_sizer(Characters)
            .with_trim(false),
    )
    .with_sentences(PairedQuotes::default());
    assert_eq!(pinned_offsets(fixed.chunk_indices(QUOTED)), MD_FIXED);
    assert_eq!(pinned_offsets(ranged.chunk_indices(QUOTED)), MD_RANGED);
}

const TEXT_FIXED: &[(usize, usize)] = &[
    (0, 19),
    (19, 9),
    (28, 17),
    (45, 14),
    (59, 17),
    (76, 14),
    (90, 11),
    (101, 10),
    (111, 18),
    (129, 11),
    (140, 11),
    (151, 18),
    (169, 10),
    (179, 19),
    (198, 17),
    (215, 13),
    (228, 16),
    (244, 17),
    (261, 19),
    (280, 20),
    (300, 10),
];
const TEXT_RANGED: &[(usize, usize)] = &[
    (0, 12),
    (12, 16),
    (28, 12),
    (40, 19),
    (59, 12),
    (71, 19),
    (90, 11),
    (101, 10),
    (111, 12),
    (123, 17),
    (140, 11),
    (151, 18),
    (169, 10),
    (179, 13),
    (192, 12),
    (204, 11),
    (215, 13),
    (228, 16),
    (244, 17),
    (261, 14),
    (275, 12),
    (287, 13),
    (300, 10),
];
#[cfg(feature = "markdown")]
const MD_FIXED: &[(usize, usize)] = &[
    (0, 19),
    (19, 9),
    (28, 17),
    (45, 14),
    (59, 17),
    (76, 14),
    (90, 11),
    (101, 10),
    (111, 18),
    (129, 11),
    (140, 11),
    (151, 18),
    (169, 10),
    (179, 19),
    (198, 17),
    (215, 13),
    (228, 16),
    (244, 17),
    (261, 19),
    (280, 20),
    (300, 10),
];
#[cfg(feature = "markdown")]
const MD_RANGED: &[(usize, usize)] = &[
    (0, 12),
    (12, 16),
    (28, 12),
    (40, 19),
    (59, 12),
    (71, 19),
    (90, 11),
    (101, 10),
    (111, 12),
    (123, 17),
    (140, 11),
    (151, 18),
    (169, 10),
    (179, 13),
    (192, 12),
    (204, 11),
    (215, 13),
    (228, 16),
    (244, 17),
    (261, 14),
    (275, 12),
    (287, 13),
    (300, 10),
];

/// Near the end of a text the whole rest fits in the probe's window. The
/// probe and the chunk's sections must still read the same boundaries: when
/// they did not, a stray quotation mark gave the probe a short sentence and the
/// sections a long one, and the splitter panicked on a chunk over capacity.
#[cfg(feature = "markdown")]
#[test]
fn a_replaced_segmenter_keeps_every_chunk_within_capacity_near_the_end() {
    let sentences = [
        "He said \"we left early. ",
        "The road was long\" and wet. ",
        "It rained. ",
        "A \"stray mark. ",
        "The mill stood by the river for a hundred years. ",
        "Short. ",
    ];
    for seed in 0..60_usize {
        let mut text = String::new();
        let mut state = seed;
        for _ in 0..(20 + seed * 3) {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            text.push_str(sentences[(state >> 33) % sentences.len()]);
        }
        for capacity in [12, 20, 30, 45, 64, 100, 160] {
            let splitter = MarkdownSplitter::new(
                ChunkConfig::new(capacity)
                    .with_sizer(Characters)
                    .with_trim(false),
            )
            .with_sentences(PairedQuotes::default());
            let mut end = 0;
            for (offset, chunk) in splitter.chunk_indices(&text) {
                assert_eq!(offset, end, "seed {seed} capacity {capacity}");
                assert!(
                    Characters.size(chunk) <= capacity,
                    "seed {seed} capacity {capacity}: {chunk:?}"
                );
                end = offset + chunk.len();
            }
            assert_eq!(end, text.len(), "seed {seed} capacity {capacity}");
        }
    }
}

/// A ranged capacity sizes the whole first section, because a sizer can count
/// the section as smaller than its prefixes.
#[test]
fn a_ranged_capacity_keeps_a_section_that_fits_only_as_a_whole() {
    struct SmallAsAWhole(usize);

    impl ChunkSizer for SmallAsAWhole {
        fn size(&self, chunk: &str) -> usize {
            if chunk.len() == self.0 {
                1
            } else {
                chunk.len()
            }
        }
    }

    let text = "é".repeat(2_000);
    let splitter = TextSplitter::new(
        ChunkConfig::new(1..=10)
            .with_sizer(SmallAsAWhole(text.len()))
            .with_trim(false),
    );

    assert_eq!(splitter.chunks(&text).collect::<Vec<_>>(), [text.as_str()]);
}
