# Installer, Updates and Releases

- **Installer:** per-user NSIS (no UAC), Start menu shortcut, WebView2 via Tauri's bootstrapper; installs to `%LOCALAPPDATA%\Diffwire`.
- **Data:** `notes.db` lives in Tauri's app-local data folder `%LOCALAPPDATA%\io.github.diffwire` (beside WebView2's data), apart from the program files. First start moves it once from `%LOCALAPPDATA%\diffwire` (or `ai-release-notes`) with its `-wal`/`-shm` (those first, so an interrupted move finishes on the next start), never overwriting and rolling back on error, then removes the old folder only if it is empty and not the install folder. Uninstall keeps the data unless *Delete the application data* is ticked; then [Tauri 2.13.1's NSIS template](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.13.1/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi#L655-L671) runs `RmDir /r "$LOCALAPPDATA\${BUNDLEID}"` (never during updates), so there is no custom hook.
- **Starting:** a second launch brings the open window forward. If the app can't start (a database from a newer version, a locked or damaged file), a message box says why and where the notes are.
- **Version:** only `[workspace.package] version` in `Cargo.toml`; Settings › General shows it.
- **Updater:** checks `latest.json` on startup and daily (Settings, default on), downloads in the background, verifies the signature (bound to the version) and installs only on **Restart to update**. Rust commands do the work; the webview gets no updater or process permission.

## Release runbook
1. Bump `[workspace.package] version`, run the `AGENTS.md` checks, merge to `main`. If a dependency changed, `node scripts/notices.mjs` updates the licence texts that the installer includes (CI fails if they are out of date).
2. Tag `main`; the annotated message becomes the release notes: `git tag -a v0.2.0 -m "What changed"`, then `git push origin v0.2.0`. A prerelease (`v0.2.0-rc.1`, with that exact Cargo version) is published as a GitHub prerelease, never *latest*, so installed apps never update to it.
3. `release.yml` runs five jobs. **test** runs all of `ci.yml` on the tagged commit. **build** checks the tag is `v` + the Cargo version and builds without seeing any secret. **sign** and **publish** use the `release` environment, so each waits for your approval on the run's page. **sign** alone sees the key. On a clean runner it checks that the build's version, the tag and the installer's name all match `Cargo.toml` and that there is exactly one installer. Then it downloads Tauri's own signer, checks it against the hash in `release.yml`, and runs it outside the checkout, so nothing from this repository or from npm runs beside the key. **manifest** verifies the `.sig` against `plugins.updater.pubkey`, writes `latest.json` and uploads all three as one artifact. **publish** alone sees `RELEASES_TOKEN`. It checks out nothing and runs no file from this repository or the artifact: its steps are written out in `release.yml`, and they upload to a draft in `diffwire/releases` and publish it last.
   - If a run fails, use *Re-run failed jobs*. Drafts left for that tag are deleted first. A tag that is already published is refused: bump the version instead.
4. Verify: the release has `Diffwire_X.Y.Z_x64-setup.exe`, `.sig` and `latest.json`; [the endpoint](https://github.com/diffwire/releases/releases/latest/download/latest.json) shows the new version; an older install finds it via Settings › General › Check for updates.

Dry run: Actions › Release › Run workflow, from `main` (artifacts only, nothing published). It signs the installer too, so it also waits for approval.
Local build: `npm --prefix ui run tauri build` needs no key. To try a `.sig`, sign the installer with a throwaway key under `target/` from the repository root (create the folder first): `npm --prefix ui exec -- tauri signer generate --ci -p "" -w target/updater-throwaway/throwaway.key`, then `npm --prefix ui exec -- tauri signer sign -f target/updater-throwaway/throwaway.key -p "" --app-version <version> <installer>`.

Updating the signer: when `@tauri-apps/cli` changes in `ui/package-lock.json`, set `SIGNER_VERSION` in `release.yml` to the same version, and `SIGNER_SHA256` to the digest that Tauri's GitHub release shows for `cargo-tauri-x86_64-pc-windows-msvc.zip`.

## The `release` environment (one time)
The secrets live in this environment, never as repository secrets, so a workflow on another branch can't read them.

1. Repository › Settings › Environments › New environment › `release`.
2. Add yourself as a required reviewer, and limit deployments to the `main` branch and `v*` tags.
3. Add `TAURI_SIGNING_PRIVATE_KEY` and its password as `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, then `RELEASES_TOKEN` (below).

## RELEASES_TOKEN (one time)
1. GitHub › Settings › Developer settings › Fine-grained tokens › Generate new token.
2. Resource owner `diffwire`; repository access *Only select repositories* › `diffwire/releases`; permission **Contents: Read and write** (Metadata read is automatic). Set an expiry and a reminder; approve it in the org if required.
3. `gh secret set RELEASES_TOKEN --env release -R diffwire/diffwire`, then paste the token.
4. Give `diffwire/releases` one commit (a README) so releases can create tags.

## Back up the signing key
Keep `TAURI_SIGNING_PRIVATE_KEY` and its password in an offline backup (password manager). If lost, installed copies reject every future update and must be reinstalled by hand; if leaked, anyone can sign "updates". Never commit it.

## Manual test plan (Windows 11)
1. Install the dry-run `0.1.0` artifact: no UAC, Start menu entry, Settings shows `Diffwire 0.1.0`.
2. Publish `0.1.1`. In `0.1.0`, Ctrl+K › *Check for app updates*: rail shows *Update available v0.1.1* with %, then *Restart to update*; *Later* hides it; Restart reinstalls and reopens `0.1.1` with notes intact.
3. Offline: startup and daily checks stay silent; the manual check explains the error.
4. Uninstall twice, once with *Delete the application data*: `notes.db` stays, then is removed.

Automated: `crates/app/src/update.rs` runs check, download and verification against a local mock server (valid, tampered, wrong version, stalled, up to date, missing manifest).
