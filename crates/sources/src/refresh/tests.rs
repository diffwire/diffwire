use super::*;
use diffwire_core::{Catalog, FeedFilter, ProductFilter};
use std::time::Duration;
use wiremock::{
    Mock, MockServer, ResponseTemplate as Response,
    matchers::{header, method, path},
};

fn at(seconds: i64) -> Timestamp {
    Timestamp::new(seconds, 0).unwrap()
}
fn endpoint(server: &MockServer) -> Url {
    https_url(&server.uri().replace("http:", "https:")).unwrap()
}
fn client() -> Client {
    let mut client = Client::new().unwrap();
    client.loopback = true;
    client
}
async fn mount(server: &MockServer, response: Response) {
    Mock::given(method("GET"))
        .respond_with(response)
        .expect(1)
        .mount(server)
        .await
}
async fn status(response: Response) -> Status {
    let server = MockServer::start().await;
    mount(&server, response).await;
    client()
        .get(&endpoint(&server), None, at(0))
        .await
        .err()
        .unwrap()
        .status
}

#[tokio::test]
async fn redirect_hops_are_validated_before_transport() {
    for location in ["http://127.0.0.1/bad", "https://user:pass@127.0.0.1/bad"] {
        let server = MockServer::start().await;
        Mock::given(path("/"))
            .respond_with(Response::new(302).insert_header("location", "/next"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/next"))
            .respond_with(Response::new(307).insert_header("location", location))
            .expect(1)
            .mount(&server)
            .await;
        let result = client().get(&endpoint(&server), None, at(0)).await;
        // The address itself is refused, before the check for local hosts.
        assert_eq!(result.err().unwrap().status, Status::ParseError);
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn local_and_private_targets_and_redirects_are_blocked() {
    let strict = Client::new().unwrap();
    for raw in [
        "https://localhost/feed",
        "https://127.0.0.1/feed",
        "https://10.0.0.1/feed",
        "https://169.254.169.254/latest/meta-data/",
        "https://[::1]/feed",
    ] {
        let url = https_url(raw).unwrap();
        let err = strict.get(&url, None, at(0)).await.err().unwrap();
        assert_eq!(err.status, Status::NetworkError, "url {raw}");
        assert!(
            err.message.contains("Blocked local or private address"),
            "unexpected message for {raw}: {}",
            err.message
        );
    }

    for location in [
        "https://localhost/secret",
        "https://127.0.0.1:9/secret",
        "https://10.0.0.1/secret",
        "https://169.254.169.254/latest/meta-data/",
        "https://[::1]/secret",
        "https://[::ffff:127.0.0.1]/secret",
    ] {
        let server = MockServer::start().await;
        Mock::given(path("/"))
            .respond_with(Response::new(302).insert_header("location", location))
            .expect(1)
            .mount(&server)
            .await;
        let err = client()
            .get(&endpoint(&server), None, at(0))
            .await
            .err()
            .unwrap();
        assert_eq!(err.status, Status::NetworkError, "redirect {location}");
        assert!(
            err.message.contains("Blocked local or private address"),
            "unexpected message for redirect {location}: {}",
            err.message
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn names_that_resolve_into_the_local_network_are_blocked() {
    // Nothing here asks the real DNS.
    let private_dns: crate::net::Lookup = |host| {
        assert_eq!(host, "feeds.example");
        Ok(vec![
            "127.0.0.1:0".parse().unwrap(),
            "192.168.1.1:0".parse().unwrap(),
            "[fd00::1]:0".parse().unwrap(),
        ])
    };
    let target = "https://feeds.example/feed";
    let mut client = Client::with_dns(private_dns).unwrap();
    client.loopback = true;
    let server = MockServer::start().await;
    mount(
        &server,
        Response::new(302).insert_header("location", target),
    )
    .await;
    for url in [https_url(target).unwrap(), endpoint(&server)] {
        let error = client.get(&url, None, at(0)).await.err().unwrap();
        assert_eq!(error.message, crate::net::BLOCKED_ADDRESS_MESSAGE, "{url}");
    }
}

#[tokio::test]
async fn challenge_and_forbidden_are_not_retried() {
    for response in [
        Response::new(403),
        Response::new(200).set_body_string(
            "<title>Just a moment...</title><script>window._cf_chl_opt={}</script>",
        ),
        Response::new(503).insert_header("cf-mitigated", "challenge"),
    ] {
        assert_eq!(status(response).await, Status::BlockedByHost)
    }
}

#[tokio::test]
async fn rate_headers_suspend_the_host() {
    for response in [
        Response::new(429).insert_header("retry-after", "60"),
        Response::new(403)
            .insert_header("x-ratelimit-remaining", "0")
            .insert_header("x-ratelimit-reset", "60"),
        Response::new(503).insert_header("retry-after", "Thu, 01 Jan 1970 00:01:00 GMT"),
    ] {
        let server = MockServer::start().await;
        mount(&server, response).await;
        let client = client();
        for t in [0, 59] {
            assert_eq!(
                client
                    .get(&endpoint(&server), None, at(t))
                    .await
                    .err()
                    .unwrap()
                    .status,
                Status::RateLimited
            )
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_host_cannot_ask_for_an_endless_cooldown() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(Response::new(429).insert_header("retry-after", "4294967295"))
        .expect(2)
        .mount(&server)
        .await;
    let client = client();
    for seconds in [0, 24 * 60 * 60 - 1, 24 * 60 * 60 + 1] {
        let error = client.get(&endpoint(&server), None, at(seconds)).await;
        assert_eq!(error.err().unwrap().status, Status::RateLimited);
    }
}

#[tokio::test]
async fn transient_backoff_then_success() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(Response::new(502))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    mount(&server, Response::new(200).set_body_string("ok")).await;
    let start = std::time::Instant::now();
    let page = client()
        .get(&endpoint(&server), None, at(0))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&*page.body, "ok");
    assert!(start.elapsed() >= Duration::from_millis(600));
}

#[tokio::test]
async fn invalid_bytes_and_large_responses() {
    assert_eq!(
        status(Response::new(200).set_body_bytes([255])).await,
        Status::ParseError
    );
    assert_eq!(
        status(Response::new(200).set_body_bytes(vec![1; crate::client::MAX_RESPONSE_BYTES + 1]))
            .await,
        Status::NetworkError
    );
}

#[tokio::test]
async fn total_deadline() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(Response::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let mut client = client();
    client.timeout = Duration::from_millis(100);
    assert!(
        client
            .get(&endpoint(&server), None, at(0))
            .await
            .err()
            .unwrap()
            .message
            .contains("timed out")
    );
}

fn service(server: &MockServer, adapter: Adapter) -> RefreshService {
    let mut catalog = Catalog::bundled().unwrap();
    catalog.sources.truncate(1);
    let s = &mut catalog.sources[0];
    s.id = "first".into();
    s.repo = None;
    s.url = Some(endpoint(server).to_string());
    s.adapter = adapter;
    let db = Database::in_memory(&catalog, at(0)).unwrap();
    let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
    service.client = client();
    service
}

const BODY: &str = "## 1.0.0\nAlpha\n## 0.9.0\nBeta\n";
fn ok() -> Response {
    Response::new(200)
        .insert_header("etag", "release")
        .insert_header("last-modified", "yesterday")
        .set_body_string(BODY)
}
#[tokio::test]
async fn category_then_conditional_manual_refresh_and_debounce() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    mount(&server, ok()).await;
    service.refresh_category("ai", false, at(0)).await.unwrap();
    server.reset().await;
    Mock::given(header("if-none-match", "release"))
        .and(header("if-modified-since", "yesterday"))
        .and(header("user-agent", "Diffwire"))
        .respond_with(Response::new(304))
        .expect(1)
        .mount(&server)
        .await;
    service.refresh_all(true, at(14)).await.unwrap();
    service
        .refresh_source("first", false, at(15))
        .await
        .unwrap();
    assert!(server.received_requests().await.unwrap().is_empty());
    service.refresh_source("first", true, at(15)).await.unwrap();
    let db = service.db.lock().unwrap();
    assert_eq!(db.global_last_checked().unwrap(), Some(at(15)));
    assert_eq!(
        db.sync_states().unwrap()[0].last_success_at,
        Some(diffwire_core::WireTimestamp(at(15)))
    );
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 2);
}

#[tokio::test]
async fn new_product_on_cached_url_and_normalized_dedup() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    let mut source = service
        .db
        .lock()
        .unwrap()
        .catalog()
        .unwrap()
        .sources
        .remove(0);
    source.product_filter = Some(ProductFilter {
        include_keywords: vec!["alpha".into()],
        ..Default::default()
    });
    service.db.lock().unwrap().save_source(&source).unwrap();
    mount(&server, ok()).await;
    service.refresh_all(false, at(0)).await.unwrap();
    server.reset().await;
    source.id = "second".into();
    source.url = Some(format!("{}x/../", endpoint(&server)));
    source.product_filter = Some(ProductFilter {
        exclude_keywords: vec!["Alpha".into()],
        ..Default::default()
    });
    service.db.lock().unwrap().save_source(&source).unwrap();
    // A conditional request here would return 304 and leave the new product empty.
    Mock::given(header("if-none-match", "release"))
        .respond_with(Response::new(304))
        .expect(0)
        .mount(&server)
        .await;
    mount(&server, ok()).await;
    service.refresh_all(true, at(16)).await.unwrap();
    let rows = service
        .db
        .lock()
        .unwrap()
        .feed(&FeedFilter::default())
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|r| r.source_id == "second" && r.external_id == "0.9.0")
    );
}

#[tokio::test]
async fn failures_keep_history_and_release_gate() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubReleases);
    for (i, (code, body, expected)) in [
        (
            200,
            include_str!("../../tests/fixtures/orca.json"),
            Status::Ok,
        ),
        (200, "bad", Status::ParseError),
        (200, "[]", Status::ParserYieldedEmpty),
        (403, "forbidden", Status::BlockedByHost),
        (429, "later", Status::RateLimited),
    ]
    .into_iter()
    .enumerate()
    {
        server.reset().await;
        mount(&server, Response::new(code).set_body_string(body)).await;
        let time = at(i as i64 * 15);
        service.refresh_all(true, time).await.unwrap();
        let db = service.db.lock().unwrap();
        let state = db.sync_states().unwrap().remove(0);
        assert_eq!(state.last_status, expected);
        assert_eq!(
            state.last_checked_at,
            Some(diffwire_core::WireTimestamp(time))
        );
        assert_eq!(
            state.last_success_at,
            Some(diffwire_core::WireTimestamp(at(0)))
        );
        assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 1);
    }
}

