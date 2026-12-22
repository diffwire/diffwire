//! Canonical version labels and tidy display titles.

/// Strip a leading `v` or `V` when followed by an ASCII digit; leave other version text unchanged.
pub fn canonical_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed
        .strip_prefix(['v', 'V'])
        .filter(|rest| rest.as_bytes().first().is_some_and(u8::is_ascii_digit))
        .unwrap_or(trimmed);
    Some(normalized.to_owned())
}

const PRODUCT_WORDS: &[&str] = &["cli", "desktop", "ide", "app", "web", "cloud"];

const CHANNEL_WORDS: &[&str] = &[
    "release candidate",
    "pre-release",
    "prerelease",
    "nightly",
    "canary",
    "preview",
    "alpha",
    "beta",
    "dev",
    "rc",
];

const MONTHS: &[&str] = &[
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "jan",
    "feb",
    "mar",
    "apr",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
];

fn trim_separators(text: &str) -> &str {
    text.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '—' | '–' | ':' | '/' | '|' | '·')
    })
}

fn strip_prefix_ci_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let word_len = word.len();
    if text.len() < word_len || !text.is_char_boundary(word_len) {
        return None;
    }
    if !text[..word_len].eq_ignore_ascii_case(word) {
        return None;
    }
    let rest = &text[word_len..];
    match rest.chars().next() {
        None => Some(rest),
        Some(c)
            if c.is_whitespace()
                || matches!(c, '-' | '—' | '–' | ':' | '/' | '|' | '·' | '(' | ')') =>
        {
            Some(rest)
        }
        Some(_) => None,
    }
}

fn is_version_number(token: &str) -> bool {
    let bytes = token.as_bytes();
    let major = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if major == 0 || bytes.get(major) != Some(&b'.') {
        return false;
    }
    let minor = bytes[major + 1..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if minor == 0 {
        return false;
    }
    // Ensure remaining characters are valid version/prerelease/build characters.
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

fn is_iso_date(token: &str) -> bool {
    let b = token.as_bytes();
    b.len() == 10
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
}

fn is_commit_hash(token: &str) -> bool {
    (6..=40).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit())
}

fn consume_human_date(text: &str) -> Option<&str> {
    // Matches "Dec 17, 2026" / "December 17, 2026" / "17 Dec 2026".
    for &month in MONTHS {
        if let Some(after_month) = strip_prefix_ci_word(text, month) {
            let after_month = after_month.trim_start();
            let day_len = after_month.bytes().take_while(u8::is_ascii_digit).count();
            if !(1..=2).contains(&day_len) {
                continue;
            }
            let after_day = after_month[day_len..].trim_start_matches([',', ' ']);
            let year_len = after_day.bytes().take_while(u8::is_ascii_digit).count();
            if year_len == 4 {
                let tail = &after_day[year_len..];
                if tail.chars().next().is_none_or(|c| !c.is_alphanumeric()) {
                    return Some(tail);
                }
            }
        }
    }
    None
}

fn is_trailing_noise_only(mut rest: &str) -> bool {
    loop {
        rest = trim_separators(rest);
        if rest.is_empty() {
            return true;
        }
        // Parenthesised commit hash, date, or channel word, e.g. "(180b54c5c5e6)", "(2026-12-17)", "(Beta)".
        if let Some(inner_start) = rest.strip_prefix('(')
            && let Some(close) = inner_start.find(')')
        {
            let inner = inner_start[..close].trim();
            let valid_inner = is_commit_hash(inner)
                || is_iso_date(inner)
                || consume_human_date(inner).is_some_and(|t| t.trim().is_empty())
                || CHANNEL_WORDS
                    .iter()
                    .any(|&ch| inner.eq_ignore_ascii_case(ch));
            if valid_inner {
                rest = &inner_start[close + 1..];
                continue;
            }
            return false;
        }
        // Bare ISO date "2026-08-24".
        let tok_end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | ';'))
            .unwrap_or(rest.len());
        let token = &rest[..tok_end];
        if is_iso_date(token) {
            rest = &rest[tok_end..];
            continue;
        }
        // Bare human date "Dec 17, 2026".
        if let Some(after) = consume_human_date(rest) {
            rest = after;
            continue;
        }
        // Trailing channel word "Nightly", "Beta", "Release Candidate", etc.
        if let Some(after) = CHANNEL_WORDS
            .iter()
            .find_map(|&word| strip_prefix_ci_word(rest, word))
        {
            rest = after;
            continue;
        }
        return false;
    }
}

