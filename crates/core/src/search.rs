//! Shared search query parsing and FTS5 MATCH expression builder.
//!
//! Keep these rules in sync with `ui/src/lib/markdown.ts` (`parseSearchTerms`)
//! and `docs/search.md`.

/// Whether the index keeps anything of a term. It has only letters, digits, `+` and `#`.
fn is_searchable(term: &str) -> bool {
    term.contains(|c: char| c.is_alphanumeric() || matches!(c, '+' | '#'))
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
    let mut terms: Vec<_> = query
        .split_whitespace()
        .map(|raw| {
            // The index has no apostrophes.
            let term = raw.replace(['\'', '’'], "");
            if term.is_empty() { raw.into() } else { term }
        })
        .collect();
    // Lone symbols match nothing, so they are left out unless there is nothing else.
    if terms.iter().any(|term| is_searchable(term)) {
        terms.retain(|term| is_searchable(term));
    }
    let parts: Vec<_> = terms
        .iter()
        .map(|term| {
            let quoted = quote_prefix(term);
            let bare = term.strip_prefix(['v', 'V']).unwrap_or(term);
            if !bare.starts_with(|c: char| c.is_ascii_digit()) {
                return quoted;
            }
            let other = if bare == term {
                quote_prefix(&format!("v{term}"))
            } else {
                quote_prefix(bare)
            };
            format!("({quoted} OR {other})")
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" AND "))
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
