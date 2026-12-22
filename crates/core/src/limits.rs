//! How much a publisher can make the app keep, send to the window and show.

/// Releases that one response may list, and that are kept of one source. The longest real
/// changelogs have around a thousand.
pub const MAX_SOURCE_RELEASES: usize = 10_000;
pub const MAX_TITLE_BYTES: usize = 1_000;
/// The longest Git tag that GitHub accepts is about this long.
pub const MAX_VERSION_BYTES: usize = 250;
/// A publisher's own id for a release, often its address.
pub const MAX_ID_BYTES: usize = 1_000;
/// What to tell about a failed check.
pub const MAX_MESSAGE_BYTES: usize = 2_000;

/// Cut a text that is longer than the limit, and mark where. The result fits, mark included.
pub fn shorten(mut text: String, limit: usize) -> String {
    const MARK: &str = "…";
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit.saturating_sub(MARK.len())));
        text.push_str(MARK);
        // Do not hold on to the memory of a huge text.
        text.shrink_to_fit();
    }
    text
}

#[test]
fn only_long_texts_are_cut_and_always_fit() {
    assert_eq!(shorten("é".repeat(5), 10), "é".repeat(5));
    assert_eq!(shorten("é".repeat(6), 10), "ééé…");
    let cut = shorten("é".repeat(1 << 20), MAX_TITLE_BYTES);
    assert!(cut.len() <= MAX_TITLE_BYTES && cut.capacity() < 2 * MAX_TITLE_BYTES);
    assert_eq!(shorten(cut.clone(), MAX_TITLE_BYTES), cut);
}