#[tokio::test]
async fn cancellation_releases_single_flight() {
    let server = MockServer::start().await;
    let mut service = service(&server, Adapter::GithubChangelog);
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    service.emit = Arc::new(move |event| lock(&captured).push(event));
    let service = Arc::new(service);
    let guard = Mock::given(method("GET"))
        .respond_with(ok().set_delay(Duration::from_secs(5)))
        .expect(1)
        .mount_as_scoped(&server)
        .await;
    let other = service.clone();
    let pending = tokio::spawn(async move { other.refresh_all(true, at(0)).await });
    tokio::time::timeout(Duration::from_secs(3), guard.wait_until_satisfied())
        .await
        .unwrap();
    service.refresh_source("first", true, at(0)).await.unwrap();
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    assert!(
        matches!(lock(&events).as_slice(),[.., Event::Failed{source_id,..},Event::Completed{failed_count:1,error:Some(_),..}] if source_id=="first")
    );
    drop(guard);
    mount(&server, ok()).await;
    service.refresh_all(true, at(0)).await.unwrap();
    assert_eq!(
        service.db.lock().unwrap().sync_states().unwrap()[0].last_status,
        Status::Ok
    );
}

#[tokio::test]
async fn unchanged_blob_is_not_refetched() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    let body = serde_json::json!([{"name":"1.md","sha":"a","download_url":format!("{}one",endpoint(&server)),"html_url":"https://example.org/1"}]);
    Mock::given(path("/"))
        .respond_with(Response::new(200).set_body_json(body))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(path("/one"))
        .respond_with(Response::new(200).set_body_string("# 1\nnew"))
        .expect(1)
        .mount(&server)
        .await;
    for t in [0, 15] {
        service.refresh_all(true, at(t)).await.unwrap();
    }
    assert_eq!(
        service.db.lock().unwrap().sync_states().unwrap()[0].last_status,
        Status::Ok
    );
}

/// One refresh of a directory that lists `files` as version and stamp. Every file must be
/// asked for at most once, and the listing answers 304 to its own validator. Returns the
/// versions that were downloaded.
async fn refresh_directory(
    service: &RefreshService,
    server: &MockServer,
    time: i64,
    files: &[(usize, &str)],
) -> Vec<usize> {
    server.reset().await;
    let etag = digest(format!("{files:?}"));
    let listing: Vec<_> = files
        .iter()
        .map(|(n, sha)| {
            serde_json::json!({"name": format!("0.{n}.0.md"), "sha": sha,
                "download_url": format!("{}file/{n}", endpoint(server)),
                "html_url": format!("https://example.org/{n}")})
        })
        .collect();
    Mock::given(path("/"))
        .and(header("if-none-match", etag.as_str()))
        .respond_with(Response::new(304))
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(path("/"))
        .respond_with(
            Response::new(200)
                .insert_header("etag", etag.as_str())
                .set_body_json(listing),
        )
        .mount(server)
        .await;
    for (n, sha) in files {
        Mock::given(path(format!("/file/{n}")))
            .respond_with(Response::new(200).set_body_string(format!("- Change {sha}")))
            .mount(server)
            .await;
    }
    service.refresh_all(true, at(time)).await.unwrap();
    assert_eq!(
        lock(&service.db).sync_states().unwrap()[0].last_status,
        Status::Ok
    );
    let mut downloaded: Vec<usize> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter_map(|request| request.url.path().strip_prefix("/file/")?.parse().ok())
        .collect();
    downloaded.sort_unstable();
    downloaded
}

fn unread(service: &RefreshService) -> usize {
    lock(&service.db).unread_counts().unwrap().total_unread as usize
}

fn versions(range: std::ops::RangeInclusive<usize>) -> Vec<(usize, &'static str)> {
    range.map(|n| (n, "a")).collect()
}

fn set_filter(service: &RefreshService, filter: ProductFilter) {
    let mut db = lock(&service.db);
    let mut source = db.catalog().unwrap().sources.remove(0);
    source.product_filter = Some(filter);
    db.save_source(&source).unwrap();
}

#[tokio::test]
async fn a_first_sync_keeps_older_directory_files_as_history() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    let newest = MAX_DIRECTORY_FILES * 2;
    let mut files = versions(1..=newest);
    let first = refresh_directory(&service, &server, 0, &files).await;
    assert_eq!(first, Vec::from_iter(MAX_DIRECTORY_FILES + 1..=newest));
    assert!(
        refresh_directory(&service, &server, 15, &files)
            .await
            .is_empty()
    );
    // An edit to history is read, but it is not news.
    files[0].1 = "edited";
    assert_eq!(refresh_directory(&service, &server, 30, &files).await, [1]);
    assert_eq!(unread(&service), 0);
}

#[tokio::test]
async fn a_large_directory_change_arrives_in_batches() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    let newest = MAX_DIRECTORY_FILES * 2 + 11;
    refresh_directory(&service, &server, 0, &versions(newest..=newest)).await;
    let mut files = versions(1..=newest);
    let batch = refresh_directory(&service, &server, 15, &files).await;
    assert_eq!(batch, Vec::from_iter(newest - MAX_DIRECTORY_FILES..newest));
    assert_eq!(unread(&service), MAX_DIRECTORY_FILES);
    // The next batch comes although the listing is unchanged.
    let batch = refresh_directory(&service, &server, 30, &files).await;
    assert_eq!(batch, Vec::from_iter(11..11 + MAX_DIRECTORY_FILES));
    // An edit to a file that still waits arrives once, with the new text.
    files[0].1 = "edited";
    let batch = refresh_directory(&service, &server, 45, &files).await;
    assert_eq!(batch, Vec::from_iter(1..=10));
    assert_eq!(unread(&service), newest - 1);
    let edited = FeedFilter {
        search: Some("edited".into()),
        ..Default::default()
    };
    assert_eq!(lock(&service.db).feed(&edited).unwrap().rows.len(), 1);
    assert!(
        refresh_directory(&service, &server, 60, &files)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_batch_that_the_filter_drops_does_not_block_the_next() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    set_filter(
        &service,
        ProductFilter {
            include_keywords: vec!["wanted".into()],
            ..Default::default()
        },
    );
    let newest = MAX_DIRECTORY_FILES + 2;
    refresh_directory(&service, &server, 0, &[(newest, "wanted")]).await;
    let mut files = versions(1..=newest);
    files[0].1 = "wanted";
    files[newest - 1].1 = "wanted";
    refresh_directory(&service, &server, 15, &files).await;
    assert_eq!(unread(&service), 0);
    assert_eq!(refresh_directory(&service, &server, 30, &files).await, [1]);
    assert_eq!(unread(&service), 1);
}

#[tokio::test]
async fn a_changed_filter_that_drops_the_newest_files_reaches_the_pending_ones() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    let newest = MAX_DIRECTORY_FILES * 2;
    refresh_directory(&service, &server, 0, &versions(6..=newest)).await;
    set_filter(
        &service,
        ProductFilter {
            include_keywords: vec!["wanted".into()],
            ..Default::default()
        },
    );
    let mut files = versions(1..=newest);
    for file in &mut files[..5] {
        file.1 = "wanted";
    }
    let batch = refresh_directory(&service, &server, 15, &files).await;
    assert_eq!(batch, Vec::from_iter(MAX_DIRECTORY_FILES + 1..=newest));
    assert_eq!(unread(&service), 0);
    let batch = refresh_directory(&service, &server, 30, &files).await;
    assert_eq!(batch, Vec::from_iter(1..=5));
    assert_eq!(unread(&service), 5);
}

#[tokio::test]
async fn changed_settings_keep_pending_files_but_do_not_import_another_directory() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    let excluding = |word: &str| ProductFilter {
        exclude_keywords: vec![word.into()],
        ..Default::default()
    };
    let newest = MAX_DIRECTORY_FILES * 2 + 1;
    refresh_directory(&service, &server, 0, &versions(newest..=newest)).await;
    let files = versions(1..=newest);
    refresh_directory(&service, &server, 15, &files).await;
    set_filter(&service, excluding("one"));
    // The newest files are read again, and those still waiting follow.
    for t in [30, 45] {
        refresh_directory(&service, &server, t, &files).await;
    }
    assert_eq!(unread(&service), newest - 1);
    assert!(
        refresh_directory(&service, &server, 60, &files)
            .await
            .is_empty()
    );
    // Nothing at the new address matches the last receipt.
    {
        let mut db = lock(&service.db);
        let mut source = db.catalog().unwrap().sources.remove(0);
        source.url = Some(format!("{}?ref=other", endpoint(&server)));
        db.save_source(&source).unwrap();
    }
    let other: Vec<_> = (1000..1000 + newest).map(|n| (n, "other")).collect();
    let batch = refresh_directory(&service, &server, 75, &other).await;
    assert_eq!(batch.len(), MAX_DIRECTORY_FILES);
    assert!(
        refresh_directory(&service, &server, 90, &other)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_changed_filter_keeps_regenerated_files_pending() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    let newest = MAX_DIRECTORY_FILES + 5;
    refresh_directory(&service, &server, 0, &versions(newest..=newest)).await;
    set_filter(
        &service,
        ProductFilter {
            exclude_keywords: vec!["unwanted".into()],
            ..Default::default()
        },
    );
    let files: Vec<_> = (1..=newest).map(|n| (n, "regenerated")).collect();
    refresh_directory(&service, &server, 15, &files).await;
    assert_eq!(unread(&service), MAX_DIRECTORY_FILES - 1);
    let batch = refresh_directory(&service, &server, 30, &files).await;
    assert_eq!(batch, Vec::from_iter(1..=5));
    assert_eq!(unread(&service), newest - 1);
}

#[tokio::test]
async fn an_unchanged_directory_records_its_endpoint_once_after_an_upgrade() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubDirChangelogs);
    let files = versions(1..=3);
    refresh_directory(&service, &server, 0, &files).await;
    let recorded = || lock(&service.db).ingestions().unwrap().remove("first");
    let mut receipt = recorded().unwrap();
    assert_eq!(receipt.endpoint.take(), Some(endpoint(&server).to_string()));
    lock(&service.db)
        .commit_ingestion("first", &[], &receipt, at(0), None)
        .unwrap();
    let downloaded = refresh_directory(&service, &server, 15, &files).await;
    assert!(downloaded.is_empty());
    assert_eq!(
        recorded().unwrap().endpoint,
        Some(endpoint(&server).to_string())
    );
}

#[tokio::test]
async fn a_first_sync_stores_the_newest_undated_directory_files() {
    // One file more than a first sync stores, in listing order.
    for versions in [Vec::from_iter(1..=6), vec![10, 11, 6, 7, 8, 9]] {
        let server = MockServer::start().await;
        let service = service(&server, Adapter::GithubDirChangelogs);
        let files: Vec<_> = versions.iter().map(|&n| (n, "a")).collect();
        refresh_directory(&service, &server, 0, &files).await;
        let stored: Vec<_> = lock(&service.db)
            .feed(&FeedFilter::default())
            .unwrap()
            .rows
            .into_iter()
            .map(|row| row.version.unwrap())
            .collect();
        let newest = *versions.iter().max().unwrap();
        let expected: Vec<_> = (newest - 4..=newest)
            .rev()
            .map(|n| format!("0.{n}.0"))
            .collect();
        assert_eq!(stored, expected);
    }
}

