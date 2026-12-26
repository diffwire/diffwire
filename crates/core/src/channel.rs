use crate::{ReleaseChannel, title::starts_with_version};

fn detect_from_version(version: &str) -> Option<ReleaseChannel> {
    let core = version.split('+').next().unwrap_or(version);
    let runs: Vec<String> = core
        .split(|ch: char| !ch.is_ascii_alphabetic())
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();

    let has = |word: &str| runs.iter().any(|run| run == word);
    use ReleaseChannel::*;
    [Nightly, Canary, Alpha, Beta, Rc, Preview, Dev, Prerelease]
        .into_iter()
        .find(|channel| {
            has(channel.as_str())
                || match channel {
                    Rc => runs
                        .windows(2)
                        .any(|pair| *pair == ["release", "candidate"]),
                    Prerelease => has("pre"),
                    _ => false,
                }
        })
}

fn detect_from_title_version(title: &str, version: Option<&str>) -> Option<ReleaseChannel> {
    let versions: Vec<_> = title
        .split_whitespace()
        .map(|token| {
            let token =
                token.trim_matches(|ch| matches!(ch, '(' | ')' | '[' | ']' | ',' | ':' | ';'));
            token.strip_prefix(['v', 'V']).unwrap_or(token)
        })
        .filter(|token| starts_with_version(token))
        .collect();
    // The title names this release itself, so any other version is another build's.
    if version.is_some_and(|version| versions.contains(&version)) {
        return None;
    }
    versions.into_iter().find_map(detect_from_version)
}

impl ReleaseChannel {
    /// Detect a release channel from version suffix, a version-like title token,
    /// or GitHub's prerelease flag. Plain title words never mark a build pre-release.
    pub fn detect(version: Option<&str>, title: &str, github_prerelease: bool) -> Self {
        version
            .and_then(detect_from_version)
            .or_else(|| detect_from_title_version(title, version))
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
