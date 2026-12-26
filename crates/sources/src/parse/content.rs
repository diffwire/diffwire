use super::MAX_NOTE_BYTES;
use crate::{Result, malformed};
use ammonia::{Builder, UrlRelative};
use diffwire_core::{Adapter, https_url};
use markup5ever_rcdom::NodeData;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
use regex::Regex;
use std::{
    borrow::Cow,
    collections::HashMap,
    ops::Range,
    rc::Rc,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
};
use url::Url;

type Pattern = LazyLock<std::result::Result<Regex, regex::Error>>;

/// Conversion recurses once per level, so deeper markup would overflow the stack.
pub const MAX_DEPTH: usize = 128;
/// Parsing time grows with the square of the nesting. Markup beyond this keeps its words, where
/// the worker's deadline would lose the whole response.
const MAX_OPEN_TAGS: usize = 5_000;
/// Conversion pads every cell to its column's widest, so one long cell multiplies by the rows.
const MAX_TABLE_BYTES: usize = 4 * 1024 * 1024;
/// The longest address to keep. Every relative link in a note repeats its base.
pub const MAX_URL_BYTES: usize = 8 * 1024;

/// How many words a note keeps that is too long to convert. Escaping can make them four times
/// as long.
const MAX_WORDS_BYTES: usize = MAX_NOTE_BYTES / 4;

/// What a note can still take of something. Shared, as the converters may use threads.
struct Allowance(AtomicUsize);

impl Allowance {
    /// Reserve `bytes`, or nothing when fewer are left.
    fn take(&self, bytes: usize) -> bool {
        let take = |left: usize| left.checked_sub(bytes);
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, take)
            .is_ok()
    }
}

/// Resolve a link, unless it or its base is too long to repeat.
pub fn link(base: &Url, href: &str) -> Option<Url> {
    if base.as_str().len().max(href.len()) > MAX_URL_BYTES {
        return None;
    }
    let url = base.join(href).ok()?;
    https_url(url.as_str())
        .ok()
        .filter(|url| url.as_str().len() <= MAX_URL_BYTES)
}

fn language_class(classes: &str) -> Option<&str> {
    let mut candidates = classes
        .split_ascii_whitespace()
        .filter(|c| c.starts_with("language-"));
    let class = candidates.next()?;
    let token = class.strip_prefix("language-")?;
    (candidates.next().is_none()
        && (1..=32).contains(&token.len())
        && token.starts_with(|c: char| c.is_ascii_alphanumeric())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+#_-".contains(&b)))
    .then_some(class)
}

// Mixed HTML feeds can include Markdown emphasis in individual text nodes.
// Only materialize paired spans as fixed elements, never parse their contents as HTML.
fn feed_emphasis(safe: &str) -> Cow<'_, str> {
    use ego_tree::iter::Edge;
    use scraper::{Html, Node, node::Text};
    if !safe.contains('*') && !safe.contains("__") {
        return Cow::Borrowed(safe);
    }
    let Some(mut doc) = parse_fragment(safe) else {
        return Cow::Borrowed(safe);
    };
    let templates = Html::parse_fragment("<strong></strong><em></em>");
    let keeps_marks = |node: &Node| {
        node.as_element()
            .is_some_and(|e| matches!(e.name(), "a" | "pre" | "code" | "strong" | "em"))
    };
    let mut nodes = Vec::new();
    // How many of those elements are open, to not look through the ancestors of every text.
    let mut keeping = 0_usize;
    for edge in doc.tree.root().traverse() {
        match edge {
            Edge::Open(node) if keeps_marks(node.value()) => keeping += 1,
            Edge::Close(node) if keeps_marks(node.value()) => keeping -= 1,
            Edge::Open(node) if keeping == 0 => {
                if let Some(text) = node.value().as_text()
                    && (text.contains('*') || text.contains("__"))
                {
                    nodes.push((node.id(), text.to_string()));
                }
            }
            _ => {}
        }
    }
    let literal = |s: &str| Node::Text(Text { text: s.into() });
    for (id, text) in nodes {
        let Some(mut node) = doc.tree.get_mut(id) else {
            continue;
        };
        let mut start = 0;
        for (event, range) in Parser::new(&text).into_offset_iter() {
            let (tag, width) = match event {
                Event::Start(Tag::Strong) => ("strong", 2),
                Event::Start(Tag::Emphasis) => ("em", 1),
                _ => continue,
            };
            if range.start < start || range.len() <= width * 2 {
                continue;
            }
            let Some(template) = templates
                .root_element()
                .child_elements()
                .find(|e| e.value().name() == tag)
            else {
                continue;
            };
            node.insert_before(literal(&text[start..range.start]));
            node.insert_before(Node::Element(template.value().clone()))
                .append(literal(&text[range.start + width..range.end - width]));
            start = range.end;
        }
        if start > 0 {
            *node.value() = literal(&text[start..]);
        }
    }
    Cow::Owned(doc.root_element().inner_html())
}

/// Elements whose content the HTML parser reads as raw text until their closing tag.
static RAW_TEXT_TAG: Pattern = LazyLock::new(|| {
    Regex::new(
        r"(?i)<(title|textarea|style|xmp|iframe|noembed|noframes|script|plaintext)([\s/>]|$)",
    )
});

/// Where each element is last closed by raw markup, which leaves out code that shows a tag.
type Closings = HashMap<String, usize>;

