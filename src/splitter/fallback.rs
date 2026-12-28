use std::{
    cell::RefCell,
    iter::Peekable,
    ops::Range,
    sync::{Arc, LazyLock},
};

use auto_enums::auto_enum;
use icu_properties::{props::SentenceBreak, CodePointMapData};
use icu_segmenter::{
    options::{SentenceBreakInvariantOptions, WordBreakInvariantOptions},
    GraphemeClusterSegmenter, GraphemeClusterSegmenterBorrowed,
    SentenceSegmenter as IcuSentenceSegmenter, SentenceSegmenterBorrowed, WordSegmenter,
    WordSegmenterBorrowed,
};
use itertools::Itertools;
use strum::EnumIter;

pub const GRAPHEME_SEGMENTER: GraphemeClusterSegmenterBorrowed<'static> =
    GraphemeClusterSegmenter::new();
static WORD_SEGMENTER: LazyLock<WordSegmenterBorrowed<'static>> =
    LazyLock::new(|| WordSegmenter::new_dictionary(WordBreakInvariantOptions::default()));
static SENTENCE_SEGMENTER: LazyLock<SentenceSegmenterBorrowed<'static>> =
    LazyLock::new(|| IcuSentenceSegmenter::new(SentenceBreakInvariantOptions::default()));

/// Sentence boundaries for one piece of text, as byte offsets.
///
/// Offsets past the end, or not on a character boundary, are ignored. A missing
/// `0` or `text.len()` is filled in, so the ranges cover the text.
pub trait SentenceSegmenter: Send + Sync {
    /// Byte offsets where sentences break in `text`.
    ///
    /// The splitter reads the sentences after each of these offsets from the
    /// same call: it does not segment the text again from a later boundary.
    /// A chunk that starts inside a sentence segments only the rest of that
    /// sentence.
    fn boundaries(&self, text: &str) -> Vec<usize>;

    /// Whether a sentence end found for a longer prefix is still the end after
    /// the probe drops a prefix that cannot change a Unicode sentence break.
    ///
    /// The root ICU segmenter has that property, so the probe reuses the end.
    /// It also accepts an end inside the window without a confirm when a letter
    /// follows the end.
    /// A replaced segmenter may not. A quote or a list marker later in the
    /// suffix can move the end, so the probe does not reuse the end of a
    /// window. It confirms a sentence end with the boundaries of the rest of
    /// the text, read as [`Self::boundaries`] describes.
    fn keeps_cached_end(&self) -> bool {
        false
    }
}

/// Unicode sentence boundaries with no locale. This is the default.
#[derive(Debug)]
pub struct IcuSentences;

/// The default segmenter, shared by splitters that do not replace it.
pub static ICU_SENTENCES: IcuSentences = IcuSentences;

impl SentenceSegmenter for IcuSentences {
    fn boundaries(&self, text: &str) -> Vec<usize> {
        SENTENCE_SEGMENTER.segment_str(text).collect()
    }

    fn keeps_cached_end(&self) -> bool {
        true
    }
}

/// A [`SentenceSegmenter`] owned by a splitter.
#[derive(Clone)]
pub struct SharedSentences(Arc<dyn SentenceSegmenter>);

impl std::fmt::Debug for SharedSentences {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SharedSentences")
    }
}

impl Default for SharedSentences {
    fn default() -> Self {
        Self(Arc::new(IcuSentences))
    }
}

impl SharedSentences {
    pub fn custom(segmenter: impl SentenceSegmenter + 'static) -> Self {
        Self(Arc::new(segmenter))
    }

    pub fn as_ref(&self) -> &dyn SentenceSegmenter {
        self.0.as_ref()
    }
}

fn sentence_breakpoints(text: &str, sentences: &dyn SentenceSegmenter) -> Vec<usize> {
    let mut points: Vec<usize> = sentences
        .boundaries(text)
        .into_iter()
        .filter(|offset| *offset <= text.len() && text.is_char_boundary(*offset))
        .collect();
    points.sort_unstable();
    points.dedup();
    if points.first() != Some(&0) {
        points.insert(0, 0);
    }
    if points.last() != Some(&text.len()) {
        points.push(text.len());
    }
    points
}

