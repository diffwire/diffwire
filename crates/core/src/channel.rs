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
    let words: Vec<_> = title
        .split_whitespace()
        .map(|word| {
            let word =
                word.trim_matches(|ch| matches!(ch, '(' | ')' | '[' | ']' | ',' | ':' | ';'));
            word.strip_prefix(['v', 'V']).unwrap_or(word)
        })
        .collect();
    let channel = words
        .iter()
        .filter(|word| starts_with_version(word))
        .find_map(|word| detect_from_version(word))?;
    // If the title names this release's own version, another one can be an older build's.
    // Then it counts only if a word of the title agrees, as in `v2.0.0 Beta (2.0.0-beta.3)`.
    let names_itself = version.is_some_and(|own| starts_with_version(own) && words.contains(&own));
    let says = |word: &&str| word.eq_ignore_ascii_case(channel.as_str());
    (!names_itself || words.iter().any(says)).then_some(channel)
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
