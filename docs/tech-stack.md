# Diffwire Specification

> **Target platform:** Windows 11 first, with macOS to follow.

How Diffwire works and the decisions behind it. The code is the reference for details that change often: dependency versions (`Cargo.toml`, `ui/package.json`), the database schema (`crates/storage/migrations/`) and the built-in sources (`crates/core/assets/sources.toml`).

---

## 1. Overview

**Rust core, thin web interface.** Fetching, parsing, sanitising, storage, search, filtering, read state and scheduling are in Rust. What publishers wrote is parsed in a separate worker process (section 3.3). The interface is Svelte 5 inside a Tauri 2 window, and talks to Rust through generated, typed commands.

| Part | What it does |
| :--- | :--- |
| `crates/core` | Shared types, catalog rules, release channels, search terms and refresh timing. No network or database. |
| `crates/sources` | HTTP client, the five adapters (`github_releases`, `github_changelog`, `github_dir_changelogs`, `rss_atom`, `html_scraper`), sanitising, link discovery and tidy notes. `worker` runs everything in `parse` in a separate process. |
| `crates/storage` | SQLite: migrations, catalog, releases, full-text search and check history. |
| `crates/app` | The Tauri app: window, commands, background polling and updates. |
| `crates/release` | Release helper: checks the tag and writes the update manifest. |
| `ui/` | Svelte 5, Tailwind CSS v4 and `bits-ui`, built with plain Vite. `marked`, `shiki` and `DOMPurify` render notes, the first two in a Web Worker (section 3.4). |

The visual design is in [design-system.md](../design/design-system.md). More detail: [search](search.md), [tidy notes](clean-notes.md), [channels and retention](channels-retention.md) and [the source library](source-library.md).

---

## 2. Decisions Log