/// Sentence boundaries of the last suffix that a replaced segmenter
/// segmented, as absolute byte offsets.
///
/// A replaced segmenter can look far ahead: `sentencex` pairs quotation marks
/// across a whole paragraph, so the first sentence of a suffix depends on the
/// quotes after it. Segmenting the rest of the text again for each chunk costs
/// time that grows with the square of a long paragraph (SYM-9863).
///
/// A later suffix that starts on one of these boundaries reads its sentences
/// from them, so the splitter reads one segmentation of the text, not a new
/// one from each chunk's start. A suffix that starts inside a sentence
/// segments only the rest of that sentence (`head`); the boundaries after it
/// stay. A suffix that starts outside them is segmented to its end again.
#[derive(Debug, Default)]
pub(super) struct SuffixSentences {
    /// Boundaries of the rest of the sentence a suffix started inside.
    head: Arc<[usize]>,
    /// Boundaries of the last suffix segmented to its end.
    base: Arc<[usize]>,
    /// The first boundary of `base` after `head`.
    tail: usize,
}

/// The boundaries a suffix reads: `head[start..]`, then `base[tail..]`.
struct SuffixPoints {
    head: Arc<[usize]>,
    start: usize,
    base: Arc<[usize]>,
    tail: usize,
}

impl SuffixPoints {
    fn into_iter(self) -> impl Iterator<Item = usize> {
        let head_len = self.head.len();
        let base_len = self.base.len();
        let Self {
            head,
            start,
            base,
            tail,
        } = self;
        (start..head_len)
            .map(move |index| head[index])
            .chain((tail..base_len).map(move |index| base[index]))
    }
}

impl SuffixSentences {
    fn read(&self, start: usize) -> SuffixPoints {
        SuffixPoints {
            head: Arc::clone(&self.head),
            start,
            base: Arc::clone(&self.base),
            tail: self.tail,
        }
    }

    /// The boundaries of `text[offset..]`, starting at `offset`.
    fn points_from(
        &mut self,
        text: &str,
        offset: usize,
        sentences: &dyn SentenceSegmenter,
    ) -> SuffixPoints {
        let next = self.head.partition_point(|point| *point <= offset);
        if next > 0 && self.head[next - 1] == offset {
            return self.read(next - 1);
        }
        if next > 0 && next < self.head.len() {
            // Inside the refined sentence: refine the rest of it again.
            let end = self.head[next];
            self.head = Self::refine(text, offset, end, sentences)
                .chain(self.head[next + 1..].iter().copied())
                .collect();
            return self.read(0);
        }
        let base = &self.base[self.tail..];
        let next = base.partition_point(|point| *point <= offset);
        if next > 0 && base[next - 1] == offset {
            self.head = Arc::default();
            self.tail += next - 1;
            return self.read(0);
        }
        // A sentence of the cached boundaries holds `offset` when a boundary
        // lies before it, in `base` or at the end of `head`.
        let starts_before = next > 0 || !self.head.is_empty();
        if let Some(&end) = base.get(next).filter(|_| starts_before) {
            // Segment only the rest of that sentence: the boundaries after it
            // stay, so a long paragraph is not segmented again to its end
            // for each chunk.
            self.head = Self::refine(text, offset, end, sentences).collect();
            self.tail += next + 1;
            return self.read(0);
        }
        self.head = Arc::default();
        self.base = sentence_breakpoints(&text[offset..], sentences)
            .into_iter()
            .map(|point| point + offset)
            .collect();
        self.tail = 0;
        self.read(0)
    }

    /// The boundaries of `text[offset..end]`, as absolute offsets.
    fn refine(
        text: &str,
        offset: usize,
        end: usize,
        sentences: &dyn SentenceSegmenter,
    ) -> impl Iterator<Item = usize> + use<> {
        sentence_breakpoints(&text[offset..end], sentences)
            .into_iter()
            .map(move |point| point + offset)
    }

    /// The sentences of `text[offset..]`, with offsets relative to `offset`.
    ///
    /// They come from the cached segmentation, not from a new one of this
    /// suffix. For a segmenter that looks ahead, they can differ from what
    /// [`FallbackLevel::sections_with`] returns for the suffix: a quotation
    /// mark with no pair can close a sentence in one segmentation and open one
    /// in the other.
    pub(super) fn sections<'text>(
        cache: &RefCell<Self>,
        text: &'text str,
        offset: usize,
        sentences: &dyn SentenceSegmenter,
    ) -> impl Iterator<Item = (usize, &'text str)> + use<'text> {
        let points = cache.borrow_mut().points_from(text, offset, sentences);
        sentence_sections(
            &text[offset..],
            points.into_iter().map(move |point| point - offset),
        )
    }
}

/// The first sentence of the last suffix probed, in absolute byte offsets.
#[derive(Debug, Default)]
pub(super) struct SentenceProbe {
    range: Range<usize>,
}

