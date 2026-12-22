use super::{EXACT_VERSION, Entry, Files, clean_scraped_title, date_with_now, starts_with_any};
use crate::{
    Result, digest, malformed,
    parse::{
        MAX_NOTE_BYTES,
        content::{MAX_DEPTH, parse_fragment, parse_page},
    },
};
use diffwire_core::{SecurityBulletin, Source};
use ego_tree::NodeId;
use jiff::Timestamp;
use regex::Regex;
use scraper::{ElementRef, Html, Node, Selector};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

fn selector(value: &str) -> Result<Selector> {
    Selector::parse(value).map_err(malformed)
}
fn text(entry: ElementRef<'_>) -> String {
    entry
        .text()
        .flat_map(|chunk| {
            chunk
                .split(|c: char| c.is_whitespace() || matches!(c, '\u{200b}' | '\u{feff}'))
                .filter(|word| !word.is_empty())
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn publication(
    item: ElementRef<'_>,
    now: Timestamp,
    month: Option<&str>,
) -> (Option<Timestamp>, bool) {
    let raw = item
        .attr("datetime")
        .map(String::from)
        .unwrap_or_else(|| text(item));
    let (_, value) = super::strip_date_label(&raw);
    // A year on the enclosing month heading takes precedence over rolling dates.
    let dated = month.and_then(|heading| {
        let (name, year) = heading.rsplit_once(' ')?;
        let (short, _) = value.split_once(' ')?;
        if short.len() < 3 || !name.starts_with(short) || year.len() != 4 {
            return None;
        }
        super::date(&format!("{value}, {year}"))
    });
    // A page's date selector never holds a version, so `2026.3.1` is a day here.
    let dotted = || {
        let year = value.split('.').next().filter(|year| year.len() == 4)?;
        year.parse::<u16>().ok()?;
        let day = jiff::civil::Date::strptime("%Y.%m.%d", &value).ok()?;
        super::date(&day.to_string())
    };
    (
        dated.or_else(|| date_with_now(&value, now)).or_else(dotted),
        value.parse::<Timestamp>().is_ok(),
    )
}

fn tag(source: &Source) -> Option<&str> {
    source.product_filter.as_ref()?.tag_selector.as_deref()
}

fn last_json_string_field<'a>(haystack: &'a str, key: &str) -> Option<&'a str> {
    let pos = haystack.rfind(key)?;
    let start = pos + key.len();
    let end = haystack[start..].find('"')?;
    Some(&haystack[start..start + end])
}

fn first_version_in_json_list(list: &str, exact: &Regex) -> Option<String> {
    let mut rest = list;
    while let Some(open) = rest.find('"') {
        rest = &rest[open + 1..];
        let close = rest.find('"')?;
        let candidate = &rest[..close];
        rest = &rest[close + 1..];
        if exact.is_match(candidate) {
            return Some(candidate.to_owned());
        }
    }
    None
}

/// Extract anchor -> legacy semver version mappings from embedded JSON payloads
/// (e.g. Next.js RSC payloads containing `"anchor":"2026-12-18"` and `"legacyAnchors":["v1.13.1",...]`).
fn legacy_anchor_versions(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if !raw.contains("legacyAnchors") {
        return map;
    }
    let Ok(exact) = EXACT_VERSION.as_ref() else {
        return map;
    };
    let normalized = raw.replace("\\\"", "\"");
    let marker = "\"legacyAnchors\":[";
    let mut cursor = 0;
    while let Some(rel) = normalized[cursor..].find(marker) {
        let marker_pos = cursor + rel;
        let list_start = marker_pos + marker.len();
        let Some(list_rel_end) = normalized[list_start..].find(']') else {
            break;
        };
        let list_end = list_start + list_rel_end;
        if let Some(anchor) =
            last_json_string_field(&normalized[cursor..marker_pos], "\"anchor\":\"")
            && let Some(ver) = first_version_in_json_list(&normalized[list_start..list_end], exact)
        {
            map.entry(anchor.to_owned()).or_insert(ver);
        }
        cursor = list_end + 1;
    }
    map
}

#[derive(Deserialize)]
struct ArchiveDay {
    anchor: String,
    date: String,
    title: String,
    items: Vec<ArchiveItem>,
}

#[derive(Deserialize)]
struct ArchiveItem {
    kind: String,
    text: String,
    #[serde(default, rename = "minVersions")]
    versions: HashMap<String, String>,
}

// The server renders only the first page. "Show older" uses the remaining
// date groups in the same JSON payload. Never execute the surrounding script.
fn archive_days(doc: &Html, visible: &[Entry]) -> Result<Vec<ArchiveDay>> {
    for script in doc.select(&selector("script")?) {
        let raw = script.inner_html();
        let Some(json) = raw
            .strip_prefix("self.__next_f.push(")
            .and_then(|s| s.strip_suffix(')'))
        else {
            continue;
        };
        let Ok((1, data)) = serde_json::from_str::<(u8, String)>(json) else {
            continue;
        };
        let Some(start) = data.find(r#""entries":[{"anchor":"#) else {
            continue;
        };
        let list = &data[start + r#""entries":"#.len()..];
        let Some(Ok(days)) = serde_json::Deserializer::from_str(list)
            .into_iter::<Vec<ArchiveDay>>()
            .next()
        else {
            continue;
        };
        if visible
            .first()
            .zip(days.first())
            .is_some_and(|(row, day)| row.id == day.anchor && row.title == day.title)
        {
            return Ok(days);
        }
    }
    Ok(Vec::new())
}

impl ArchiveDay {
    fn body(&self) -> String {
        let mut out = String::new();
        let mut group = "";
        for item in &self.items {
            if item.kind != group {
                if !group.is_empty() {
                    out.push_str("</ul>");
                }
                group = &item.kind;
                out.push_str(&format!("<p>{}</p><ul>", escape_html_text(group)));
            }
            out.push_str("<li>");
            out.push_str(&escape_html_text(&item.text));
            for (key, label) in [
                ("desktop", "Desktop"),
                ("ios", "iPhone"),
                ("android", "Android"),
            ] {
                if let Some(version) = item.versions.get(key) {
                    out.push_str(&format!(" [{label} {}+]", escape_html_text(version)));
                }
            }
            out.push_str("</li>");
        }
        out.push_str("</ul>");
        out
    }
}

#[derive(Deserialize)]
struct ChangelogDetails {
    releases: HashMap<String, HashMap<String, Vec<String>>>,
}

/// Validate a `data-product` slug against `^[a-z0-9-]{1,32}$` before using it in a URL path.
pub fn is_product_slug(slug: &str) -> bool {
    (1..=32).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

const LAZY_DETAILS: &str = r#"details[data-details-lazy="true"][data-product]"#;

/// Whether a page can have details to load at all, which only a few do.
pub fn lists_lazy_details(raw: &str) -> bool {
    raw.contains("data-details-lazy")
}

/// Inspect an HTML page for lazy accordion details (`LAZY_DETAILS`)
/// inside entries matched by any of the given `HtmlScraper` sources.
pub fn lazy_detail_products(raw: &str, entry_selectors: &[String]) -> Result<Vec<String>> {
    let lazy_sel = selector(LAZY_DETAILS)?;
    let doc = parse_page(raw)?;
    let mut products = BTreeSet::new();
    for entry_expr in entry_selectors {
        let Ok(entry_sel) = Selector::parse(entry_expr) else {
            continue;
        };
        for row in doc.select(&entry_sel) {
            for details in row.select(&lazy_sel) {
                if let Some(product) = details.attr("data-product").map(str::trim)
                    && is_product_slug(product)
                {
                    products.insert(product.to_owned());
                }
            }
        }
    }
    Ok(products.into_iter().collect())
}

fn escape_html_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_version_chip(el: ElementRef<'_>) -> bool {
    el.value().name() == "span"
        && el
            .attr("title")
            .is_some_and(|title| title.starts_with("Requires "))
}

/// The elements of a note that are not copied as they are. They are found in one pass: asking
/// every element what it holds would read deeply nested markup once per level.
#[derive(Default)]
struct Rewrites {
    /// Elements to drop, or to replace.
    normalized: HashSet<NodeId>,
    /// Elements around those or around lazy details, whose children have to be looked at.
    around: HashSet<NodeId>,
    has_lazy: bool,
}

impl Rewrites {
    fn find(
        content: ElementRef<'_>,
        normalize_sel: &Selector,
        download_sel: Option<&Selector>,
        lazy_sel: Option<&Selector>,
    ) -> Self {
        let mut rewrites = Self::default();
        for el in content.select(normalize_sel) {
            rewrites.normalized.insert(el.id());
            for_each_ancestor(el, content, |outer| rewrites.around.insert(outer.id()));
        }
        for el in lazy_sel.iter().flat_map(|sel| content.select(sel)) {
            rewrites.has_lazy = true;
            for_each_ancestor(el, content, |outer| rewrites.around.insert(outer.id()));
        }
        // An accordion that offers a download is dropped as a whole.
        let mut holders = HashSet::new();
        let mut accordions = Vec::new();
        for title in download_sel.iter().flat_map(|sel| content.select(sel)) {
            for_each_ancestor(title, content, |outer| {
                let new = holders.insert(outer.id());
                if new && outer.value().name() == "details" {
                    accordions.push(outer);
                }
                new
            });
        }
        for el in accordions {
            rewrites.normalized.insert(el.id());
            for_each_ancestor(el, content, |outer| rewrites.around.insert(outer.id()));
        }
        rewrites
    }

    fn is_empty(&self) -> bool {
        self.normalized.is_empty() && !self.has_lazy
    }
}

/// Visit the elements around `el` inside `top`, from the innermost, while `visit` says that one
/// is new. Those around a known element are known too.
fn for_each_ancestor<'a>(
    el: ElementRef<'a>,
    top: ElementRef<'a>,
    mut visit: impl FnMut(ElementRef<'a>) -> bool,
) {
    for outer in el.ancestors().map_while(ElementRef::wrap) {
        if outer == top || !visit(outer) {
            break;
        }
    }
}

/// Stops once the output is past the limit, for the caller to refuse.
fn render_normalized_html(
    node: ElementRef<'_>,
    rewrites: &Rewrites,
    details_by_product: &HashMap<&str, ChangelogDetails>,
    depth: usize,
    limit: usize,
    out: &mut String,
) {
    // Markup this deep is reduced to its words later, so stop recursing here.
    if depth > MAX_DEPTH {
        out.push_str(&node.inner_html());
        return;
    }
    for child in node.children() {
        if out.len() > limit {
            return;
        }
        match child.value() {
            Node::Text(text) => out.push_str(&escape_html_text(text)),
            Node::Element(_) => {
                let Some(el) = ElementRef::wrap(child) else {
                    continue;
                };
                if el.value().name() == "span" && el.attr("data-as") == Some("p") {
                    out.push_str("<p>");
                    render_normalized_html(el, rewrites, details_by_product, depth + 1, limit, out);
                    out.push_str("</p>");
                    continue;
                }
                let normalized = rewrites.normalized.contains(&el.id());
                if normalized
                    && el.value().name() == "span"
                    && el.value().classes().any(|c| c == "ml-2")
                {
                    out.push_str(" <em>(");
                    out.push_str(&escape_html_text(&text(el)));
                    out.push_str(")</em>");
                    continue;
                }
                if normalized && !is_version_chip(el) {
                    continue;
                }
                if is_version_chip(el) {
                    let chip = text(el);
                    if !chip.is_empty() {
                        out.push_str(" [");
                        out.push_str(&escape_html_text(&chip));
                        out.push(']');
                    }
                } else if el.value().name() == "details"
                    && el.attr("data-details-lazy") == Some("true")
                    && let (Some(product), Some(version), Some(item_title)) = (
                        el.attr("data-product"),
                        el.attr("data-version"),
                        el.attr("data-item-title"),
                    )
                    && let Some(items) = details_by_product
                        .get(product)
                        .and_then(|d| d.releases.get(version))
                        .and_then(|sections| sections.get(item_title))
                    && !items.is_empty()
                {
                    out.push_str("<h4>");
                    out.push_str(&escape_html_text(item_title));
                    out.push_str("</h4><ul>");
                    // A page can ask for the same details many times.
                    for item in items {
                        if out.len() > limit {
                            return;
                        }
                        out.push_str("<li>");
                        out.push_str(item);
                        out.push_str("</li>");
                    }
                    out.push_str("</ul>");
                } else if !rewrites.around.contains(&el.id()) {
                    out.push_str(&el.html());
                } else {
                    // Preserve wrapper tag structure (e.g. <div>, <ul>, <li>, <p>) while normalizing children.
                    let tag_name = el.value().name();
                    out.push('<');
                    out.push_str(tag_name);
                    for (attr_name, attr_val) in el.value().attrs() {
                        out.push(' ');
                        out.push_str(attr_name);
                        out.push_str("=\"");
                        out.push_str(&escape_html_text(attr_val).replace('"', "&quot;"));
                        out.push('"');
                    }
                    out.push('>');
                    render_normalized_html(el, rewrites, details_by_product, depth + 1, limit, out);
                    out.push_str("</");
                    out.push_str(tag_name);
                    out.push('>');
                }
            }
            _ => {}
        }
    }
}

/// Entries can lie inside one another, and each repeats what it holds.
fn reserve(entry: &Entry, budget: &mut usize) -> Result<()> {
    let optional = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    let size = entry.body.len()
        + entry.title.len()
        + entry.id.len()
        + entry.url.len()
        + optional(&entry.version)
        + optional(&entry.stream_version)
        + optional(&entry.tag);
    *budget = budget
        .checked_sub(size)
        .ok_or_else(|| malformed("overlapping HTML entries"))?;
    Ok(())
}

fn heading_level(el: ElementRef<'_>) -> Option<u8> {
    match el.value().name() {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn sole_element_child(el: ElementRef<'_>) -> Option<ElementRef<'_>> {
    let mut only = None;
    for child in el.children() {
        match child.value() {
            Node::Element(_) => {
                if only.is_some() {
                    return None;
                }
                only = ElementRef::wrap(child);
            }
            Node::Text(text) if !text.trim().is_empty() => return None,
            _ => {}
        }
    }
    only
}

/// If a heading sits inside a single-child inline wrapper (e.g. `<span class="not-prose"><h2>…</h2></span>`),
/// lift the split boundary up to that wrapper so sibling traversal sees the entry content.
fn lift_heading_wrapper<'a>(heading: ElementRef<'a>, container: ElementRef<'a>) -> ElementRef<'a> {
    let mut current = heading;
    while let Some(parent) = current.parent().and_then(ElementRef::wrap) {
        if parent == container {
            break;
        }
        if parent.value().name() == "span" && sole_element_child(parent) == Some(current) {
            current = parent;
        } else {
            break;
        }
    }
    current
}

fn is_split_boundary(el: ElementRef<'_>, split_sel: &Selector, level: Option<u8>) -> bool {
    let matches_heading = |node: ElementRef<'_>| {
        split_sel.matches(&node)
            || level.is_some_and(|lvl| heading_level(node).is_some_and(|sl| sl <= lvl))
    };
    if matches_heading(el) {
        return true;
    }
    if el.value().name() == "span"
        && let Some(child) = sole_element_child(el)
    {
        return matches_heading(child);
    }
    false
}

fn find_in_split<'a>(
    sel: &Selector,
    heading: ElementRef<'a>,
    siblings: &[ElementRef<'a>],
) -> Option<ElementRef<'a>> {
    if sel.matches(&heading) {
        return Some(heading);
    }
    if let Some(found) = heading.select(sel).next() {
        return Some(found);
    }
    for &sib in siblings {
        if sel.matches(&sib) {
            return Some(sib);
        }
        if let Some(found) = sib.select(sel).next() {
            return Some(found);
        }
    }
    None
}

fn html_heading_split(
    source: &Source,
    config: &diffwire_core::HtmlSelectors,
    split_expr: &str,
    raw: &str,
    now: Timestamp,
) -> Result<Vec<Entry>> {
    let container_sel = selector(&config.entry)?;
    let ui = selector(r#"script, style, button, figure.not-prose[role="img"]"#)?;
    let code_widget = selector("[data-language] pre.shiki")?;
    let split_sel = selector(split_expr)?;
    let title_sel = selector(&config.title)?;
    let optional = |value: &Option<String>| value.as_deref().map(selector).transpose();
    let time = optional(&config.date)?;
    let version = optional(&config.version)?;
    let link = optional(&config.link)?;
    let tag_sel = tag(source).map(selector).transpose()?;

    let doc = parse_page(raw)?;
    let mut result = Vec::new();
    let mut budget = crate::client::MAX_RESPONSE_BYTES * 2;

    let sections = selector(&format!("h2, {}", config.entry))?;
    let mut month = None;
    for container in doc.select(&sections) {
        if !container_sel.matches(&container) {
            month = Some((
                lift_heading_wrapper(container, doc.root_element())
                    .parent()
                    .map(|p| p.id()),
                text(container),
            ));
            continue;
        }
        let context = month
            .as_ref()
            .filter(|(parent, _)| *parent == container.parent().map(|p| p.id()))
            .map(|(_, name)| name.as_str());
        // For headings without a date of their own. Looked up once, not once per heading.
        let container_date = time.as_ref().and_then(|sel| container.select(sel).next());
        for heading in container.select(&split_sel) {
            let boundary = lift_heading_wrapper(heading, container);
            let level = heading_level(heading);
            let mut siblings = Vec::new();
            let mut body = String::new();
            for next in boundary.next_siblings() {
                match next.value() {
                    Node::Element(_) => {
                        let Some(sib) = ElementRef::wrap(next) else {
                            continue;
                        };
                        if is_split_boundary(sib, &split_sel, level) {
                            break;
                        }
                        if ui.matches(&sib) {
                            continue;
                        }
                        // Drop the code widget chrome and JSON dumps without losing commands
                        // or inline API identifiers in surrounding prose.
                        if sib.value().classes().any(|class| class == "not-prose")
                            && let Some(pre) = sib.select(&code_widget).next()
                        {
                            let code = pre.text().collect::<String>();
                            if !code.trim_start().starts_with(['{', '[']) {
                                body.push_str(&pre.html());
                            }
                            continue;
                        }
                        body.push_str(&sib.html());
                        siblings.push(sib);
                    }
                    Node::Text(chunk) if !chunk.trim().is_empty() => {
                        body.push_str(&escape_html_text(chunk));
                    }
                    _ => {}
                }
            }
            if body.trim().is_empty() {
                continue;
            }
            let title = clean_scraped_title(
                find_in_split(&title_sel, heading, &siblings)
                    .map(text)
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| text(heading)),
            );
            if title.is_empty() {
                continue;
            }
            let (parsed_date, time_known) = time
                .as_ref()
                .and_then(|sel| find_in_split(sel, heading, &siblings).or(container_date))
                .map(|item| publication(item, now, context))
                .unwrap_or_default();
            let anchor = heading.attr("id");
            let href = link
                .as_ref()
                .and_then(|sel| find_in_split(sel, heading, &siblings))
                .and_then(|el| el.attr("href"))
                .or_else(|| heading.attr("href"));
            let url = href
                .map(String::from)
                .or_else(|| anchor.map(|value| format!("#{value}")))
                .unwrap_or_default();
            let parsed_version = version
                .as_ref()
                .and_then(|sel| find_in_split(sel, heading, &siblings))
                .map(text);
            let id = anchor
                .or(href)
                .map(String::from)
                .or_else(|| {
                    parsed_version
                        .as_ref()
                        .filter(|value| !value.is_empty())
                        .map(|value| digest(format!("version:{value}")))
                })
                .unwrap_or_else(|| digest(format!("{parsed_date:?}:{title}")));
            let parsed_tag = tag_sel
                .as_ref()
                .and_then(|sel| find_in_split(sel, heading, &siblings))
                .map(text);
            let entry = Entry {
                id,
                url,
                title,
                body,
                date: parsed_date,
                time_known,
                version: parsed_version,
                tag: parsed_tag,
                stream_version: None,
                prerelease: false,
            };
            reserve(&entry, &mut budget)?;
            result.push(entry);
        }
    }
    Ok(result)
}

pub(super) fn html(
    source: &Source,
    raw: &str,
    files: &Files,
    version_re: &Regex,
    now: Timestamp,
) -> Result<Vec<Entry>> {
    let config = source
        .selectors
        .as_ref()
        .ok_or_else(|| malformed("missing HTML selectors"))?;
    if let Some(split_expr) = config.split_heading.as_deref() {
        return html_heading_split(source, config, split_expr, raw, now);
    }
    let entry = selector(&config.entry)?;
    let title = selector(&config.title)?;
    let body = selector(&config.body)?;
    let optional = |value: &Option<String>| value.as_deref().map(selector).transpose();
    let time = optional(&config.date)?;
    let version = optional(&config.version)?;
    let link = optional(&config.link)?;
    let tag = tag(source).map(selector).transpose()?;
    let legacy_versions = legacy_anchor_versions(raw);
    let lazy_sel = selector(LAZY_DETAILS)?;
    let normalize_sel =
        selector(r#"span[data-as="p"], span[title^="Requires "], a[download], button"#)?;
    let download_sel = selector(r#"[data-component-part="accordion-title"][id^="download-"]"#)?;
    let stream_normalize = selector("h3,li > span > span.ml-2")?;
    let mut details_by_product: HashMap<&str, ChangelogDetails> = HashMap::new();
    if lists_lazy_details(raw) {
        for (product, payload) in &files.details {
            let parsed: ChangelogDetails = serde_json::from_str(payload).map_err(malformed)?;
            details_by_product.insert(product.as_str(), parsed);
        }
    }
    let doc = parse_page(raw)?;
    let mut result = Vec::new();
    let mut budget = crate::client::MAX_RESPONSE_BYTES * 2;
    for row in doc.select(&entry) {
        let Some(heading) = row
            .select(&title)
            .next()
            .or_else(|| version.as_ref().and_then(|sel| row.select(sel).next()))
        else {
            continue;
        };
        let Some(content) = row.select(&body).next() else {
            continue;
        };
        let find = |value: &Option<Selector>| value.as_ref().and_then(|sel| row.select(sel).next());
        let mut title = clean_scraped_title(text(heading));
        let (date, time_known) = find(&time)
            .map(|item| publication(item, now, None))
            .unwrap_or_default();
        let anchor = row.attr("id");
        let href = find(&link).unwrap_or(row).attr("href");
        let url = href
            .map(String::from)
            .or_else(|| anchor.map(|value| format!("#{value}")))
            .unwrap_or_default();
        let mut version = find(&version).map(text);
        // Multi-stream changelogs use stream-vVERSION anchors, with a bare
        // vVERSION for the terminal client. Keep the publisher headline.
        let mut stream_version = None;
        let stream = heading
            .attr("data-track")
            .filter(|track| track.ends_with(".release-anchor"));
        if stream.is_some()
            && let Some(anchor) = anchor
        {
            let (label, number) = anchor
                .split_once("-v")
                .unwrap_or(("terminal", anchor.trim_start_matches('v')));
            let label = match label {
                "ios" => "iOS".to_owned(),
                _ => {
                    let mut chars = label.chars();
                    chars
                        .next()
                        .map(|c| format!("{}{rest}", c.to_ascii_uppercase(), rest = chars.as_str()))
                        .unwrap_or_default()
                }
            };
            stream_version = Some(format!("{label} {number}"));
            if let Some(headline) = heading.next_siblings().find_map(ElementRef::wrap) {
                let subtitle = text(headline);
                if subtitle.contains(' ') {
                    title = subtitle;
                } else {
                    title.push(' ');
                    title.push_str(&subtitle);
                }
            }
        }
        if !legacy_versions.is_empty()
            && version
                .as_deref()
                .is_none_or(|value| !version_re.is_match(value))
        {
            let fragment =
                anchor.or_else(|| href.and_then(|value| value.rsplit_once('#').map(|(_, f)| f)));
            if let Some(mapped) = fragment.and_then(|key| legacy_versions.get(key)) {
                version = Some(mapped.clone());
            }
        }
        let id = anchor
            .or(href)
            .map(String::from)
            .or_else(|| {
                version
                    .as_ref()
                    .filter(|value| !value.is_empty())
                    .map(|value| digest(format!("version:{value}")))
            })
            .unwrap_or_else(|| digest(format!("{date:?}:{title}")));
        let lazy_sel = (!details_by_product.is_empty()).then_some(&lazy_sel);
        let rewrites = if stream.is_some() {
            Rewrites::find(content, &stream_normalize, None, lazy_sel)
        } else {
            Rewrites::find(content, &normalize_sel, Some(&download_sel), lazy_sel)
        };
        let body = if stream.is_some() || !rewrites.is_empty() {
            let mut normalized = String::new();
            render_normalized_html(
                content,
                &rewrites,
                &details_by_product,
                0,
                budget,
                &mut normalized,
            );
            normalized
        } else {
            content.inner_html()
        };
        let entry = Entry {
            id,
            url,
            title,
            body,
            date,
            time_known,
            version,
            stream_version,
            tag: find(&tag).map(text),
            prerelease: false,
        };
        reserve(&entry, &mut budget)?;
        result.push(entry);
    }
    if raw.contains(".show-older") && !legacy_versions.is_empty() {
        let mut seen: BTreeSet<_> = result.iter().map(|row| row.id.clone()).collect();
        for day in archive_days(&doc, &result)? {
            let Some(date) = super::date(&day.date) else {
                continue;
            };
            if day.date != day.anchor || day.items.is_empty() || !seen.insert(day.anchor.clone()) {
                continue;
            }
            let body = day.body();
            let entry = Entry {
                body,
                date: Some(date),
                time_known: false,
                version: legacy_versions.get(&day.anchor).cloned(),
                url: format!("#{}", day.anchor),
                id: day.anchor,
                title: day.title,
                stream_version: None,
                tag: None,
                prerelease: false,
            };
            reserve(&entry, &mut budget)?;
            result.push(entry);
        }
    }
    Ok(result)
}

/// Entries as the feed lists them, before posts of one day are combined.
pub(super) fn posts(source: &Source, raw: &str) -> Result<Vec<Entry>> {
    let feed = feed_rs::parser::Builder::new()
        .id_generator(|links, title, _| {
            links
                .first()
                .map(|link| link.href.clone())
                .unwrap_or_else(|| digest(title.as_ref().map_or("", |item| item.content.as_str())))
        })
        .build()
        .parse(raw.as_bytes())
        .map_err(malformed)?;
    // RSS requires a clock in pubDate. Some publishers pad every day with midnight.
    // A single timestamp (or a mixed feed) is insufficient evidence of padding.
    let mut dates = feed
        .entries
        .iter()
        .filter_map(|e| e.published.as_ref().or(e.updated.as_ref()))
        .map(|d| d.timestamp());
    let day_only = dates.next().is_some_and(|first| {
        let midnight =
            |ts: Timestamp| ts.as_second().rem_euclid(86400) == 0 && ts.subsec_nanosecond() == 0;
        midnight(first) && dates.clone().any(|d| d != first) && dates.all(midnight)
    });
    // Some feeds cut every plain-text summary at the same character limit,
    // even mid-word. Require repeated evidence before marking an excerpt.
    let mut lengths = HashMap::new();
    for entry in &feed.entries {
        if entry.content.is_none()
            && let Some(summary) = &entry.summary
            && !summary.content.contains('<')
        {
            *lengths.entry(summary.content.chars().count()).or_insert(0) += 1;
        }
    }
    let cutoff = lengths.into_iter().find_map(|(len, count)| {
        (len >= 200 && count >= 3 && count * 2 > feed.entries.len()).then_some(len)
    });
    let posts = feed.entries.into_iter().map(|entry| {
        let tag = source
            .product_filter
            .as_ref()
            .and_then(|filter| filter.feed_category.as_deref())
            .and_then(|name| {
                entry
                    .categories
                    .iter()
                    .find(|content| content.term.eq_ignore_ascii_case(name))
            })
            .map(|content| content.term.clone());
        let url = entry
            .links
            .first()
            .map(|link| link.href.clone())
            .unwrap_or_default();
        // A date-only headline names the release day. RSS publication can lag
        // behind by several days and even reverse adjacent daily entries.
        let release_day = entry.title.as_ref().and_then(|title| {
            let label = title.content.trim();
            label.contains(',').then(|| super::date(label)).flatten()
        });
        let date = entry
            .published
            .or(entry.updated)
            .map(|value| value.timestamp());
        let body = entry
            .content
            .and_then(|content| content.body)
            .unwrap_or_else(|| {
                let mut text = entry.summary.map(|value| value.content).unwrap_or_default();
                // Entity decoding and whitespace normalization can shift the boundary.
                if let Some(limit) = cutoff
                    && !text.contains('<')
                    && text.chars().count().abs_diff(limit) <= limit / 10
                    && !text.ends_with(['.', '!', '?', '…', '。', '！', '？'])
                    && diffwire_core::https_url(&url).is_ok()
                {
                    text.push_str(&format!(
                        r#"… <a href="{}">Read more</a>"#,
                        ammonia::clean_text(&url)
                    ));
                }
                text
            });
        Entry {
            id: entry.id,
            title: entry
                .title
                .map(|item| item.content)
                .unwrap_or_else(|| source.name.clone()),
            date: release_day.or(date),
            time_known: release_day.is_none() && date.is_some() && !day_only,
            url,
            tag,
            stream_version: None,
            version: None,
            body,
            prerelease: false,
        }
    });
    Ok(posts.collect())
}

/// `dropped` holds the posts of a day that the feed no longer lists.
pub(super) fn feed(
    source: &Source,
    raw: &str,
    dropped: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<Entry>> {
    let mut entries = posts(source, raw)?;
    if super::daily::groups(source) {
        entries = super::daily::group(entries, dropped);
    }
    for entry in &mut entries {
        if entry.body.contains("<video")
            && let Some(mut doc) = parse_fragment(&entry.body)
            && super::articles::link_videos(&mut doc).is_some()
        {
            entry.body = doc.root_element().inner_html();
        }
        if let Some(bulletin) = source
            .product_filter
            .as_ref()
            .and_then(|filter| filter.security_bulletin.as_ref())
            && entry.body.contains(&bulletin.heading)
            && let Some(body) = security_bulletin(&entry.body, bulletin)?
        {
            entry.body = body;
        }
    }
    Ok(entries)
}

/// A bulletin packs the vulnerability list into a single paragraph separated by breaks.
/// Rebuild the list without reward placeholders, keeping issue links and attribution.
/// Returns nothing without such a list, or when it would be too long for a note.
fn security_bulletin(raw: &str, config: &SecurityBulletin) -> Result<Option<String>> {
    let Some(doc) = parse_fragment(raw) else {
        return Ok(None);
    };
    let heading = selector("h1,h2,h3,h4")?;
    let issue = selector("a[href]")?;
    let mut out = String::new();
    let mut security = false;
    let blocks = selector("h1,h2,h3,h4,p,li,div")?;
    // A `div` is only a block of its own if there is none inside it.
    let mut holders = HashSet::new();
    for block in doc.select(&blocks) {
        for_each_ancestor(block, doc.root_element(), |outer| {
            holders.insert(outer.id())
        });
    }
    for block in doc.select(&blocks) {
        if block.value().name() == "div" && holders.contains(&block.id()) {
            continue;
        }
        let label = text(block);
        let label = label.trim();
        if label.is_empty() {
            continue;
        }
        if heading.matches(&block) && label == config.heading {
            security = true;
            out.push_str("<h2>Security</h2>");
        } else if security && starts_with_any(label, &config.stop_prefixes) {
            break;
        } else if security && starts_with_any(label, &config.skip_prefixes) {
            continue;
        } else if security && label.starts_with('[') && label.contains("CVE-") {
            out.push_str("<ul>");
            for line in block.inner_html().split("<br>") {
                let Some(row) = parse_fragment(line) else {
                    return Ok(None);
                };
                let value = row.root_element().text().collect::<String>();
                if value.trim().is_empty() {
                    continue;
                }
                out.push_str("<li>");
                if let Some((_, detail)) = value.split_once("] ")
                    && detail.contains("CVE-")
                    && let Some(link) = row.select(&issue).next()
                {
                    out.push_str(&escape_html_text(detail));
                    out.push_str(" (");
                    if let Some(reward) = value
                        .trim()
                        .strip_prefix("[$")
                        .and_then(|v| v.split_once(']'))
                        .map(|(n, _)| n)
                        && reward.starts_with(|c: char| c.is_ascii_digit())
                    {
                        out.push('$');
                        out.push_str(&escape_html_text(reward));
                        out.push_str(" · ");
                    }
                    out.push_str(&link.html());
                    out.push(')');
                } else {
                    out.push_str(line);
                }
                out.push_str("</li>");
            }
            out.push_str("</ul>");
        } else {
            out.push_str(&block.html());
        }
        // Blocks can lie inside one another, and each repeats what it holds.
        if out.len() > MAX_NOTE_BYTES {
            return Ok(None);
        }
    }
    Ok(security.then_some(out))
}

#[test]
fn repeated_details_stop_at_the_limit() {
    let lazy = "<details data-details-lazy=true data-product=p data-version=v data-item-title=t></details>";
    let doc = Html::parse_fragment(&lazy.repeat(1_000));
    let sections = HashMap::from([("t".to_owned(), vec!["x".repeat(100_000)])]);
    let releases = HashMap::from([("v".to_owned(), sections)]);
    let details = HashMap::from([("p", ChangelogDetails { releases })]);
    let (lazy, normalize) = (selector("details").unwrap(), selector("button").unwrap());
    let rewrites = Rewrites::find(doc.root_element(), &normalize, None, Some(&lazy));
    let mut out = String::new();
    render_normalized_html(
        doc.root_element(),
        &rewrites,
        &details,
        0,
        1_000_000,
        &mut out,
    );
    assert!((1_000_000..1_200_000).contains(&out.len()), "{}", out.len());
}
