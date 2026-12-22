# Diffwire Source Library Guide

`crates/core/assets/sources.toml` is Diffwire's read-only built-in source library.
Startup never auto-adds entries from this file; sources enter SQLite only when the
user picks them in the first-run **"Choose what to follow"** screen or **"Add from library"**
(Catalog / `Ctrl+K`). Categories and their ancestors are created on demand when the
first source needing them is added.

## Adding a Library Entry

1. **Pick a stable `id`** (lowercase kebab-case, never reused or renamed once shipped).
   The storage **Official** rule (Decision 17) marks a source Official only when its `id`
   exists in `sources.toml` with `official = true` and its fetch endpoint
   (`adapter`, `url`/`repo`, `selectors`, `product_filter`) and `official_web_url` match the
   library entry.
2. **Choose the right adapter** (prefer official RSS/Atom feeds over GitHub API when
   quality is equal to conserve the unauthenticated 60 req/hr GitHub budget):
   - `rss_atom`: official RSS, Atom, or JSON Feed URL. Optional
     `product_filter.feed_category` or `heading_regex` splits shared feeds (sources
     sharing one URL are automatically fetched once per refresh).
   - `github_releases`: set `repo = "owner/repo"` (no `url`). Optional
     `product_filter.exclude_keywords` filters multi-product release tags.
   - `github_changelog`: any HTTPS raw Markdown changelog (`## <version>` or date-headed
     `## December 18, 2026 {#anchor}`).
   - `github_dir_changelogs`: GitHub Contents API directory of per-version `.md` files.
   - `html_scraper`: server-rendered HTML with `[sources.selectors]`.
     - Standard card mode: set `entry`, `title`, `body`, plus optional `date`, `link`, `version`.
     - Heading-split mode: set `entry` (container), `split_heading` (e.g. `"h2"`), `title`,
       and optional `date`/`link`/`version` (omit `body`; siblings until the next heading of
       the same or higher level form the body).
3. **Assign a category** from `[[categories]]` in `sources.toml`. If adding a new
   category, define its `id`, `label`, optional `parent`, `sort_order`, and `followed = true`.
4. **Set `starter = true`** only if the entry belongs in the first-run pre-ticked starter set
   (keep GitHub API sources in the starter set well below 12). Omit `starter` otherwise.
5. **Update tests if counts changed:**
   - `crates/core/tests/domain.rs` (`bundled_round_trips`)
   - `ui/src/lib/tiles.test.ts` (distinct tile labels across all bundled entries)
   - If using a new parser pattern or unusual HTML/Markdown layout, save a small 2-entry
     fixture in `crates/sources/tests/fixtures/`, with the page's markup but invented text, and add an offline unit test in
     `crates/sources/src/parse/adapters/tests.rs`.

## Verification

### Live Verification (hits real vendor HTTPS endpoints)

Run the ignored verifier whenever adding or updating entries in `sources.toml`:

```sh
cargo test -p diffwire-sources verify_live_library_entries -- --ignored --nocapture
```

It fetches every library entry through `diffwire_sources::client::Client` (exercising
HTTPS-only, `GlobalDnsResolver`, redirect safety, and the real `User-Agent: Diffwire`)
and asserts each source returns non-empty, recent entries with publisher dates.

### Offline CI Checks

All regular tests run offline against fixtures and in-memory SQLite:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --locked -p diffwire-app -- bindings
git diff --exit-code -- ui/src/lib/bindings.ts
```

And in `ui/`:

```sh
npm run check
npm test
npm run build
```
