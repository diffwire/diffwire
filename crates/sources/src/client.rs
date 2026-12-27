use crate::{
    Failure, Result, Status, cooldown::Cooldowns, lock, malformed, net::GlobalDnsResolver,
};
use diffwire_core::{GITHUB_API_HOST, https_url};
use diffwire_storage::HttpCache;
use encoding_rs::Encoding;
use jiff::{SignedDuration, Timestamp};
use regex::Regex;
use reqwest::{Response, header::*};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, Weak},
    time::{Duration, SystemTime},
};
use url::Url;

pub(crate) const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// The list of released models holds every provider's prices, and keeps growing.
pub(crate) const MAX_MODELS_BYTES: usize = 32 * 1024 * 1024;
pub(super) const MAX_ARTICLE_BYTES: usize = 32 * 1024 * 1024;
pub(super) const MAX_REQUESTS: usize = 4;
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
const OVERALL_TIMEOUT: Duration = Duration::from_secs(30);

// Weak references keep the registry from becoming an in-memory response cache.
// OnceCell hands initialization to another waiter when the first task is dropped.
type Flight = tokio::sync::OnceCell<(Option<HttpCache>, Result<Option<Page>>)>;

pub struct Client {
    flights: Mutex<HashMap<Url, Weak<Flight>>>,
    requests: tokio::sync::Semaphore,
    inner: reqwest::Client,
    pub(super) timeout: Duration,
    pub(super) cooldowns: Cooldowns,
    #[cfg(test)]
    pub loopback: bool,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub body: Arc<str>,
    pub cache: HttpCache,
    pub url: Url,
}

fn network(reason: impl Into<String>) -> Failure {
    Failure::new(Status::NetworkError, reason)
}
fn blocked() -> Failure {
    Failure::new(Status::BlockedByHost, "host denied access")
}
fn header<'a>(response: &'a Response, key: &str) -> Option<&'a str> {
    response.headers().get(key)?.to_str().ok()
}

/// A media type, or a parameter's value, without what follows it.
pub(crate) fn media_type(value: &str) -> &str {
    value.split(';').next().unwrap_or_default().trim()
}

fn retry_at(response: &Response, now: i64) -> Option<i64> {
    let value = header(response, "retry-after")?;
    if let Ok(seconds) = value.parse::<u32>() {
        return Some(now + i64::from(seconds));
    }
    let date = httpdate::parse_http_date(value)
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?;
    i64::try_from(date.as_secs()).ok()
}

impl Client {
    pub fn new() -> reqwest::Result<Self> {
        Self::with_attempt_timeout(ATTEMPT_TIMEOUT)
    }

    pub(super) fn with_attempt_timeout(attempt: Duration) -> reqwest::Result<Self> {
        Self::build(attempt, GlobalDnsResolver::default())
    }

    /// The real client, with a stand-in for the system's DNS.
    #[cfg(test)]
    pub fn with_dns(lookup: crate::net::Lookup) -> reqwest::Result<Self> {
        Self::build(ATTEMPT_TIMEOUT, GlobalDnsResolver(lookup))
    }

    fn build(attempt: Duration, resolver: GlobalDnsResolver) -> reqwest::Result<Self> {
        Ok(Self {
            timeout: OVERALL_TIMEOUT,
            flights: Mutex::default(),
            requests: tokio::sync::Semaphore::new(MAX_REQUESTS),
            inner: reqwest::Client::builder()
                .user_agent("Diffwire")
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .https_only(!cfg!(test))
                // A CONNECT proxy could resolve the final target outside our resolver.
                .no_proxy()
                .dns_resolver(Arc::new(resolver))
                .connect_timeout(Duration::from_secs(6))
                .timeout(attempt)
                .gzip(true)
                .brotli(true)
                .build()?,
            cooldowns: Cooldowns::default(),
            #[cfg(test)]
            loopback: false,
        })
    }

    #[cfg(test)]
    fn check_target(&self, initial: &Url, target: &Url) -> Result<()> {
        if self.loopback
            && target.host_str() == Some("127.0.0.1")
            && target.origin() == initial.origin()
        {
            return Ok(());
        }
        crate::net::check_public_host(target).map_err(network)
    }

    #[cfg(not(test))]
    fn check_target(&self, _: &Url, target: &Url) -> Result<()> {
        crate::net::check_public_host(target).map_err(network)
    }