impl SentenceProbe {
    #[cfg(test)]
    pub(super) fn first<'text>(&mut self, text: &'text str, offset: usize) -> Option<&'text str> {
        self.first_within(text, offset, usize::MAX)
            .map(|(sentence, _)| sentence)
    }

    /// First sentence of `text[offset..]`. On a miss, segment at most about
    /// `window` bytes: a run without a sentence boundary (such as a long run of
    /// punctuation) would otherwise be segmented to its end for every chunk.
    /// Returns `true` with a prefix of the first sentence when the sentence
    /// reaches the window. A prefix is not cached.
    ///
    /// Tests call this with the default segmenter. Production passes its own
    /// through [`Self::first_within_with`].
    #[cfg(test)]
    pub(super) fn first_within<'text>(
        &mut self,
        text: &'text str,
        offset: usize,
        window: usize,
    ) -> Option<(&'text str, bool)> {
        self.first_within_with(text, offset, window, &ICU_SENTENCES, &RefCell::default())
    }

    /// Like [`Self::first_within`], with the splitter's segmenter. A replaced
    /// segmenter confirms a sentence end with `suffixes`.
    pub(super) fn first_within_with<'text>(
        &mut self,
        text: &'text str,
        offset: usize,
        window: usize,
        sentences: &dyn SentenceSegmenter,
        suffixes: &RefCell<SuffixSentences>,
    ) -> Option<(&'text str, bool)> {
        let suffix = &text[offset..];
        if sentences.keeps_cached_end()
            && self.range.contains(&offset)
            && can_drop_sentence_prefix(&text[self.range.start..offset], suffix.chars().next()?)
            // What is left can be a bare list marker, which a fresh
            // segmentation joins to the sentence after it.
            && !is_list_marker(&text[offset..self.range.end])
        {
            // Only the newly discarded prefix needs checking on the next probe.
            self.range.start = offset;
            return Some((&text[self.range.clone()], false));
        }
        let (sentence, truncated) = if sentences.keeps_cached_end() {
            FallbackLevel::Sentence.first_section_within_with(suffix, window, sentences)?
        } else {
            FallbackLevel::Sentence.first_section_within_confirming(
                suffix,
                window,
                sentences,
                || {
                    SuffixSentences::sections(suffixes, text, offset, sentences)
                        .next()
                        .map(|(_, section)| section)
                },
            )?
        };
        if !truncated {
            self.range = offset..offset + sentence.len();
        }
        Some((sentence, truncated))
    }
}

/// The first word of the last suffix probed, in absolute byte offsets.
#[derive(Debug, Default)]
pub(super) struct WordProbe {
    range: Range<usize>,
}

impl WordProbe {
    /// First word of `text[offset..]`. Segmenting a long run without word
    /// breaks takes time proportional to the run, so a later offset inside the
    /// same run reuses the previous result. On a miss, peek into the caller's
    /// iterator so it can continue with the same ICU segmentation pass.
    #[cfg(test)]
    pub(super) fn first<'text>(
        &mut self,
        text: &'text str,
        offset: usize,
        words: &mut Peekable<impl Iterator<Item = (usize, &'text str)>>,
    ) -> Option<&'text str> {
        self.first_within(text, offset, words, usize::MAX)
            .map(|(word, _)| word)
    }

    /// Like [`Self::first`], but a miss segments at most about `window` bytes
    /// before peeking. The ASCII reuse above does not cover a long run of
    /// other letters (accented Latin, Cyrillic), which ICU would otherwise
    /// segment to its end for every chunk. Returns `true` with a prefix of the
    /// first word when the word reaches the window; the caller's iterator is
    /// then left untouched and nothing is cached.
    pub(super) fn first_within<'text>(
        &mut self,
        text: &'text str,
        offset: usize,
        words: &mut Peekable<impl Iterator<Item = (usize, &'text str)>>,
        window: usize,
    ) -> Option<(&'text str, bool)> {
        let suffix = &text[offset..];
        // Dropping ASCII letters/digits before another one cannot change the word's end.
        // For other restarts, including on or across a non-ASCII scalar, ask ICU again.
        if self.range.contains(&offset)
            && suffix.starts_with(|c: char| c.is_ascii_alphanumeric())
            && text[self.range.start..offset]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric())
        {
            // Only the newly discarded prefix needs checking on the next probe.
            self.range.start = offset;
            return Some((&text[self.range.clone()], false));
        }
        // A word ends before a space, so a space inside the window means that the
        // iterator stops there too. This avoids segmenting the word twice.
        if window < suffix.len()
            && memchr::memchr(b' ', &suffix.as_bytes()[..window]).is_none_or(|at| at == 0)
        {
            if let Some((word, true)) = FallbackLevel::Word.first_section_within(suffix, window) {
                return Some((word, true));
            }
        }
        let &(_, word) = words.peek()?;
        self.range = offset..offset + word.len();
        Some((word, false))
    }
}