| Date | # | Topic | Decision |
| :--- | :-: | :--- | :--- |
| **2026-12-17** | 1 | **UI Stack** | Adopt **Tauri 2 + Svelte 5 + Tailwind CSS v4 + `shadcn-svelte` (`bits-ui`)** using **plain Vite 8 + Svelte** (not SvelteKit) and `tauri-specta` typed IPC. Keep **GPUI + `gpui-component`** as the all-Rust fallback; note **Rune** as pre-release / worth watching. *(As built: `bits-ui` is used directly, without `shadcn-svelte`.)* |
| **2026-12-17** | 2 | **Audience & Sharing** | Build as a **personal tool first** (possibly shared later): no paid Windows code signing in the MVP, while documenting what changes if/when shared publicly. *(Now open source: Decision 28.)* |
| **2026-12-17** | 3 | **Official vs. Unofficial Sources** | **Official sources first.** Track `official = true \| false` per source and display a clear UI badge (verified check icon for official; distinct unofficial indicator for third-party mirrors). Allow unofficial mirrors only when no official source exists/works and only after passing explicit safety criteria. *(Superseded by Decision 17 for Custom sources and storage-enforced Official status.)* |
| **2026-12-17** | 4 | **App Updates** | Implement **Antigravity-style in-app updates** ("Update available" indicator → background download → "Restart to update" button) using `tauri-plugin-updater` + `tauri-plugin-process` hosted on GitHub Releases with a free Ed25519 updater signing key. Defer system tray + Windows toast notifications to post-MVP (`P1`). |
| **2026-12-17** | 5 | **Source Granularity** | Model **separate sources per product** (e.g., Antigravity IDE vs. Antigravity CLI; ChatGPT vs. Codex). When one official feed/page covers multiple products, fetch once per URL and split entries per product in the Rust parser. |
| **2026-12-17** | 6 | **GitHub Token** | **No GitHub PAT in the MVP**—unauthenticated 60 req/hr with `ETag`/`304 Not Modified` caching and raw/`.atom` feeds is sufficient. Defer an optional PAT setting (stored in Windows Credential Manager) to post-MVP (`P2`). |
| **2026-12-17** | 7 | **Manual Refresh & Status UX** | Make **manual refresh a core MVP feature**: global toolbar Refresh button, per-source and per-category refresh (stale-on-click + hover icon / context-menu `"Refresh now"`), refresh on app open, global and per-source `"Last checked"` timestamps, active spinner, non-destructive error badges over cached notes, staleness rules, debouncing, and `ETag`/`Last-Modified` caching. |
| **2026-12-17** | 8 | **Background Polling** | Default **every 15 minutes** while the app is running, configurable in Settings including Off (**`Off / 5 / 15 / 30 / 60 min`**). *(Sources on GitHub's API can be checked less often: Decision 31.)* |
| **2026-12-17** | 9 | **Data-Driven Categories** | Ship **AI categories only** initially, built on a **100% data-driven schema**: many-to-many category tags, optional nesting (`parent_id`) and ordering (`sort_order`), full in-app add/edit/remove for categories and sources, and **zero hard-coded category names** in Rust or Svelte. |
| **2026-12-17** | 10 | **Markdown Renderer** | Standardize on **`marked` + `marked-shiki` + `shiki` + `DOMPurify`** in Svelte (paired with Rust `ammonia` sanitization on ingest). |
| **2026-12-17** | 11 | **Visual Design** | **Flat Linear / Raycast style** (no Windows Mica/Acrylic translucency): dark-first with light theme toggle, 3-pane layout, compact typography, subtle transitions, `Ctrl+K` command palette, and full keyboard navigation. |
| **2026-12-17** | 12 | **Source of Truth & Import/Export** | **SQLite** is the runtime source of truth for categories, sources, and settings. Bundled `sources.toml` is a read-only seed on first run and non-destructive upgrade seeder (adds new bundled defaults by stable `id` without overwriting user edits/deletions); UI edits never rewrite `sources.toml`. Settings provides **Import / Export** (TOML or JSON) for backup and sharing. *(Superseded for startup seeding by Decision 25: `sources.toml` is now the opt-in source library rather than auto-seeded on startup.)* |
| **2026-12-17** | 13 | **Read State Behavior** | Releases auto-mark read after **~1.5 seconds** open in the reading pane (configurable: `1.5s dwell` default, `Immediate`, or `Manual only`). Support **"Mark all as read"** (per source, per category, and global) and **"Mark as unread"** on any release, with live sidebar unread counts. |
| **2026-12-19** | 14 | **Filtered mark all as read** | "Mark all as read" marks every unread release matching the current view's filter (category subtree, source, unread, search, follow visibility via the shared predicate) up to the view's insertion ceiling (`release_key`), including unloaded pages, while leaving releases inserted after the view opened unread. Confirmation shows the real count from a count query using the same predicate and ceiling. *(Replaces the M3/M4 loaded-rows-only key-set bound.)* |
| **2026-12-17** | 15 | **Category follow inheritance** | A category is effectively followed only when it and every ancestor are followed. Unfollowing a category disables its entire subtree. Combined feeds, unread counts and bulk reads include a followed source if it has no tags or at least one direct tag is effectively followed. Visible sources count once under each tag and ancestor. |
| **2026-12-18** | 16 | **Naming, Distribution & Signing** | Rename the app to **Diffwire** (identifier `io.github.diffwire`). Keep the source code private; host installers and update manifests publicly in `diffwire/releases` (under the `diffwire` GitHub org). Accept an unsigned installer for now. *(The source is now public: Decision 28. Releases moved: Decision 32.)* |
| **2026-12-19** | 17 | **Custom Sources** | `"Official"` is never user-settable. A source is Official only when it came from the bundled seed and its endpoint (`adapter`, `url`/`repo`, `selectors`, `product_filter`) and website (`official_web_url`) are unchanged; editing other fields keeps it Official, while changing any of these makes it Custom. Each note also records whether its source was Official when it was fetched, so notes from a custom address stay Custom, with the same link checks, after the source's own address is restored. If the official feed later carries the same note, its version replaces the custom one. No history is deleted. User-added and imported sources are Custom (imported `official` flags are ignored unless the `id` is a bundled default with an unchanged endpoint). Enforced in storage; the UI removes the Official/verification checkboxes and mirror safety checklist and displays a neutral `"Custom"` badge. *(Website and per-note status added 2026-12-22, migration 021.)* |
| **2026-12-19** | 18 | **Installer & Update Channel** | Ship a **per-user NSIS installer** (`currentUser`, no UAC, Start menu shortcut, WebView2 download bootstrapper); the database lives in Tauri's app-local data folder `%LOCALAPPDATA%\io.github.diffwire` (beside WebView2's data, apart from the install folder `%LOCALAPPDATA%\Diffwire`), which uninstall keeps unless *Delete the application data* is ticked. The updater reads **`https://github.com/diffwire/releases/releases/latest/download/latest.json`**, requires signatures bound to the announced version (`requireSignedVersion`), checks on startup and daily (setting, default on), downloads in the background and installs only on **Restart to update**. Refines Decision 4: Rust commands check, download, install and restart (`AppHandle::restart`), so the webview gets no updater or process permissions and `tauri-plugin-process` is not needed. `v*` tags in `diffwire/diffwire` publish to `diffwire/releases` with a fine-grained `RELEASES_TOKEN`. *(Superseded on where releases live: Decision 32.)* |
| **2026-12-19** | 19 | **Release Channels** | Model release channels as a property of each release (`stable`, `nightly`, `canary`, `alpha`, `beta`, `rc`, `preview`, `dev`, `prerelease`), not separate sources. Detect only from build signals—version suffix, version-like title tokens, and GitHub's `prerelease` flag (never plain feature title words)—and persist on `releases` with a one-time Rust backfill via `ReleaseChannel::detect`. One setting `"Show pre-release builds"` (default off) controls visibility everywhere through the shared feed predicate (feed, counts, mark-all-read, search, palette); when enabled, non-stable rows show a channel badge beside the version. |
| **2026-12-19** | 20 | **12-Month Retention** | Keep releases for **12 months** (`RETENTION_MONTHS = 12`). Automatically delete rows older than 12 months on startup and after refresh (using `published_at`, or `first_seen_at` for estimated/undated rows), followed by an occasional `VACUUM` when meaningful freelist space can be reclaimed and never while a refresh is running. |
| **2026-12-20** | 21 | **Clean Notes View** | Rule-based **Tidy release notes** (`tidy_notes`, Settings > Reading, default **On**) is computed on the fly in Rust without modifying stored originals. Each note's reader header shows a per-note **Show original** switch only when tidy content meaningfully differs from the original (ignoring whitespace, bullet markers, heading levels, and a duplicate leading title/version heading). Contributor credits (sections, first-contribution lines, avatars, `by @user in <PR>` keeping the PR link, trailing `(@user)`, and Codex trailing `[@user](https://github.com/user)` links) are always shown collapsed under **Contributors** in tidy view when detected; rule-based key points and the `show_credits` setting are removed (preserving `.key-points` CSS for future AI summaries). In tidy view, version-only release titles strip redundant source/channel/date/hash wrappers to display the canonical version number, while headline-style titles stay unchanged. *(Updated 2026-12-20.)* |
| **2026-12-20** | 22 | **Full-Text Search & Highlighting** | Rebuild `releases_fts` over a `releases_fts_source` view (`title`, `version`, `source_name`, `body_plain`) kept in sync by `releases` and `sources` triggers (including source renames and pre-delete cleanup) using `unicode61 tokenchars "+#"` with straight/curly apostrophes stripped consistently in the index and query. Literal-term prefix queries remain safe against FTS5 operators; digit-leading and `v`+digit terms expand inside that single term to match both `0.1.17` and `v0.1.17`. Feed list (product name, version chip, excerpt) and reader (header, title, body, credits) highlighting share the same term-parsing rules (`docs/search.md`); the feed stays date-sorted through the shared predicate. |
| **2026-12-20** | 23 | **Consistent Tidy Note Sections & Grok Bot Source** | Compute canonical tidy sections in Rust (`TidyNotes.sections` with `TidySectionKind`, `TidyItem`, area `tags`, and item `count`) in fixed order—**Highlights**, **New Features**, **Improved**, **Fixed**, **Removed**, **Breaking Changes** *(emphasised)*, **Security** *(emphasised)*, **Other Changes**, **Full changelog** *(collapsed by default)*, **Maintenance** *(collapsed by default)*—omitting empty sections, followed by the collapsed **Contributors** panel. Classify each change line losslessly in order: (a) clear publisher section heading (mixed headings like "Improvements and bug fixes" or "What's changed" stay neutral; broad `Improvements` promotes explicit `Added`/`New`/`Introduce(d)` items to **New Features**), (b) developer type prefix (`feat`/`fix`/`perf`/maintenance/`!`), (c) reverts/dependency bumps → **Maintenance** and conservative first-word verbs, (d) **2026-12-20 refinement** — retain meaningful publisher headings such as **Compatibility Notes** for otherwise unclassified items, in first appearance order after Security and before Other Changes. Keep product, version, build and date groupings as tags and ignore generic headings such as Patch Changes, Minor Changes, What’s Changed, Changes, Other, Misc and Updates. Descriptive posts and narrative bullets without a change category belong in Highlights. Reserve **Other Changes** for ambiguous items without a meaningful heading, without guessing a verb. Extract bracketed labels (including escaped brackets), repeating/known `Label:` prefixes, conventional scopes, area headings, and Grok Bot version chips into leading grey tags while keeping unique feature-name `Label:` prefixes in the text (skipping them when matching the verb); strip developer type prefixes with sentence capitalisation and move leading PR links to the end as `([#N](…))`. Truncate long sections after 10 items with a `"Show all N …"` button; `"Show original"` keeps the publisher's exact layout and `has_changes` accounts for regrouping. Switch bundled unmodified **Grok Bot** to `https://grok.com/product/bot/changelog` (`article[id]`, `New`/`Improved`/`Fixed`/`Removed`, version chips as area tags, date anchor as `external_id`, upgraded via migration `009` without touching user-modified sources). |
| **2026-12-20** | 24 | **Collapsed Full Changelog Section** | When a release note contains both curated content (Highlights, curated sections, or substantive intro prose—excluding single-line release-stats banners) and a full developer change list (`Changelog`/`What's changed`/`Full changelog` headings or PR-link/conventional-commit lists), keep the curated content in the canonical sections and route the developer list into a separate collapsed **Full changelog (N)** section (`TidySectionKind::FullChangelog`, ordered after **Other Changes** and before **Maintenance**), keeping area tags, cleaned type prefixes, and trailing PR links in publisher order. Notes that consist only of a change list (e.g. Claude Code, Antigravity CLI, Grok Build, or T3 Code without curated highlights) continue classifying directly into the canonical sections. |
| **2026-12-20** | 25 | **Source Library, First-Run Onboarding & Paste-a-Link** | `crates/core/assets/sources.toml` is now the read-only built-in **source library** (now 38 official sources across **AI > Coding tools / Assistants / Models / Local AI** and top-level **Developer tools** and **Browsers**, with `starter = true` on 13 default entries). Startup no longer auto-adds library sources; sources enter SQLite only through the first-run **"Choose what to follow"** picker or **"Add from library"** (from Catalog or `Ctrl+K`), creating needed categories and ancestors on demand so existing databases stay untouched and never gain empty categories. Migration `010_onboarding.sql` marks `onboarding_complete = true` for any existing DB that already has sources; fresh DBs show the picker with the 13 starters pre-ticked, a GitHub API source counter warning above 12 (60 req/hr unauthenticated ÷ 4 checks/hr at 15 min), **"Start following"** and **"Skip"** (starter set), followed by the first refresh. **"Paste a link"** (`discover_source`) previews up to 3 entries without writing to SQLite—matching library entries as Official, `github.com/owner/repo[/releases...]` as Custom `github_releases`, direct or `<link rel="alternate">` RSS/Atom feeds as Custom `rss_atom`, or offering the prefilled Advanced manual form. Adapters extend `date()` (`%b %d, %Y`, `%Y.%m.%d`, leading labels like `Date:`), add `html_scraper` heading-split mode (`split_heading`), and allow date-headed Markdown on any HTTPS URL in `github_changelog`. |
| **2026-12-20** | 26 | **Network & Note Link Safety** | Every HTTP fetch—including every redirect hop and Paste-a-link discovery—rejects `localhost`, `.local`/`.localhost`, and IP-literal hosts and resolves hostnames through a custom `reqwest::dns::Resolve` (`GlobalDnsResolver`) that drops all non-global IPv4/IPv6 addresses (loopback, private, link-local, CGNAT `100.64.0.0/10`, unspecified, broadcast, multicast, documentation, unique-local `fc00::/7`, and IPv4-mapped/NAT64 forms), surfacing `"Blocked local or private address"` in source health without retries (with a `cfg(test)` loopback allowance for local mock servers). Every rendered link in release notes always sets its `title` tooltip to the real `href`; clicking a note link from a **Custom** source or whose link text looks like a URL/domain different from the `href` domain asks for confirmation displaying the destination domain before opening. The app never loads an image in a note (changed 2026-12-23; it used to fetch one on a click): an “Open image” link names the website and opens the browser under the same link rules, and the CSP allows no image from outside the app. |
| **2026-12-20** | 27 | **First successful sync** | For each newly added source, including onboarding, library and pasted links, save up to the five newest visible releases as read after daily grouping, retention and prerelease filtering. Also store hidden prereleases as read without using visible slots. Remember all initial identities, including hidden and undated entries, and ignore repeated identities when inserting. Any new identity arrives unread, even when dated before the first-sync entries, because publishers can post out of date order. Only legacy date-only baselines (migrations 014 and 016, no identities) still hide dated entries older than their newest date. A `github_releases` source requests 50 releases per page, which keeps each response under the 8 MiB cap even for repositories with large release bodies. On its first sync only, it reads up to two more pages (three in total, same endpoint, `page=N` built locally) while fewer than five releases would be visible, so busy repositories that ship mostly hidden builds still fill the first view. Hidden builds from the extra pages join the baseline as identities without being stored, and later refreshes read page one only. Existing notes still receive edits and daily notes reopen on added bullets. Existing synced sources keep their history. Deleting and re-adding starts fresh, while unfollowing preserves the baseline. |
| **2026-12-22** | 28 | **Licence & Open Source** | License the code under **MIT** and develop it in the open at `diffwire/diffwire`. Launch on Windows first, with macOS to follow. Installers and update manifests stay in `diffwire/releases`, still unsigned for now. *(Releases moved: Decision 32.)* |
| **2026-12-24** | 29 | **Parsing in a Separate Process** | Text from publishers is parsed only in a worker: the app's own program, started hidden with limited memory and a deadline per job. A page that crashes or stalls a parser, or makes it use gigabytes, then fails its own source instead of the app. This replaces predicting what a page would cost, which kept missing cases. Cheap limits on entries, note size and nesting stay, so that messy pages succeed rather than time out. Where a system cannot enforce the limits, nothing is parsed (section 3.3). |
| **2026-12-24** | 30 | **Formatting Notes in a Web Worker** | Markdown is parsed and code is coloured in a Web Worker with a deadline, and a note may only add a limited number of elements to the window. A note that takes too long or is too large is shown as plain text, so it cannot freeze the window, even when it is the note that opens at startup (section 3.4). |
| **2026-12-24** | 31 | **GitHub Request Pacing** | Automatic checks of all followed `api.github.com` addresses together use at most half of GitHub's 60 requests an hour, so these sources can be checked less often than the user's setting (section 4.4). A manual refresh skips a GitHub source that was checked successfully less than 5 minutes ago. A host's request limit is remembered across restarts. An optional token for faster checks stays planned (section 8). |
| **2026-12-24** | 32 | **Releases Beside the Code** | The source is public, so installers and update manifests are published as releases of `diffwire/diffwire`, and the updater reads **`https://github.com/diffwire/diffwire/releases/latest/download/latest.json`**. The publish job uses the workflow's own token with `contents: write`, so there is no `RELEASES_TOKEN`. It still waits for approval in the `release` environment. Changes where Decisions 16, 18 and 28 put releases. |

