use crate::{
    Failure, Status,
    client::{Client, Page},
    digest,
    parse::{Files, InspectFeed, InspectPage, ListDirectory, ParseReleases},
    worker::Batch,
};
use diffwire_core::{
    Adapter, Catalog, DiscoverResult, PreviewEntry, Source, https_url, valid_repo,
};
use jiff::Timestamp;
use url::Url;

const PREVIEW_LIMIT: usize = 3;

const RESERVED_GITHUB_OWNERS: &[&str] = &[
    "about",
    "collections",
    "events",
    "explore",
    "features",
    "login",
    "marketplace",
    "notifications",
    "orgs",
    "pricing",
    "search",
    "settings",
    "signup",
    "sponsors",
    "topics",
    "trending",
];

fn normalize_input(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a URL to check.".into());
    }
    let candidate =
        if !trimmed.contains("://") && !trimmed.starts_with("//") && trimmed.contains('.') {
            format!("https://{trimmed}")
        } else {
            trimmed.to_owned()
        };
    https_url(&candidate).map_err(|_| "Enter a valid HTTPS URL without credentials.".into())
}

fn canonical_url_key(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    let path = url.path().trim_end_matches('/');
    let query = url
        .query()
        .filter(|q| !q.is_empty())
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    format!("{host}{port}{path}{query}")
}

fn parse_github_repo(url: &Url) -> Option<(String, String)> {
    let host = url.host_str()?;
    if host != "github.com" && host != "www.github.com" {
        return None;
    }
    let segments: Vec<&str> = url.path_segments()?.filter(|seg| !seg.is_empty()).collect();
    if segments.len() < 2 {
        return None;
    }
    let owner = segments[0];
    let repo = segments[1].strip_suffix(".git").unwrap_or(segments[1]);
    if RESERVED_GITHUB_OWNERS.contains(&owner.to_ascii_lowercase().as_str())
        || !valid_repo(&format!("{owner}/{repo}"))
    {
        return None;
    }
    let rest = &segments[2..];
    let allowed_rest = rest.is_empty()
        || rest == ["releases"]
        || rest == ["releases", "latest"]
        || rest == ["tags"]
        || (rest.len() >= 2 && rest[0] == "releases" && rest[1] == "tag");
    if !allowed_rest {
        return None;
    }
    Some((owner.to_owned(), repo.to_owned()))
}

fn match_library<'a>(library: &'a Catalog, url: &Url) -> Option<&'a Source> {
    let key = canonical_url_key(url);
    // Prefer exact official page match first (disambiguates shared feed URLs like OpenAI RSS).
    for source in &library.sources {
        if let Ok(web) = https_url(&source.official_web_url)
            && canonical_url_key(&web) == key
        {
            return Some(source);
        }
    }
    for source in &library.sources {
        if let Ok(fetch) = source.fetch_url()
            && canonical_url_key(&fetch) == key
        {
            return Some(source);
        }
    }
    if let Some((owner, repo)) = parse_github_repo(url) {
        let target = format!("{owner}/{repo}");
        for source in &library.sources {
            if source
                .repo
                .as_deref()
                .is_some_and(|existing| existing.eq_ignore_ascii_case(&target))
            {
                return Some(source);
            }
        }
    }
    None
}