#[tokio::test]
async fn a_page_cannot_ask_for_endless_details() {
    let server = MockServer::start().await;
    let mut catalog = Catalog::bundled().unwrap();
    catalog.sources.retain(|s| s.id == "antigravity-ide");
    catalog.sources[0].url = Some(endpoint(&server).to_string());
    let entry = catalog.sources[0].selectors.as_ref().unwrap().entry.clone();
    assert!(entry.contains("rel-ide-"), "{entry}");
    let db = Database::in_memory(&catalog, at(0)).unwrap();
    let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
    service.client = client();
    let details: String = (0..=MAX_DETAIL_PRODUCTS)
        .map(|n| format!(r#"<details data-details-lazy="true" data-product="p{n}"></details>"#))
        .collect();
    Mock::given(path("/"))
        .respond_with(Response::new(200).set_body_string(format!(
            r#"<article id="rel-ide-1"><h3>1.0.0</h3>{details}</article>"#
        )))
        .mount(&server)
        .await;
    service.refresh_all(true, at(0)).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    let state = &lock(&service.db).sync_states().unwrap()[0];
    assert_eq!(state.last_status, Status::ParseError);
    let error = state.last_error.as_deref().unwrap();
    assert!(error.contains("too many"), "{error}");
}

#[tokio::test]
async fn overlapping_source_scopes_share_one_request() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    let mut s = service
        .db
        .lock()
        .unwrap()
        .catalog()
        .unwrap()
        .sources
        .remove(0);
    s.id = "other".into();
    service.db.lock().unwrap().save_source(&s).unwrap();
    mount(&server, ok().set_delay(Duration::from_millis(300))).await;
    let (a, b) = tokio::join!(
        service.refresh_source("first", true, at(0)),
        service.refresh_source("other", true, at(0))
    );
    a.unwrap();
    b.unwrap();
    assert_eq!(
        service
            .db
            .lock()
            .unwrap()
            .feed(&FeedFilter::default())
            .unwrap()
            .rows
            .len(),
        4
    );
}

#[tokio::test]
async fn changed_shared_validator_does_not_skip_a_stale_sibling() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    let mut s = service
        .db
        .lock()
        .unwrap()
        .catalog()
        .unwrap()
        .sources
        .remove(0);
    s.id = "other".into();
    service.db.lock().unwrap().save_source(&s).unwrap();
    mount(&server, ok()).await;
    service.refresh_all(true, at(0)).await.unwrap();
    server.reset().await;
    let updated = Response::new(200)
        .insert_header("etag", "new")
        .set_body_string("## 2.0.0\nAdded");
    mount(&server, updated.clone()).await;
    service.refresh_source("first", true, at(16)).await.unwrap();
    server.reset().await;
    Mock::given(header("if-none-match", "new"))
        .respond_with(Response::new(304))
        .expect(0)
        .mount(&server)
        .await;
    mount(&server, updated).await;
    service.refresh_source("other", true, at(32)).await.unwrap();
    assert_eq!(
        service
            .db
            .lock()
            .unwrap()
            .feed(&FeedFilter::default())
            .unwrap()
            .rows
            .len(),
        6
    );
}

#[tokio::test]
async fn estimated_history_stays_below_dated_notes_after_edits() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    let mut dated = service
        .db
        .lock()
        .unwrap()
        .catalog()
        .unwrap()
        .sources
        .remove(0);
    dated.id = "dated".into();
    dated.url = Some(format!("{}dated", endpoint(&server)));
    service.db.lock().unwrap().save_source(&dated).unwrap();
    Mock::given(path("/dated"))
        .respond_with(Response::new(200).set_body_string("## 3.0.0 - 2026-09-02\nrelease"))
        .mount(&server)
        .await;
    Mock::given(path("/"))
        .respond_with(ok())
        .mount(&server)
        .await;
    let feed = || {
        service
            .db
            .lock()
            .unwrap()
            .feed(&FeedFilter::default())
            .unwrap()
            .rows
    };
    let now = at(1_800_000_000);
    service.refresh_all(true, now).await.unwrap();
    let first = feed();
    assert_eq!(first[0].source_id, "dated");
    assert!(!first[0].published_at_estimated);
    assert!(first[1].published_at_estimated);
    server.reset().await;
    mount(
        &server,
        Response::new(200).set_body_string("## 2.0.0\nNew\n## 1.0.0\nEdited"),
    )
    .await;
    service
        .refresh_source("first", true, at(1_800_000_060))
        .await
        .unwrap();
    let second = feed();
    assert_eq!(second[0].external_id, "2.0.0");
    assert_eq!(second[1].id, first[0].id);
    assert_eq!(second[2].published_at, first[1].published_at);
    assert_eq!(second[2].excerpt, "Edited");
}

#[tokio::test]
async fn storage_failure_rolls_back_only_its_source_and_finishes_run() {
    let server = MockServer::start().await;
    mount(&server, ok()).await;
    let directory = tempfile::tempdir_in(".").unwrap();
    let mut service = service(&server, Adapter::GithubChangelog);
    let mut catalog = lock(&service.db).catalog().unwrap();
    let mut sibling = catalog.sources[0].clone();
    sibling.id = "second".into();
    catalog.sources.push(sibling);
    let path = directory.path().join("failure.db");
    let mut db = Database::open(&path, at(0)).unwrap();
    db.apply_catalog(&catalog, diffwire_core::ImportMode::Replace)
        .unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_success BEFORE INSERT ON source_sync_state
 WHEN new.source_id='first' AND new.last_status='ok'
 BEGIN SELECT RAISE(ABORT,'injected write failure'); END;",
        )
        .unwrap();
    service.db = Arc::new(Mutex::new(db));
    let events = Arc::new(Mutex::new(Vec::new()));
    let recorded = events.clone();
    service.emit = Arc::new(move |event| lock(&recorded).push(event));
    assert!(matches!(
        service.refresh_all(true, at(30)).await,
        Err(Error::Storage(_))
    ));
    let db = lock(&service.db);
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.source_id == "second"));
    assert!(!db.ingestions().unwrap().contains_key("first"));
    let states = db.sync_states().unwrap();
    assert_eq!(states[0].last_status, Status::StorageError);
    assert_eq!(
        states[0].last_checked_at,
        Some(diffwire_core::WireTimestamp(at(30)))
    );
    assert_eq!(states[1].last_status, Status::Ok);
    let events = lock(&events);
    assert!(matches!(
        events.last(),
        Some(Event::Completed {
            failed_count: 1,
            error: Some(_),
            ..
        })
    ));
    let checked: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Checked { source_id, .. } => Some(source_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(checked, ["first", "second"]);
}

#[tokio::test]
async fn attempt_timeout_can_retry_before_deadline() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ok().set_delay(Duration::from_secs(3)))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    mount(
        &server,
        Response::new(200).set_body_string("Release notes mention cf-chl- codes"),
    )
    .await;
    let mut client = Client::with_attempt_timeout(Duration::from_millis(300)).unwrap();
    client.loopback = true;
    let page = client
        .get(&endpoint(&server), None, at(0))
        .await
        .unwrap()
        .unwrap();
    assert!(page.body.contains("cf-chl-"));
}

#[tokio::test]
async fn refresh_prunes_releases_older_than_retention_window() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    // The first release is stored while it is recent, and has expired by the second refresh.
    for (now, id, day) in [
        ("2026-06-01T12:00:00Z", "1.0.0", "2025-10-01"),
        ("2026-12-19T12:00:00Z", "2.0.0", "2026-11-01"),
    ] {
        server.reset().await;
        let body = format!("## {id} - {day}\nNotes\n");
        mount(&server, Response::new(200).set_body_string(body)).await;
        service
            .refresh_all(true, now.parse().unwrap())
            .await
            .unwrap();
        let rows = lock(&service.db).feed(&FeedFilter::default()).unwrap().rows;
        let ids: Vec<_> = rows.iter().map(|row| row.external_id.as_str()).collect();
        assert_eq!(ids, [id]);
    }
}

