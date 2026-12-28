# text-splitter

[![Docs](https://docs.rs/text-splitter/badge.svg)](https://docs.rs/text-splitter/)
[![Licence](https://img.shields.io/crates/l/text-splitter)](https://github.com/benbrandt/text-splitter/blob/main/LICENSE.txt)
[![Crates.io](https://img.shields.io/crates/v/text-splitter)](https://crates.io/crates/text-splitter)
[![codecov](https://codecov.io/github/benbrandt/text-splitter/branch/main/graph/badge.svg?token=TUF1IAI7G7)](https://codecov.io/github/benbrandt/text-splitter)

- **Rust Crate**: [text-splitter](https://crates.io/crates/text-splitter)
- **Python Bindings**: [semantic-text-splitter](https://pypi.org/project/semantic-text-splitter/) (unfortunately couldn't acquire the same package name)

## Symbolic fork

This is Symbolic's fork of [benbrandt/text-splitter](https://github.com/benbrandt/text-splitter). Symbolic's `cortex_text` crate, the Rust NIF behind `Cortex.Text`, uses `MarkdownSplitter` to cut documents into chunks under a token budget. It pins a commit of this fork by `rev`. Symbolic's own guide is `docs/text_splitting/text_splitter_fork.md` in the Symbolic repository.

The branch `symbolic/v0.33.6` is upstream's `v0.33.6` tag plus the commits below. The table has one row for each change. The confirm row also covers the two commits after it: one reads the probe's last sentence from the cached boundaries, and one pins the cached sentence ends in tests. The commits that change only documentation, the CHANGELOG or a code comment have no row: `af273fb`, `477ae94`, `f880854` and the commit that adds this note.

| Commit | What it does for Symbolic |
| --- | --- |
| Bound fallback segmentation to a window at a fixed capacity | A run with no sentence, word or grapheme cluster boundary (a run of punctuation, a long run of accented or Cyrillic letters, a letter with thousands of combining marks) was segmented to its end for every chunk. A 1 MB run at 300 tokens took 1–2.4 s and now takes about 0.1 s. |
| Markdown: end a chunk at a sentence when the sentence fits | Adds a `Sentence` level to `MarkdownSplitter`, between inline elements and blocks, and stops a smart quote or an entity from splitting a word ("isn'" + "t"). |
| Markdown sentences: keep inline spans and markers whole | A chunk does not cut a link label, an image's alt text or an emphasis span, and a list, task, quote or footnote marker stays with its first sentence. |
| Keep a list marker and a word part in one chunk | "1. " is not a sentence of its own, and a word that touches inline markup ("`foo`s") is not cut. |
| Keep a link or an image out of a joined word | A word joined to a link never puts the URL inside a section the word fallback can cut. |
| Let a caller supply the sentence segmenter the Sentence level uses | `MarkdownSplitter::with_sentences` and `TextSplitter::with_sentences`. The default stays the root ICU segmenter. |
| Confirm a replaced segmenter's sentence end from boundaries found once | A replaced segmenter was run again on the whole rest of the text for each chunk that needed a sentence end confirmed. A long paragraph with quotation marks that do not pair up (OCR text) took time that grew with the square of the paragraph: 1 MB took 70 s at 300 tokens. The splitter now keeps the boundaries of the last suffix it segmented. A chunk that starts on one of them reads its sentences from them, and so does the probe, also when the rest of the text fits in its window. A chunk that starts inside a sentence segments only the rest of that sentence. A segmenter's boundaries are read from one call, not from a new call at each boundary. The same 1 MB takes 0.3 s. With a replaced segmenter, some chunks can change where a quotation mark has no pair, because the old code segmented again from each chunk's start. The default ICU path does not change. |
| Index line breaks for the indentation trim | A trim that preserves indentation asked whether each candidate chunk had a line break inside it, and scanned the candidate to find out. A line of megabytes is in many candidates, so the work grew with the length of the line. The splitter now indexes the document's line breaks once and answers with a binary search. The chunks do not change. |
| Segment a section inside the fallback window only once | The window commit above segmented the first sentence, word and grapheme cluster of a chunk two times when they ended well inside the window. Normal prose paid for this at each chunk. The splitter now confirms an end only when more text can move it. A replaced sentence segmenter always confirms, as before. The chunks do not change. |

`MarkdownSplitter::with_sentences` and `TextSplitter::with_sentences` replace the sentence segmenter. The default stays Unicode sentence boundaries with no locale. Markdown prose and the plain-text fallback both use the replacement, including the list-marker join.

The fork's own tests are `tests/long_runs.rs`, `tests/markdown_sentences.rs` and the unit tests in `src/splitter/fallback.rs` and `src/splitter/markdown.rs`. The fork's lock resolves the newest compatible ICU, so its tests can run a newer `icu_segmenter` than `cortex_text`'s lock ships. The Python bindings are left as upstream's: Symbolic does not use them.

Dropped when the fork moved from 0.28.0 (rev `e46a8c0`) to 0.33.6:

- **BPE tokenizer support** (the `bpe` feature and its `bpe-openai` sizer). `cortex_text` sizes chunks with its own counter around `bpe-openai`, so it never used the fork's sizer.
- **The old quadratic fix** (`98fedf3`). Upstream's own boundary probe (`da32637`, v0.32.0) now covers the semantic levels it fixed. The first commit above carries over its fallback-level window.
- **The ranged-capacity guard.** `cortex_text` always uses a fixed capacity.

To update the fork, branch `symbolic/vX.Y.Z` from the new upstream tag, cherry-pick the five code commits, the segmenter-hook commit, the commit that documents the hook (`477ae94`, which the first confirm commit edits), the two confirm commits, the commit that pins their sentence ends in tests and the line-break index commit, and run `cargo test -p text-splitter --all-features`. Then follow the Symbolic guide to point `cortex_text` at the new commit and compare its chunks before and after.

The fork can go away when upstream has the window, the Markdown `Sentence` level, a way for the caller to supply the sentence segmenter, and a confirm that does not segment a replaced segmenter again to the end of the text for each chunk, or equivalents, or when Symbolic stops using `MarkdownSplitter`.

Large language models (LLMs) can be used for many tasks, but often have a limited context size that can be smaller than documents you might want to use. To use documents of larger length, you often have to split your text into chunks to fit within this context size.

This crate provides methods for splitting longer pieces of text into smaller chunks, aiming to maximize a desired chunk size, but still splitting at semantically sensible boundaries whenever possible.

## Get Started

Add it to your project with

```sh
cargo add text-splitter
```

### By Number of Characters

The simplest way to use this crate is to use the default implementation, which uses character count for chunk size.

```rust
use text_splitter::TextSplitter;

// Maximum number of characters in a chunk
let max_characters = 1000;
// Default implementation uses character count for chunk size
let splitter = TextSplitter::new(max_characters);

let chunks = splitter.chunks("your document text");
```

### With Hugging Face Tokenizer

For the Oniguruma backend, add the following dependencies. The `http` feature is needed here because the example downloads a tokenizer with `from_pretrained()`.

```sh
cargo add text-splitter --features tokenizers
cargo add tokenizers@0.23 --features http
```

For the pure-Rust `fancy-regex` backend, use these commands **instead**. Disable the `tokenizers` crate's default features so it does not re-enable Oniguruma:

```sh
cargo add text-splitter --features tokenizers-fancy-regex
cargo add tokenizers@0.23 --no-default-features --features http
```

```rust
use text_splitter::{ChunkConfig, TextSplitter};
// Can also use anything else that implements the ChunkSizer
// trait from the text_splitter crate.
use tokenizers::Tokenizer;

let mut tokenizer = Tokenizer::from_pretrained("bert-base-cased", None).unwrap();
// If your tokenizer has truncation enabled, disable it before passing it to
// the splitter. Otherwise chunk sizes can be capped by the tokenizer's
// truncation limit.
tokenizer.with_truncation(None).unwrap();

let max_tokens = 1000;
let splitter = TextSplitter::new(ChunkConfig::new(max_tokens).with_sizer(tokenizer));

let chunks = splitter.chunks("your document text");
```

### With Tiktoken Tokenizer

Requires the `tiktoken-rs` feature to be activated and adding `tiktoken-rs` to dependencies.

```sh
cargo add text-splitter --features tiktoken-rs
cargo add tiktoken-rs
```

```rust
use text_splitter::{ChunkConfig, TextSplitter};
// Can also use anything else that implements the ChunkSizer
// trait from the text_splitter crate.
use tiktoken_rs::cl100k_base;

let tokenizer = cl100k_base().unwrap();
let max_tokens = 1000;
let splitter = TextSplitter::new(ChunkConfig::new(max_tokens).with_sizer(tokenizer));

let chunks = splitter.chunks("your document text");
```

### Using a Range for Chunk Capacity

You also have the option of specifying your chunk capacity as a range.

Once a chunk has reached a length that falls within the range it will be returned.

It is always possible that a chunk may be returned that is less than the `start` value, as adding the next piece of text may have made it larger than the `end` capacity.

```rust
use text_splitter::{ChunkConfig, TextSplitter};

// Maximum number of characters in a chunk. Will fill up the
// chunk until it is somewhere in this range.
let max_characters = 500..2000;
// Default implementation uses character count for chunk size
let splitter = TextSplitter::new(max_characters);

let chunks = splitter.chunks("your document text");
```

### Markdown

All of the above examples also can also work with Markdown text. If you enable the `markdown` feature, you can use the `MarkdownSplitter` in the same ways as the `TextSplitter`.

```sh
cargo add text-splitter --features markdown
```

```rust
use text_splitter::MarkdownSplitter;
// Maximum number of characters in a chunk. Can also use a range.
let max_characters = 1000;
// Default implementation uses character count for chunk size.
// Can also use all of the same tokenizer implementations as `TextSplitter`.
let splitter = MarkdownSplitter::new(max_characters);

let chunks = splitter.chunks("# Header\n\nyour document text");
```

### Code

All of the above examples also can also work with code that can be [parsed with tree-sitter](https://tree-sitter.github.io/tree-sitter/#parsers). If you enable the `code` feature, you can use the `CodeSplitter` in the same ways as the `TextSplitter`.

```sh
cargo add text-splitter --features code
cargo add tree-sitter-<language>
```

```rust
use text_splitter::CodeSplitter;
// Maximum number of characters in a chunk. Can also use a range.
let max_characters = 1000;
// Default implementation uses character count for chunk size.
// Can also use all of the same tokenizer implementations as `TextSplitter`.
let splitter = CodeSplitter::new(tree_sitter_rust::LANGUAGE, max_characters).expect("Invalid tree-sitter language");

let chunks = splitter.chunks("your code file");
```

## Method

To preserve as much semantic meaning within a chunk as possible, each chunk is composed of the largest semantic units that can fit in the next given chunk. For each splitter type, there is a defined set of semantic levels. Here is an example of the steps used:

1. Split the text by a increasing semantic levels.
2. Check the first item for each level and select the highest level whose first item still fits within the chunk size.
3. Merge as many of these neighboring sections of this level or above into a chunk to maximize chunk length. Boundaries of higher semantic levels are always included when merging, so that the chunk doesn't inadvertantly cross semantic boundaries.

The boundaries used to split the text if using the `chunks` method, in ascending order:

### `TextSplitter` Semantic Levels

1. Characters
2. [Unicode Grapheme Cluster Boundaries](https://www.unicode.org/reports/tr29/#Grapheme_Cluster_Boundaries)
3. [Unicode Word Boundaries](https://www.unicode.org/reports/tr29/#Word_Boundaries)
4. [Unicode Sentence Boundaries](https://www.unicode.org/reports/tr29/#Sentence_Boundaries)
5. Ascending sequence length of newlines. (Newline is `\r\n`, `\n`, or `\r`) Each unique length of consecutive newline sequences is treated as its own semantic level. So a sequence of 2 newlines is a higher level than a sequence of 1 newline, and so on.

Splitting doesn't occur below the character level, otherwise you could get partial bytes of a char, which may not be a valid unicode str.

### `MarkdownSplitter` Semantic Levels

Markdown is parsed according to the `CommonMark` spec, along with some optional features such as GitHub Flavored Markdown.

1. Characters
2. [Unicode Grapheme Cluster Boundaries](https://www.unicode.org/reports/tr29/#Grapheme_Cluster_Boundaries)
3. [Unicode Word Boundaries](https://www.unicode.org/reports/tr29/#Word_Boundaries)
4. [Unicode Sentence Boundaries](https://www.unicode.org/reports/tr29/#Sentence_Boundaries)
5. Soft line breaks (single newline) which isn't necessarily a new element in Markdown.
6. Inline elements such as: text nodes, emphasis, strong, strikethrough, link, image, table cells, inline code, footnote references, task list markers, and inline html.
7. Sentences of prose in a paragraph, list item, block quote or footnote. A chunk goes below a sentence only when the sentence does not fit.
8. Block elements suce as: paragraphs, code blocks, footnote definitions, metadata. Also, a block quote or row/item within a table or list that can contain other "block" type elements, and a list or table that contains items.
9. Thematic breaks or horizontal rules.
10. Headings by level

Splitting doesn't occur below the character level, otherwise you could get partial bytes of a char, which may not be a valid unicode str.

### `CodeSplitter` Semantic Levels

1. Characters
2. [Unicode Grapheme Cluster Boundaries](https://www.unicode.org/reports/tr29/#Grapheme_Cluster_Boundaries)
3. [Unicode Word Boundaries](https://www.unicode.org/reports/tr29/#Word_Boundaries)
4. [Unicode Sentence Boundaries](https://www.unicode.org/reports/tr29/#Sentence_Boundaries)
5. Ascending depth of the syntax tree. So function would have a higher level than a statement inside of the function, and so on.

Splitting doesn't occur below the character level, otherwise you could get partial bytes of a char, which may not be a valid unicode str.

### Note on sentences

There are lots of methods of determining sentence breaks, all to varying degrees of accuracy, and many requiring ML models to do so. Rather than trying to find the perfect sentence breaks, we rely on unicode method of sentence boundaries, which in most cases is good enough for finding a decent semantic breaking point if a paragraph is too large, and avoids the performance penalties of many other methods.

## Feature Flags

### Document Format Support

| Feature    | Description                                                                                                                                 |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `code`     | Enables the `CodeSplitter` struct for parsing code documents via [tree-sitter parsers](https://tree-sitter.github.io/tree-sitter/#parsers). |
| `markdown` | Enables the `MarkdownSplitter` struct for parsing Markdown documents via the `CommonMark` spec.                                             |

### Tokenizer Support

| Dependency Feature | Version Supported | Description                                                                                                                                                                    |
| ------------------ | ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `tiktoken-rs`      | `^0.12.0`         | Enables `(Text/Markdown)Splitter::new` to take `tiktoken_rs::CoreBPE` as an argument. This is useful for splitting text for `OpenAI` models.                                   |
| `tokenizers`       | `^0.23.0`         | Enables `(Text/Markdown)Splitter::new` to take `tokenizers::Tokenizer` as an argument. This is useful for splitting text models that have a Hugging Face-compatible tokenizer. |
| `tokenizers-onig`  | `^0.23.0`         | Same as `tokenizers`, using the Oniguruma regex backend (`tokenizers/onig`). `tokenizers` is an alias for this feature, so existing setups are unchanged.                       |
| `tokenizers-fancy-regex` | `^0.23.0`   | Same tokenizer support, using the pure-Rust `fancy-regex` backend (`tokenizers/fancy-regex`).                                                                                   |

`text-splitter` has no default features. Cargo combines features requested for the same version of `tokenizers`, and `tokenizers` uses Oniguruma if both regex backends are enabled. To use `fancy-regex`, no dependency may enable `tokenizers/onig`, whether through the upstream crate's defaults or through `text-splitter`'s `tokenizers` or `tokenizers-onig` features.

Using `fancy-regex` avoids compiling Oniguruma, not necessarily all C code: for example, the `http` feature's TLS dependencies can still compile C.

## Inspiration

This crate was inspired by [LangChain's TextSplitter](https://api.python.langchain.com/en/latest/character/langchain_text_splitters.character.RecursiveCharacterTextSplitter.html#langchain_text_splitters.character.RecursiveCharacterTextSplitter). But, looking into the implementation, there was potential for better performance as well as better semantic chunking.

A big thank you to the Unicode team for their [icu_segmenter](https://crates.io/crates/icu_segmenter) crate that manages a lot of the complexity of matching the Unicode rules for words and sentences.