fn closings(raw: &str) -> Closings {
    let mut last = Closings::new();
    for (event, range) in markdown(raw).into_offset_iter() {
        if let Event::Html(markup) | Event::InlineHtml(markup) = event {
            for tail in markup.split("</").skip(1) {
                if let Some(name) = tail.split(['>', ' ', '\n']).next() {
                    last.insert(name.to_ascii_lowercase(), range.end);
                }
            }
        }
    }
    last
}

fn markdown(raw: &str) -> Parser<'_> {
    Parser::new_ext(raw, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH)
}

/// Show an unclosed raw-text tag literally, as GitHub does, so it cannot swallow what follows.
fn escape_unclosed_raw_text(markup: &str, closed: impl Fn(&str) -> bool) -> Option<String> {
    let escaped = RAW_TEXT_TAG
        .as_ref()
        .ok()?
        .replace_all(markup, |tag: &regex::Captures<'_>| {
            if closed(&tag[1].to_ascii_lowercase()) {
                tag[0].to_owned()
            } else {
                format!("&lt;{}{}", &tag[1], &tag[2])
            }
        });
    match escaped {
        Cow::Owned(text) => Some(text),
        Cow::Borrowed(_) => None,
    }
}

/// Estimate from the tags alone whether markup is nested too deeply to parse.
pub fn too_nested_to_parse(html: &str) -> bool {
    static TAG: Pattern = LazyLock::new(|| {
        // Comments and quoted attributes can hold text that only looks like tags.
        Regex::new(
            r#"(?s)<!--.*?(?:-->|\z)|<(/?)([A-Za-z][A-Za-z0-9-]*)(?:=\s*"[^"]*(?:"|\z)|=\s*'[^']*(?:'|\z)|[^>])*?(?:>|\z)"#,
        )
    });
    let Ok(tag) = TAG.as_ref() else {
        return false;
    };
    let mut open: HashMap<String, usize> = HashMap::new();
    let mut total = 0_usize;
    for found in tag.captures_iter(html) {
        let Some(name) = found.get(2) else {
            continue;
        };
        let name = name.as_str().to_ascii_lowercase();
        let closes = !found[1].is_empty();
        let inside = |name: &str| open.get(name).is_some_and(|&count| count > 0);
        let in_svg = inside("svg");
        // A script's text is not markup, and only SVG has self-closing tags.
        if (inside("script") && !in_svg && !(closes && name == "script"))
            || (in_svg && found[0].ends_with("/>"))
        {
            continue;
        }
        if !closes {
            // These have no end tag, or one that publishers may leave out.
            if matches!(
                name.as_str(),
                "area"
                    | "base"
                    | "br"
                    | "col"
                    | "embed"
                    | "hr"
                    | "img"
                    | "input"
                    | "link"
                    | "meta"
                    | "source"
                    | "track"
                    | "wbr"
                    | "p"
                    | "li"
                    | "dt"
                    | "dd"
                    | "tr"
                    | "td"
                    | "th"
                    | "thead"
                    | "tbody"
                    | "tfoot"
                    | "option"
            ) {
                continue;
            }
            *open.entry(name).or_default() += 1;
            total += 1;
            if total > MAX_OPEN_TAGS {
                return true;
            }
        } else if let Some(count) = open.get_mut(&name).filter(|count| **count > 0) {
            *count -= 1;
            total -= 1;
        }
    }
    false
}

/// Parse a whole publisher page.
pub fn parse_page(raw: &str) -> Result<scraper::Html> {
    if too_nested_to_parse(raw) {
        return Err(malformed("page is nested too deeply"));
    }
    Ok(scraper::Html::parse_document(raw))
}

/// Parse part of a page or feed, unless it is nested too deeply.
pub fn parse_fragment(raw: &str) -> Option<scraper::Html> {
    (!too_nested_to_parse(raw)).then(|| scraper::Html::parse_fragment(raw))
}

fn exceeds_depth(root: &Rc<htmd::Node>) -> bool {
    let mut pending = vec![(root.clone(), 0)];
    while let Some((node, depth)) = pending.pop() {
        if depth > MAX_DEPTH {
            return true;
        }
        pending.extend(
            node.children
                .borrow()
                .iter()
                .map(|child| (child.clone(), depth + 1)),
        );
    }
    false
}

