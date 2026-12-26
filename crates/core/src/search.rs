//! Shared search query parsing and FTS5 MATCH expression builder.
//!
//! Keep these rules in sync with `ui/src/lib/markdown.ts` (`parseSearchTerms`)
//! and `docs/search.md`.

/// A single normalized search term parsed from user input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTerm {
    /// Whitespace-delimited term with straight (`'`) and curly (`’`) apostrophes stripped
    /// (falling back to the raw term if it consisted solely of apostrophes).
    pub normalized: String,
    /// True when the term starts with an ASCII digit or `v`/`V` + ASCII digit,
    /// so both bare (`0.1.17`) and `v`-prefixed (`v0.1.17`) forms should match.
    pub version_variant: bool,
}

fn strip_apostrophes(term: &str) -> String {
    term.chars().filter(|&c| c != '\'' && c != '’').collect()
}

fn is_version_variant(term: &str) -> bool {
    let bytes = term.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_digit)
        || (bytes.first().is_some_and(|&b| b == b'v' || b == b'V')
            && bytes.get(1).is_some_and(u8::is_ascii_digit))
}

/// Whether the index keeps anything of a term. It has only letters, digits, `+` and `#`.
fn is_searchable(term: &SearchTerm) -> bool {
    term.normalized
        .contains(|c: char| c.is_alphanumeric() || matches!(c, '+' | '#'))
}

/// Split raw user input into literal search terms matching the FTS5 index rules.
/// Lone symbols match nothing, so they are left out unless there is nothing else.
pub fn parse_search_terms(query: &str) -> Vec<SearchTerm> {
    let mut terms: Vec<_> = query
        .split_whitespace()
        .map(|raw| {
            let stripped = strip_apostrophes(raw);
            let normalized = if stripped.is_empty() {
                raw.to_owned()
            } else {
                stripped
            };
            let version_variant = is_version_variant(&normalized);
            SearchTerm {
                normalized,
                version_variant,
            }
        })
        .collect();
    if terms.iter().any(is_searchable) {
        terms.retain(is_searchable);
    }
    terms
}

fn quote_prefix(term: &str) -> String {
    format!("\"{}\"*", term.replace('"', "\"\""))
}

/// Build a safe, literal FTS5 `MATCH` expression from user input.
///
/// Every term is double-quoted as a literal prefix token (never executable FTS5
/// syntax like `OR`, `NOT`, `NEAR`, or `col:term`). Terms starting with a digit
/// or `v`+digit expand strictly inside parentheses to match both bare and
/// `v`-prefixed forms.
pub fn fts5_query(query: &str) -> Option<String> {
    let terms = parse_search_terms(query);
    if terms.is_empty() {
        return None;
    }
    let parts: Vec<String> = terms
        .into_iter()
        .map(|term| {
            if term.version_variant {
                let bytes = term.normalized.as_bytes();
                if bytes.first().is_some_and(u8::is_ascii_digit) {
                    format!(
                        "({} OR {})",
                        quote_prefix(&term.normalized),
                        quote_prefix(&format!("v{}", term.normalized))
                    )
                } else {
                    let bare = &term.normalized[1..];
                    format!(
                        "({} OR {})",
                        quote_prefix(&term.normalized),
                        quote_prefix(bare)
                    )
                }
            } else {
                quote_prefix(&term.normalized)
            }
        })
        .collect();
    Some(parts.join(" AND "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_safe_fts5_queries_with_version_variants_apostrophes_and_symbols() {
        assert_eq!(fts5_query("   "), None);
        assert_eq!(fts5_query("pl").as_deref(), Some("\"pl\"*"));
        assert_eq!(fts5_query("OR").as_deref(), Some("\"OR\"*"));
        assert_eq!(fts5_query("*").as_deref(), Some("\"*\"*"));
        assert_eq!(fts5_query("a & b").as_deref(), Some("\"a\"* AND \"b\"*"));
        assert_eq!(
            fts5_query("0.1.17").as_deref(),
            Some("(\"0.1.17\"* OR \"v0.1.17\"*)")
        );
        assert_eq!(
            fts5_query("v1.13.1").as_deref(),
            Some("(\"v1.13.1\"* OR \"1.13.1\"*)")
        );
        assert_eq!(fts5_query("it's").as_deref(), Some("\"its\"*"));
        assert_eq!(fts5_query("it’s").as_deref(), Some("\"its\"*"));
        assert_eq!(fts5_query("'").as_deref(), Some("\"'\"*"));
        assert_eq!(fts5_query("c++").as_deref(), Some("\"c++\"*"));
        assert_eq!(fts5_query("c#").as_deref(), Some("\"c#\"*"));
        assert_eq!(
            fts5_query("agent plugins 1.1.0 pl").as_deref(),
            Some("\"agent\"* AND \"plugins\"* AND (\"1.1.0\"* OR \"v1.1.0\"*) AND \"pl\"*")
        );
    }
}