---

## 3. Refresh Architecture, Polling & IPC Contract

### 3.1 Refresh Triggers, Staleness & Debouncing
Release notes refresh through **four triggers**, all routed through `crates/sources/src/refresh.rs`, with the shared gate in `crates/core/src/sync.rs`:
1. **On app open:** Immediately loads cached releases from SQLite (instant startup), then kicks off a non-blocking `refresh_all(false)` in the background.
2. **Periodic background polling (while running):** A Tokio timer waits for the configured interval, or less when a followed source has a shorter `refresh_minutes` of its own (**default: 15 minutes**; Settings options: **`Off` / `5` / `15` / `30` / `60` min**). Updating the interval in Settings notifies a `tokio::sync::watch` channel to reschedule immediately without restarting the app. Skip a busy tick. Start the next delay after the current poll completes to avoid catch-up bursts. Checking a source with a shorter interval doesn't push back the regular poll, and `Off` stops both. The timer also wakes for a GitHub source that pacing (section 4.4) made due between two regular polls.
3. **Stale-on-click:** Clicking a source or category in the sidebar calls `refresh_source(id, false)` or `refresh_category(id, false)`, which only hits the network for sources that are currently **stale**.
4. **Explicit manual refresh:** Clicking the main toolbar **Refresh** button (`refresh_all(true)`), a sidebar hover refresh icon, or context menu `"Refresh now"` (`refresh_source(id, true)` / `refresh_category(id, true)`).