/// The text of a table with a space between cells, for one that is too wide to convert.
fn table_words(node: &Rc<htmd::Node>) -> String {
    let mut words = String::new();
    let mut pending = vec![node.clone()];
    while let Some(node) = pending.pop() {
        if let NodeData::Text { contents } = &node.data {
            words.push_str(&contents.borrow());
        } else {
            words.push(' ');
        }
        pending.extend(node.children.borrow().iter().rev().cloned());
    }
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Roughly how long a node's Markdown is. Lists and quotes indent every line inside them.
fn markdown_width(node: &Rc<htmd::Node>, indent: usize) -> usize {
    const INDENT: usize = 8;
    let (own, indent) = match &node.data {
        NodeData::Text { contents } => {
            let text = contents.borrow();
            (text.len() + text.matches('\n').count() * indent, indent)
        }
        NodeData::Element { name, attrs, .. } => {
            let nested = matches!(name.local.as_ref(), "li" | "blockquote");
            let indent = indent + if nested { INDENT } else { 0 };
            let attrs: usize = attrs
                .borrow()
                .iter()
                .filter(|attr| matches!(attr.name.local.as_ref(), "href" | "src" | "alt" | "title"))
                .map(|attr| attr.value.len())
                .sum();
            (attrs + indent, indent)
        }
        _ => (0, indent),
    };
    let children = node.children.borrow();
    own + children
        .iter()
        .map(|child| markdown_width(child, indent))
        .sum::<usize>()
}

/// The shape of a table's own rows, not those of tables inside its cells.
#[derive(Default)]
struct TableShape {
    widths: Vec<usize>,
    rows: usize,
    has_header: bool,
}

impl TableShape {
    fn measure(&mut self, node: &Rc<htmd::Node>) {
        for child in node.children.borrow().iter() {
            let NodeData::Element { name, .. } = &child.data else {
                continue;
            };
            self.has_header |= name.local.as_ref() == "thead";
            if name.local.as_ref() != "tr" {
                self.measure(child);
                continue;
            }
            self.rows += 1;
            let cells = child.children.borrow();
            let cells = cells.iter().filter_map(|cell| match &cell.data {
                NodeData::Element { name, .. } => Some((name.local.as_ref(), cell)),
                _ => None,
            });
            for (column, (name, cell)) in cells.enumerate() {
                self.has_header |= name == "th";
                let width = markdown_width(cell, 0) + 3;
                match self.widths.get_mut(column) {
                    Some(widest) => *widest = width.max(*widest),
                    None => self.widths.push(width),
                }
            }
        }
    }

    /// The size of the Markdown table. Every cell is padded to the widest in its column.
    /// Without a header, the converter writes the cells as text instead.
    fn padded_size(&self) -> usize {
        if !self.has_header {
            return 0;
        }
        let row = self.widths.iter().sum::<usize>();
        row.saturating_mul(self.rows + 1)
    }
}

fn tag_name(node: &htmd::Node) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.as_ref()),
        _ => None,
    }
}

/// A copy of an element under another name, holding these children instead of its own.
fn element_like(model: &htmd::Node, tag: &str, children: Vec<Rc<htmd::Node>>) -> Rc<htmd::Node> {
    let mut data = model.data.clone();
    if let NodeData::Element { name, .. } = &mut data {
        name.local = tag.into();
    }
    let element = htmd::Node::new(data);
    for child in &children {
        child.parent.set(Some(Rc::downgrade(&element)));
    }
    element.children.replace(children);
    element
}

/// Give a table that has heading cells one header row, with only plain cells below it.
/// The converter reads no other shape: it drops a heading at the start of a row, and the
/// row's other cells move into the wrong columns.
fn separate_headers(table: &Rc<htmd::Node>) {
    let mut rows = Vec::new();
    let mut rest = Vec::new();
    let mut first_is_header = false;
    let mut has_headings = false;
    for part in table.children.borrow().iter() {
        let part_name = tag_name(part);
        if !matches!(part_name, Some("thead" | "tbody" | "tfoot")) {
            rest.push(part.clone());
            continue;
        }
        for row in part.children.borrow().iter() {
            let cells = row.children.borrow();
            let cells = cells.iter().filter(|cell| tag_name(cell).is_some());
            let Some(first) = cells.clone().next() else {
                continue;
            };
            let in_head = part_name == Some("thead");
            has_headings |= in_head || cells.clone().any(|cell| tag_name(cell) == Some("th"));
            if rows.is_empty() {
                // The corner above a column of headings is often an empty plain cell.
                let corner = tag_name(first) == Some("td") && table_words(first).is_empty();
                first_is_header = in_head
                    || cells
                        .skip(usize::from(corner))
                        .all(|cell| tag_name(cell) == Some("th"));
            }
            rows.push(row.clone());
        }
    }
    let Some(first) = rows.first().cloned().filter(|_| has_headings) else {
        return;
    };
    let rename = |row: &Rc<htmd::Node>, tag: &str| {
        let cells = row.children.take();
        let cells = cells.iter().filter(|cell| tag_name(cell).is_some());
        let cells = cells.map(|cell| element_like(cell, tag, cell.children.take()));
        element_like(row, "tr", cells.collect())
    };
    // Markdown has no table without a header, so one that has none gets an empty one.
    let header = if first_is_header {
        rename(&rows.remove(0), "th")
    } else {
        element_like(&first, "tr", vec![element_like(&first, "th", Vec::new())])
    };
    let body = rows.iter().map(|row| rename(row, "td")).collect();
    rest.push(element_like(&first, "thead", vec![header]));
    rest.push(element_like(&first, "tbody", body));
    for part in &rest {
        part.parent.set(Some(Rc::downgrade(table)));
    }
    table.children.replace(rest);
}

/// Undo Markdown escapes inside bare URLs, which readers link exactly as written.
fn unescape_bare_urls(md: &str) -> Cow<'_, str> {
    rewrite_bare_urls(md, "\\", |url| {
        url.replace(r"\_", "_")
            .replace(r"\*", "*")
            .replace(r"\~", "~")
    })
}

