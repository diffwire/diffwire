use crate::{Adapter, AppError, Source};
use url::Url;

pub fn https_url(input: &str) -> Result<Url, AppError> {
    let (scheme, authority) = input.split_once("://").ok_or(AppError::UnsafeUrl)?;
    let url = Url::parse(input).map_err(|_| AppError::UnsafeUrl)?;
    if url.scheme() != "https"
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || !scheme.eq_ignore_ascii_case("https")
        || input
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        || authority.starts_with('/')
    {
        return Err(AppError::UnsafeUrl);
    }
    Ok(url)
}

/// GitHub limits unauthenticated requests to this host by IP address.
pub const GITHUB_API_HOST: &str = "api.github.com";

/// Releases requested per GitHub API page. GitHub allows 100, but some repositories have
/// release bodies large enough that 100 would exceed the response size cap.
pub const GITHUB_PAGE_SIZE: usize = 50;

impl Source {
    pub fn fetch_url(&self) -> Result<Url, AppError> {
        match (&self.url, &self.repo) {
            (Some(url), None) => https_url(url).map_err(|_| {
                self.field_error("url", "Enter an absolute HTTPS URL without credentials.")
            }),
            (None, Some(repo)) if self.adapter == Adapter::GithubReleases && valid_repo(repo) => {
                https_url(&format!(
                    "https://{GITHUB_API_HOST}/repos/{repo}/releases?per_page={GITHUB_PAGE_SIZE}"
                ))
            }
            (None, None) => Err(AppError::Catalog(format!(
                "source {} has no endpoint",
                self.id
            ))),
            (Some(_), Some(_)) => Err(AppError::Catalog(format!(
                "source {} specifies both url and repo",
                self.id
            ))),
            _ if self.adapter != Adapter::GithubReleases => Err(AppError::Catalog(format!(
                "source {} uses repo with an incompatible adapter",
                self.id
            ))),
            _ => Err(self.field_error("repo", "Use owner/repository with no URL prefix.")),
        }
    }
}

/// Whether a text is `owner/repository`.
pub fn valid_repo(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(owner, name)| {
        [owner, name].iter().all(|segment| {
            !matches!(*segment, "" | "." | "..")
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    })
}
