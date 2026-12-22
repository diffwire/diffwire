use crate::ReleaseChannel;

fn is_version_token(token: &str) -> bool {
    let rest = token
        .strip_prefix(['v', 'V'])
        .filter(|rest| rest.as_bytes().first().is_some_and(u8::is_ascii_digit))
        .unwrap_or(token);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    let after_major = &rest[digits..];
    after_major.starts_with('.')
        && after_major
            .as_bytes()
            .get(1)
            .is_some_and(u8::is_ascii_digit)
}

fn detect_from_version(version: &str) -> Option<ReleaseChannel> {
    let core = version.split('+').next().unwrap_or(version);
    let runs: Vec<String> = core
        .split(|ch: char| !ch.is_ascii_alphabetic())
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();

    if runs.iter().any(|run| run == "nightly") {
        return Some(ReleaseChannel::Nightly);
    }
    if runs.iter().any(|run| run == "canary") {
        return Some(ReleaseChannel::Canary);
    }
    if runs.iter().any(|run| run == "alpha") {
        return Some(ReleaseChannel::Alpha);
    }
    if runs.iter().any(|run| run == "beta") {
        return Some(ReleaseChannel::Beta);
    }
    if runs.iter().any(|run| run == "rc")
        || runs
            .windows(2)
            .any(|pair| pair[0] == "release" && pair[1] == "candidate")
    {
        return Some(ReleaseChannel::Rc);
    }
    if runs.iter().any(|run| run == "preview") {
        return Some(ReleaseChannel::Preview);
    }
    if runs.iter().any(|run| run == "dev") {
        return Some(ReleaseChannel::Dev);
    }
    if runs.iter().any(|run| run == "pre" || run == "prerelease") {
        return Some(ReleaseChannel::Prerelease);
    }
    None
}

fn detect_from_title_version(title: &str) -> Option<ReleaseChannel> {
    for token in title.split_whitespace() {
        let trimmed =
            token.trim_matches(|ch: char| matches!(ch, '(' | ')' | '[' | ']' | ',' | ':' | ';'));
        if is_version_token(trimmed)
            && let Some(channel) = detect_from_version(trimmed)
        {
            return Some(channel);
        }
    }
    None
}

impl ReleaseChannel {
    /// Detect a release channel from version suffix, a version-like title token,
    /// or GitHub's prerelease flag. Plain title words never mark a build pre-release.
    pub fn detect(version: Option<&str>, title: &str, github_prerelease: bool) -> Self {
        version
            .and_then(detect_from_version)
            .or_else(|| detect_from_title_version(title))
            .unwrap_or(if github_prerelease {
                Self::Prerelease
            } else {
                Self::Stable
            })
    }

    pub fn is_prerelease(self) -> bool {
        self != Self::Stable
    }
}