/// Rewrite the URLs in Markdown text that contain any of `marks`, leaving links and code alone.
fn rewrite_bare_urls<'a>(
    md: &'a str,
    marks: &str,
    rewrite: impl Fn(&str) -> String,
) -> Cow<'a, str> {
    static BARE_URL: Pattern = LazyLock::new(|| Regex::new(r#"https://[^\s<>()\[\]`"|]+"#));
    let Ok(bare) = BARE_URL.as_ref() else {
        return md.into();
    };
    // An escaped URL is only rewritten when undoing the escapes.
    let applies =
        |url: &str| url.contains(|ch| marks.contains(ch)) && (marks == "\\" || !url.contains('\\'));
    if !bare.find_iter(md).any(|url| applies(url.as_str())) {
        return md.into();
    }
    let literal: Vec<Range<usize>> = markdown(md)
        .into_offset_iter()
        .filter(|(event, _)| {
            matches!(
                event,
                Event::Code(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::Start(Tag::CodeBlock(_) | Tag::Link { .. } | Tag::Image { .. })
            )
        })
        .map(|(_, range)| range)
        .collect();
    let mut out = String::with_capacity(md.len());
    let (mut copied, mut next) = (0, 0);
    for url in bare.find_iter(md).filter(|url| applies(url.as_str())) {
        while literal
            .get(next)
            .is_some_and(|range| range.end <= url.start())
        {
            next += 1;
        }
        if literal
            .get(next)
            .is_some_and(|range| range.contains(&url.start()))
        {
            continue;
        }
        out.push_str(&md[copied..url.start()]);
        out.push_str(&rewrite(url.as_str()));
        copied = url.end();
    }
    out.push_str(&md[copied..]);
    out.into()
}

pub fn literal_markdown(plain: &str) -> String {
    plain
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace('<', "&lt;")
}

/// Escape what could end an image's description or start markup in it.
fn escape_description(words: &str) -> String {
    let mut escaped = String::with_capacity(words.len());
    for ch in words.chars() {
        if r"\[]`<".contains(ch) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// Keep the words of markup that is too deep or too long to convert, as Markdown and plain text.
/// Only the first ones, if even those are too long.
pub fn words_only(html: &str) -> (String, String) {
    static TAG: Pattern = LazyLock::new(|| Regex::new(r"<[^<>]*>"));
    let mut text = PlainText::default();
    match TAG.as_ref() {
        Ok(tag) => text.push(&tag.replace_all(html, " ")),
        Err(_) => text.push(html),
    }
    let mut plain = text
        .finish()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");
    if plain.len() > MAX_WORDS_BYTES {
        plain.truncate(plain.floor_char_boundary(MAX_WORDS_BYTES));
        plain.push('…');
    }
    (literal_markdown(&plain), plain)
}

fn inline_example(tag: &str, closed: impl Fn(&str) -> bool) -> bool {
    let Some(inner) = tag.strip_prefix('<').and_then(|s| s.strip_suffix('>')) else {
        return false;
    };
    if !inner
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b' '))
    {
        return false;
    }
    let Some(name) = inner.split_ascii_whitespace().next() else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    !matches!(
        name.as_str(),
        "br" | "hr" | "img" | "wbr" | "input" | "source" | "meta" | "link"
    ) && !closed(&name)
}

/// Convert a note to Markdown and plain text. Links past `MAX_NOTE_BYTES` keep only their text,
/// and a note that is longer than that keeps only its words.
pub fn clean(raw: &str, adapter: Adapter, base: &Url) -> Result<(String, String)> {
    let mut rendered = String::new();
    let input = if !matches!(adapter, Adapter::HtmlScraper | Adapter::RssAtom) {
        // A PR title can mention a literal <script> or <flag>. An unmatched
        // raw-text element would consume the rest of the release during HTML
        // sanitization. Render standalone inline examples as escaped code.
        let raw = rewrite_bare_urls(raw, "_*~", |url| {
            // Emphasis such as `__init__` is not markup inside a URL, but marks at its end
            // close emphasis around it. Readers leave those out of the link too.
            let end = url
                .find("**")
                .or_else(|| url.find("~~"))
                .unwrap_or(url.len());
            let end = url[..end]
                .trim_end_matches(|ch| "_*~.,:;!?'".contains(ch))
                .len();
            let (url, after) = url.split_at(end);
            url.replace('_', r"\_")
                .replace('*', r"\*")
                .replace('~', r"\~")
                + after
        });
        let closings = closings(&raw);
        let events = markdown(&raw).into_offset_iter().map(|(event, range)| {
            let closed = |name: &str| closings.get(name).is_some_and(|&end| end > range.start);
            match event {
                Event::InlineHtml(tag) if inline_example(&tag, closed) => Event::Code(tag),
                Event::Html(markup) => match escape_unclosed_raw_text(&markup, closed) {
                    Some(escaped) => Event::Html(escaped.into()),
                    None => Event::Html(markup),
                },
                Event::InlineHtml(markup) => match escape_unclosed_raw_text(&markup, closed) {
                    Some(escaped) => Event::InlineHtml(escaped.into()),
                    None => Event::InlineHtml(markup),
                },
                other => other,
            }
        });
        html::push_html(&mut rendered, events);
        &rendered
    } else {
        raw
    };
    if too_nested_to_parse(input) {
        return Ok(words_only(input));
    }
    let root = base.clone();
    let attributes = Allowance(MAX_NOTE_BYTES.into());
    let safe = Builder::default()
        .url_schemes(["https"].into())
        .url_relative(UrlRelative::RewriteWithBase(base.clone()))
        .add_tags(["button"])
        .add_tag_attributes("button", ["aria-controls"])
        .add_clean_content_tags(["iframe", "form", "object", "template"])
        .add_tag_attributes("pre", ["class"])
        .add_tag_attributes("code", ["class"])
        .attribute_filter(move |tag, name, value| {
            let value = match name {
                "class" if matches!(tag, "pre" | "code") => Cow::Borrowed(language_class(value)?),
                "href" | "src" | "cite" => Cow::Owned(link(&root, value)?.into()),
                _ => Cow::Borrowed(value),
            };
            // The parser repeats an unclosed tag in later blocks, so count every attribute.
            attributes.take(value.len()).then_some(value)
        })
        .clean(input)
        .to_string();
    let safe = if adapter != Adapter::RssAtom {
        Cow::Borrowed(safe.as_str())
    } else {
        feed_emphasis(&safe)
    };
    let tables = Allowance(MAX_TABLE_BYTES.into());
    // Keep the description of an image whose address was refused. The converter would drop it.
    let image = |handlers: &dyn htmd::element_handler::Handlers, element: htmd::Element| {
        let attr = |name: &str| {
            let found = element.attrs.iter().find(|a| a.name.local.as_ref() == name);
            found.map(|a| a.value.to_string())
        };
        if attr("src").is_some() {
            return handlers.fallback(element);
        }
        let alt = attr("alt")?;
        let words = alt.split_whitespace().collect::<Vec<_>>().join(" ");
        (!words.is_empty()).then(|| format!("![{}]()", escape_description(&words)).into())
    };
    // Preserve control labels in the original, with inert markers for tidy mode.
    let converter = htmd::HtmlToMarkdown::builder()
        .add_handler(vec!["img"], image)
        .add_handler(
            vec!["table"],
            move |handlers: &dyn htmd::element_handler::Handlers, element: htmd::Element| {
                separate_headers(element.node);
                let mut shape = TableShape::default();
                shape.measure(element.node);
                if tables.take(shape.padded_size()) {
                    return handlers.fallback(element);
                }
                let words = literal_markdown(&table_words(element.node));
                Some(format!("\n\n{words}\n\n").into())
            },
        )
        .add_handler(
            vec!["button"],
            |handlers: &dyn htmd::element_handler::Handlers, element: htmd::Element| {
                let label = handlers.walk_children(element.node).content;
                if element
                    .attrs
                    .iter()
                    .any(|a| a.name.local.as_ref() == "aria-controls")
                {
                    Some(format!("\n\n### {label}\n\n").into())
                } else {
                    Some(format!("<span data-control>{label}</span>").into())
                }
            },
        )
        .build();
    let tree = converter.html_to_tree(&safe).map_err(malformed)?;
    if exceeds_depth(&tree) {
        return Ok(words_only(&safe));
    }
    let md = converter.tree_to_markdown(&tree);
    if md.len() > MAX_NOTE_BYTES {
        return Ok(words_only(&safe));
    }
    let md = unescape_bare_urls(&md).into_owned();
    // HTML text can itself spell Markdown. Check the converted representation too.
    let mut text = PlainText::default();
    let mut unsafe_markup = false;
    for event in Parser::new(&md) {
        match event {
            Event::Text(part) | Event::Code(part) => text.push(&part),
            Event::SoftBreak | Event::HardBreak => text.separate(),
            Event::InlineHtml(tag) if matches!(tag.as_ref(), "<span data-control>" | "</span>") => {
            }
            Event::Html(_) | Event::InlineHtml(_) => unsafe_markup = true,
            // An image without an address only has a description to show.
            Event::Start(Tag::Image { dest_url, .. }) if dest_url.is_empty() => (),
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. })
                if https_url(&dest_url).is_err() =>
            {
                unsafe_markup = true
            }
            Event::Start(tag) if !is_inline(&tag) => text.separate(),
            Event::End(tag) if !is_inline_end(&tag) => text.separate(),
            Event::Rule => text.separate(),
            _ => (),
        }
    }
    let plain = text.finish();
    let md = if unsafe_markup {
        literal_markdown(&plain)
    } else {
        md
    };
    Ok((md, plain))
}

