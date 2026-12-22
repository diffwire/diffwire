//! What a pasted link leads to: a feed, or a page that offers some.

use super::content::{link, parse_page};
use crate::{Result, client::media_type};
use diffwire_core::{MAX_TITLE_BYTES, https_url, shorten};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use url::Url;

/// Feeds a page offers that are tried in turn.
const MAX_FEEDS: usize = 3;
/// Feed links read from a page. Every one is resolved against an address the page chooses.
const MAX_FEED_LINKS: usize = 64;
const MAX_LINK_LENGTH: usize = 2048;

#[derive(Serialize, Deserialize)]
pub struct FeedSummary {
    pub title: Option<String>,
    pub author: Option<String>,
    /// The page that the feed belongs to.
    pub page: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct PageSummary {
    pub title: Option<String>,
    pub feeds: Vec<Url>,
}

pub(super) fn feed(raw: &str) -> Option<FeedSummary> {
    let feed = feed_rs::parser::parse(raw.as_bytes()).ok()?;
    if feed.entries.is_empty() {
        return None;
    }
    let text = |text: String| {
        Some(shorten(text.trim().to_owned(), MAX_TITLE_BYTES)).filter(|text| !text.is_empty())
    };
    let links = || feed.links.iter();
    Some(FeedSummary {
        page: links()
            .find(|link| link.rel.as_deref() == Some("alternate"))
            .or_else(|| links().find(|link| link.rel.as_deref() != Some("self")))
            .filter(|link| link.href.len() <= MAX_LINK_LENGTH)
            .and_then(|link| https_url(&link.href).ok())
            .map(String::from),
        title: feed.title.and_then(|title| text(title.content)),
        author: feed
            .authors
            .into_iter()
            .next()
            .and_then(|author| author.name)
            .and_then(text),
    })
}

pub(super) fn page(raw: &str, url: &Url) -> Result<PageSummary> {
    let doc = parse_page(raw)?;
    Ok(PageSummary {
        title: extract_html_title(&doc),
        feeds: extract_alternate_feeds(&doc, url),
    })
}

fn extract_html_title(doc: &Html) -> Option<String> {
    let sel = Selector::parse("title").ok()?;
    let title = doc
        .select(&sel)
        .next()?
        .text()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    (!title.is_empty()).then(|| shorten(title, MAX_TITLE_BYTES))
}

fn extract_alternate_feeds(doc: &Html, base: &Url) -> Vec<Url> {
    let Ok(sel) = Selector::parse(r#"link[rel~="alternate" i][href]"#) else {
        return Vec::new();
    };
    let declared_base = Selector::parse("base[href]")
        .ok()
        .and_then(|selector| doc.select(&selector).next())
        .and_then(|el| el.attr("href"))
        .filter(|href| href.len() <= MAX_LINK_LENGTH)
        .and_then(|href| link(base, href));
    let base = declared_base.as_ref().unwrap_or(base);
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    let mut seen = HashSet::new();
    let mut links = 0;
    for el in doc.select(&sel) {
        let Some(href) = el
            .attr("href")
            .map(str::trim)
            .filter(|href| (1..=MAX_LINK_LENGTH).contains(&href.len()))
        else {
            continue;
        };
        let mime = media_type(el.attr("type").unwrap_or_default()).to_ascii_lowercase();
        let is_primary = matches!(
            mime.as_str(),
            "application/rss+xml" | "application/atom+xml" | "application/feed+json"
        );
        let is_secondary = matches!(
            mime.as_str(),
            "application/rdf+xml" | "application/xml" | "text/xml"
        );
        if !is_primary && !is_secondary {
            continue;
        }
        links += 1;
        if links > MAX_FEED_LINKS {
            break;
        }
        let Some(resolved) = link(base, href) else {
            continue;
        };
        if seen.insert(resolved.as_str().to_owned()) {
            if is_primary {
                primary.push(resolved);
            } else {
                secondary.push(resolved);
            }
        }
    }
    primary.extend(secondary);
    primary.truncate(MAX_FEEDS);
    primary
}

#[test]
fn a_page_cannot_offer_endless_or_oversized_feed_links() {
    let page = https_url("https://acme.example/blog").unwrap();
    let link =
        |href: &str| format!(r#"<link rel="alternate" type="application/rss+xml" href="{href}">"#);
    let feeds = |html: &str| -> Vec<String> {
        extract_alternate_feeds(&Html::parse_document(html), &page)
            .into_iter()
            .map(String::from)
            .collect()
    };
    let many: String = (0..5000).map(|n| link(&format!("{n}.xml"))).collect();
    assert_eq!(feeds(&many).len(), MAX_FEEDS);

    let long = "a".repeat(MAX_LINK_LENGTH);
    let html = link(&format!("/{long}")) + &link("/ok.xml");
    assert_eq!(feeds(&html), ["https://acme.example/ok.xml"]);

    // An oversized base would be repeated in every resolved link.
    let html = format!(r#"<base href="/{long}/">"#) + &link("feed.xml");
    assert_eq!(feeds(&html), ["https://acme.example/feed.xml"]);

    // Links past the limit are never resolved.
    let invalid = link("http://acme.example/feed").repeat(MAX_FEED_LINKS);
    assert!(feeds(&(invalid + &link("/late.xml"))).is_empty());
    // Translations of a page are alternates too, but not feeds.
    let translations = r#"<link rel="alternate" hreflang="de" href="/de">"#.repeat(100);
    assert_eq!(feeds(&(translations + &link("/ok.xml"))).len(), 1);
}

#[test]
fn a_new_source_gets_no_oversized_name_or_address() {
    let long = "x".repeat(1 << 20);
    let raw = format!(
        "<rss version=\"2.0\"><channel><title>{long}</title><link>https://acme.example/{long}</link>\
         <item><title>One</title></item></channel></rss>"
    );
    let summary = feed(&raw).unwrap();
    assert!(summary.title.unwrap().len() <= MAX_TITLE_BYTES);
    assert_eq!(summary.page, None);
    let url = https_url("https://acme.example/").unwrap();
    let page = page(&format!("<title>{long}</title>"), &url).unwrap();
    assert!(page.title.unwrap().len() <= MAX_TITLE_BYTES);
}