    fn transport(&self, url: &Url) -> Url {
        #[cfg(test)]
        if self.loopback && url.host_str() == Some("127.0.0.1") {
            let mut local = url.clone();
            let _ = local.set_scheme("http");
            return local;
        }
        url.clone()
    }

    pub async fn get(
        &self,
        url: &Url,
        cache: Option<&HttpCache>,
        now: Timestamp,
    ) -> Result<Option<Page>> {
        self.get_up_to(MAX_RESPONSE_BYTES, url, cache, now).await
    }

    /// Like [`Self::get`], for an address whose answer may be larger or smaller than usual.
    pub async fn get_up_to(
        &self,
        limit: usize,
        url: &Url,
        cache: Option<&HttpCache>,
        now: Timestamp,
    ) -> Result<Option<Page>> {
        https_url(url.as_str()).map_err(malformed)?;
        let flight = {
            let mut flights = lock(&self.flights);
            flights.retain(|_, flight| flight.strong_count() != 0);
            let entry = flights.entry(url.clone()).or_default();
            entry.upgrade().unwrap_or_else(|| {
                let cell = Arc::new(Flight::new());
                *entry = Arc::downgrade(&cell);
                cell
            })
        };
        let (sent, result) = flight
            .get_or_init(|| async { (cache.cloned(), self.request(limit, url, cache, now).await) })
            .await;
        // A concurrent first ingestion cannot use someone else's 304.
        if matches!(result, Ok(None)) && sent.as_ref() != cache {
            return self.request(limit, url, None, now).await;
        }
        result.clone()
    }

    async fn request(
        &self,
        limit: usize,
        url: &Url,
        cache: Option<&HttpCache>,
        now: Timestamp,
    ) -> Result<Option<Page>> {
        let _permit = self.requests.acquire().await;
        tokio::time::timeout(self.timeout, async {
            match self.attempts(url, cache, now).await? {
                Some((response, url)) => read(response, url, limit).await.map(Some),
                None => Ok(None),
            }
        })
        .await
        .map_err(|_| network("request timed out"))?
    }

    async fn attempts(
        &self,
        url: &Url,
        cache: Option<&HttpCache>,
        now: Timestamp,
    ) -> Result<Option<(Response, Url)>> {
        let mut target = url.clone();
        let mut redirects = 0;
        let mut retry = 0;
        let start = tokio::time::Instant::now();
        loop {
            self.check_target(url, &target)?;
            let now = SignedDuration::try_from(start.elapsed())
                .ok()
                .and_then(|elapsed| now.checked_add(elapsed).ok())
                .unwrap_or(now);
            let seconds = now.as_second();
            let host = target.host_str().unwrap_or_default();
            self.cooldowns.check(host, now)?;
            let mut request = self.inner.get(self.transport(&target));
            if host == GITHUB_API_HOST {
                request = request
                    .header(ACCEPT, "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28");
            }
            if let Some(validators) = cache.filter(|_| target.origin() == url.origin()) {
                if let Some(etag) = &validators.etag {
                    request = request.header(IF_NONE_MATCH, etag)
                }
                if let Some(modified) = &validators.last_modified {
                    request = request.header(IF_MODIFIED_SINCE, modified)
                }
            }
            let failure = match request.send().await {
                Err(error) if crate::net::is_blocked_address_error(&error) => {
                    return Err(network(crate::net::BLOCKED_ADDRESS_MESSAGE));
                }
                Err(error) if error.is_timeout() || error.is_connect() => Failure::new(
                    if error.is_connect() {
                        Status::Offline
                    } else {
                        Status::NetworkError
                    },
                    error.without_url().to_string(),
                ),
                Err(error) => return Err(network(error.without_url().to_string())),
                Ok(response) => {
                    let code = response.status().as_u16();
                    if header(&response, "cf-mitigated") == Some("challenge") {
                        return Err(blocked());
                    }
                    let after = retry_at(&response, seconds);
                    let reset = if header(&response, "x-ratelimit-remaining") == Some("0") {
                        Some(
                            header(&response, "x-ratelimit-reset")
                                .and_then(|value| value.parse().ok())
                                .unwrap_or(seconds + 60),
                        )
                    } else {
                        None
                    };
                    if code == 429
                        || (matches!(code, 403 | 408 | 500..=599) && after.is_some())
                        || reset.is_some()
                    {
                        let until = after.into_iter().chain(reset).max().unwrap_or(seconds + 60);
                        let limited = self.cooldowns.start(host, until, now);
                        if code >= 400 {
                            return Err(limited);
                        }
                    }
                    match code {
                        304 if cache.is_some_and(|validators| {
                            validators.etag.is_some() || validators.last_modified.is_some()
                        }) && target.origin() == url.origin() =>
                        {
                            return Ok(None);
                        }
                        301 | 302 | 303 | 307 | 308 if redirects < 5 => {
                            let location = header(&response, "location")
                                .ok_or_else(|| network("missing redirect location"))?;
                            let next = target.join(location).map_err(malformed)?;
                            target = https_url(next.as_str()).map_err(malformed)?;
                            redirects += 1;
                            continue;
                        }
                        403 => return Err(blocked()),
                        200 => return Ok(Some((response, target))),
                        408 | 500 | 502..=504 => network(format!("HTTP {code}")),
                        _ => return Err(network(format!("unexpected HTTP {code}"))),
                    }
                }
            };
            if retry >= 2 {
                return Err(failure);
            }
            let delay = 200 << retry;
            tokio::time::sleep(Duration::from_millis(delay + fastrand::u64(0..delay))).await;
            retry += 1;
        }
    }
}

