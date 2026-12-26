# Search & Highlighting

Release search uses SQLite FTS5 (`releases_fts`, migration `008_search_index.sql`) backed by the `releases_fts_source` view (`title`, `version`, `source_name`, `body_plain`, rowid `releases.release_key`) and stays date-sorted through the shared feed predicate.

## Index & Triggers

- **Tokenizer:** `unicode61 tokenchars "+#"` keeps `+` and `#` inside tokens so `c++` and `c#` never explode into single-letter `c` matches.
- **Apostrophes:** Straight (`'`) and curly (`’`) apostrophes are stripped in the view, triggers, and query terms so contractions (`it's`, `it’s`) match as one word (`its`) without falsely matching `it shows` or breaking `'single-quoted'` words.
- **Sync:** Triggers on `releases` (insert/update/delete) and `sources` (rename + `BEFORE DELETE` cleanup so `releases_delete` still reads `sources.name`) keep `releases_fts` consistent and passing `'integrity-check'`.

## Plain Text (`body_plain`)

`content::clean` builds the indexed and previewed text from the sanitised Markdown: inline fragments (links, code, emphasis) join without spaces so `(#65725)` and `Portals, which` stay intact, blocks and line breaks join with one space, and bare commit hashes (with their `[hash] -` leader) and bare URLs are dropped, so feed previews match what tidy shows. PR numbers, words and code identifiers stay searchable. Changing this rule requires bumping `PARSER_REVISION` so stored text is rebuilt on the next refresh.

## Shared Term Rules (Rust & TypeScript)

Implemented in `crates/core/src/search.rs` (`parse_search_terms` / `fts5_query`) and `ui/src/lib/markdown.ts` (`parseSearchTerms` / `searchPrefixPattern`):

1. Split input on whitespace; strip `'` and `’` (falling back to the raw token if empty); double-quote every term as a literal prefix (`"term"*`) joined with `AND` so FTS5 operators (`OR`, `NOT`, `NEAR`, `*`, `col:x`) stay plain text. Leave out terms without a letter, digit, `+` or `#` (such as `&` or a dash), which the index does not hold, unless the search has nothing else.
2. When a term starts with a digit or `v`+digit, expand strictly within that term to match both bare and `v`-prefixed forms (`("0.1.17"* OR "v0.1.17"*)`).
3. Highlighting applies the same prefix, `v`-prefix, apostrophe, and `+#` word-boundary rules across feed rows (product name, version chip, excerpt) and the reader (header product/version, title, body, credits).