**Staleness & Anti-Hammering Rules:**
- **Stale definition:** A source is stale when `last_checked_at IS NULL` or `(now - last_checked_at) >= stale_threshold`. `stale_threshold` uses the source's optional `refresh_minutes` override, else the global polling interval (default 15 min; if global polling is set to `Off`, click-triggered staleness falls back to 15 min). Pacing can make a GitHub source wait longer (section 4.4).
- **In-flight coalescing (single-flight lock):** The Rust sync coordinator tracks an in-memory `HashSet<SourceId>` of currently refreshing sources. If a source is already being fetched, duplicate triggers (manual + background or repeated clicks) are silently coalesced.
- **Manual-click debounce:** Explicit `force = true` refreshes enforce a short per-source cooldown (default **15 seconds** since `last_checked_at`) so rapid clicking never hammers upstream hosts (while returning the cached state cleanly). A GitHub source is skipped for **5 minutes** after a successful check with its current settings. If a refresh had nothing else to check, the status bar says "Checked less than 5 minutes ago".
- **Request limits:** One check of a source downloads at most 50 changed changelog files, newest first (`github_dir_changelogs`), 32 articles and 16 lazy detail files. A pasted page offers at most three feeds. Changelog files over the limit are history on a first sync; on a source that has synced before they stay pending, and later refreshes download them in batches of the same size. Changing its filter does not make it a new source; changing its address does, unless the two listings share a file.
- **Conversion limits:** A link is dropped, keeping its text, when its full address is longer than 8 KiB. A note longer than 2 MiB once converted keeps only its first words. A response with more than 10,000 entries, or more than 32 MiB of notes, is refused. HTML nested too deeply, and Markdown tables that would grow far beyond their source, keep their words without formatting. Titles are cut at 1,000 bytes, versions and tags at 250, and error messages at 2,000. An id longer than 1,000 bytes is replaced by its hash. A longer title, version or id that an earlier version stored is cut when it is read.
- **Storage limits:** A source keeps at most 10,000 releases and 64 MiB of text, and at most 50 releases with the same title and date. The ones it listed longest ago go first. Once more than 50,000 identities are remembered of releases that were not stored, those the source no longer lists are forgotten.
- **Conditional HTTP:** After successful ingestion of the cached representation, even `force = true` manual refreshes send `If-None-Match` (`ETag`) and `If-Modified-Since` headers from `http_cache`. Unchanged sources return `304 Not Modified` in milliseconds and update `last_checked_at` and `last_success_at`. First ingestion, a changed parser configuration or a product that missed an updated validator forces a full response for the whole due group. Sources that share a feed also share its article downloads, and each extracts the text with its own settings.