fn can_drop_sentence_prefix(prefix: &str, next: char) -> bool {
    let properties = CodePointMapData::<SentenceBreak>::new();
    let letter_or_number = |class| {
        matches!(
            class,
            SentenceBreak::Upper
                | SentenceBreak::Lower
                | SentenceBreak::OLetter
                | SentenceBreak::Numeric
        )
    };
    // In the UAX #29 sentence rules, no context before a letter or number can
    // affect a break *after* it. A leading space is different: it can carry a
    // pending terminator from the discarded prefix (e.g. "Hello.  World.").
    // Only reuse at a space if the prefix was ordinary text with no such context.
    match properties.get(next) {
        SentenceBreak::Sp => prefix.chars().all(|c| {
            let class = properties.get(c);
            letter_or_number(class)
                || matches!(
                    class,
                    SentenceBreak::Sp | SentenceBreak::Extend | SentenceBreak::Format
                )
        }),
        class => letter_or_number(class),
    }
}

/// When using a custom semantic level, it is possible that none of them will
/// be small enough to fit into the chunk size. In order to make sure we can
/// still move the cursor forward, we fallback to unicode segmentation.
#[derive(Clone, Copy, Debug, EnumIter, Eq, PartialEq, Ord, PartialOrd)]
pub enum FallbackLevel {
    /// Split by individual chars. May be larger than a single byte,
    /// but we don't go lower so we always have valid UTF str's.
    Char,
    /// Split by [unicode grapheme clusters](https://www.unicode.org/reports/tr29/#Grapheme_Cluster_Boundaries)    Grapheme,
    GraphemeCluster,
    /// Split by [unicode words](https://www.unicode.org/reports/tr29/#Word_Boundaries)
    Word,
    /// Split by [unicode sentences](https://www.unicode.org/reports/tr29/#Sentence_Boundaries)
    Sentence,
}

impl FallbackLevel {
    pub fn boundary_level_for_probe(self) -> Option<Self> {
        match self {
            Self::Sentence => Some(Self::Word),
            Self::Char | Self::GraphemeCluster | Self::Word => None,
        }
    }

    /// The first section of `text`, segmenting at most about `window` bytes.
    ///
    /// Returns `false` with the exact first section, or `true` with a prefix
    /// of it when the section may reach past the window. Cutting the text can
    /// only add boundaries (the rules that suppress a break look ahead), so the
    /// first boundary in the cut text is at or before the real one.
    pub fn first_section_within(self, text: &str, window: usize) -> Option<(&str, bool)> {
        self.first_section_within_with(text, window, &ICU_SENTENCES)
    }

