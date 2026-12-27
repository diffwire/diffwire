# Diffwire

A fast Windows app for following the release notes and changelogs of the software you use, in one place.

> **Beta:** Diffwire is new, so expect some rough edges. Please report problems in the Issues tab.

![Diffwire listing releases, adding sources and searching notes](docs/images/demo.webp)

<sub>Product names belong to their owners. Diffwire is not affiliated with or endorsed by them.</sub>

- **Pick what to follow** from a built-in library of 38 sources: AI coding tools, assistants, models, local AI, developer tools and browsers.
- **Add anything else** by pasting a link to a GitHub repository, an RSS or Atom feed, or a page that has one. Other changelog pages can be set up by hand.
- **Tidy notes:** each release is sorted into New Features, Improved, Fixed and so on. *Show original* brings back the publisher's own order and headings. It isn't a copy of the page: every note is cleaned up and saved as plain formatted text.
- **Track AI models** (optional): which are out, with dates, and which are rumoured, with a rating and the evidence. Watch a model or lab to hear when something changes.
- **Search** every saved note, and work from the keyboard (`Ctrl+K` for commands, `?` for the shortcuts).
- **Works offline:** notes are saved on your computer and stay readable when a source can't be reached. A source you add starts with its five newest notes, and notes are kept for 12 months.

## Install

**Windows only for now**, built for Windows 11. macOS is planned next.

Download the installer from the [latest release](https://github.com/diffwire/diffwire/releases/latest).

The installer isn't code-signed, so Windows may show a "Windows protected your PC" message. Choose **More info**, then **Run anyway**. It installs for your user only and doesn't need administrator rights. Updates inside the app are signed, and are checked before they are installed.

## Your data

There is no account and no telemetry. Diffwire contacts only the sources you follow, any link you paste, and GitHub to check for app updates (you can turn that off in Settings). If you turn on the model tracker, it also downloads lists from models.dev and this repository. It never loads the images in notes: each one shows its description and website, and opens in your browser when you click it. Your notes and settings are in `%LOCALAPPDATA%\io.github.diffwire`.

## Build it yourself

You need Windows, [Rust](https://rustup.rs) with the MSVC build tools, and Node 26. From the repository root:

```powershell
npm --prefix ui ci
npm --prefix ui run tauri build
```

The installer is written to `target\release\bundle\nsis`.

[CONTRIBUTING.md](CONTRIBUTING.md) covers running it while you work on it, the checks and the tests.

## Licence

[MIT](LICENSE). The bundled Inter and JetBrains Mono fonts keep [their own licences](ui/public/licenses). The licences of everything built into the app are in [THIRD-PARTY-NOTICES.txt](crates/app/THIRD-PARTY-NOTICES.txt), which is installed with it.