fn host_label(url: &Url) -> String {
    let host = url.host_str().unwrap_or("Custom source");
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

async fn build_rss_source(
    parser: &Batch<'_>,
    feed: &Page,
    page_url: &Url,
    html_title: Option<&str>,
    now: Timestamp,
) -> Result<Option<Source>, String> {
    let raw = feed.body.clone();
    let summary = parser.run(InspectFeed { raw }).await;
    let Some(summary) = summary.map_err(|err| err.message)? else {
        return Ok(None);
    };
    let name = summary
        .title
        .or_else(|| html_title.map(str::to_owned))
        .unwrap_or_else(|| host_label(page_url));
    let vendor = summary.author.unwrap_or_else(|| host_label(page_url));
    let official_web_url = summary.page.unwrap_or_else(|| page_url.as_str().to_owned());
    let id = format!(
        "custom-{}",
        &digest(format!("{}:{}", feed.url.as_str(), now.as_second()))[..12]
    );
    Ok(Some(Source {
        id,
        name,
        vendor,
        official: false,
        starter: false,
        official_web_url,
        followed: true,
        categories: Vec::new(),
        adapter: Adapter::RssAtom,
        url: Some(feed.url.as_str().to_owned()),
        repo: None,
        selectors: None,
        product_filter: None,
        refresh_minutes: None,
    }))
}

async fn preview_source(
    client: &Client,
    parser: &Batch<'_>,
    source: &Source,
    preloaded: Option<&Page>,
    now: Timestamp,
) -> std::result::Result<Vec<PreviewEntry>, Failure> {
    let (base_url, body) = match preloaded {
        Some(page) => (page.url.clone(), page.body.clone()),
        None => {
            let fetch = source
                .fetch_url()
                .map_err(|err| Failure::new(Status::ParseError, err.to_string()))?;
            let page = client
                .get(&fetch, None, now)
                .await?
                .ok_or_else(|| Failure::new(Status::NetworkError, "Empty response"))?;
            (page.url, page.body)
        }
    };
    let mut files = Files::default();
    if source.adapter == Adapter::GithubDirChangelogs {
        let listing = parser.run(ListDirectory { raw: body.clone() }).await?;
        for file in listing.into_iter().take(PREVIEW_LIMIT) {
            if let Some(dl) = &file.download_url
                && let Ok(dl_url) = https_url(dl)
                && let Ok(Some(blob)) = client.get(&dl_url, None, now).await
            {
                files.changed.push((file, blob.body));
            }
        }
    }
    let parse = ParseReleases {
        source: source.clone(),
        base: base_url,
        raw: body,
        files,
        now,
        seen: None,
    };
    Ok(parser
        .run(parse)
        .await?
        .into_releases()
        .into_iter()
        .take(PREVIEW_LIMIT)
        .map(|rel| PreviewEntry {
            title: rel.title,
            version: rel.version,
            published_at: rel.published_at,
            published_at_estimated: rel.published_at_estimated,
        })
        .collect())
}

fn find_existing_source<'a>(existing: &'a [Source], candidate: &Source) -> Option<&'a Source> {
    let key = |source: &Source| source.fetch_url().ok().map(|url| canonical_url_key(&url));
    let candidate_key = key(candidate);
    existing.iter().find(|source| {
        let same_repo = matches!((&source.repo, &candidate.repo), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b));
        source.same_parsing(candidate)
            && (same_repo || (candidate_key.is_some() && key(source) == candidate_key))
    })
}

/// Offer a source with a preview of its notes, unless the user already follows it.
async fn offer(
    client: &Client,
    parser: &Batch<'_>,
    existing: &[Source],
    source: &Source,
    from_library: bool,
    preloaded: Option<&Page>,
    now: Timestamp,
) -> std::result::Result<DiscoverResult, Failure> {
    if let Some(followed) = find_existing_source(existing, source) {
        return Ok(DiscoverResult::AlreadyFollowing {
            source_id: followed.id.clone(),
            name: followed.name.clone(),
        });
    }
    let entries = preview_source(client, parser, source, preloaded, now).await?;
    Ok(DiscoverResult::Found {
        source: Box::new(source.clone()),
        library_id: from_library.then(|| source.id.clone()),
        entries,
    })
}