/// Plain text for previews and search: inline fragments join without spaces
/// ("(#65725)"), blocks and line breaks join with one, and bare commit-hash
/// text (a "[hash] -" prefix on changelog lines) and bare URLs are dropped.
#[derive(Default)]
struct PlainText(String);

impl PlainText {
    fn push(&mut self, part: &str) {
        self.0.push_str(part);
    }

    fn separate(&mut self) {
        self.0.push(' ');
    }

    fn finish(self) -> String {
        let mut words = Vec::new();
        let mut iter = self.0.split_whitespace().peekable();
        while let Some(word) = iter.next() {
            if is_commit_hash(word.trim_matches(['[', ']'])) {
                // Drop the whole "[hash] -" leader, not just the hash.
                iter.next_if_eq(&"-");
            } else if !word.starts_with("https://") {
                words.push(word);
            }
        }
        words.join(" ")
    }
}

fn is_commit_hash(word: &str) -> bool {
    (7..=40).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_hexdigit())
        && word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| matches!(b, b'a'..=b'f' | b'A'..=b'F'))
}

fn is_inline(tag: &Tag) -> bool {
    matches!(
        tag,
        Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
    )
}

fn is_inline_end(tag: &TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

#[test]
fn hostile_markup() {
    let base = https_url("https://example.org/news/").unwrap();
    let (md, text) = clean(
        r#"<div><script>steal()</script><style>hide</style><iframe>spy</iframe><form>post</form>
 <p onerror="oops"><b>Nested</b> text <a href="../ok">safe</a>
 <a href="javascript:go()">bad</a><img src="data:text/html,evil"><a href="http://bad">bad</a>
 <a href="https://u:p@example.org">secret</a></p></div>"#,
        Adapter::HtmlScraper,
        &base,
    )
    .unwrap();
    for bad in [
        "steal",
        "hide",
        "spy",
        "post",
        "oops",
        "javascript:",
        "data:",
        "http:",
        "u:p",
    ] {
        assert!(!md.contains(bad), "{md}")
    }
    assert!(md.contains("https://example.org/ok"));
    assert!(text.contains("Nested"));
    let (md, _) = clean(
        "[x](javascript:alert) <script>evil</script>",
        Adapter::GithubReleases,
        &base,
    )
    .unwrap();
    assert!(!md.contains("javascript:") && !md.contains("evil"));
}

#[test]
fn mixed_feed_formats_only_safe_language_and_paired_emphasis() {
    let base = https_url("https://example.org/").unwrap();
    let (md, _) = clean(
        r#"<p>Try **Multiplayer steering** and *more*.</p><a href="/ok">**literal**</a><code>**raw**</code>
    <pre><code class="highlight language-bash">echo hi</code></pre>
    <pre class="language-json"><code>{}</code></pre>
    <pre><code class="language-bad```">bad</code></pre>"#,
        Adapter::RssAtom,
        &base,
    ).unwrap();
    for part in [
        "**Multiplayer steering**",
        "*more*",
        "`**raw**`",
        "```bash",
        "```json",
        r"\*\*literal\*\*",
    ] {
        assert!(md.contains(part), "{part}: {md}");
    }
    assert!(!md.contains("```bad"));
    assert_eq!(language_class("language-rust language-js"), None);
}

#[test]
fn inline_tag_examples_preserve_following_changes() {
    let base = https_url("https://example.org/").unwrap();
    let (md, _) = clean("* keep the text after a <script> or <title> tag in comments\n* Strip --<flag>-file input\n* set <html lang> to the UI language\n* Last fix", Adapter::GithubReleases, &base).unwrap();
    for expected in [
        "`<script>`",
        "`<title>`",
        "`<flag>`",
        "`<html lang>`",
        "Last fix",
    ] {
        assert!(md.contains(expected), "{md}");
    }
}

#[test]
fn plain_text_joins_inline_fragments_and_skips_commit_hashes() {
    let base = https_url("https://example.org/").unwrap();
    let (_, plain) = clean(
        "## Fixes\n\n* Fix `Portals`, which broke ([#65725](https://github.com/o/r/pull/65725)).\n* [`e849f9ed85`](https://github.com/o/r/commit/e849f9ed85) - **doc**: add *Yuya* [#68280](https://github.com/o/r/pull/68280)\n* by @jo in https://github.com/o/r/pull/9\n\nNext paragraph",
        Adapter::GithubReleases,
        &base,
    )
    .unwrap();
    assert_eq!(
        plain,
        "Fixes Fix Portals, which broke (#65725). doc: add Yuya #68280 by @jo in Next paragraph"
    );
}

#[test]
fn plain_text_keeps_long_plain_numbers() {
    let base = https_url("https://example.org/").unwrap();
    let (_, plain) = clean(
        "Raise the token limit to 1000000 (build 20260101).",
        Adapter::GithubReleases,
        &base,
    )
    .unwrap();
    assert_eq!(plain, "Raise the token limit to 1000000 (build 20260101).");
}

#[test]
fn deeply_nested_markup_keeps_its_words() {
    let base = https_url("https://example.org/").unwrap();
    for levels in [200, 2_000, 200_000] {
        for (raw, adapter) in [
            (">".repeat(levels) + " deep [link", Adapter::GithubReleases),
            ("<div>".repeat(levels) + "deep [link", Adapter::RssAtom),
        ] {
            let (md, plain) = clean(&raw, adapter, &base).unwrap();
            assert_eq!(plain, "deep [link");
            assert_eq!(md, r"deep \[link");
        }
    }
    // Ordinary nesting still converts.
    let (md, _) = clean(
        &format!("{} quoted", ">".repeat(20)),
        Adapter::GithubReleases,
        &base,
    )
    .unwrap();
    assert!(md.starts_with("> >"), "{md}");
}

#[test]
fn a_table_that_padding_would_inflate_keeps_its_words() {
    let base = https_url("https://example.org/").unwrap();
    let raw = format!(
        "|a|b|\n|-|-|\n|{}|x|\n{}",
        "w".repeat(60_000),
        "|1|2|\n".repeat(10_000)
    );
    let (md, _) = clean(&raw, Adapter::GithubReleases, &base).unwrap();
    assert!(md.len() < 2 * raw.len(), "{}", md.len());
    let (md, _) = clean("|Flag|Use|\n|-|-|\n|a|b|", Adapter::GithubReleases, &base).unwrap();
    assert!(md.contains("| Flag | Use |"), "{md}");
}

#[test]
fn bare_urls_are_not_escaped() {
    let base = https_url("https://example.org/").unwrap();
    let (md, _) = clean(
        "**Full Changelog**: https://github.com/o/my_repo/compare/v_1...v_2\n\nsnake_case and `https://a.b/c\\_d` in [https://a.b/x_y](https://a.b/x_y)",
        Adapter::GithubReleases,
        &base,
    )
    .unwrap();
    assert!(
        md.contains("https://github.com/o/my_repo/compare/v_1...v_2"),
        "{md}"
    );
    assert!(md.contains(r"snake\_case"), "{md}");
    assert!(md.contains(r"`https://a.b/c\_d`"), "{md}");
    assert!(md.contains("](https://a.b/x_y)"), "{md}");
}

#[test]
fn an_unclosed_raw_tag_starting_a_bullet_keeps_the_rest_of_the_note() {
    let base = https_url("https://example.org/").unwrap();
    for tag in ["<script>", "<title>", "<style media=x>", "<iframe>"] {
        let (md, plain) = clean(
            &format!("- {tag} tags no longer run\n- Second fix\n\n## Later\n\nLast fix"),
            Adapter::GithubReleases,
            &base,
        )
        .unwrap();
        for part in [tag, "tags no longer run", "Second fix", "Last fix"] {
            assert!(plain.contains(part), "{tag}: {plain}");
        }
        assert!(md.contains("## Later"), "{md}");
    }
}

#[test]
fn icons_and_scripts_do_not_count_as_nesting() {
    let icons = r#"<svg><path d="M0"/><circle r="1" /></svg>"#.repeat(6_000);
    let script = format!("<script>{}</script>", "'<div>' + ".repeat(6_000));
    assert!(!too_nested_to_parse(&format!("{icons}{script}")));
    assert!(too_nested_to_parse(&"<div/>".repeat(6_000)));
}

#[test]
fn comments_attributes_and_scripts_cannot_hide_nesting() {
    for hidden in [r#"<div title="</div>">"#, "<div><!--</div>-->"] {
        assert!(too_nested_to_parse(&hidden.repeat(6_000)), "{hidden}");
    }
    let script = format!("<script><script></script>{}", "<div>".repeat(6_000));
    assert!(too_nested_to_parse(&script));
}

#[test]
fn only_the_inflating_table_loses_its_layout() {
    let base = https_url("https://example.org/").unwrap();
    let rows = "<tr><td>1</td><td>2</td></tr>";
    let table = |cell: &str, count: usize| {
        format!(
            "<table><tr><th>{cell}</th><th>x</th></tr>{}</table>",
            rows.repeat(count)
        )
    };
    let wide = format!(
        "<h2>Before</h2>{}<p><b>After</b></p>",
        table(&"w".repeat(60_000), 10_000)
    );
    let (md, plain) = clean(&wide, Adapter::RssAtom, &base).unwrap();
    assert!(md.starts_with("## Before") && md.ends_with("**After**"));
    assert!(md.len() < wide.len() && plain.contains("x 1 2 1 2"));
    // Neither a layout table nor long attributes make an ordinary table too wide.
    let long = format!(r#"<i class="{}">Name</i>"#, "c".repeat(20_000));
    let nested = format!(
        "<table><tr><td><h3>Inner</h3>{}</td></tr></table>{}",
        table("Name", 400),
        table(&long, 400)
    );
    let (md, _) = clean(&nested, Adapter::RssAtom, &base).unwrap();
    assert!(md.contains("### Inner") && md.contains("| 1      | 2 |"));
}

#[test]
fn tables_keep_the_headings_of_their_rows() {
    let base = https_url("https://example.org/").unwrap();
    let head = "<tr><td></td><th>x64</th><th>Arm</th></tr>";
    let row = "<tr><th>Windows</th><td>5 MB</td><td>6 MB</td></tr>";
    for (raw, expected) in [
        (
            format!("<table><thead>{head}</thead><tbody>{row}</tbody></table>"),
            vec!["||x64|Arm|", "|-|-|-|", "|Windows|5MB|6MB|"],
        ),
        (
            format!("<table>{head}{row}</table>"),
            vec!["||x64|Arm|", "|-|-|-|", "|Windows|5MB|6MB|"],
        ),
        (
            format!("<table>{row}<tr><th>Mac</th><td>7 MB</td><td></td></tr></table>"),
            vec!["||||", "|-|-|-|", "|Windows|5MB|6MB|", "|Mac|7MB||"],
        ),
        (
            "<table><thead><tr><th>Size</th></tr><tr><th>MB</th></tr></thead><tr><td>5</td></tr></table>"
                .into(),
            vec!["|Size|", "|-|", "|MB|", "|5|"],
        ),
    ] {
        let (md, _) = clean(&raw, Adapter::HtmlScraper, &base).unwrap();
        let mut lines: Vec<String> = md.lines().map(|line| line.replace(' ', "")).collect();
        lines[1] = lines[1].split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
        assert_eq!(lines, expected, "{md}");
    }
}

#[test]
fn a_closing_tag_shown_in_code_does_not_close_a_literal_one() {
    let base = https_url("https://example.org/").unwrap();
    let raw = "- <title> is now escaped\n- Support `</title>` in templates\n- Last fix";
    let (md, _) = clean(raw, Adapter::GithubReleases, &base).unwrap();
    assert_eq!(
        md.lines().filter(|line| line.starts_with('*')).count(),
        3,
        "{md}"
    );
    assert!(!md.contains("li>"), "{md}");
}

#[test]
fn emphasis_around_a_bare_url_still_closes() {
    let base = https_url("https://example.org/").unwrap();
    let url = "https://a.b/x_y/compare/v1...v2";
    for (raw, expected) in [
        (
            format!("**Full Changelog: {url}**"),
            format!("**Full Changelog: {url}**"),
        ),
        (format!("*See {url}*"), format!("*See {url}*")),
        (format!("_See {url}_"), format!("*See {url}*")),
        (format!("**{url}**: text"), format!("**{url}**: text")),
        (format!("**{url}:** text"), format!("**{url}:** text")),
        (format!("**日志：{url}**。"), format!("**日志：{url}**。")),
        (format!("**{url}**，后续"), format!("**{url}**，后续")),
    ] {
        let (md, _) = clean(&raw, Adapter::GithubReleases, &base).unwrap();
        assert_eq!(md, expected);
    }
}

#[test]
fn a_bare_url_ends_at_its_table_cell() {
    let base = https_url("https://example.org/").unwrap();
    let raw = "|Link|State|\n|-|-|\n|https://a.b/c|**Fixed**|";
    let (md, _) = clean(raw, Adapter::GithubReleases, &base).unwrap();
    assert!(md.contains("| **Fixed** |"), "{md}");
}

#[test]
fn nested_lists_count_towards_a_tables_width() {
    let base = https_url("https://example.org/").unwrap();
    let raw = format!(
        "<table><tr><th>{}{}</th></tr>{}</table>",
        "<ul><li>".repeat(50),
        "<li>a".repeat(1_000),
        "<tr><td>b</td></tr>".repeat(1_000)
    );
    let (md, _) = clean(&raw, Adapter::RssAtom, &base).unwrap();
    assert!(md.len() < raw.len(), "{}", md.len());
}

#[test]
fn emphasis_marks_inside_bare_urls_survive() {
    let base = https_url("https://example.org/").unwrap();
    let url = "https://github.com/o/r/blob/main/pkg/__init__.py";
    for raw in [
        format!("See {url} for __more__"),
        format!("- [code]({url}) and {url}"),
        format!("<a href=\"{url}\">code</a> {url}"),
    ] {
        let (md, _) = clean(&raw, Adapter::GithubReleases, &base).unwrap();
        assert!(md.contains(url) && !md.contains("**init**"), "{md}");
    }
}

#[test]
fn only_links_that_resolve_to_a_long_address_are_dropped() {
    let base = |length: usize| {
        let start = "https://example.org/";
        https_url(&format!("{start}{}/", "a".repeat(length - start.len() - 1))).unwrap()
    };
    let raw = r#"<p><a href="b">Relative</a> <a href="/c">Absolute</a> <img src="d" alt="e"></p>"#;
    let longest = base(MAX_URL_BYTES - 1);
    let (md, _) = clean(raw, Adapter::RssAtom, &longest).unwrap();
    assert!(md.contains(&format!("[Relative]({longest}b)")));
    assert!(md.contains(&format!("![e]({longest}d)")));
    for adapter in [Adapter::RssAtom, Adapter::GithubReleases] {
        let (md, _) = clean(raw, adapter, &base(MAX_URL_BYTES)).unwrap();
        assert_eq!(md, "Relative [Absolute](https://example.org/c) ![e]()");
    }
    assert!(link(&base(MAX_URL_BYTES + 1), "/c").is_none());
}

#[test]
fn repeated_links_and_attributes_stay_within_the_limit() {
    let base = https_url(&format!("https://example.org/{}/", "a".repeat(8_000))).unwrap();
    let title = "t".repeat(100_000);
    for (raw, adapter) in [
        ("<a href=b>c</a> ".repeat(20_000), Adapter::RssAtom),
        ("[c](b) ".repeat(20_000), Adapter::GithubReleases),
        // An unclosed tag is repeated, with its attributes, in every later paragraph.
        (
            format!("<p><a href=b title={title}>{}", "c<p>".repeat(2_000)),
            Adapter::HtmlScraper,
        ),
    ] {
        let (md, plain) = clean(&raw, adapter, &base).unwrap();
        assert!(md.len() <= MAX_NOTE_BYTES, "{}", md.len());
        assert_eq!(plain.matches('c').count(), raw.matches('c').count());
    }
}

#[test]
fn a_note_that_indenting_would_inflate_keeps_its_words() {
    let base = https_url("https://example.org/").unwrap();
    let raw = format!(
        "{}<pre>{}</pre>",
        "<ul><li>".repeat(40),
        "a\n".repeat(200_000)
    );
    let (md, plain) = clean(&raw, Adapter::RssAtom, &base).unwrap();
    assert!(md.len() <= raw.len(), "{}", md.len());
    assert_eq!(plain.matches('a').count(), 200_000);
}

#[test]
fn a_note_that_is_too_long_keeps_its_first_words() {
    let base = https_url("https://example.org/").unwrap();
    let raw = format!("<p>first {}</p>", "&lt;é ".repeat(MAX_NOTE_BYTES));
    let (md, plain) = clean(&raw, Adapter::RssAtom, &base).unwrap();
    assert!(plain.starts_with("first <é") && plain.ends_with('…'));
    assert!(md.len() <= MAX_NOTE_BYTES, "{}", md.len());
}