#[tokio::test]
async fn html_scraper_fetches_lazy_changelog_details_json() {
    let server = MockServer::start().await;
    let mut catalog = Catalog::bundled().unwrap();
    let mut ide = catalog
        .sources
        .into_iter()
        .find(|s| s.id == "antigravity-ide")
        .unwrap();
    ide.url = Some(format!("{}docs/changelog/", endpoint(&server)));
    catalog.sources = vec![ide];
    let db = Database::in_memory(&catalog, at(0)).unwrap();
    let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
    service.client = client();

    Mock::given(method("GET"))
        .and(path("/docs/changelog/"))
        .respond_with(
            Response::new(200)
                .set_body_string(include_str!("../../tests/fixtures/antigravity-ide.html")),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/changelog-details/ide.json"))
        .respond_with(Response::new(200).set_body_string(include_str!(
            "../../tests/fixtures/antigravity-ide-details.json"
        )))
        .expect(1)
        .mount(&server)
        .await;

    service.refresh_all(true, at(10)).await.unwrap();
    let db = lock(&service.db);
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(rows.len(), 1);
    let stored = db.get_release(&rows[0].id).unwrap();
    assert!(stored.release.body_markdown.contains("#### Improvements"));
    assert!(stored.release.body_markdown.contains("Export Theme Pack"));
    assert!(stored.release.body_markdown.contains("#### Fixes"));
    assert!(stored.release.body_markdown.contains("Page Turning"));
}

#[tokio::test]
async fn article_refresh_keeps_full_body_when_detail_fetch_fails() {
    let server = MockServer::start().await;
    let mut catalog = Catalog::bundled().unwrap();
    catalog.sources.retain(|s| s.id == "vscode");
    catalog.sources[0].url = Some(endpoint(&server).to_string());
    let now: Timestamp = "2026-12-20T12:00:00Z".parse().unwrap();
    let db = Database::in_memory(&catalog, now).unwrap();
    let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
    service.client = client();
    let raw = include_str!("../../tests/fixtures/editor.xml")
        .replace("https://code.visualstudio.com/", endpoint(&server).as_str());
    Mock::given(path("/"))
        .respond_with(Response::new(200).set_body_string(raw))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(path("/updates/v1_151"))
        .respond_with(
            Response::new(200).set_body_string(include_str!("../../tests/fixtures/editor.html")),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    for offset in [0, 60] {
        if offset == 60 {
            let mut db = lock(&service.db);
            let mut receipt = db.ingestions().unwrap().remove("vscode").unwrap();
            receipt.blobs.insert("obsolete".into(), "stamp".into());
            db.commit_ingestion("vscode", &[], &receipt, now, None)
                .unwrap();
        }
        service
            .refresh_all(
                true,
                now.checked_add(jiff::SignedDuration::from_secs(offset))
                    .unwrap(),
            )
            .await
            .unwrap();
        let db = service.db.lock().unwrap();
        let rows = db.feed(&FeedFilter::default()).unwrap().rows;
        assert_eq!(rows.len(), 1);
        let stored = db.get_release(&rows[0].id).unwrap();
        assert!(stored.release.body_markdown.contains("## Agent sessions"));
        let state = &db.sync_states().unwrap()[0];
        assert_eq!(state.last_status, Status::Ok);
        assert_eq!(state.last_error.is_some(), offset == 60);
        if offset == 60 {
            assert!(
                state
                    .last_error
                    .as_deref()
                    .unwrap()
                    .contains("Article warning")
            );
            let receipt = &db.ingestions().unwrap()["vscode"];
            assert_eq!(receipt.blobs.len(), 1);
            assert!(!receipt.blobs.contains_key("obsolete"));
        }
        assert!(stored.release.published_time_known);
        assert_eq!(
            db.sync_states().unwrap()[0].last_success_at,
            Some(diffwire_core::WireTimestamp(
                now.checked_add(jiff::SignedDuration::from_secs(offset))
                    .unwrap()
            ))
        );
    }
}

#[tokio::test]
async fn second_subscription_fetches_older_articles_and_keeps_failed_teasers() {
    let server = MockServer::start().await;
    let mut catalog = Catalog::bundled().unwrap();
    catalog.sources.retain(|s| s.id == "vscode");
    catalog.sources[0].url = Some(endpoint(&server).to_string());
    let now: Timestamp = "2026-12-20T12:00:00Z".parse().unwrap();
    let db = Database::in_memory(&catalog, now).unwrap();
    let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
    service.client = client();
    let raw = include_str!("../../tests/fixtures/editor.xml")
        .replace("https://code.visualstudio.com/", endpoint(&server).as_str());
    let entry = raw
        .rsplit_once("<entry>")
        .unwrap()
        .1
        .split_once("</entry>")
        .unwrap()
        .0;
    let raw = raw.replace(
        "</feed>",
        &format!(
            "<entry>{}</entry><entry>{}</entry></feed>",
            entry.replace("151", "150"),
            entry.replace("151", "149")
        ),
    );
    Mock::given(path("/"))
        .respond_with(Response::new(200).set_body_string(raw))
        .expect(2)
        .mount(&server)
        .await;
    for version in [151, 150] {
        Mock::given(path(format!("/updates/v1_{version}")))
            .respond_with(
                Response::new(200)
                    .set_body_string(include_str!("../../tests/fixtures/editor.html")),
            )
            .expect(2)
            .mount(&server)
            .await;
    }
    service.refresh_all(true, now).await.unwrap();
    let mut sibling = catalog.sources.remove(0);
    sibling.id = "zz-second".into();
    lock(&service.db).save_source(&sibling).unwrap();
    service
        .refresh_all(
            true,
            now.checked_add(jiff::SignedDuration::from_secs(60))
                .unwrap(),
        )
        .await
        .unwrap();
    let db = lock(&service.db);
    let rows = db
        .feed(&FeedFilter {
            source_id: Some(sibling.id),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 3);
    for row in rows {
        let note = db.get_release(&row.id).unwrap().release;
        assert!(note.body_markdown.contains(if note.url.ends_with("149") {
            "Read the full article"
        } else {
            "## Agent sessions"
        }));
    }
}

#[test]
fn article_budget_rejects_only_overflow_and_explains_the_skip() {
    let mut remaining = 4;
    let failure = reserve_article(5, &mut remaining).unwrap_err();
    assert!(failure.message.contains("budget exceeded"));
    reserve_article(4, &mut remaining).unwrap();
    assert_eq!(remaining, 0);
}

#[tokio::test]
async fn sources_that_share_an_article_extract_it_with_their_own_settings() {
    let server = MockServer::start().await;
    let mut catalog = Catalog::bundled().unwrap();
    catalog.sources.retain(|s| s.id == "vscode");
    catalog.sources[0].url = Some(endpoint(&server).to_string());
    for (id, selector) in [("a-custom", ".other"), ("z-broken", ".absent")] {
        let mut source = catalog.sources[0].clone();
        source.id = id.into();
        let filter = source.product_filter.as_mut().unwrap();
        filter
            .article_expansion
            .as_mut()
            .unwrap()
            .container_selector = selector.into();
        catalog.sources.push(source);
    }
    let now: Timestamp = "2026-12-20T12:00:00Z".parse().unwrap();
    let db = Database::in_memory(&catalog, now).unwrap();
    let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
    service.client = client();
    let feed = include_str!("../../tests/fixtures/editor.xml")
        .replace("https://code.visualstudio.com/", endpoint(&server).as_str());
    let article = format!(
        "{}<div class=other><p>Only for the custom source</p></div>",
        include_str!("../../tests/fixtures/editor.html")
    );
    for (page, body) in [("/", feed), ("/updates/v1_151", article)] {
        Mock::given(path(page))
            .respond_with(Response::new(200).set_body_string(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    service.refresh_all(true, now).await.unwrap();
    let db = lock(&service.db);
    for (id, own) in [
        ("vscode", "## Agent sessions"),
        ("a-custom", "Only for the custom source"),
        ("z-broken", "Read the full article"),
    ] {
        let filter = FeedFilter {
            source_id: Some(id.into()),
            ..Default::default()
        };
        let rows = db.feed(&filter).unwrap().rows;
        assert_eq!(rows.len(), 1, "{id}");
        let body = db.get_release(&rows[0].id).unwrap().release.body_markdown;
        assert!(body.contains(own), "{id}: {body}");
        assert_eq!(body.contains("Only for the custom"), id == "a-custom");
    }
    for state in db.sync_states().unwrap() {
        assert_eq!(state.last_error.is_some(), state.source_id == "z-broken");
    }
}

#[tokio::test]
async fn article_worker_failure_still_persists_every_check_and_ignores_stale_config() {
    let mut catalog = Catalog::bundled().unwrap();
    catalog.sources.retain(|s| s.id == "vscode");
    let mut other = catalog.sources[0].clone();
    other.id = "sibling".into();
    catalog.sources.push(other);
    let now: Timestamp = "2026-12-20T12:00:00Z".parse().unwrap();
    let mut db = Database::in_memory(&catalog, now).unwrap();
    let previous = Ingestion {
        fingerprint: "stale:validator".into(),
        blobs: [(
            "https://code.visualstudio.com/updates/v1_151".into(),
            "old".into(),
        )]
        .into(),
        ..Default::default()
    };
    db.commit_ingestion("sibling", &[], &previous, at(0), None)
        .unwrap();
    let service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
    let group = plan(
        &lock(&service.db),
        service.gate.clone(),
        Scope::All,
        true,
        now,
    )
    .unwrap()
    .0
    .pop()
    .unwrap();
    assert_eq!(group.jobs.len(), 2);
    assert!(group.jobs.iter().all(|j| j.previous.blobs.is_empty()));
    let page = Page {
        url: group.url.clone(),
        body: Arc::from(include_str!("../../tests/fixtures/editor.xml")),
        cache: HttpCache {
            etag: None,
            last_modified: None,
            last_fetched: None,
        },
    };
    let mut group = group;
    for job in &mut group.jobs {
        if job.source.id == "vscode" {
            let filter = job.source.product_filter.as_mut().unwrap();
            filter.article_expansion.as_mut().unwrap().link_regex = "(".into();
        }
    }
    let articles = service.articles(&page, &group.jobs, now).await;
    let page = Ok(Some(page));
    let results = service
        .parse(&group, &page, &Ok(Files::default()), articles, now)
        .await;
    let report = persist(
        service.db.clone(),
        group,
        page,
        results,
        &Cooldowns::default(),
        now,
    );
    assert_eq!(report.events.len(), 2);
    let db = lock(&service.db);
    let states = db.sync_states().unwrap();
    assert!(
        states
            .iter()
            .all(|state| state.last_checked_at == Some(diffwire_core::WireTimestamp(now)))
    );
    assert_eq!(states[0].last_status, Status::Ok);
    assert_eq!(states[1].last_status, Status::ParseError);
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 1);
}

mod first_sync_paging {
    use super::*;
    use wiremock::matchers::{query_param, query_param_is_missing};

    fn releases(page: usize, stable: usize, size: usize) -> String {
        // Newest first, one minute apart, so pages continue where the last one ended.
        let items: Vec<_> = (0..size)
            .map(|i| {
                let n = page * 50 + i;
                let prerelease = i >= stable;
                serde_json::json!({
                    "id": 10_000 - n,
                    "tag_name": if prerelease { format!("nightly-{n}") } else { format!("v0.1.{}", 500 - n) },
                    "name": format!("P{page} {} {n}", if prerelease { "nightly" } else { "stable" }),
                    "prerelease": prerelease,
                    "published_at": format!("2026-12-18T{:02}:{:02}:00Z", 23 - n / 60 % 24, 59 - n % 60),
                    "html_url": format!("https://github.com/a/b/releases/tag/{n}"),
                    "body": "- Change",
                })
            })
            .collect();
        serde_json::to_string(&items).unwrap()
    }

    async fn page(server: &MockServer, number: Option<usize>, body: String, times: u64) {
        let mock = Mock::given(method("GET")).and(path("/repos/a/b/releases"));
        match number {
            Some(n) => mock.and(query_param("page", n.to_string())),
            None => mock.and(query_param_is_missing("page")),
        }
        .and(query_param("per_page", "50"))
        .respond_with(
            Response::new(200)
                .insert_header("etag", format!("page-{number:?}"))
                .set_body_string(body),
        )
        .expect(times)
        .mount(server)
        .await;
    }

    fn service(server: &MockServer) -> RefreshService {
        let mut catalog = Catalog::bundled().unwrap();
        catalog.sources.truncate(1);
        let s = &mut catalog.sources[0];
        s.id = "busy".into();
        s.adapter = Adapter::GithubReleases;
        s.repo = None;
        s.selectors = None;
        s.product_filter = None;
        s.url = Some(format!(
            "{}repos/a/b/releases?per_page=50",
            endpoint(server)
        ));
        let db = Database::in_memory(&catalog, at(0)).unwrap();
        let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
        service.client = client();
        service
    }

    /// Every request, including those for pages that no test set up.
    async fn requests(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    fn titles(service: &RefreshService, search: &str) -> usize {
        let db = lock(&service.db);
        db.feed(&FeedFilter {
            search: Some(search.into()),
            ..Default::default()
        })
        .unwrap()
        .rows
        .len()
    }

    const NOW: &str = "2026-12-19T12:00:00Z";

    #[tokio::test]
    async fn busy_repo_reaches_five_visible_releases_and_later_reads_page_one() {
        let server = MockServer::start().await;
        let service = service(&server);
        let now: Timestamp = NOW.parse().unwrap();
        page(&server, None, releases(0, 0, 50), 2).await;
        page(&server, Some(2), releases(1, 6, 50), 1).await;
        service.refresh_all(true, now).await.unwrap();
        let rows = lock(&service.db).feed(&FeedFilter::default()).unwrap().rows;
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|r| r.read_at.is_some()));
        // Hidden builds from the extra page are never stored, but join the baseline.
        let mut settings = lock(&service.db).settings().unwrap();
        settings.show_prereleases = diffwire_core::ShowPrereleases::On;
        lock(&service.db).save_settings(&settings).unwrap();
        assert_eq!(titles(&service, "P1 nightly"), 0);
        assert!(titles(&service, "P0 nightly") > 0);
        // A later refresh reads only page one, with its own validators.
        service
            .refresh_all(true, "2026-12-19T13:00:00Z".parse().unwrap())
            .await
            .unwrap();
        assert_eq!(lock(&service.db).unread_counts().unwrap().total_unread, 0);
        assert_eq!(requests(&server).await, 3);
    }

    #[tokio::test]
    async fn paging_stops_after_three_pages() {
        let server = MockServer::start().await;
        let service = service(&server);
        page(&server, None, releases(0, 0, 50), 1).await;
        page(&server, Some(2), releases(1, 0, 50), 1).await;
        page(&server, Some(3), releases(2, 0, 50), 1).await;
        service
            .refresh_all(true, NOW.parse().unwrap())
            .await
            .unwrap();
        assert!(
            lock(&service.db)
                .feed(&FeedFilter::default())
                .unwrap()
                .rows
                .is_empty()
        );
        assert_eq!(requests(&server).await, 3);
    }

    #[tokio::test]
    async fn a_filter_that_matches_nothing_yet_reads_another_page() {
        let server = MockServer::start().await;
        let service = service(&server);
        let mut source = lock(&service.db).catalog().unwrap().sources.remove(0);
        source.product_filter = Some(ProductFilter {
            tag_regex: Some("^v".into()),
            ..Default::default()
        });
        lock(&service.db).save_source(&source).unwrap();
        // Page one holds only another product's tags.
        page(&server, None, releases(0, 0, 50), 1).await;
        page(&server, Some(2), releases(1, 6, 50), 1).await;
        service
            .refresh_all(true, NOW.parse().unwrap())
            .await
            .unwrap();
        let db = lock(&service.db);
        assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 5);
        assert_eq!(db.sync_states().unwrap()[0].last_status, Status::Ok);
    }

    #[tokio::test]
    async fn failed_extra_page_keeps_the_first_page() {
        let server = MockServer::start().await;
        let service = service(&server);
        page(&server, None, releases(0, 3, 50), 1).await;
        Mock::given(method("GET"))
            .and(query_param("page", "2"))
            .respond_with(Response::new(403))
            .mount(&server)
            .await;
        service
            .refresh_all(true, NOW.parse().unwrap())
            .await
            .unwrap();
        let rows = lock(&service.db).feed(&FeedFilter::default()).unwrap().rows;
        assert_eq!(rows.len(), 3);
    }

    #[tokio::test]
    async fn quiet_repo_makes_one_request() {
        let server = MockServer::start().await;
        let service = service(&server);
        page(&server, None, releases(0, 2, 30), 1).await;
        service
            .refresh_all(true, NOW.parse().unwrap())
            .await
            .unwrap();
        assert_eq!(
            lock(&service.db)
                .feed(&FeedFilter::default())
                .unwrap()
                .rows
                .len(),
            2
        );
        assert_eq!(requests(&server).await, 1);
    }

    #[tokio::test]
    async fn a_failed_extra_page_with_nothing_to_show_is_read_again() {
        let server = MockServer::start().await;
        let service = service(&server);
        page(&server, None, releases(0, 0, 50), 2).await;
        Mock::given(method("GET"))
            .and(query_param("page", "2"))
            .respond_with(Response::new(403))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        page(&server, Some(2), releases(1, 6, 50), 1).await;
        let feed = || {
            lock(&service.db)
                .feed(&FeedFilter::default())
                .unwrap()
                .rows
                .len()
        };
        service
            .refresh_all(true, NOW.parse().unwrap())
            .await
            .unwrap();
        assert_eq!(feed(), 0);
        service
            .refresh_all(true, "2026-12-19T13:00:00Z".parse().unwrap())
            .await
            .unwrap();
        assert_eq!(feed(), 5);
    }

    #[tokio::test]
    async fn adding_a_source_does_not_flood_a_synced_sibling() {
        let server = MockServer::start().await;
        let service = service(&server);
        page(&server, None, releases(0, 5, 50), 2).await;
        page(&server, Some(2), releases(1, 6, 50), 1).await;
        service
            .refresh_all(true, NOW.parse().unwrap())
            .await
            .unwrap();
        let mut sibling = lock(&service.db).catalog().unwrap().sources.remove(0);
        sibling.id = "sibling".into();
        sibling.product_filter = Some(ProductFilter {
            include_keywords: vec!["v0.1.500".into(), "v0.1.45".into(), "v0.1.44".into()],
            ..Default::default()
        });
        lock(&service.db).save_source(&sibling).unwrap();
        service
            .refresh_all(true, "2026-12-19T13:00:00Z".parse().unwrap())
            .await
            .unwrap();
        let rows = lock(&service.db).feed(&FeedFilter::default()).unwrap().rows;
        let count = |id: &str| rows.iter().filter(|row| row.source_id == id).count();
        assert_eq!((count("busy"), count("sibling")), (5, 5));
        assert_eq!(lock(&service.db).unread_counts().unwrap().total_unread, 0);
    }
}

#[tokio::test]
async fn a_parser_upgrade_is_told_apart_from_changed_settings() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    let source = lock(&service.db).catalog().unwrap().sources.remove(0);
    let url = source.fetch_url().unwrap();
    let old = config(&source, &url, PARSER_REVISION - 1).unwrap();
    for (prior, expected) in [(old.as_str(), true), ("other", false)] {
        let receipt = Ingestion {
            fingerprint: format!("{prior}:validator"),
            ..Default::default()
        };
        let mut db = lock(&service.db);
        db.commit_ingestion("first", &[], &receipt, at(0), None)
            .unwrap();
        let (groups, _) = plan(&db, service.gate.clone(), Scope::All, true, at(100)).unwrap();
        assert_eq!(groups[0].jobs[0].reparsed, expected, "{prior}");
    }
}

#[tokio::test]
async fn only_a_followed_source_with_a_shorter_interval_sets_the_next_check() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    let set = |poll, minutes, followed| {
        let mut db = lock(&service.db);
        let mut settings = db.settings().unwrap();
        settings.poll_interval = poll;
        db.save_settings(&settings).unwrap();
        let mut source = db.catalog().unwrap().sources.remove(0);
        source.refresh_minutes = std::num::NonZeroU16::new(minutes);
        source.followed = followed;
        db.save_source(&source).unwrap();
    };
    use diffwire_core::PollInterval::{Off, Sixty};
    set(Sixty, 5, true);
    assert_eq!(
        service.next_due(at(1000)).await.unwrap(),
        Some(Timestamp::MIN)
    );
    lock(&service.db)
        .record_check("first", at(1000), Status::Ok, None)
        .unwrap();
    assert_eq!(service.next_due(at(1000)).await.unwrap(), Some(at(1300)));
    for (poll, minutes, followed) in [
        (Sixty, 5, false),
        (Sixty, 0, true),
        (Sixty, 90, true),
        (Off, 5, true),
    ] {
        set(poll, minutes, followed);
        assert_eq!(service.next_due(at(1000)).await.unwrap(), None);
    }
}

/// Make the only source read this many GitHub repositories instead, one for each copy.
fn follow_github(service: &RefreshService, count: usize) {
    let mut db = lock(&service.db);
    let mut source = db.catalog().unwrap().sources.remove(0);
    db.delete_source("first").unwrap();
    source.adapter = Adapter::GithubReleases;
    source.url = None;
    for n in 0..count {
        source.id = format!("repo-{n}");
        source.repo = Some(format!("owner/repo-{n}"));
        db.save_source(&source).unwrap();
    }
}

#[tokio::test]
async fn a_paced_github_source_wakes_the_scheduler_when_it_is_due() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubReleases);
    follow_github(&service, 12);
    for n in 0..12 {
        lock(&service.db)
            .record_check(&format!("repo-{n}"), at(0), Status::Ok, None)
            .unwrap();
    }
    // Between the regular polls after 15 and 30 minutes.
    let due = service.next_due(at(900)).await.unwrap();
    assert_eq!(due, Some(at(24 * 60)));
    // Until then, neither polling nor opening a source sends a request.
    for (now, started) in [(24 * 60 - 1, 0), (24 * 60, 12)] {
        let gate = Gate::default();
        let (groups, _) = plan(&lock(&service.db), gate, Scope::All, false, at(now)).unwrap();
        assert_eq!(groups.len(), started);
    }
}