    pub fn first_section_within_with<'text>(
        self,
        text: &'text str,
        window: usize,
        sentences: &dyn SentenceSegmenter,
    ) -> Option<(&'text str, bool)> {
        self.first_section_within_confirming(text, window, sentences, || {
            self.sections_with(text, sentences)
                .next()
                .map(|(_, section)| section)
        })
    }

    /// Like [`Self::first_section_within_with`], but `confirm` gives the first
    /// section of the whole of `text`. It is used when the whole text fits in
    /// the window, and when a boundary well inside the window needs
    /// confirming. It must read the same source as the chunk's sections, or the
    /// probe and the sections disagree near the end of the text.
    fn first_section_within_confirming<'text>(
        self,
        text: &'text str,
        window: usize,
        sentences: &dyn SentenceSegmenter,
        confirm: impl FnOnce() -> Option<&'text str>,
    ) -> Option<(&'text str, bool)> {
        // The whole text fits in the window. Read it from the same source as a
        // confirm, so the probe and the chunk's sections agree.
        if window >= text.len() {
            return confirm().map(|section| (section, false));
        }

        let mut end = window.max(1);
        while !text.is_char_boundary(end) {
            end += 1;
        }

        match self.sections_with(&text[..end], sentences).next() {
            // A boundary near the cut may disappear with more context.
            Some((_, section)) if section.len() >= end / 2 => Some((section, true)),
            // The boundary is final, so do not segment the section again. The
            // rule is Unicode's: a replaced segmenter always confirms.
            Some((_, section))
                if (self != Self::Sentence || sentences.keeps_cached_end())
                    && self.boundary_is_final(&text[section.len()..end]) =>
            {
                Some((section, false))
            }
            // A boundary well before the cut may move once the rest of the
            // suffix is visible. Confirm it there. The root ICU segmenter
            // stops at the first boundary; a replaced segmenter reads it from
            // the boundaries of a suffix it segmented once.
            Some((_, section)) if section.len() < end => confirm().map(|section| (section, false)),
            _ => Some((&text[..end], true)),
        }
    }

    /// Whether a boundary directly before `rest` stays when more text follows.
    /// `false` means that it must be confirmed.
    fn boundary_is_final(self, rest: &str) -> bool {
        match self {
            // The rules look at the next character only.
            Self::Char | Self::GraphemeCluster => !rest.is_empty(),
            Self::Word => false,
            // Only rule SB8 of UAX #29 looks further: it skips everything up to
            // the next letter, paragraph separator or terminator. A letter
            // directly after the boundary leaves it nothing to skip.
            Self::Sentence => rest.chars().next().is_some_and(|next| {
                matches!(
                    CodePointMapData::<SentenceBreak>::new().get(next),
                    SentenceBreak::Upper | SentenceBreak::Lower | SentenceBreak::OLetter
                )
            }),
        }
    }

    pub fn sections(self, text: &str) -> impl Iterator<Item = (usize, &str)> {
        self.sections_with(text, &ICU_SENTENCES)
    }

    #[auto_enum(Iterator)]
    pub fn sections_with<'text>(
        self,
        text: &'text str,
        sentences: &dyn SentenceSegmenter,
    ) -> impl Iterator<Item = (usize, &'text str)> + use<'text> {
        match self {
            Self::Char => text.char_indices().map(move |(i, c)| {
                (
                    i,
                    text.get(i..i + c.len_utf8()).expect("char should be valid"),
                )
            }),
            Self::GraphemeCluster => GRAPHEME_SEGMENTER
                .segment_str(text)
                .tuple_windows()
                .map(|(i, j)| (i, &text[i..j])),
            Self::Word => WORD_SEGMENTER
                .segment_str(text)
                .tuple_windows()
                .map(|(i, j)| (i, &text[i..j])),
            // A list marker ("1. ", "2) ") ends a Unicode sentence when the
            // next word starts with a capital letter. It is not a sentence:
            // it stays with the words after it. The marker rule runs on the
            // caller's boundaries, so a replaced segmenter keeps the same join.
            Self::Sentence => sentence_sections(text, sentence_breakpoints(text, sentences)),
        }
    }
}

/// The sentences between consecutive `points` of `text`, with a list marker
/// joined to the sentence after it.
fn sentence_sections(
    text: &str,
    points: impl IntoIterator<Item = usize>,
) -> impl Iterator<Item = (usize, &str)> {
    points
        .into_iter()
        .tuple_windows()
        .map(|(i, j)| (i, &text[i..j]))
        .coalesce(|(i, a), (j, b)| {
            if is_list_marker(a) {
                Ok((i, &text[i..j + b.len()]))
            } else {
                Err(((i, a), (j, b)))
            }
        })
}