/// Text that is not UTF-8 is decoded by its byte order mark, HTTP charset or own declaration.
fn decode(bytes: Vec<u8>, charset: Option<&str>) -> Result<String> {
    static DECLARED: LazyLock<std::result::Result<Regex, regex::Error>> = LazyLock::new(|| {
        Regex::new(r#"(?i)(<\?xml[^>]*?encoding|<meta[^>]*?charset)(\s*=\s*["']?)([\w.:-]+)"#)
    });
    let error = match String::from_utf8(bytes) {
        Ok(text) => return Ok(text),
        Err(error) => error,
    };
    let bytes = error.as_bytes();
    let declared = DECLARED.as_ref().map_err(malformed)?;
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    // The text is known not to be UTF-8, whatever a header says.
    let named = |label: &str| {
        Encoding::for_label(label.as_bytes()).filter(|found| *found != encoding_rs::UTF_8)
    };
    let encoding = Encoding::for_bom(bytes)
        .map(|(encoding, _)| encoding)
        .filter(|found| *found != encoding_rs::UTF_8)
        .or_else(|| named(charset?))
        .or_else(|| named(&declared.captures(&head)?[3]));
    let Some(encoding) = encoding else {
        return Err(malformed(error));
    };
    let (text, _, _) = encoding.decode(bytes);
    // The text is UTF-8 now, so its own declaration must not decode it again.
    Ok(declared.replace(&text, "${1}${2}utf-8").into_owned())
}

async fn body(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| network(error.without_url().to_string()))?
    {
        if chunk.len() > limit - bytes.len() {
            return Err(network(format!("response exceeds {} MiB", limit >> 20)));
        }
        bytes.extend_from_slice(&chunk)
    }
    Ok(bytes)
}

async fn read(response: Response, url: Url, limit: usize) -> Result<Page> {
    let cache = HttpCache {
        etag: header(&response, "etag").map(String::from),
        last_modified: header(&response, "last-modified").map(String::from),
    };
    let charset = header(&response, "content-type")
        .and_then(|value| value.split_once("charset="))
        .map(|(_, name)| media_type(name).trim_matches('"').to_owned());
    let body = decode(body(response, limit).await?, charset.as_deref())?;
    if body.contains("<title>Just a moment")
        && (body.contains("/cdn-cgi/challenge-platform/") || body.contains("window._cf_chl_opt"))
    {
        return Err(blocked());
    }
    Ok(Page {
        body: body.into(),
        cache,
        url,
    })
}

#[test]
fn declared_encodings_are_decoded_once() {
    let xml = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><t>caf\xe9</t>";
    let expected = "<?xml version=\"1.0\" encoding=\"utf-8\"?><t>caf\u{e9}</t>";
    assert_eq!(decode(xml.to_vec(), None).unwrap(), expected);
    assert_eq!(
        decode(b"caf\xe9".to_vec(), Some("iso-8859-1")).unwrap(),
        "caf\u{e9}"
    );
    assert_eq!(decode(b"\xff\xfeh\0i\0".to_vec(), None).unwrap(), "hi");
    assert_eq!(
        decode("caf\u{e9}".into(), Some("iso-8859-1")).unwrap(),
        "caf\u{e9}"
    );
    assert!(decode(b"caf\xe9".to_vec(), None).is_err());
    assert!(decode(b"caf\xe9".to_vec(), Some("utf-8")).is_err());
    assert_eq!(decode(xml.to_vec(), Some("utf-8")).unwrap(), expected);
}