#[tokio::test]
async fn a_manual_refresh_reports_a_github_source_it_skips() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubReleases);
    follow_github(&service, 1);
    let mut source = lock(&service.db).catalog().unwrap().sources.remove(0);
    let url = source.fetch_url().unwrap();
    let receipt = Ingestion {
        fingerprint: format!("{}:", config(&source, &url, PARSER_REVISION).unwrap()),
        ..Default::default()
    };
    lock(&service.db)
        .commit_ingestion("repo-0", &[], &receipt, at(0), None)
        .unwrap();
    let decide = || {
        let scope = Scope::Source("repo-0".into());
        plan(&lock(&service.db), Gate::default(), scope, true, at(60)).unwrap()
    };
    let (groups, skipped) = decide();
    assert!(groups.is_empty());
    assert!(matches!(
        skipped.as_slice(),
        [Event::Skipped(id, Decision::RecentlyChecked)] if id == "repo-0"
    ));
    // Changed settings have not been checked yet.
    source.repo = Some("owner/other".into());
    lock(&service.db).save_source(&source).unwrap();
    assert_eq!(decide().0.len(), 1);
}

#[tokio::test]
async fn a_restart_keeps_waiting_for_a_host_that_asked_to() {
    let server = MockServer::start().await;
    let service = service(&server, Adapter::GithubChangelog);
    mount(
        &server,
        Response::new(429).insert_header("retry-after", "3600"),
    )
    .await;
    service.refresh_all(true, at(0)).await.unwrap();
    let restart = || {
        let mut service = RefreshService::new(service.db.clone(), |_| {}).unwrap();
        service.client.loopback = true;
        service
    };
    restart().refresh_all(true, at(3599)).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    let state = lock(&service.db).sync_states().unwrap().remove(0);
    assert_eq!(state.last_status, Status::RateLimited);
    // A clock that went back by days must not keep the host locked out.
    server.reset().await;
    mount(&server, ok()).await;
    let days_before = at(-3 * 24 * 60 * 60);
    restart().refresh_all(true, days_before).await.unwrap();
    server.verify().await;
}