/// True for a section that holds only an ordered list marker: one to nine
/// digits, then `.` or `)`.
fn is_list_marker(section: &str) -> bool {
    let Some(label) = section
        .trim()
        .strip_suffix('.')
        .or_else(|| section.trim().strip_suffix(')'))
    else {
        return false;
    };
    (1..=9).contains(&label.len()) && label.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    #[test]
    fn only_the_first_ascii_word_probe_advances_icu() {
        let text = "abC123def456 next";
        let mut probe = WordProbe::default();
        let mut scanned = 0;
        for offset in 0..12 {
            let mut words = FallbackLevel::Word
                .sections(&text[offset..])
                .inspect(|_| scanned += 1)
                .peekable();
            assert_eq!(
                probe.first(text, offset, &mut words),
                Some(&text[offset..12])
            );
        }
        assert_eq!(scanned, 1);
    }

    #[test]
    fn list_marker_is_not_a_sentence() {
        for (text, expected) in [
            (
                "1. Actual numbers don't matter.",
                vec!["1. Actual numbers don't matter."],
            ),
            (
                "12) First item. 3. Second item.",
                vec!["12) First item. ", "3. Second item."],
            ),
            ("E. M. Forster.", vec!["E. ", "M. ", "Forster."]),
            (
                "It ends at 1. Then more.",
                vec!["It ends at 1. ", "Then more."],
            ),
            ("1. ", vec!["1. "]),
        ] {
            let sections = FallbackLevel::Sentence
                .sections(text)
                .map(|(_, section)| section)
                .collect::<Vec<_>>();
            assert_eq!(expected, sections, "{text}");
        }
    }

    /// The probe reuses a sentence end only where a fresh segmentation would
    /// end there too, including the rule that joins a list marker to the
    /// sentence after it.
    #[test]
    fn sentence_probes_match_fresh_sections_around_list_markers() {
        for text in [
            "abc 1. Next item. 2) Other item.",
            "Intro. 1. Next item. 12) Other. E. M. Forster.",
            "It ends at 1. Then more.",
        ] {
            let offsets = text
                .char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect::<Vec<_>>();
            for (i, &from) in offsets.iter().enumerate() {
                for &at in &offsets[i..] {
                    let mut probe = SentenceProbe::default();
                    let _ = probe.first(text, from);
                    let expected = FallbackLevel::Sentence
                        .sections(&text[at..])
                        .next()
                        .map(|(_, section)| section);
                    assert_eq!(probe.first(text, at), expected, "{text:?}: {from} → {at}");
                }
            }
        }
    }

    /// Breaks ten bytes from the start of the text it is given, so a cached
    /// end from a longer prefix is not the end of the suffix.
    struct PrefixRelative;

    impl SentenceSegmenter for PrefixRelative {
        fn boundaries(&self, text: &str) -> Vec<usize> {
            let end = 10.min(text.len());
            let mut points = vec![0];
            if end != 0 {
                points.push(end);
            }
            if points.last() != Some(&text.len()) {
                points.push(text.len());
            }
            points
        }
    }

    #[test]
    fn a_replaced_segmenter_probe_uses_the_suffix_break() {
        let text = "abcdefghijKLMNOPQRST";
        let segmenter = PrefixRelative;
        let mut probe = SentenceProbe::default();
        assert_eq!(
            probe
                .first_within_with(text, 0, usize::MAX, &segmenter, &RefCell::default())
                .map(|(sentence, _)| sentence),
            Some(&text[..10])
        );
        assert_eq!(
            probe
                .first_within_with(text, 4, usize::MAX, &segmenter, &RefCell::default())
                .map(|(sentence, _)| sentence),
            Some(&text[4..14])
        );
    }

    /// Records each text it segments, and breaks after every ". ".
    #[derive(Default)]
    struct Recording(std::sync::Mutex<Vec<String>>);

    impl SentenceSegmenter for Recording {
        fn boundaries(&self, text: &str) -> Vec<usize> {
            self.0.lock().unwrap().push(text.to_string());
            text.match_indices(". ").map(|(i, _)| i + 2).collect()
        }
    }

    #[test]
    fn suffix_sentences_segment_the_rest_of_the_text_once() {
        let text = "One two. Three four. Five six. Seven.";
        let segmenter = Recording::default();
        let cache = RefCell::default();
        let sections = |offset| {
            SuffixSentences::sections(&cache, text, offset, &segmenter)
                .map(|(start, section)| (start, section.to_string()))
                .collect::<Vec<_>>()
        };
        let fresh = |offset: usize| {
            FallbackLevel::Sentence
                .sections_with(&text[offset..], &Recording::default())
                .map(|(start, section)| (start, section.to_string()))
                .collect::<Vec<_>>()
        };

        // Starting on a boundary reads the cached boundaries.
        assert_eq!(sections(0), fresh(0));
        assert_eq!(sections(9), fresh(9));
        assert_eq!(sections(21), fresh(21));
        assert_eq!(*segmenter.0.lock().unwrap(), vec![text]);

        // Starting inside a sentence segments only the rest of that sentence.
        assert_eq!(sections(24), fresh(24));
        assert_eq!(*segmenter.0.lock().unwrap(), vec![text, &text[24..31]]);

        // The refined sentence ends on a cached boundary, and a start inside
        // the sentence after it segments only that sentence.
        assert_eq!(sections(31), fresh(31));
        assert_eq!(sections(33), fresh(33));
        assert_eq!(
            *segmenter.0.lock().unwrap(),
            vec![text, &text[24..31], &text[33..]]
        );
    }

    /// Breaks after ". " outside a quotation, pairing quotation marks from the
    /// start of the text it is given, so its boundaries depend on where the
    /// text starts.
    struct PairedQuotes;

    impl SentenceSegmenter for PairedQuotes {
        fn boundaries(&self, text: &str) -> Vec<usize> {
            let marks = text.match_indices('"').map(|(i, _)| i).collect::<Vec<_>>();
            let spans = marks
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[open, close]| open..close)
                .collect::<Vec<_>>();
            text.match_indices(". ")
                .map(|(i, _)| i + 2)
                .filter(|end| !spans.iter().any(|span| span.contains(end)))
                .collect()
        }
    }

    #[test]
    fn suffix_sentences_refine_a_sentence_with_a_segmenter_that_looks_ahead() {
        let text = "Al said \"go. We wait. Then eat\" and left. Bo ran. Cy sat.";
        let cache = RefCell::default();
        let sections = |offset| {
            SuffixSentences::sections(&cache, text, offset, &PairedQuotes)
                .map(|(start, section)| (start, section.to_string()))
                .collect::<Vec<_>>()
        };

        let owned = |sections: &[(usize, &str)]| {
            sections
                .iter()
                .map(|&(start, section)| (start, section.to_string()))
                .collect::<Vec<_>>()
        };

        // From the start, the quotation pairs and holds its sentence ends.
        assert_eq!(
            sections(0),
            owned(&[
                (0, "Al said \"go. We wait. Then eat\" and left. "),
                (42, "Bo ran. "),
                (50, "Cy sat."),
            ])
        );
        // A start inside the quotation sees only its closing mark, so the
        // rest of the sentence splits at "wait. "; the cached ends after it stay.
        assert_eq!(
            sections(13),
            owned(&[
                (0, "We wait. "),
                (9, "Then eat\" and left. "),
                (29, "Bo ran. "),
                (37, "Cy sat."),
            ])
        );
        // A start on a refined boundary reads it.
        assert_eq!(
            sections(22),
            owned(&[
                (0, "Then eat\" and left. "),
                (20, "Bo ran. "),
                (28, "Cy sat.")
            ])
        );
    }

    #[test]
    fn word_probes_match_fresh_icu_at_each_restart() {
        for text in [
            "",
            "abc123def  hello.world 3.14 can't a_b",
            "aBébc7 猫123abc",
            "abc\u{301}def\u{200d}ghi ٢٣abc 日本語abc",
            "ab-cd\r\nxyz.  Q9",
        ] {
            let offsets = text
                .char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect::<Vec<_>>();
            for (i, &from) in offsets.iter().enumerate() {
                for &at in &offsets[i..] {
                    let mut probe = WordProbe::default();
                    let words_at =
                        |offset| FallbackLevel::Word.sections(&text[offset..]).peekable();
                    let _ = probe.first(text, from, &mut words_at(from));
                    let suffix = &text[at..];
                    let expected = WORD_SEGMENTER
                        .segment_str(suffix)
                        .nth(1)
                        .map(|end| &suffix[..end]);
                    assert_eq!(
                        probe.first(text, at, &mut words_at(at)),
                        expected,
                        "{text:?}: {from} -> {at}"
                    );
                }
            }
        }
    }

    #[test]
    fn restarting_can_remove_or_introduce_a_sentence_boundary() {
        let mut probe = SentenceProbe::default();
        let text = "Hello.  World.";
        assert_eq!(probe.first(text, 0), Some("Hello.  "));
        assert_eq!(probe.first(text, 6), Some("  World."));

        let mut probe = SentenceProbe::default();
        let text = "A.B. Next.";
        assert_eq!(probe.first(text, 0), Some("A.B. "));
        assert_eq!(probe.first(text, 1), Some("."));
    }

    #[test]
    fn sentence_probes_match_fresh_icu_at_each_restart() {
        for text in [
            "",
            "U.S.A.  Price: 3.14!  \"Really?\"  Next.",
            "A\u{301}.\u{200d}B. e\u{301}lan.  אָב。東京！",
            "٢.٣ ¿Qué tal?\r\n\u{2029}🦀!  Καλημέρα。",
        ] {
            let offsets = text
                .char_indices()
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect::<Vec<_>>();
            for (i, &from) in offsets.iter().enumerate() {
                for &at in &offsets[i..] {
                    let mut probe = SentenceProbe::default();
                    let _ = probe.first(text, from);
                    let suffix = &text[at..];
                    let expected = SENTENCE_SEGMENTER
                        .segment_str(suffix)
                        .nth(1)
                        .map(|end| &suffix[..end]);
                    assert_eq!(probe.first(text, at), expected, "{text:?}: {from} → {at}");
                }
            }
        }
    }

    #[test]
    fn a_section_found_within_a_window_is_a_prefix_of_the_whole_section() {
        let texts = [
            "Short sentence one. Another sentence follows here. And a third.",
            "1. Short sentence one. Another sentence follows here. 2. And a third.",
            "U.S. Senate. Rep. Smith said: \"Yes.\" then left. Next one here.",
            "東京都は日本の首都である。人口は約千四百万人だ！多くの企業がある？",
            "&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,&,",
        ];
        for text in texts {
            for level in FallbackLevel::iter() {
                let (_, expected) = level.sections(text).next().unwrap();
                for window in [
                    1,
                    5,
                    18,
                    19,
                    20,
                    40,
                    text.len() - 1,
                    text.len(),
                    text.len() + 10,
                ] {
                    let (section, truncated) = level.first_section_within(text, window).unwrap();
                    assert!(expected.starts_with(section), "{level:?} {window} {text:?}");
                    if !truncated {
                        assert_eq!(section, expected, "{level:?} {window} {text:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_final_section_matches_the_whole_text_for_every_short_combination() {
        // One character or more for each sentence break rule that looks ahead or back.
        let parts = [
            "a", "A", "1", ".", "!", " ", "\"", ",", "&", "\n", "\u{301}", "あ",
        ];
        for first in parts {
            for second in parts {
                for third in parts {
                    for last in parts {
                        // Padding puts the boundary well before the cut. `last`
                        // is outside the window and can remove the boundary.
                        for padding in ["&&&&&&&&", "bbbbbbbb", "BBBBBBBB"] {
                            let start = [first, second, third, padding].concat();
                            let text = [&start, last].concat();
                            for level in FallbackLevel::iter() {
                                let (section, truncated) =
                                    level.first_section_within(&text, start.len()).unwrap();
                                if !truncated {
                                    let (_, expected) = level.sections(&text).next().unwrap();
                                    assert_eq!(section, expected, "{level:?} {text:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_section_within_a_window_handles_long_runs_and_char_boundaries() {
        let text = "https://example.com/a 2026-01-01T00:00:00+02:00   ".repeat(2_000);
        let (section, truncated) = FallbackLevel::Sentence
            .first_section_within(&text, 1_000)
            .unwrap();
        assert!(truncated);
        assert!(section.len() <= 1_000);

        let unicode = "é".repeat(1_000);
        for window in 1..10 {
            for level in [FallbackLevel::Word, FallbackLevel::Sentence] {
                let (section, truncated) = level.first_section_within(&unicode, window).unwrap();
                assert!(truncated);
                assert!(unicode.is_char_boundary(section.len()));
                assert!(section.len() <= window + 1);
            }
        }
    }

    #[test]
    fn a_probe_miss_on_a_long_run_stops_at_the_window_and_caches_nothing() {
        // A run of punctuation has no sentence boundary and no reusable prefix.
        let ampersands = "&,".repeat(50_000);
        let mut sentences = SentenceProbe::default();
        let (section, truncated) = sentences.first_within(&ampersands, 0, 1_024).unwrap();
        assert!(truncated);
        assert!(section.len() <= 1_024);
        assert!(sentences.range.is_empty());

        // A run of non-ASCII letters is one word the ASCII reuse does not cover.
        let cyrillic = "жизнь".repeat(20_000);
        let mut words_probe = WordProbe::default();
        let mut words = FallbackLevel::Word.sections(&cyrillic).peekable();
        let (section, truncated) = words_probe
            .first_within(&cyrillic, 0, &mut words, 1_024)
            .unwrap();
        assert!(truncated);
        assert!(section.len() <= 1_024 + 1);
        assert!(words_probe.range.is_empty());
    }

    #[test]
    fn a_probe_within_a_window_matches_fresh_icu_when_the_section_ends_inside_it() {
        let text = "Hello world. Ünïcödé wörds here! 東京都は日本の首都である。Next.";
        let offsets = text.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
        for &at in &offsets {
            let suffix = &text[at..];
            let mut sentences = SentenceProbe::default();
            if let Some((sentence, false)) = sentences.first_within(text, at, 64) {
                let expected = SENTENCE_SEGMENTER
                    .segment_str(suffix)
                    .nth(1)
                    .map(|end| &suffix[..end]);
                assert_eq!(Some(sentence), expected, "sentence at {at}");
            }

            let mut words_probe = WordProbe::default();
            let mut words = FallbackLevel::Word.sections(suffix).peekable();
            if let Some((word, false)) = words_probe.first_within(text, at, &mut words, 64) {
                let expected = WORD_SEGMENTER
                    .segment_str(suffix)
                    .nth(1)
                    .map(|end| &suffix[..end]);
                assert_eq!(Some(word), expected, "word at {at}");
            }
        }
    }
}
