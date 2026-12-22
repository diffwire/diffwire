//! Expand release-only Atom teasers into complete, versioned update articles.
use super::{Entry, Files, article_expansion, matches, starts_with_any, web};
use crate::{Result, malformed, parse::content};
use diffwire_core::{ArticleExpansion, Source, https_url};
use regex::Regex;
use scraper::{Html, Node, Selector, node::Text};
use url::Url;

pub fn links(source: &Source, raw: &str, base: &Url) -> Result<Vec<(Url, String)>> {
    let Some(config) = article_expansion(source) else {
        return Ok(Vec::new());
    };
    let heading = source
        .product_filter
        .as_ref()
        .and_then(|p| p.heading_regex.as_deref())
        .map(Regex::new)
        .transpose()
        .map_err(malformed)?;
    let pattern = Regex::new(&config.link_regex).map_err(malformed)?;
    let mut links = Vec::new();
    for entry in web::feed(source, raw, &Default::default())? {
        if entry.body.contains(&config.teaser_text)
            && matches(source, &entry, &entry.body, heading.as_ref())
            && let Ok(url) = https_url(&entry.url)
            && url.origin() == base.origin()
            && pattern.is_match(url.path())
            && url.query().is_none()
            && url.fragment().is_none()
        {
            if links.len() >= 32 {
                break;
            }
            links.push((url, format!("{:?}", entry.date)));
        }
    }
    Ok(links)
}

pub(super) fn hydrate(entries: &mut Vec<Entry>, files: &Files) {
    entries.retain_mut(|entry| {
        // Downloads are keyed by the normalised URL from `links`.
        let key = https_url(&entry.url).map_or_else(|_| entry.url.clone(), |url| url.to_string());
        if let Some(body) = files.articles.get(&key) {
            entry.body = body.to_string();
            true
        } else {
            // A receipt without a download means this subscription already has a full body.
            !files.blobs.contains_key(&key)
        }
    });
}

// The reader cannot embed video. Preserve the media target as a normal link
// before the common sanitizer resolves relative URLs and checks their scheme.
pub(super) fn link_videos(doc: &mut Html) -> Option<()> {
    let selector =
        Selector::parse("video[src], figure.release-highlights-video figcaption.sr-only").ok()?;
    let media = doc
        .select(&selector)
        .map(|el| {
            (
                el.id(),
                el.attr("src").map(str::to_owned),
                el.attr("title").unwrap_or("Watch video").to_owned(),
            )
        })
        .collect::<Vec<_>>();
    for (id, src, title) in media {
        let mut node = doc.tree.get_mut(id)?;
        if let Some(src) = src {
            let link =
                Html::parse_fragment(&format!(r#"<a href="{}"></a>"#, ammonia::clean_text(&src)));
            let anchor = link.root_element().child_elements().next()?;
            node.insert_before(Node::Element(anchor.value().clone()))
                .append(Node::Text(Text { text: title.into() }));
        }
        node.detach();
    }
    Some(())
}

pub fn extract(raw: &str, config: &ArticleExpansion) -> Option<String> {
    let container = Selector::parse(&config.container_selector).ok()?;
    let skip = Selector::parse(&config.skip_selector).ok()?;

    let mut doc = content::parse_page(raw).ok()?;
    link_videos(&mut doc)?;
    let main = doc.select(&container).next()?;
    // Older articles use plain paragraphs instead of metadata and guidance classes.
    let mut body = String::new();
    let mut welcome = false;
    for el in main.child_elements().filter(|e| !skip.matches(e)) {
        let follows_welcome = std::mem::take(&mut welcome);
        if el.value().name() == "p" {
            let text = el.text().collect::<String>();
            let text = text.trim_start();
            welcome = config
                .intro_prefix
                .as_deref()
                .is_some_and(|prefix| text.starts_with(prefix));
            if starts_with_any(text, &config.stop_prefixes) {
                break;
            }
            if starts_with_any(text, &config.skip_prefixes) {
                continue;
            }
        }
        if el.value().name() == "hr" && (body.is_empty() || body.ends_with("<hr>")) {
            continue;
        }
        // Older layouts use a bare list after the welcome paragraph.
        if follows_welcome && el.value().name() == "ul" {
            body.push_str("<h2>Release highlights</h2>");
        }
        body.push_str(&el.html());
    }
    let body = body.trim_end_matches("<hr>").to_owned();
    (!content::parse_fragment(&body)?
        .root_element()
        .text()
        .all(|t| t.trim().is_empty()))
    .then_some(body)
}