/// A feed that exports each bullet of a dated heading as an item, newest first.
fn daily_feed(bullets: &[(u8, &str, &str)]) -> String {
    let items: String = bullets
        .iter()
        .map(|(day, anchor, text)| {
            format!(
                "<item><title>Notes — December {day}, 2026</title>\
                 <link>https://example.org/notes#{anchor}</link>\
                 <pubDate>{day} Dec 2026 00:00:00 GMT</pubDate>\
                 <description>&lt;ul&gt;&lt;li&gt;{text}&lt;/li&gt;&lt;/ul&gt;</description></item>"
            )
        })
        .collect();
    format!(r#"<rss version="2.0"><channel><title>Notes</title>{items}</channel></rss>"#)
}

async fn daily_service(server: &MockServer) -> RefreshService {
    let service = service(server, Adapter::RssAtom);
    let mut source = lock(&service.db).catalog().unwrap().sources.remove(0);
    source.product_filter = Some(ProductFilter {
        group_daily: true,
        ..Default::default()
    });
    lock(&service.db).save_source(&source).unwrap();
    service
}

async fn read_daily(service: &RefreshService, server: &MockServer, hour: i64, feed: String) {
    server.reset().await;
    mount(server, Response::new(200).set_body_string(feed)).await;
    let start: Timestamp = "2026-12-19T00:00:00Z".parse().unwrap();
    let now = start + jiff::SignedDuration::from_hours(hour);
    service.refresh_all(true, now).await.unwrap();
}

/// The stored text of a day in December.
fn stored_day(service: &RefreshService, day: u8) -> String {
    let db = lock(&service.db);
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    let row = rows
        .iter()
        .find(|row| row.external_id.ends_with(&format!("#2026-12-{day}")))
        .unwrap();
    db.get_release(&row.id).unwrap().release.body_plain
}

#[tokio::test]
async fn a_daily_note_keeps_bullets_that_a_full_feed_dropped() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    let (a, b, c) = ((17, "a", "Alpha"), (17, "b", "Beta"), (17, "c", "Gamma"));
    let old = (16, "old", "Older");
    read_daily(&service, &server, 1, daily_feed(&[a, b, c, old])).await;
    // Two new bullets push out the last two items, and one that stays is reworded shorter.
    let news = [(18, "x", "New one"), (18, "y", "New two")];
    let short = (17, "a", "Al");
    read_daily(
        &service,
        &server,
        2,
        daily_feed(&[news[0], news[1], short, b]),
    )
    .await;
    assert_eq!(stored_day(&service, 17), "Al Beta Gamma");
    // It is still known when even more are gone.
    read_daily(&service, &server, 3, daily_feed(&[news[0], news[1], short])).await;
    assert_eq!(stored_day(&service, 17), "Al Beta Gamma");
}

#[tokio::test]
async fn a_daily_note_never_takes_another_categorys_bullets() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    let mut source = lock(&service.db).catalog().unwrap().sources.remove(0);
    source.product_filter.as_mut().unwrap().feed_category = Some("Mine".into());
    lock(&service.db).save_source(&source).unwrap();
    let feed = |posts: &[(u8, &str, &str)], mine: &[&str]| {
        let mut feed = daily_feed(posts);
        for anchor in mine {
            let link = format!("#{anchor}</link>");
            feed = feed.replace(&link, &format!("{link}<category>Mine</category>"));
        }
        feed
    };
    let (a, b) = ((17, "a", "Alpha"), (17, "b", "Other product"));
    let old = (16, "old", "Older");
    read_daily(&service, &server, 1, feed(&[a, b, old], &["a", "old"])).await;
    let new = (18, "x", "New");
    read_daily(&service, &server, 2, feed(&[new, a], &["x", "a"])).await;
    assert_eq!(stored_day(&service, 17), "Alpha");
}

#[tokio::test]
async fn a_daily_note_accepts_corrections_that_make_it_shorter() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    let (a, b, c) = ((17, "a", "Alpha"), (17, "b", "Beta"), (17, "c", "Gamma"));
    let old = (16, "old", "Older");
    read_daily(&service, &server, 1, daily_feed(&[a, b, c, old])).await;
    // An older day is still listed, so this one is complete: its last bullet was withdrawn.
    read_daily(&service, &server, 2, daily_feed(&[a, (17, "b", "B"), old])).await;
    assert_eq!(stored_day(&service, 17), "Alpha B");
    // On the oldest day, a reworded bullet can come with a new address.
    read_daily(
        &service,
        &server,
        3,
        daily_feed(&[(17, "alpha", "Al"), (17, "b", "B")]),
    )
    .await;
    assert_eq!(stored_day(&service, 17), "Al B");
}

#[tokio::test]
async fn a_daily_note_without_a_record_of_its_bullets_never_shrinks() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    let (a, b) = ((17, "a", "Alpha"), (17, "b", "Beta"));
    read_daily(&service, &server, 1, daily_feed(&[a, b])).await;
    forget_days(&service);
    let news = (18, "x", "New one");
    for hour in [2, 3] {
        read_daily(&service, &server, hour, daily_feed(&[news, a])).await;
        assert_eq!(stored_day(&service, 17), "Alpha Beta");
    }
}

/// A day that is already the oldest one listed when it first appears, and then gains a bullet
/// that pushes out the one that was listed.
const FIRST_SEEN_LAST: [&str; 2] = [
    // Shorter than the bullet it displaces, or longer.
    "Dark theme.",
    "A dark theme is available in the settings of every app, on every device you own.",
];

#[tokio::test]
async fn a_day_first_seen_at_the_end_of_a_feed_keeps_its_bullets() {
    for text in FIRST_SEEN_LAST {
        let server = MockServer::start().await;
        let service = daily_service(&server).await;
        let unread = || lock(&service.db).unread_counts().unwrap().total_unread;
        let news = (18, "x", "New");
        let (a, b) = ((17, "a", FIRST), (17, "b", text));
        read_daily(&service, &server, 1, daily_feed(&[news])).await;
        for hour in [2, 3] {
            read_daily(&service, &server, hour, daily_feed(&[news, a])).await;
        }
        mark_all_read(&service);
        for hour in [4, 5] {
            read_daily(&service, &server, hour, daily_feed(&[news, b])).await;
            assert_eq!(stored_day(&service, 17), format!("{text} {FIRST}"));
            assert_eq!(unread(), 1);
        }
    }
}

#[tokio::test]
async fn a_day_first_seen_at_the_end_of_a_page_keeps_its_posts() {
    for text in FIRST_SEEN_LAST {
        let server = MockServer::start().await;
        let service = page_service(&server).await;
        let news = (18, "x", "New");
        let (a, b) = ((17, "a", FIRST), (17, "b", text));
        read_daily(&service, &server, 1, daily_page(&[news])).await;
        read_daily(&service, &server, 2, daily_page(&[news, a])).await;
        mark_all_read(&service);
        read_daily(&service, &server, 3, daily_page(&[news, b])).await;
        assert_eq!(
            stored_posts(&service, 17),
            (format!("{text}|{FIRST}"), true)
        );
    }
}

#[tokio::test]
async fn bullets_that_share_a_link_are_told_apart() {
    let linked = |text: &str| {
        format!(
            "{text} &lt;a href=\"https://example.org/documentation/reference/configuration/\
             workspace-settings/keyboard-shortcuts-and-accessibility-options\"&gt;Docs&lt;/a&gt;"
        )
    };
    for text in ["Faster search.", "Dark theme for tables."] {
        let server = MockServer::start().await;
        let service = daily_service(&server).await;
        let (old, new) = (linked("Dark theme."), linked(text));
        let a = (17, "a", FIRST);
        read_daily(&service, &server, 1, daily_feed(&[a, (17, "b", &old)])).await;
        read_daily(&service, &server, 2, daily_feed(&[a, (17, "c", &new)])).await;
        assert_eq!(
            stored_day(&service, 17),
            format!("{FIRST} {text} Docs Dark theme. Docs")
        );
    }
}

/// A feed whose items all link to the heading of their day, and are told apart by id.
fn heading_feed(bullets: &[(u8, &str, &str)]) -> String {
    let mut feed = daily_feed(bullets);
    for (day, id, _) in bullets {
        let link = |anchor: &str| format!("<link>https://example.org/notes#{anchor}</link>");
        let heading = link(&format!("december-{day}"));
        feed = feed.replace(&link(id), &format!("{heading}<guid>{id}</guid>"));
    }
    feed
}

const NEWS: (u8, &str, &str) = (18, "x", "New");

#[tokio::test]
async fn bullets_that_link_to_one_heading_stay_when_a_full_feed_drops_them() {
    // Each has its own id, or all share one.
    for ids in [["a", "b", "c"], ["same", "same", "same"]] {
        let server = MockServer::start().await;
        let service = daily_service(&server).await;
        let [a, b, c] =
            [(ids[0], FIRST), (ids[1], SECOND), (ids[2], THIRD)].map(|(id, text)| (17, id, text));
        read_daily(&service, &server, 1, heading_feed(&[a, b])).await;
        // A late bullet takes the place of the one that is gone.
        for (hour, listed) in [(2, [NEWS, c, a]), (3, [NEWS, NEWS, c])] {
            read_daily(&service, &server, hour, heading_feed(&listed)).await;
            assert_eq!(
                stored_day(&service, 17),
                format!("{THIRD} {FIRST} {SECOND}"),
                "{ids:?} {hour}"
            );
        }
    }
}

#[tokio::test]
async fn a_reworded_bullet_with_its_own_id_replaces_the_old_one() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    let (a, b) = ((17, "a", FIRST), (17, "b", SECOND));
    read_daily(&service, &server, 1, heading_feed(&[a, b])).await;
    let a = (17, "a", "Rewritten.");
    read_daily(&service, &server, 2, heading_feed(&[NEWS, a])).await;
    assert_eq!(stored_day(&service, 17), format!("Rewritten. {SECOND}"));
}