### 3.2 Typed Rust IPC Commands & Progress Events (`tauri-specta`)

The shell registers commands in [commands.rs](../crates/app/src/commands.rs).
Run `cargo run --locked -p diffwire-app -- bindings` to regenerate [the TypeScript contract](../ui/src/lib/bindings.ts).
Tauri Specta rc.30 reads Tauri command metadata. Commands return typed success or
`CommandError` with a user-facing message. The UI subscribes to its events before
loading the cache and starts the stale check on the next animation frame.

The main commands are below; the generated contract lists them all.

| Command | Contract |
| --- | --- |
| `feed(filter, cursor)` | Returns up to 40 summaries with a `FeedBound` and optional next cursor. Start with a null cursor. The cursor carries the initial maximum release key and the last row's backfill flag, publication timestamp and ID. New inserts, even backfills, wait for a new first page. |
| `count_newer(bound)` | Counts releases in the view that arrived after it opened, wherever they sort, so late backfills are offered too. |
| `get_release(id)` | Loads the full stored release only for the reader or an explicit open action. |
| `set_release_read(id, read)`, `count_unread(bound)`, `mark_all_read(bound)` | Use the Rust write time and the view's `FeedBound` (`filter` plus decimal-string `ceiling` `release_key` to preserve 64-bit precision). Both `count_unread` and `mark_all_read` share the feed predicate bounded by `release_key <= ceiling`, covering unloaded pages while leaving later arrivals unread. |
| `catalog()`, `unread_counts()`, `sync_states(category_id)` | Return ordered catalog data, deduplicated counts, and persisted health including global check time and applicable source IDs. |
| `change_catalog(change)` | Save or remove a category or source, submit a complete category order, or apply a validated catalog with Merge or Replace. Returns the new catalog. A validation error can identify the input field. |
| `choose_catalog()`, `export_catalog(kind)` | Native dialogs run in Rust. Import reads files up to 4 MiB with categories nested up to 16 deep, and returns a validated catalog and counts by stable ID. Removals apply only to Replace. Cancel returns null for import or false for export. The webview receives no paths or filesystem permission. |
| `visit()`, `get_settings()`, `set_settings(settings)` | Record the visit and return its predecessor for comparison with first_seen_at. Preferences include the Rust-derived read delay and single-key shortcut setting. |
| `refresh_all(force)`, `refresh_source(id, force)`, `refresh_category(id, force)` | Share one service. Progress arrives by event. Processed rows do not measure new arrivals. |
| `open_link(url)` | Validate HTTPS in Rust and open through the opener plugin. No general shell or opener permission is exposed to the webview. |