/// A dated release heading can contain a meaningful codename and support status.
fn dated_version(title: &str, known: &str) -> Option<String> {
    let (day, release) = title.split_once(", Version ")?;
    if !is_iso_date(day) || !is_version_number(known) {
        return None;
    }
    let (label, author) = release.rsplit_once(", @")?;
    if author.is_empty()
        || !author
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let suffix = label.strip_prefix(known)?;
    let status = suffix
        .strip_suffix(" (LTS)")
        .or_else(|| suffix.strip_suffix(" (Current)"))?;
    if !status.is_empty() {
        let codename = status.strip_prefix(" '")?.strip_suffix('\'')?;
        if codename.is_empty() || !codename.chars().all(char::is_alphabetic) {
            return None;
        }
    }
    Some(label.to_owned())
}

/// Compute the tidy display title for a release.
///
/// Strips a redundant leading source name (plus an optional known product word
/// such as `CLI` when followed by a version), optional channel qualifier, and
/// leading `v`/`V` before a digit. When what remains is only the version number
/// (optionally followed by a channel word, date, or parenthesised commit hash),
/// returns the canonical version number alone. Headline-style titles with
/// substantive text are returned unchanged.
pub fn tidy_title(title: &str, source_name: Option<&str>, version: Option<&str>) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let known = version.and_then(canonical_version);
    if let Some(version) = &known
        && let Some(label) = dated_version(trimmed, version)
    {
        return label;
    }

    let mut rest = trimmed;
    let mut stripped_source = false;

    if let Some(name) = source_name.map(str::trim).filter(|n| !n.is_empty())
        && let Some(after) = strip_prefix_ci_word(rest, name)
    {
        rest = trim_separators(after);
        stripped_source = true;
    }

    // Some product-specific feeds use only the final word of the source name.
    let product = source_name.and_then(|name| name.split_whitespace().next_back());
    if let Some(after) = PRODUCT_WORDS
        .iter()
        .filter(|word| stripped_source || product.is_some_and(|p| p.eq_ignore_ascii_case(word)))
        .find_map(|&word| strip_prefix_ci_word(rest, word))
    {
        rest = trim_separators(after);
    }

    // Strip an optional leading channel word (e.g. "T3 Code Nightly 0.1.17-nightly...").
    if let Some(after) = CHANNEL_WORDS
        .iter()
        .find_map(|&word| strip_prefix_ci_word(rest, word))
    {
        rest = trim_separators(after);
    }

    if known.is_some() {
        rest = strip_prefix_ci_word(rest, "release")
            .map(str::trim_start)
            .unwrap_or(rest);
        if let Some(prefix) = rest.strip_suffix(" (release)") {
            rest = prefix;
        }
    }

    // Parse the candidate version token at the start of `rest`.
    let tok_end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
        .unwrap_or(rest.len());
    let raw_token = &rest[..tok_end];
    let after_token = &rest[tok_end..];

    let Some(candidate) = canonical_version(raw_token) else {
        return trimmed.to_owned();
    };
    if !is_version_number(&candidate) {
        return trimmed.to_owned();
    }

    // If the release already carries a known version, require the title's version
    // to match it (canonicalized) so we never collapse an unrelated number.
    if let Some(known) = known
        && !candidate.eq_ignore_ascii_case(&known)
    {
        return trimmed.to_owned();
    }

    if !is_trailing_noise_only(after_token) {
        return trimmed.to_owned();
    }

    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_suffix_is_redundant_only_for_the_matching_feed() {
        assert_eq!(
            tidy_title("CLI v3.0.77", Some("Cline CLI"), Some("3.0.77")),
            "3.0.77"
        );
        assert_eq!(
            tidy_title("Desktop v0.0.52", Some("Cline Desktop"), None),
            "0.0.52"
        );
        assert_eq!(
            tidy_title("Desktop v0.0.52", Some("Cline CLI"), None),
            "Desktop v0.0.52"
        );
    }

    #[test]
    fn tidies_version_titles_and_preserves_headlines() {
        for (title, source, version, expected) in [
            ("Release v0.74.1", None, Some("0.74.1"), "0.74.1"),
            ("v7.10.0 (release)", None, Some("7.10.0"), "7.10.0"),
            ("Release v0.74.1", None, Some("0.74.2"), "Release v0.74.1"),
            ("Release v0.74.1", None, None, "Release v0.74.1"),
            (
                "Release v1.5 brings tools",
                None,
                Some("1.5"),
                "Release v1.5 brings tools",
            ),
            (
                "Junie 1.5 (build 12345)",
                Some("Junie"),
                Some("1.5"),
                "Junie 1.5 (build 12345)",
            ),
            (
                "2026-12-17, Version 26.15.1 'Lithium' (LTS), @FrankDEV",
                None,
                Some("26.15.1"),
                "26.15.1 'Lithium' (LTS)",
            ),
            ("1.5", Some("App"), Some("1.5"), "1.5"),
            ("v1.5", Some("App"), Some("1.5"), "1.5"),
            ("V1.5", Some("App"), None, "1.5"),
            ("T3 Code v0.1.17", Some("T3 Code"), Some("0.1.17"), "0.1.17"),
            (
                "Codex CLI 0.151.0",
                Some("Codex"),
                Some("0.151.0"),
                "0.151.0",
            ),
            (
                "Codex CLI 0.179.0",
                Some("Codex"),
                Some("0.179.0"),
                "0.179.0",
            ),
            (
                "T3 Code Nightly 0.1.17-nightly.20261218.6431 (180b54c5c5e6)",
                Some("T3 Code"),
                Some("0.1.17-nightly.20261218.6431"),
                "0.1.17-nightly.20261218.6431",
            ),
            (
                "1.0.9 — 2026-08-24",
                Some("Grok Build"),
                Some("1.0.9"),
                "1.0.9",
            ),
            ("v2.1.352", Some("Claude Code"), Some("2.1.352"), "2.1.352"),
            ("1.6.0", Some("Antigravity CLI"), Some("1.6.0"), "1.6.0"),
            ("1.4.313", Some("Orca"), Some("1.4.313"), "1.4.313"),
            (
                "MyTool v2.0.0-beta.1 (Beta) - 2026-12-19",
                Some("MyTool"),
                Some("2.0.0-beta.1"),
                "2.0.0-beta.1",
            ),
            // Headline-style titles must stay unchanged.
            (
                "Use multiple identity providers for single sign-on",
                Some("ChatGPT"),
                None,
                "Use multiple identity providers for single sign-on",
            ),
            (
                "GitLab support in Codex cloud (Beta)",
                Some("Codex"),
                None,
                "GitLab support in Codex cloud (Beta)",
            ),
            (
                "Codex CLI introduces sandboxing",
                Some("Codex"),
                None,
                "Codex CLI introduces sandboxing",
            ),
            (
                "PR cards, 3D cross-sections, and exit shortcuts",
                Some("Grok Bot"),
                Some("1.12.1"),
                "PR cards, 3D cross-sections, and exit shortcuts",
            ),
            (
                "Bots remember the chat you left open",
                Some("Orca"),
                Some("1.4.315"),
                "Bots remember the chat you left open",
            ),
            (
                "Download Logs for Support, chat link detection, Ctrl+Enter send option",
                Some("Antigravity IDE"),
                Some("2.10.0"),
                "Download Logs for Support, chat link detection, Ctrl+Enter send option",
            ),
            (
                "T3 Code v0.1.17 — New diff viewer",
                Some("T3 Code"),
                Some("0.1.17"),
                "T3 Code v0.1.17 — New diff viewer",
            ),
        ] {
            assert_eq!(
                tidy_title(title, source, version),
                expected,
                "title={title:?} source={source:?} version={version:?}"
            );
        }
    }
}