#[tokio::test]
async fn a_record_that_knows_bullets_by_address_still_works() {
    let body = |text: &str| format!("<ul><li>{text}</li></ul>");
    let (a, b) = ((17, "a", FIRST), (17, "b", SECOND));
    // All bullets link to the heading, or each has its own address.
    for (feed, anchors) in [
        (heading_feed as fn(&[_]) -> String, ["december-17"; 2]),
        (daily_feed, ["a", "b"]),
    ] {
        let server = MockServer::start().await;
        let service = daily_service(&server).await;
        read_daily(&service, &server, 1, feed(&[a, b])).await;
        {
            let mut db = lock(&service.db);
            let source = db.catalog().unwrap().sources.remove(0);
            let mut receipt = db.ingestions().unwrap().remove("first").unwrap();
            let url = source.fetch_url().unwrap();
            let old = config(&source, &url, PARSER_REVISION - 1).unwrap();
            receipt.fingerprint = format!("{old}:validator");
            let address = |anchor| format!("https://example.org/notes#{anchor}");
            let record = [
                (address(anchors[0]), body(FIRST)),
                (address(anchors[1]), body(SECOND)),
            ];
            let day = receipt.blobs.values_mut().next().unwrap();
            *day = serde_json::to_string(&record).unwrap();
            db.commit_ingestion("first", &[], &receipt, at(0), None)
                .unwrap();
        }
        read_daily(&service, &server, 2, feed(&[NEWS, a])).await;
        assert_eq!(stored_day(&service, 17), format!("{FIRST} {SECOND}"));
        // The upgraded record is complete: a correction can still make the note shorter.
        let short = (17, "a", "Winter hours.");
        read_daily(&service, &server, 3, feed(&[NEWS, short])).await;
        assert_eq!(stored_day(&service, 17), format!("Winter hours. {SECOND}"));
        // The one that is gone cannot pass for a new one at the same address.
        let late = (17, "late", THIRD);
        read_daily(&service, &server, 4, feed(&[NEWS, late])).await;
        assert_eq!(
            stored_day(&service, 17),
            format!("{THIRD} Winter hours. {SECOND}")
        );
    }
}

#[tokio::test]
async fn a_refused_image_keeps_its_description_from_download_to_reader() {
    let images = "&lt;p&gt;Before &lt;img src=\"http://example.org/a.png\" alt=\"Plain chart\"&gt; \
        &lt;img src=\"data:image/png;base64,AAAA\" alt=\"Inline ](https://evil.example/x) &amp;lt;b&amp;gt;\"&gt; \
        &lt;a href=\"https://example.org/page\"&gt;&lt;img src=\"file:///c.png\" alt=\"Linked\"&gt;&lt;/a&gt; \
        &lt;img src=\"http://example.org/pixel.png\"&gt; \
        &lt;img src=\"https://example.org/ok.png\" alt=\"Usable\"&gt; after&lt;/p&gt;";
    let server = MockServer::start().await;
    let service = service(&server, Adapter::RssAtom);
    let feed = format!(
        "<rss version=\"2.0\"><channel><title>t</title><item><title>1.0.0</title>\
         <link>https://example.org/1</link><description>{images}</description></item></channel></rss>"
    );
    mount(&server, Response::new(200).set_body_string(feed)).await;
    service.refresh_all(true, at(0)).await.unwrap();
    let release = {
        let db = lock(&service.db);
        let id = db.feed(&FeedFilter::default()).unwrap().rows.remove(0).id;
        db.get_release(&id).unwrap().release
    };
    let expected = r"Before ![Plain chart]() ![Inline \](https://evil.example/x) \<b>]() [![Linked]()](https://example.org/page) ![Usable](https://example.org/ok.png) after";
    assert_eq!(release.body_markdown, expected);
    for words in ["Plain chart", "Inline", "Linked", "Usable"] {
        assert!(release.body_plain.contains(words), "{}", release.body_plain);
    }
    let tidied = serde_json::to_string(&service.tidy(&release, None).await).unwrap();
    for image in ["![Plain chart]()", "![Linked]()", "![Usable](https:"] {
        assert!(tidied.contains(image), "{tidied}");
    }
}

#[tokio::test]
async fn long_bullets_that_differ_in_one_word_are_told_apart() {
    let crash = |platform: &str| {
        format!("Fixed a crash when opening very large notes with many images on {platform}.")
    };
    let (a, c) = ((17, "a", FIRST), (17, "c", THIRD));
    for (old, new) in [
        ("Windows", "Linux"),
        ("C", "C++"),
        ("C", "C#"),
        ("Mac", "macOS"),
    ] {
        let (old, new) = (crash(old), crash(new));
        // The other bullet left the feed too, or is still listed.
        for (above, expected) in [
            (c, format!("{THIRD} {new} {FIRST} {old}")),
            (a, format!("{FIRST} {new} {old}")),
        ] {
            let server = MockServer::start().await;
            let service = daily_service(&server).await;
            let feeds = [
                [a, (17, "old", old.as_str())],
                [above, (17, "new", new.as_str())],
            ];
            read_daily(&service, &server, 1, daily_feed(&feeds[0])).await;
            read_daily(&service, &server, 2, daily_feed(&feeds[1])).await;
            assert_eq!(stored_day(&service, 17), expected);
            assert_eq!(lock(&service.db).unread_counts().unwrap().total_unread, 1);
        }
    }
}

fn mark_all_read(service: &RefreshService) {
    let mut db = lock(&service.db);
    let bound = db.feed(&FeedFilter::default()).unwrap().bound;
    db.mark_all_read(&bound, at(0)).unwrap();
}

/// As after a settings change, which clears what the receipt remembers.
fn forget_days(service: &RefreshService) {
    let mut db = lock(&service.db);
    let mut receipt = db.ingestions().unwrap().remove("first").unwrap();
    receipt.blobs.clear();
    db.commit_ingestion("first", &[], &receipt, at(0), None)
        .unwrap();
}

/// A page of posts, newest first.
fn daily_page(posts: &[(u8, &str, &str)]) -> String {
    let posts: String = posts
        .iter()
        .map(|(day, slug, text)| {
            format!(
                "<article><h2><a href='/{slug}'>Post {slug}</a></h2>\
                 <time>December {day}, 2026</time><p>{text}</p></article>"
            )
        })
        .collect();
    format!("<html><body>{posts}</body></html>")
}

async fn page_service(server: &MockServer) -> RefreshService {
    let service = service(server, Adapter::RssAtom);
    let mut source = lock(&service.db).catalog().unwrap().sources.remove(0);
    source.adapter = Adapter::HtmlScraper;
    source.product_filter = Some(ProductFilter {
        group_daily: true,
        ..Default::default()
    });
    source.selectors = Some(diffwire_core::HtmlSelectors {
        entry: "article".into(),
        title: "h2".into(),
        body: "p".into(),
        date: Some("time".into()),
        link: Some("h2 a".into()),
        version: None,
        split_heading: None,
    });
    lock(&service.db).save_source(&source).unwrap();
    service
}

/// The text of a scraped day's posts, and whether the note is unread.
fn stored_posts(service: &RefreshService, day: u8) -> (String, bool) {
    let db = lock(&service.db);
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    let id = format!("2026-12-{day}");
    let row = rows.iter().find(|row| row.external_id == id).unwrap();
    let body = db.get_release(&row.id).unwrap().release.body_markdown;
    let text: Vec<_> = body
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    (text.join("|"), row.read_at.is_none())
}

const FIRST: &str = "The gallery opens an hour later in winter.";
const SECOND: &str = "Visitors can borrow a folding chair at the desk.";
const THIRD: &str = "Postcards now cost the same in every shop.";

#[tokio::test]
async fn a_scraped_daily_note_accepts_corrections_that_make_it_shorter() {
    let server = MockServer::start().await;
    let service = page_service(&server).await;
    let (a, b, c) = ((17, "a", FIRST), (17, "b", SECOND), (17, "c", THIRD));
    let old = (16, "old", "Older");
    let read = async |hour, posts: &[_]| {
        // A post keeps its title at another address.
        let page = daily_page(posts).replace("Post cards", "Post c");
        read_daily(&service, &server, hour, page).await;
        stored_posts(&service, 17)
    };
    let text = |posts: &[&str], unread| (posts.join("|"), unread);
    assert_eq!(
        read(1, &[a, b, c, old]).await,
        text(&[FIRST, SECOND, THIRD], false)
    );
    // One post is cut, and another withdrawn. An older day follows, so none scrolled off.
    let short = "The gallery opens later in winter.";
    let a = (17, "a", short);
    assert_eq!(read(2, &[a, c, old]).await, text(&[short, THIRD], false));
    // The day is last on the page now, but the missing post was above one that is still there.
    assert_eq!(read(3, &[c]).await, text(&[THIRD], false));
    // A new address and wording for the last post don't list it twice.
    let short = "Postcards cost the same in every shop.";
    assert_eq!(
        read(4, &[(17, "cards", short)]).await,
        text(&[short], false)
    );
    assert!(read(5, &[a, (17, "cards", short)]).await.1);
}

#[tokio::test]
async fn a_scraped_daily_note_keeps_posts_that_scrolled_off_the_page() {
    let server = MockServer::start().await;
    let service = page_service(&server).await;
    let (a, b, c) = ((17, "a", FIRST), (17, "b", SECOND), (17, "c", THIRD));
    let news = (18, "x", "New");
    // An old post stays pinned to the top of the page.
    let pinned = (15, "pinned", "Pinned");
    let read = async |hour, posts: &[_]| {
        read_daily(&service, &server, hour, daily_page(posts)).await;
        stored_posts(&service, 17)
    };
    let text = |posts: &[&str], unread| (posts.join("|"), unread);
    read(1, &[pinned, a, b, c]).await;
    let short = "The gallery opens later in winter.";
    let a = (17, "a", short);
    let all = text(&[short, SECOND, THIRD], false);
    assert_eq!(read(2, &[pinned, news, a, b]).await, all);
    assert_eq!(read(3, &[pinned, news, a]).await, all);
    // A late post on the cut day does not take the place of the ones below it.
    let late = "The cafe has a new menu.";
    assert_eq!(
        read(4, &[pinned, news, (17, "late", late), a]).await,
        text(&[late, short, SECOND, THIRD], true)
    );
    // The day has left the page.
    assert_eq!(
        read(5, &[pinned, news]).await.0,
        format!("{late}|{short}|{SECOND}|{THIRD}")
    );
}

#[tokio::test]
async fn a_scraped_daily_note_without_a_record_of_its_posts_never_shrinks() {
    let server = MockServer::start().await;
    let service = page_service(&server).await;
    let (a, b) = ((17, "a", FIRST), (17, "b", SECOND));
    read_daily(&service, &server, 1, daily_page(&[a, b])).await;
    forget_days(&service);
    for hour in [2, 3] {
        read_daily(&service, &server, hour, daily_page(&[(18, "x", "New"), a])).await;
        let (text, unread) = stored_posts(&service, 17);
        assert_eq!((text, unread), (format!("{FIRST}|{SECOND}"), false));
    }
}