- `sync-event` carries a discriminated union of started, recently checked, checking, checked, failed and completed. Started lists only due sources. Recently checked names a GitHub source that a manual refresh skipped. A checked source can have a persisted error. Failed covers unfinished work.
- `unread-changed` invalidates counts after read changes or successful checks. The UI queries fresh counts and ignores late responses. A refresh with new results offers Jump to newest to preserve reading position.

*Why this keeps cached notes always visible:* Errors (`Offline`, `BlockedByHost`, `RateLimited`, `ParseError`) only update `source_sync_state` (`last_checked_at`, `last_status`, `last_error`) and never delete or hide rows in `releases`.

### 3.3 Parse Worker

Everything that reads what publishers sent is in `crates/sources/src/parse`: feeds, pages, GitHub responses, directory listings, lazy details, articles, link discovery and tidying a stored note. The app reaches it only by sending a job to a worker (`worker::Parser`), and Clippy refuses the HTML, feed and Markdown parsers anywhere else (`clippy.toml`). Fetching, address checks and the database stay in the app.

- **Process:** the app's own program with the argument `parse-worker`, checked first in `main`. It opens no window, log or database. Requests and replies are JSON with a length in front, over standard input and output: 64 MiB at most for a request and 32 MiB for a reply. The worker says when it has read a request and starts on it.
- **Workers:** at most two, one for refreshing and one for what you are waiting for (opening a note, pasting a link). Each starts with its first job, so a refresh where nothing changed starts none, and is reused until a job fails. If an idle worker was ended by something else, the next job gets a new one. A job that its worker had started on is never tried again.
- **Limits:** 256 MiB of memory and 10 seconds per job. On Windows a job object sets the memory limit before the worker gets any input, and ends the worker when the app ends for any reason. If the limits cannot be applied, nothing is parsed. Other systems need their own version of `worker/windows.rs` first.
- **Failures:** the sources that needed the job get `ParseError` with the reason, keep their cached notes and count as checked, so opening the app again does not retry them straight away. A note that cannot be tidied is shown as it was published.

Two things read the sanitised Markdown that a worker returned, without its limits: the webview parses it again to show a note, and storage compares the wording of a daily note with its earlier text, in the app's process, to tell whether it gained a bullet.

The worker limits what parsing can use up. It is not a sandbox: it runs with the same rights as the app.

### 3.4 Showing a Note

The window runs `marked`, `shiki` and `parse5` only in a Web Worker (`ui/src/lib/note.worker.ts`). It sanitises the HTML that comes back with `DOMPurify` and builds image links and code blocks itself.

- **Deadline:** 4 seconds per note. A stuck worker is ended and the next note gets a new one. If only the code was still being coloured, the note is shown formatted with that code plain. Leaving a note cuts its remaining time to a quarter of a second.
- **Limits:** 512 KiB of Markdown, 4 MiB of output, 60,000 elements, 2,000 images and 100 nested levels for one view of a note (`LIMITS` in `note-format.ts`). `parse5` counts the elements as a browser would create them, because a few unclosed tags can turn into millions. The parts of a tidy note count together.
- **Too large or too slow:** the note says so and shows its published text without formatting, in blocks that are only laid out near the screen.
- **Find and search:** hidden items are read in the same worker. At most 10,000 words are marked for a search, but every match is counted and reachable.
- **CSP:** the worker is a file of the app, which `script-src 'self'` already allows.

---

## 4. Sources, Trust Policy & Categories

### 4.1 Official-First Policy & Unofficial Source Safety Criteria
- **Official sources first:** Every tracked product defaults to its vendor's official endpoint.
- **Explicit trust metadata & UI badges:** Each source stores `official = true | false` plus `official_web_url`. The UI shows a verified checkmark icon (`BadgeCheck`) for official sources and a neutral `"Custom"` badge for everything else (Decision 17).
- **Safety criteria for unofficial mirrors:** Permitted **only when no official source exists or works** (e.g., JS-only SPA or Cloudflare `403`), and only after passing all five checks:
  1. **Reputable host:** Established, transparent operator (e.g., Releasebot, Agentic Index) with clean domain reputation and attribution back to vendor pages.
  2. **HTTPS only:** Strict TLS verification via `reqwest`/`rustls`; plain `http://` URLs or downgrades are rejected in Rust.
  3. **Zero script execution:** Parsed purely as static `XML`/`JSON`/`HTML` text in Rust—never executed in a browser/JS engine.
  4. **Dual-layer sanitization:** Sanitized with `ammonia` in Rust on ingest and again with `DOMPurify` in Svelte before rendering, under Tauri's strict CSP; all external links open via `tauri-plugin-opener`.
  5. **Transparent labelling:** Marked `official = false`, visibly badged as Custom in the sidebar and reading pane.