pub(crate) async fn discover_with_client(
    client: &Client,
    parser: &Batch<'_>,
    library: &Catalog,
    existing: &[Source],
    input: &str,
    now: Timestamp,
) -> Result<DiscoverResult, String> {
    let mut url = normalize_input(input)?;
    // Fragments identify positions within a page, never distinct feed requests.
    url.set_fragment(None);

    // 1. Direct match against bundled source library (Official).
    if let Some(entry) = match_library(library, &url) {
        return offer(client, parser, existing, entry, true, None, now)
            .await
            .map_err(|err| err.message);
    }

    // 2. GitHub repository URL -> github_releases (Custom).
    if let Some((owner, repo)) = parse_github_repo(&url) {
        let repo_slug = format!("{owner}/{repo}");
        let id = format!(
            "custom-{}",
            &digest(format!("github:{repo_slug}:{}", now.as_second()))[..12]
        );
        let source = Source {
            id,
            name: repo.clone(),
            vendor: owner.clone(),
            official: false,
            starter: false,
            official_web_url: format!("https://github.com/{owner}/{repo}/releases"),
            followed: true,
            categories: Vec::new(),
            adapter: Adapter::GithubReleases,
            url: None,
            repo: Some(repo_slug),
            selectors: None,
            product_filter: None,
            refresh_minutes: None,
        };
        return match offer(client, parser, existing, &source, false, None, now).await {
            Ok(found) => Ok(found),
            Err(err) if err.status == Status::ParserYieldedEmpty => Ok(DiscoverResult::NoFeed {
                url: source.official_web_url,
                message: "No GitHub releases found for this repository.".into(),
            }),
            Err(err) => Err(err.message),
        };
    }

    // 3. Fetch URL and inspect response (redirects validated by Client).
    let page = client
        .get(&url, None, now)
        .await
        .map_err(|err| err.message)?
        .ok_or_else(|| "Empty response from host.".to_owned())?;

    // Check if redirect landed on a bundled library entry.
    if canonical_url_key(&page.url) != canonical_url_key(&url)
        && let Some(entry) = match_library(library, &page.url)
    {
        let preloaded = entry
            .fetch_url()
            .ok()
            .filter(|fetch| canonical_url_key(fetch) == canonical_url_key(&page.url))
            .map(|_| &page);
        return offer(client, parser, existing, entry, true, preloaded, now)
            .await
            .map_err(|err| err.message);
    }

    // 4. Direct RSS / Atom / JSON Feed response.
    if let Some(source) = build_rss_source(parser, &page, &page.url, None, now).await?
        && let Ok(found) = offer(client, parser, existing, &source, false, Some(&page), now).await
    {
        return Ok(found);
    }

    // 5. HTML page with <link rel="alternate"> RSS/Atom feed.
    let inspect = InspectPage {
        raw: page.body.clone(),
        url: page.url.clone(),
    };
    let offered = parser.run(inspect).await.map_err(|err| err.message)?;
    for feed_url in offered.feeds {
        if let Some(entry) = match_library(library, &feed_url) {
            return offer(client, parser, existing, entry, true, None, now)
                .await
                .map_err(|err| err.message);
        }
        let Ok(Some(feed_page)) = client.get(&feed_url, None, now).await else {
            continue;
        };
        if let Some(source) =
            build_rss_source(parser, &feed_page, &page.url, offered.title.as_deref(), now).await?
            && let Ok(found) = offer(
                client,
                parser,
                existing,
                &source,
                false,
                Some(&feed_page),
                now,
            )
            .await
        {
            return Ok(found);
        }
    }

    Ok(DiscoverResult::NoFeed {
        url: page.url.into(),
        message: "No feed found at this URL.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::{Lane, Parser};
    use wiremock::{
        Mock, MockServer, ResponseTemplate as Response,
        matchers::{method, path},
    };

    const SAMPLE_RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
  <title>Acme Changelog</title>
  <link>https://acme.example/changelog</link>
  <item><title>Acme v2.1.0</title><link>https://acme.example/v2.1.0</link><pubDate>Fri, 18 Dec 2026 00:00:00 GMT</pubDate><description>Added fast sync.</description></item>
  <item><title>Acme v2.0.0</title><link>https://acme.example/v2.0.0</link><pubDate>Mon, 14 Dec 2026 00:00:00 GMT</pubDate><description>Major release.</description></item>
  <item><title>Acme v1.9.0</title><link>https://acme.example/v1.9.0</link><pubDate>Thu, 10 Dec 2026 00:00:00 GMT</pubDate><description>Bug fixes.</description></item>
  <item><title>Acme v1.8.0</title><link>https://acme.example/v1.8.0</link><pubDate>Mon, 07 Dec 2026 00:00:00 GMT</pubDate><description>Older release.</description></item>
</channel></rss>"#;

    fn local_client() -> Client {
        let mut client = Client::new().unwrap();
        client.loopback = true;
        client
    }

    /// Discover with a parser in this process.
    async fn discover(
        client: &Client,
        library: &Catalog,
        existing: &[Source],
        input: &str,
        now: Timestamp,
    ) -> Result<DiscoverResult, String> {
        let parser = Parser::default();
        let batch = parser.batch(Lane::User);
        discover_with_client(client, &batch, library, existing, input, now).await
    }

    fn https_server(server: &MockServer, suffix: &str) -> String {
        format!("{}{suffix}", server.uri().replace("http:", "https:"))
    }

    #[test]
    fn parses_github_repo_urls_and_matches_bundled_library() {
        let lib = Catalog::bundled().unwrap();
        let url = https_url("https://github.com/anthropics/claude-code").unwrap();
        assert_eq!(
            match_library(&lib, &url).map(|s| s.id.as_str()),
            Some("claude-code")
        );

        let desktop_web = https_url("https://grok.com/product/build/changelog/").unwrap();
        assert_eq!(
            match_library(&lib, &desktop_web).map(|s| s.id.as_str()),
            Some("grok-build")
        );

        let openai_api = https_url("https://developers.openai.com/api/docs/changelog").unwrap();
        assert_eq!(
            match_library(&lib, &openai_api).map(|s| s.id.as_str()),
            Some("openai-api")
        );

        assert_eq!(
            parse_github_repo(&https_url("https://github.com/foo/bar/releases").unwrap()),
            Some(("foo".into(), "bar".into()))
        );
        assert_eq!(
            parse_github_repo(&https_url("https://github.com/foo/bar/releases.atom").unwrap()),
            None
        );
        assert_eq!(
            parse_github_repo(&https_url("https://github.com/explore/topics").unwrap()),
            None
        );
    }

    #[tokio::test]
    async fn discovers_direct_rss_and_html_alternate_feed_and_no_feed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rss.xml"))
            .respond_with(Response::new(200).set_body_string(SAMPLE_RSS))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/nested/rss.xml"))
            .respond_with(Response::new(302).insert_header("location", "/rss.xml"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/blog"))
            .respond_with(Response::new(200).set_body_string(
                r#"<html><head><title>Acme Blog</title><base href="/nested/"><link rel="Alternate" type="application/rss+xml" href="rss.xml"></head><body>Hi</body></html>"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/plain"))
            .respond_with(
                Response::new(200).set_body_string("<html><body>No feeds here</body></html>"),
            )
            .mount(&server)
            .await;

        let client = local_client();
        let lib = Catalog::default();
        let now: Timestamp = "2026-12-20T12:00:00Z".parse().unwrap();

        // Direct RSS
        let direct = discover(
            &client,
            &lib,
            &[],
            &https_server(&server, "/rss.xml#entry"),
            now,
        )
        .await
        .unwrap();
        let custom_rss = match direct {
            DiscoverResult::Found {
                source,
                library_id,
                entries,
            } => {
                assert_eq!(library_id, None);
                assert!(!source.official);
                assert_eq!(source.adapter, Adapter::RssAtom);
                assert_eq!(source.name, "Acme Changelog");
                assert_eq!(source.url, Some(https_server(&server, "/rss.xml")));
                assert_eq!(entries.len(), 3);
                assert_eq!(entries[0].title, "Acme v2.1.0");
                assert_eq!(entries[0].version.as_deref(), Some("2.1.0"));
                *source
            }
            other => panic!("expected Found, got {other:?}"),
        };

        // HTML with <link rel="alternate">
        let alt = discover(&client, &lib, &[], &https_server(&server, "/blog"), now)
            .await
            .unwrap();
        match alt {
            DiscoverResult::Found {
                source,
                library_id,
                entries,
            } => {
                assert_eq!(library_id, None);
                assert!(!source.official);
                assert_eq!(source.adapter, Adapter::RssAtom);
                assert_eq!(
                    source.url.as_deref(),
                    Some(https_server(&server, "/rss.xml").as_str())
                );
                assert_eq!(entries.len(), 3);
            }
            other => panic!("expected Found, got {other:?}"),
        }

        // Duplicate custom RSS endpoint (both direct and via HTML alternate) returns AlreadyFollowing.
        for candidate in ["/rss.xml", "/blog"] {
            let dup = discover(
                &client,
                &lib,
                std::slice::from_ref(&custom_rss),
                &https_server(&server, candidate),
                now,
            )
            .await
            .unwrap();
            assert_eq!(
                dup,
                DiscoverResult::AlreadyFollowing {
                    source_id: custom_rss.id.clone(),
                    name: "Acme Changelog".into(),
                }
            );
        }

        // Plain HTML -> NoFeed
        let plain = discover(&client, &lib, &[], &https_server(&server, "/plain"), now)
            .await
            .unwrap();
        assert!(matches!(plain, DiscoverResult::NoFeed { .. }));
    }

    #[tokio::test]
    async fn discovers_library_match_with_official_status_and_blocks_private_urls() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/feed.xml"))
            .respond_with(Response::new(200).set_body_string(SAMPLE_RSS))
            .mount(&server)
            .await;

        let feed_url = https_server(&server, "/feed.xml");
        let page_url = https_server(&server, "/changelog");
        let acme = Source {
            id: "acme".into(),
            name: "Acme".into(),
            vendor: "Acme Corp".into(),
            official: true,
            starter: false,
            official_web_url: page_url.clone(),
            followed: true,
            categories: vec![],
            adapter: Adapter::RssAtom,
            url: Some(feed_url),
            repo: None,
            selectors: None,
            product_filter: None,
            refresh_minutes: None,
        };
        let lib = Catalog {
            categories: vec![],
            sources: vec![acme.clone()],
        };
        let now: Timestamp = "2026-12-20T12:00:00Z".parse().unwrap();

        let result = discover(&local_client(), &lib, &[], &page_url, now)
            .await
            .unwrap();
        match result {
            DiscoverResult::Found {
                source,
                library_id,
                entries,
            } => {
                assert_eq!(library_id.as_deref(), Some("acme"));
                assert!(source.official);
                assert_eq!(entries.len(), 3);
            }
            other => panic!("expected Found, got {other:?}"),
        }

        // Already following a library source (even if renamed by the user) returns AlreadyFollowing.
        let mut renamed = acme.clone();
        renamed.name = "My Acme Feed".into();
        let dup = discover(&local_client(), &lib, &[renamed], &page_url, now)
            .await
            .unwrap();
        assert_eq!(
            dup,
            DiscoverResult::AlreadyFollowing {
                source_id: "acme".into(),
                name: "My Acme Feed".into(),
            }
        );

        // Already following a custom GitHub repo returns AlreadyFollowing without fetching.
        let existing_gh = Source {
            id: "custom-gh".into(),
            name: "Foo Bar".into(),
            vendor: "foo".into(),
            official: false,
            starter: false,
            official_web_url: "https://github.com/foo/bar/releases".into(),
            followed: true,
            categories: vec![],
            adapter: Adapter::GithubReleases,
            url: None,
            repo: Some("foo/bar".into()),
            selectors: None,
            product_filter: None,
            refresh_minutes: None,
        };
        let dup_gh = discover(
            &Client::new().unwrap(),
            &lib,
            &[existing_gh],
            "https://github.com/FOO/bar/releases",
            now,
        )
        .await
        .unwrap();
        assert_eq!(
            dup_gh,
            DiscoverResult::AlreadyFollowing {
                source_id: "custom-gh".into(),
                name: "Foo Bar".into(),
            }
        );

        // Strict client blocks localhost/private addresses immediately.
        let strict = Client::new().unwrap();
        for bad in [
            "https://localhost/feed",
            "https://10.0.0.1/feed",
            "http://example.org/feed",
        ] {
            assert!(
                discover(&strict, &lib, &[], bad, now).await.is_err(),
                "expected {bad} to fail"
            );
        }
    }
}
