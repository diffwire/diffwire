# Diffwire

A fast desktop app for following the release notes and changelogs of the software you use,
in one place. It ships with AI tool sources, but categories and sources are user-editable data.
Rust core, Tauri 2 shell, Svelte 5 UI. Windows first.

## Read before changing anything

- `docs/tech-stack.md` is the spec. Its **Decisions log** (section 2) is binding;
  don't reverse a decision without agreement. To change one, open an issue first.
- `CONTRIBUTING.md` has the setup and the desktop smoke test; `docs/releasing.md` has the
  release steps.
- `design/design-system.md` and `design/mockups/index.html` are the visual design.
  Match them when building UI; the guide lists the parts that aren't built.

## Key decisions (summary; the spec has the detail)

- **Stack:** Tauri 2 + Svelte 5 + Tailwind CSS v4 + bits-ui, plain Vite.
  Keep logic in Rust; the UI stays thin and typed via generated bindings.
- **Look:** flat, dark-first Linear/Raycast style with a light theme. No Mica/Acrylic.
  Keyboard-first, Ctrl+K command palette.
- **Data-driven catalog:** categories and sources are data (SQLite at runtime;
  `crates/core/assets/sources.toml` is the built-in opt-in source library, never
  auto-seeded on startup). Sources enter SQLite via the first-run picker or
  "Add from library", creating needed categories on demand. Never hard-code category
  or source names in code. Sources are many-to-many with categories; categories can
  nest and be reordered.
- **Sources:** official sources first, labelled with a badge. Unofficial feeds only
  when no official one exists and they pass the safety rules in the spec.
  One source per product, even when products share a page.
- **Refresh:** manual Refresh button (global, per source, per category), refresh on
  open, background polling every 15 min (configurable, can be off). GitHub API sources are
  paced to half of GitHub's request limit. Show "Last checked" globally and per source. Errors
  keep cached notes visible.
- **Read state:** read after ~1.5 s open (configurable). "Mark all as read" applies only
  to what is currently showing, using the same filter type as the feed query.
- **Updates:** in-app "Update available" then "Restart to update" via tauri-plugin-updater.
- **Open source** under the MIT licence. Windows first, with macOS to follow.

## Code standards

- DRY: one source of truth per rule; shared types and helpers; no duplicated SQL or logic.
- Idiomatic, readable Rust with clear, consistent naming and small focused modules.
  No dead code or unused dependencies.
- Safe: no `unwrap`/`expect`/`panic!` in library code (tests are fine); parameterised SQL
  only; HTTPS-only public source URLs (block localhost, IP literals, and non-global DNS
  targets on fetches and redirects); sanitise all fetched HTML/Markdown; never commit secrets.
- Performant: index hot queries, batch writes in transactions, avoid N+1 queries.
- Tests run offline: fixtures for parsers, in-memory SQLite, no network.

## Checks (must pass before committing)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Also run `npm run check`, `npm test` and `npm run build` in `ui/`. After changing a Tauri command or
a type it uses, run `cargo run --locked -p diffwire-app -- bindings` and commit
`ui/src/lib/bindings.ts`; after changing dependencies, run `node scripts/notices.mjs` and commit its
output. CI checks both. Docs-only changes can skip all of these checks.

## Keeping the computer usable

A build from scratch takes many minutes and every core, often on the computer someone is working on.

- While working, check and test only the crate or file you changed (`cargo test -p diffwire-core`,
  `npx vitest run src/lib/format.test.ts`). Run the full checks above once, before committing.
- One Cargo build at a time per computer, with `CARGO_BUILD_JOBS` at about two thirds of its cores.
  Several agents can read at once, but only one should build or run the interface tests.
- Build in the checkout you were given. Don't make a clone, worktree or `CARGO_TARGET_DIR` just to
  review or compare: a new build folder starts from nothing.
- Save the output of a slow command to a file and search that, instead of running it again.
- Rerun an interface test that timed out by itself before treating it as a bug.
- Start a new session for a new task. A long one sends its whole history again with every step.

## Branches

- Branches in this repository are named `<type>/<kebab-description>`, where type is
  `feature`, `fix`, `refactor`, `ci` or `docs` (e.g. `fix/feed-cursor-order`).
- Any branch name is fine in a fork.

## Workflow

- Work on a feature branch, never commit straight to `main`.
- Small, logical commits with clear messages.
- Every pull request is reviewed before it is merged. Only the maintainer's own docs-only
  changes can skip this.
- Don't change GitHub settings, publish releases or add secrets without asking.