### 4.2 Shared Multi-Product Pages (Deduplicated Fetch + Parser Splitting)
When multiple sources share one upstream URL (e.g., `openai.com/products/release-notes/rss.xml`, `chatgpt.com/changelog`, `grok.com/product/changelog`):
1. **URL-keyed fetch deduplication:** `crates/sources` groups due sources by `fetch_url`, fetches each URL **once** using its shared `http_cache` ETag, and fans the in-memory payload out to each dependent product parser.
2. **Declarative `product_filter`:** Each source defines `include_keywords`, `exclude_keywords`, `tag_selector` (HTML CSS), `feed_category` (RSS/Atom category term), or `heading_regex` in config/DB to split RSS entries or HTML/Markdown sections cleanly into its own `releases` rows.
3. **Drift detection:** If a non-empty shared document yields zero matches for a dependent source, `source_sync_state` records a `ParserYieldedEmpty` warning while keeping cached releases intact.

### 4.3 Source of Truth & Bundled `sources.toml`
- **SQLite is the sole runtime source of truth:** All categories, sources, follow toggles, read states, and settings (`poll_interval_minutes`, `mark_read_mode`, `theme`, `single_keys`, etc.) are read from and mutated directly in SQLite. **UI edits never rewrite `sources.toml`.**
- **Bundled `sources.toml` as a read-only library (Decision 25):** It is compiled into the binary (`include_str!`). Entries enter SQLite only when the user picks them, as `origin = 'bundled'`, `user_modified = 0`.
  - **Upgrades:** migrations ship URL, adapter and parsing fixes to entries that are still `user_modified = 0`. Following, unfollowing and reordering don't count as edits; any other change does, and that entry is then left alone.
  - **Restoring a backup:** entries identical to the saved ones keep their status, and entries identical to the library count as library entries again, even after an edit. A backup from before a library change still differs from the library, so restoring it brings the old entry back as an edit.
- **Backup & Sharing (Import / Export in Settings):** Users can export their live SQLite categories and sources to a clean `.toml` or `.json` file at any time, and import a `.toml`/`.json` file (`Merge` by stable `id` or `Replace`, validated through the same HTTPS/schema safety checks).
- **Zero hard-coded categories:** Neither Rust nor Svelte hard-codes any category name or enum. Categories are arbitrary user-managed records with optional nesting (`parent`) and explicit ordering (`sort_order`), linked many-to-many with sources.

### 4.4 GitHub API Limits
GitHub allows 60 unauthenticated requests an hour. The `github_releases` adapter uses this API: 14 of the 38 library sources do, reading 12 repositories. An unchanged response (`304`) counts as well.

- **Pacing:** automatic checks use at most half of the limit, 30 requests an hour. Each followed address on `api.github.com` waits at least 2 minutes times the number of those addresses between automatic checks: 24 minutes for 12 addresses, 8 minutes for 4. A longer polling interval or `refresh_minutes` still applies. Only the host of the fetch address decides this, and sources that share an address count once and wait for its latest check. It covers polling, opening the app and opening a source, also with polling `Off`. A source that was never checked does not wait. The rule is in `crates/core/src/sync.rs`.
- **Not counted:** the extra pages of a first sync (up to two per repository, Decision 27), manual refreshes, redirects and retries come out of the other half.
- **When a limit is reached:** Diffwire leaves any host alone until the time it gives, for at most 24 hours, and shows that time in the source's error. The `host_cooldowns` table keeps it across restarts. A time more than 24 hours ahead means the clock was set back, and is ignored.

---

## 5. Storage Rules

Tables, indexes and triggers are defined by the migrations in `crates/storage/migrations/`. A shared view applies Decision 15 to feeds, counts and bulk updates.

A release without a publisher date gets an estimated arrival timestamp. The initial undated batch for each source sorts below dated releases and subsequent arrivals. Feed indexes and queries use `undated_backfill, published_at DESC, id`. Content edits never replace a date with an estimate. When `StoredRelease.release.published_at_estimated` is true, label the date as unknown and display `first_seen_at`.

Storage validates CSS and regex syntax on all catalog writes. Some feeds and pages publish a day's changes as separate posts, which become one daily note. The receipt remembers each day's posts by the ids their publisher gives them, or by their text where an id repeats, so a post that the source has dropped to make room stays in the note, while one the publisher edits or removes is updated. Only the last or oldest day listed can have dropped posts. If such a day has no earlier record, the receipt remembers the posts listed from then on and marks the day incomplete, and shorter text never replaces its note. A day keeps at most 1 MiB of text and 1,000 posts, in its note and in the receipt: the oldest posts no longer listed go first, then the oldest listed ones, and a single larger post is cut to its first words. On the last or oldest day, a post with a new id replaces one that is gone only if they share at least 85% of their text and differ by added words, removed words or common word endings (`image`, `images`), not by another word or number, because a wrong match would lose the old post. A read note becomes unread again when it gains a bullet, not when one is reworded: a bullet counts as reworded if it shares at least half of its text with one that is gone.

A refresh commits releases, the parser receipt and the successful source check together. A storage failure rolls back that source and attempts a separate `storage_error` check. Each started source gets a terminal event, including failed or cancelled work. The final completion includes the failed count and an optional run error.

