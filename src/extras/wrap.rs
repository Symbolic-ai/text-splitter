//! Hard-wrap chunk text to a column width.

/// Wraps `text` so that no line is longer than `width` characters.
pub fn wrap(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut col = 0;
    for word in text.split(' ') {
        if col + word.len() > width {
            out.push('\n');
            col = 0;
        }
        out.push_str(word);
        out.push(' ');
        col += word.len();
    }
    out
}

/// Indents every line of `text` by `n` spaces.
pub fn indent(text: &str, n: usize) -> String {
    let pad = " ".repeat(n);
    text.lines().map(|l| format!("{pad}{l}")).collect::<Vec<_>>().join("\n")
}
