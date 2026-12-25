# Contributing to Diffwire

Diffwire is a Rust core with a Tauri 2 shell and a Svelte 5 interface. It runs on Windows only for now.

Before a larger change, please open an issue so we can agree on the approach. These are worth reading first:

- [AGENTS.md](AGENTS.md): the key decisions, code standards and workflow, for people and coding agents alike.
- [docs/tech-stack.md](docs/tech-stack.md): how it works and why. To change something in its decisions log, open an issue first.
- [docs/source-library.md](docs/source-library.md): how to add a product to the built-in library.
- [design/design-system.md](design/design-system.md): the visual design.

## Set up

You need Windows 11 (it includes WebView2), [Rust](https://rustup.rs) stable with the MSVC build tools, and Node 26.

```powershell
npm --prefix ui ci
cd ui
npm run tauri dev
```

This uses the same data folder as an installed copy, `%LOCALAPPDATA%\io.github.diffwire`. To keep your own notes apart, close Diffwire and pass another database:

```powershell
npm run tauri dev -- -- -- --db C:\path\to\test.db
```

## Checks

These must pass before you open a pull request. From the repository root:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix ui run check
npm --prefix ui test
npm --prefix ui run build
```

If you change a Tauri command or a type it uses, regenerate the TypeScript bindings and commit the result:

```powershell
cargo run --locked -p diffwire-app -- bindings
```

CI fails if the committed bindings are out of date.

If you add, remove or update a dependency, do the same for the licence texts shipped with the app. Run this after `npm --prefix ui ci` and a Rust build:

```powershell
node scripts/notices.mjs
```

Tests run offline. Parser tests use samples in `crates/sources/tests/fixtures`, which have real page structure and [invented text](crates/sources/tests/fixtures/README.md).

## Quicker builds

To try a change in an installed app, use the `quick` profile. It skips link-time optimisation, so it builds much faster and the installer is slightly bigger:

```powershell
npm --prefix ui run tauri build -- -- --profile quick
```

The installer is written to `target\quick\bundle\nsis`. Releases use the normal build.

All checkouts and worktrees on one computer share their compiled dependencies, in `diffwire-build` in your Cargo home folder (`.cargo/config.toml`), so a new one starts quickly. Only one of them compiles at a time; the others wait. `cargo clean` in any of them clears it for all. Leave `CARGO_TARGET_DIR` unset, or set it only to keep the finished programs elsewhere.

Development and test builds leave out debug information. To step through code in a debugger, set `$env:CARGO_PROFILE_DEV_DEBUG = 2` first.

## Desktop smoke test

This drives the real app against a throwaway database. It opens a window, and it runs locally only, not in CI.

1. Download the [Microsoft Edge WebDriver](https://developer.microsoft.com/en-us/microsoft-edge/tools/webdriver/) that matches your installed WebView2 version, and save it as `tools\msedgedriver.exe` (ignored by Git).
2. Install the driver once: `cargo install tauri-driver --version 2.2.0 --locked`
3. With ports 4444 and 4445 free, build and run it from the repository root:

```powershell
npm --prefix ui run tauri build -- --debug --no-bundle
npm --prefix ui run e2e
```

Make the Tauri build the last build before the test. A plain `cargo build` replaces the program with one that expects a development server.

## Branches and pull requests

- Any branch name is fine in your fork.
- Keep commits small, with clear messages.
- By contributing, you agree that your work is licensed under the [MIT licence](LICENSE).

Found a security problem? Please report it privately: see [SECURITY.md](SECURITY.md).

Maintainers: [docs/releasing.md](docs/releasing.md) covers publishing a release.