---

## 6. Testing & CI

Tests run offline: parsers use samples with real structure and invented text, storage uses in-memory SQLite, and HTTP tests use a local mock server.

| Layer | Tools | Covers |
| :--- | :--- | :--- |
| **Rust unit and parser tests** | `cargo test`, `insta` | Catalog rules, dates, channels, parsing, sanitising and tidy notes, using samples in `crates/sources/tests/fixtures/`. |
| **Rust integration tests** | `wiremock`, in-memory `rusqlite` | Refreshing, caching, error handling, migrations, import and export, read state and search. |
| **Worker tests** | `cargo test` | Real workers that overflow the stack, hang, run out of memory or answer wrongly, and every sample parsed both in a worker and in the test process. Other tests parse in their own process. |
| **Interface tests** | `vitest`, `jsdom` | State, rendering, links, keyboard handling and update notices. The note worker's code runs in the test's own thread (`src/test-worker.ts`). |
| **Desktop smoke test** | WebdriverIO, `tauri-driver` | The built app against a throwaway database. Run by hand: see [CONTRIBUTING](../CONTRIBUTING.md#desktop-smoke-test). |

### 6.1 CI Pipeline (GitHub Actions)
- **Pull requests (`ci.yml`; Rust on `windows-latest`, UI on `ubuntu-latest`).** It also runs on every push to `main`, which keeps the Rust cache fresh:
  1. Rust: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, then checks that the committed TypeScript bindings and third-party licence texts are up to date.
  2. Svelte 5: `npm ci`, `npm run check` (`svelte-check --tsconfig ./tsconfig.json`), `npm test` (`vitest run`), `npm run build`.
- **Release (`release.yml` on `v*` tags on `windows-latest`):**
  - Builds the Windows NSIS `.exe` with `tauri build` (no key in that step), signs it with a pinned `tauri signer sign` in a separate job that alone receives `TAURI_SIGNING_PRIVATE_KEY` and runs nothing from the repository, verifies it against the app's public key, and publishes installer + `.sig` + `latest.json` as a release in `diffwire/diffwire` (Decision 32, runbook in [Releasing](releasing.md)). Manual runs are dry runs that upload workflow artifacts only.

---

## 7. Windows Packaging & In-App Updates

### 7.1 Packaging
- **Primary Installer — NSIS (`.exe`):** Per-user install under `%LOCALAPPDATA%` (no admin UAC prompt), LZMA-compressed, about 5 MB, using Windows 11's pre-installed **Evergreen WebView2** runtime.
- **No Paid Code Signing Yet:** The installer has no Authenticode signature (one-time SmartScreen "More info → Run anyway" on fresh downloads).
- **Release Size Profile (`Cargo.toml`):** `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.

### 7.2 Antigravity-Style In-App Updates (`tauri-plugin-updater`)
- **UX Flow:** Check `latest.json` on GitHub Releases at startup & daily → show subtle **"Update available"** pill → download & verify in background → switch to **"Restart to update"**, which runs the verified installer from a Rust command (no webview updater or process permissions; see Decision 18).
- **Updater Signing Key (Free, Separate from Windows Code Signing):**
  - Generated once with `tauri signer generate` (Ed25519 keypair), kept outside the repository.
  - **Public key:** Committed in `crates/app/tauri.conf.json` (`plugins.updater.pubkey`) so the client cryptographically verifies every update bundle before applying it.
  - **Private key & passphrase:** Stored as secrets of the `release` GitHub environment (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`) plus an offline backup in your password manager—never committed to Git.

---

## 8. Ideas for Later

- System tray and Windows notifications.
- An optional GitHub token, kept in Windows Credential Manager, to raise the API limit for users who want faster checks than pacing allows (section 4.4).
- macOS, then Linux.
- A code-signed installer, and WinGet.

---

## 9. Key Risks

1. **Upstream scraping & bot-protection fragility (`Antigravity IDE`, `Grok Bot`, `ChatGPT`):**
   - *Risk:* `antigravity.google/releases` and `grok.com/product/changelog` are dynamically rendered without official RSS feeds; `openai.com` / `help.openai.com` use strict Cloudflare bot protection (`403` risk).
   - *Mitigation:* Isolate each source so failures never degrade other sources or hide cached notes; display explicit per-source error states (`Blocked`, `Offline`, `RateLimited`, `ParseError`) with `"Retry"` and `"Open in Browser"`; allow vetted unofficial RSS mirrors (`official = false`) only when passing all five safety criteria in section 4.1. Never bypass CAPTCHAs or anti-bot gates.
2. **Multi-product page drift (`OpenAI`, `Grok`):**
   - *Risk:* Shared changelogs can rename headings/tags, causing `product_filter` to miss entries.
   - *Mitigation:* `insta` fixture tests + `ParserYieldedEmpty` health warnings + editable filter config without recompiling.
3. **XSS / untrusted HTML from scraped pages or unofficial mirrors:**
   - *Risk:* Rendering external HTML inside WebView2 creates an XSS vector if unsanitized.
   - *Mitigation:* Mandatory dual sanitization (`ammonia` in Rust on ingest + `DOMPurify` in Svelte before `{@html}`), strict Tauri CSP, HTTPS-only fetching with zero script execution, and external links isolated via `tauri-plugin-opener`.
