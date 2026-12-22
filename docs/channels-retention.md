# Release Channels & Retention

## Release channels
- Every release stores a `channel`: `stable` or a pre-release channel (`nightly`, `canary`, `alpha`, `beta`, `rc`, `preview`, `dev`, `prerelease`).
- Detection runs via one source of truth (`ReleaseChannel::detect` in `crates/core/src/channel.rs`) using only build signals: version suffix, version-like title tokens (e.g. `0.1.17-nightly...`), and GitHub's `prerelease` flag. Plain title words never mark feature announcements pre-release.
- Migration `007_release_channels.sql` adds `releases.channel` (default `stable`) and indexes; `Database::backfill_channels` backfills pre-existing rows once in Rust using `ReleaseChannel::detect` (guarded by `app_meta.channels_backfilled_v1`).
- `Settings > General > Show pre-release builds` (`show_prereleases`, default `off`) enforces `channel = 'stable'` through the shared SQLite predicate across feed, totals, unread counts, mark-all-read, search, and palette; when on, pre-release rows show a channel badge beside the version.

## 12-month retention
- `RETENTION_MONTHS = 12` (`crates/core/src/model.rs`) defines the single retention window.
- `Database::prune_expired` removes rows older than 12 months (`published_at`, or `first_seen_at` for estimated/undated rows) on startup and after every refresh while delete triggers keep `releases_fts` consistent.
- `Database::tidy` runs `VACUUM` only when meaningful space is reclaimable (`>= 1 MiB`, or `>= 25%` and `>= 64 KiB`), on startup and after refreshes only when the exclusive `activity` lock confirms no refresh is active.