#[tokio::test]
async fn a_daily_note_is_unread_again_only_for_a_new_bullet() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    let unread = || lock(&service.db).unread_counts().unwrap().total_unread;
    let old = (16, "old", "Older");
    let (a, b) = ((17, "a", FIRST), (17, "b", SECOND));
    read_daily(&service, &server, 1, daily_feed(&[a, b, old])).await;
    let longer = format!("{FIRST} It closes at five.");
    // The publisher derives the address from the text, so it changes too.
    let a = (17, "a-closes", longer.as_str());
    read_daily(&service, &server, 2, daily_feed(&[a, b, old])).await;
    assert_eq!(stored_day(&service, 17), format!("{longer} {SECOND}"));
    assert_eq!(unread(), 0);
    let c = (17, "c", THIRD);
    read_daily(&service, &server, 3, daily_feed(&[a, b, c, old])).await;
    assert_eq!(unread(), 1);
}

#[tokio::test]
async fn a_similar_new_bullet_does_not_replace_one_that_a_full_feed_dropped() {
    let (a, b) = ((17, "a", FIRST), (17, "b", "Fixed a crash on start."));
    let late = (17, "late", "Fixed a crash on exit.");
    let news = (18, "x", "New");
    // Above the bullet that is still listed, or below it.
    for day in [[late, a], [a, late]] {
        let server = MockServer::start().await;
        let service = daily_service(&server).await;
        read_daily(&service, &server, 1, daily_feed(&[a, b])).await;
        read_daily(&service, &server, 2, daily_feed(&[news, a])).await;
        read_daily(&service, &server, 3, daily_feed(&[news, day[0], day[1]])).await;
        let text = stored_day(&service, 17);
        for bullet in [FIRST, b.2, late.2] {
            assert_eq!(text.matches(bullet).count(), 1, "{text}");
        }
    }
}

#[tokio::test]
async fn posts_about_languages_with_similar_names_are_told_apart() {
    for (old, new) in [("C", "C++"), ("C", "C#"), ("C++", "C#")] {
        let server = MockServer::start().await;
        let service = page_service(&server).await;
        let text = |name: &str| {
            format!(
                "Fixed a crash when opening very large notes with syntax highlighting on {name}."
            )
        };
        // Both get the same title, so only the text tells them apart.
        let page = |slug: &str, name: &str| {
            daily_page(&[(17, slug, text(name).as_str())]).replace(&format!("Post {slug}"), "Post")
        };
        read_daily(&service, &server, 1, page("first", old)).await;
        read_daily(&service, &server, 2, page("second", new)).await;
        let (body, _) = stored_posts(&service, 17);
        assert!(
            body.contains(&text(old)) && body.contains(&text(new)),
            "{body}"
        );
    }
}

#[tokio::test]
async fn posts_without_words_are_told_apart() {
    let server = MockServer::start().await;
    let service = page_service(&server).await;
    let post = |slug| (17, slug, "<img src='https://example.org/a.png'>");
    read_daily(&service, &server, 1, daily_page(&[post("first")])).await;
    read_daily(&service, &server, 2, daily_page(&[post("second")])).await;
    let db = lock(&service.db);
    let row = db.feed(&FeedFilter::default()).unwrap().rows.remove(0);
    let body = db.get_release(&row.id).unwrap().release.body_markdown;
    assert!(
        body.contains("Post first") && body.contains("Post second"),
        "{body}"
    );
    assert!(row.read_at.is_none());
}

/// The most that one day may keep, with room for what storing it adds.
const DAY_LIMIT: usize = 1024 * 1024 + 200 * 1024;

/// The stored note of December 17 and the size of the receipt's record.
fn stored_sizes(service: &RefreshService) -> (String, usize) {
    let db = lock(&service.db);
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    let row = rows
        .iter()
        .find(|row| row.external_id.ends_with("2026-12-17"))
        .unwrap();
    let body = db.get_release(&row.id).unwrap().release.body_markdown;
    let receipt = db.ingestions().unwrap().remove("first").unwrap();
    (body, receipt.blobs.values().map(String::len).sum())
}

/// Text of about this many bytes that shares no words with that of another `name`.
fn long_text(name: &str, bytes: usize) -> String {
    format!("{name} ").repeat(bytes / (name.len() + 1))
}

#[tokio::test]
async fn a_day_whose_only_post_is_always_replaced_stays_small() {
    for page in [false, true] {
        for bytes in [300 * 1024, 1200 * 1024] {
            let server = MockServer::start().await;
            let service = if page {
                page_service(&server).await
            } else {
                daily_service(&server).await
            };
            for hour in 1..=9 {
                let name = format!("word{hour}");
                let text = long_text(&name, bytes);
                let post = [(17, name.as_str(), text.as_str())];
                let body = if page {
                    daily_page(&post)
                } else {
                    daily_feed(&post)
                };
                read_daily(&service, &server, hour, body).await;
                let (note, record) = stored_sizes(&service);
                assert!(note.contains(&name), "{page} {bytes} {hour}");
                assert!(note.len() <= DAY_LIMIT, "{page} {hour}: {}", note.len());
                assert!(record <= DAY_LIMIT, "{page} {hour}: {record}");
            }
            // The oldest ones made room.
            assert!(!stored_sizes(&service).0.contains("word1 "));
        }
    }
}

#[tokio::test]
async fn a_day_that_is_full_drops_its_oldest_bullets_first() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    // The day has no record at first, which must not freeze its note once it is full.
    read_daily(&service, &server, 1, daily_feed(&[(18, "x", "New")])).await;
    let names = ["alpha", "beta", "gamma", "delta"];
    for (hour, name) in (2..).zip(names) {
        let text = long_text(name, 400 * 1024);
        let feed = daily_feed(&[(18, "x", "New"), (17, name, &text)]);
        read_daily(&service, &server, hour, feed).await;
    }
    let (note, record) = stored_sizes(&service);
    let kept = names.map(|name| note.contains(name));
    assert_eq!(kept, [false, false, true, true]);
    assert!(record <= DAY_LIMIT);
}

#[tokio::test]
async fn a_day_keeps_a_limited_number_of_bullets() {
    let server = MockServer::start().await;
    let service = daily_service(&server).await;
    let names: Vec<_> = (0..1_500).map(|n| format!("n{n}")).collect();
    let bullets = |names: &[String]| {
        let posts: Vec<_> = names.iter().map(|n| (17, n.as_str(), n.as_str())).collect();
        daily_feed(&posts)
    };
    // Earlier bullets go before any that are listed.
    read_daily(&service, &server, 1, bullets(&names[900..])).await;
    assert_eq!(stored_day(&service, 17), names[900..].join(" "));
    read_daily(&service, &server, 2, bullets(&names[..900])).await;
    let expected = names[..1_000].join(" ");
    assert_eq!(stored_day(&service, 17), expected);
    // Too many are listed at once.
    read_daily(&service, &server, 3, bullets(&names)).await;
    assert_eq!(stored_day(&service, 17), expected);
}

#[tokio::test]
async fn a_scraped_day_keeps_a_limited_number_of_posts() {
    let server = MockServer::start().await;
    let service = page_service(&server).await;
    let names: Vec<_> = (0..1_100).map(|n| format!("n{n}")).collect();
    let posts: Vec<_> = names.iter().map(|n| (17, n.as_str(), n.as_str())).collect();
    for (hour, listed) in [(1, &posts[600..]), (2, &posts[..600]), (3, &posts[..])] {
        read_daily(&service, &server, hour, daily_page(listed)).await;
        let expected = if hour == 1 {
            &names[600..]
        } else {
            &names[..1_000]
        };
        assert_eq!(stored_posts(&service, 17).0, expected.join("|"));
    }
}

#[tokio::test]
async fn a_source_that_stops_the_parser_is_recorded_and_keeps_its_notes() {
    let server = MockServer::start().await;
    let mut service = service(&server, Adapter::RssAtom);
    service.parser = Parser::isolated(Duration::from_secs(10));
    let feed = |items: &str| {
        let text = format!("<rss version=\"2.0\"><channel><title>t</title>{items}</channel></rss>");
        Response::new(200)
            .insert_header("etag", digest(&text))
            .set_body_string(text)
    };
    let item = "<item><title>1.0.0</title><link>https://example.org/1</link></item>";
    mount(&server, feed(item)).await;
    let mut sibling = lock(&service.db).catalog().unwrap().sources.remove(0);
    sibling.id = "sibling".into();
    sibling.name = "Sibling".into();
    lock(&service.db).save_source(&sibling).unwrap();
    service.refresh_all(true, at(0)).await.unwrap();
    server.reset().await;

    // A million entries, which take far more memory than a worker may have.
    mount(&server, feed(&"<item/>".repeat(1_000_000))).await;
    service.refresh_all(true, at(60)).await.unwrap();
    // Opening the app again right away has nothing to do.
    service.refresh_all(false, at(120)).await.unwrap();
    let (states, rows) = {
        let db = lock(&service.db);
        let rows = db.feed(&FeedFilter::default()).unwrap().rows;
        (db.sync_states().unwrap(), rows)
    };
    assert_eq!(states.len(), 2);
    for state in states {
        assert_eq!(state.last_status, Status::ParseError);
        assert!(state.last_error.unwrap().contains("too much memory"));
        assert_eq!(state.last_checked_at.unwrap().0, at(60));
    }
    assert_eq!(rows.len(), 2);
    server.reset().await;

    mount(&server, feed(item)).await;
    service.refresh_all(true, at(180)).await.unwrap();
    let states = lock(&service.db).sync_states().unwrap();
    assert!(states.iter().all(|state| state.last_status == Status::Ok));
}

#[tokio::test]
async fn an_unchanged_source_needs_no_worker() {
    let server = MockServer::start().await;
    let mut service = service(&server, Adapter::GithubChangelog);
    mount(&server, ok()).await;
    service.refresh_all(true, at(0)).await.unwrap();
    server.reset().await;
    service.parser = Parser::isolated(Duration::from_secs(10));
    mount(&server, Response::new(304)).await;
    service.refresh_all(true, at(60)).await.unwrap();
    assert!(!service.parser.has_worker().await);
}

#[tokio::test]
async fn a_note_that_cannot_be_tidied_is_shown_as_it_is() {
    let server = MockServer::start().await;
    let mut service = service(&server, Adapter::GithubChangelog);
    mount(&server, ok()).await;
    service.refresh_all(true, at(0)).await.unwrap();
    let release = {
        let db = lock(&service.db);
        let id = db.feed(&FeedFilter::default()).unwrap().rows.remove(0).id;
        db.get_release(&id).unwrap().release
    };
    let tidied = service.tidy(&release, None).await;
    service.parser = Parser::isolated(Duration::ZERO);
    let shown = service.tidy(&release, None).await;
    assert_eq!(shown.title, tidied.title);
    let [section] = shown.sections.as_slice() else {
        panic!("{shown:?}")
    };
    assert_eq!(
        section.prose_markdown.as_ref(),
        Some(&release.body_markdown)
    );
}
