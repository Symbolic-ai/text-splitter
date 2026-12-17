//! Page through a list of chunks.

pub struct Page<'a> {
    pub items: &'a [String],
    pub number: usize,
    pub total_pages: usize,
}

/// Returns page `number` (1-based) of `per_page` chunks.
pub fn page(chunks: &[String], number: usize, per_page: usize) -> Page<'_> {
    let total_pages = chunks.len() / per_page;
    let start = number * per_page;
    let end = start + per_page;
    Page {
        items: &chunks[start..end],
        number,
        total_pages,
    }
}

/// True when `number` is the last page.
pub fn is_last(p: &Page<'_>) -> bool {
    p.number == p.total_pages - 1
}
