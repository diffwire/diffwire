//! Combines the posts a publisher made on one day into a single organised note.

use crate::{Adapter, Release};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// One note per day, in the order the days first appear. Undated posts stay separate.
/// `page` is where the publisher lists every post.
pub fn daily_notes(posts: Vec<Release>, page: &str) -> Vec<Release> {
    let mut days: Vec<Vec<Release>> = Vec::new();
    let mut index = HashMap::new();
    for post in posts {
        if post.published_at_estimated {
            days.push(vec![post]);
            continue;
        }
        let next = days.len();
        let day = *index.entry(day_id(post.published_at.0)).or_insert(next);
        if day == next {
            days.push(Vec::new());
        }
        days[day].push(post);
    }
    days.into_iter()
        .filter_map(|posts| daily_note(posts, page))
        .collect()
}

/// The identity of a day's note.
pub fn day_id(date: jiff::Timestamp) -> String {
    date.strftime("%Y-%m-%d").to_string()
}

fn daily_note(mut posts: Vec<Release>, page: &str) -> Option<Release> {
    if posts.len() == 1 {
        let mut post = posts.pop()?;
        if !post.published_at_estimated {
            post.external_id = day_id(post.published_at.0);
            // The day can gain posts that this version does not describe.
            post.version = None;
        }
        return Some(post);
    }
    let (topics, others) = topics(&posts);
    let mut markdown = Vec::new();
    let mut ordered = Vec::new();
    for topic in topics {
        let (lead, rest) = topic.split_first()?;
        markdown.push(section("##", lead));
        markdown.extend(rest.iter().map(|post| section("###", post)));
        ordered.extend(topic);
    }
    if !ordered.is_empty() && !others.is_empty() {
        markdown.push("## Also announced".to_owned());
    }
    markdown.extend(others.iter().map(|post| section("###", post)));
    ordered.extend(others);
    let plain: Vec<_> = ordered
        .iter()
        .map(|post| format!("{}: {}", post.title, post.body_plain))
        .collect();
    let first = posts.first()?;
    Some(Release {
        external_id: day_id(first.published_at.0),
        title: first.published_at.0.strftime("%B %-d, %Y").to_string(),
        version: None,
        channel: Default::default(),
        published_time_known: false,
        url: page.to_owned(),
        body_markdown: markdown.join("\n\n"),
        body_plain: plain.join(" "),
        ..first.clone()
    })
}

/// Posts that name the same version, such as `Opus 5.6` and `Sonnet 5.6`, belong together. Each topic
/// starts with the post whose title says little else, which is the launch itself.
fn topics(posts: &[Release]) -> (Vec<Vec<&Release>>, Vec<&Release>) {
    let mut groups: Vec<(BTreeSet<&str>, Vec<usize>)> = Vec::new();
    for (index, post) in posts.iter().enumerate() {
        let mut versions: BTreeSet<_> = named_versions(&post.title).into_iter().collect();
        let mut members = vec![index];
        // A post can name two versions and so join groups that were apart until now.
        groups.retain(|(known, earlier)| {
            let related = !known.is_disjoint(&versions);
            if related {
                versions.extend(known.iter().copied());
                members.extend(earlier);
            }
            !related
        });
        members.sort_unstable();
        groups.push((versions, members));
    }
    let (mut topics, others): (Vec<_>, Vec<_>) = groups
        .into_iter()
        .map(|(_, members)| members)
        .partition(|members| members.len() > 1);
    topics.sort_by_key(|members| (std::cmp::Reverse(members.len()), members[0]));
    let topics = topics
        .into_iter()
        .map(|members| {
            let mut topic: Vec<_> = members.into_iter().map(|index| &posts[index]).collect();
            let extra_words = |post: &&Release| {
                let named = named_versions(&post.title).len();
                (post.title.split_whitespace().count()).saturating_sub(2 * named)
            };
            let lead = topic.iter().copied().min_by_key(extra_words);
            topic.sort_by_key(|post| lead.is_none_or(|lead| !std::ptr::eq(*post, lead)));
            topic
        })
        .collect::<Vec<_>>();
    let mut others: Vec<_> = others.into_iter().flatten().collect();
    others.sort_unstable();
    (topics, others.into_iter().map(|i| &posts[i]).collect())
}

/// Each version in a title that follows a name, as in `Opus 5.6`.
fn named_versions(title: &str) -> Vec<&str> {
    let words: Vec<_> = title
        .split_whitespace()
        .map(|word| word.trim_matches(|ch: char| !ch.is_alphanumeric()))
        .collect();
    words
        .windows(2)
        .filter(|pair| {
            let mut parts = pair[1].split('.');
            pair[0].starts_with(char::is_uppercase)
                && pair[1].contains('.')
                && parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|pair| pair[1])
        .collect()
}

/// A post under its linked title. Headings keep the posts in this order when tidied,
/// where bullets would be sorted by their wording.
fn section(level: &str, post: &Release) -> String {
    let mut title = String::with_capacity(post.title.len());
    for ch in post.title.chars() {
        if r"\[]*_`<".contains(ch) {
            title.push('\\');
        }
        title.push(ch);
    }
    format!("{level} [{title}]({})\n\n{}", post.url, post.body_markdown)
}

/// Whether a day's note has a bullet that its earlier text lacks. A bullet that was reworded,
/// moved or removed is a correction, not news. Each note is its title and text.
pub fn gains_bullet(adapter: Adapter, earlier: (&str, &str), now: (&str, &str)) -> bool {
    /// Percentage of the text that a reworded bullet keeps.
    const REWORDED: usize = 50;
    let known = bullets(adapter, earlier);
    // Pair the unchanged ones first, so a new bullet can only pass for one that is gone.
    let mut unchanged: HashMap<&Wording, usize> = HashMap::new();
    for bullet in &known {
        *unchanged.entry(bullet).or_default() += 1;
    }
    let mut unknown = bullets(adapter, now);
    unknown.retain(|bullet| match unchanged.get_mut(bullet) {
        Some(count) if *count > 0 => {
            *count -= 1;
            false
        }
        _ => true,
    });
    let mut gone = Vec::new();
    for bullet in &known {
        if let Some(count) = unchanged.get_mut(bullet)
            && *count > 0
        {
            *count -= 1;
            gone.push(bullet);
        }
    }
    if unknown.len() > gone.len() {
        return true;
    }
    if !Wording::comparable(gone.len(), &unknown) {
        // As many went as came, in a note too large to look closer.
        return false;
    }
    unknown.iter().any(|bullet| {
        let closest = gone
            .iter()
            .enumerate()
            .map(|(index, other)| (other.alikeness(bullet), index))
            .max();
        match closest {
            Some((alike, index)) if alike >= REWORDED => {
                gone.swap_remove(index);
                false
            }
            _ => true,
        }
    })
}

/// The words of a text and how often it has each, without the addresses of its links.
#[derive(PartialEq, Eq, Hash)]
pub struct Wording {
    words: BTreeMap<String, usize>,
    length: usize,
}

impl Wording {
    pub fn new(markdown: &str) -> Self {
        let mut wording = Self {
            words: BTreeMap::new(),
            length: 0,
        };
        for (index, part) in markdown.split("](").enumerate() {
            let shown = if index == 0 {
                part
            } else {
                part.split_once(')').map_or("", |(_, shown)| shown)
            };
            for run in shown.split(|ch: char| !ch.is_alphanumeric() && !is_name_mark(ch)) {
                // Chinese and Japanese don't put spaces between words.
                // A mark before a word is Markdown or a reference, such as `#12`.
                let mut rest = run.trim_start_matches(is_name_mark);
                while let Some(first) = rest.chars().next() {
                    let end = if is_unspaced(first) {
                        first.len_utf8()
                    } else {
                        rest.find(is_unspaced).unwrap_or(rest.len())
                    };
                    let (word, others) = rest.split_at(end);
                    wording.length += word.len();
                    *wording.words.entry(word.to_lowercase()).or_default() += word.len();
                    rest = others.trim_start_matches(is_name_mark);
                }
            }
        }
        wording
    }

    /// How much of two texts is the same words, in percent. Long words say more than short
    /// ones, and two texts without words say nothing.
    pub fn alikeness(&self, other: &Self) -> usize {
        let shared: usize = self
            .words
            .iter()
            .filter_map(|(word, length)| Some(*other.words.get(word)?.min(length)))
            .sum();
        (200 * shared)
            .checked_div(self.length + other.length)
            .unwrap_or(0)
    }

    /// Whether the texts can be two versions of one post. Words may be added or removed, or get
    /// another ending. Another word or number in place of one, such as the name of a platform,
    /// makes it a different post, however long the rest is.
    pub fn is_reworded(&self, other: &Self) -> bool {
        /// Percentage of its text that a reworded post keeps.
        const KEPT: usize = 85;
        /// Texts with more other endings than this are not nearly equal.
        const MAX_ENDINGS: usize = 5;
        if self.alikeness(other) < KEPT {
            return false;
        }
        let (mut fewer, mut more) = (self.words_beyond(other), other.words_beyond(self));
        if fewer.len() > more.len() {
            std::mem::swap(&mut fewer, &mut more);
        }
        let has_number = |words: &[&str]| words.iter().any(|w| w.contains(char::is_numeric));
        !has_number(&fewer)
            && !has_number(&more)
            && fewer.len() <= MAX_ENDINGS
            && fewer.iter().all(|word| {
                let form = more.iter().position(|other| differs_in_ending(word, other));
                form.map(|index| more.swap_remove(index)).is_some()
            })
    }

    /// The words that this text has more often than the other.
    fn words_beyond(&self, other: &Self) -> Vec<&str> {
        self.words
            .iter()
            .filter(|(word, length)| other.words.get(*word).is_none_or(|known| known < *length))
            .map(|(word, _)| word.as_str())
            .collect()
    }

    /// Whether comparing every one of `texts` with `others` more takes a moment at most, however
    /// large a publisher makes them.
    pub fn comparable(others: usize, texts: &[Self]) -> bool {
        const MAX_LOOKUPS: usize = 500_000;
        let words: usize = texts.iter().map(|text| text.words.len()).sum();
        // One pair is always worth it.
        (others <= 1 && texts.len() <= 1) || words.saturating_mul(others) <= MAX_LOOKUPS
    }
}

/// Whether one word is the other with a common ending, as in `image` and `images`. Any other
/// ending can make another name, as in `Mac` and `macOS`.
fn differs_in_ending(one: &str, other: &str) -> bool {
    let (stem, longer) = if one.len() < other.len() {
        (one, other)
    } else {
        (other, one)
    };
    // One letter is a name or an article: `C` and `CS`, `a` and `as`.
    stem.chars().nth(1).is_some()
        && longer.strip_prefix(stem).is_some_and(|ending| {
            matches!(ending, "s" | "es" | "ed" | "ing" | "ly")
                || (ending == "d" && stem.ends_with('e'))
        })
}

/// Whether a character belongs to the name it follows, as in `C++` and `C#`.
fn is_name_mark(ch: char) -> bool {
    matches!(ch, '+' | '#')
}

fn is_unspaced(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{3ffff}')
}

/// The bullets of a day's note: a post on a scraped page, or a list item or paragraph in a feed.
fn bullets(adapter: Adapter, (title, markdown): (&str, &str)) -> Vec<Wording> {
    let mut found = vec![String::new()];
    let mut fence: Option<&str> = None;
    let mut after_blank = true;
    // As written by `section`. A day's only post is stored without one, under its own title.
    let is_section = |line: &str| line.starts_with("## [") || line.starts_with("### [");
    if adapter == Adapter::HtmlScraper && !is_section(markdown) {
        found = vec![format!("{title}\n")];
    }
    for line in markdown.lines() {
        let text = line.trim_start();
        let starts = fence.is_none()
            && if adapter == Adapter::HtmlScraper {
                is_section(line)
            } else {
                is_list_item(text) || text.starts_with('#') || (after_blank && text == line)
            };
        if starts {
            found.push(String::new());
        }
        fence = match fence {
            // Only a fence at least as long, with nothing after it, closes a block.
            Some(open) => (!text.trim_end().starts_with(open)
                || code_fence(text) != Some(text.trim_end()))
            .then_some(open),
            None => code_fence(text),
        };
        after_blank = text.is_empty();
        if let Some(bullet) = found.last_mut() {
            bullet.push_str(line);
            bullet.push('\n');
        }
    }
    found
        .iter()
        // A feed's own heading, such as `Improvements`, says nothing by itself.
        .filter(|bullet| adapter == Adapter::HtmlScraper || !bullet.starts_with('#'))
        .map(|bullet| Wording::new(bullet))
        .filter(|wording| wording.length > 0)
        .collect()
}

/// The backticks or tildes that start a line, if they are enough to fence a code block.
fn code_fence(text: &str) -> Option<&str> {
    let mark = text.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
    let length = text.len() - text.trim_start_matches(mark).len();
    (length >= 3).then(|| &text[..length])
}

fn is_list_item(text: &str) -> bool {
    let marker = text.split(char::is_whitespace).next().unwrap_or_default();
    matches!(marker, "-" | "*" | "+")
        || marker
            .strip_suffix(['.', ')'])
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_bullet_is_news() {
        let gains = |earlier, now| gains_bullet(Adapter::RssAtom, ("Day", earlier), ("Day", now));
        let old = "- Faster search in long notes\n\n- Fixed a crash on start";
        for corrected in [
            // Longer, shorter, moved, relinked, numbered, or with a heading.
            "- Faster search in very long release notes and titles\n- Fixed a crash on start",
            "- Faster search\n- Fixed a crash on start",
            "- Fixed a crash on start\n- Faster search in long notes",
            "- Faster [search](https://example.org/a) in long notes\n- Fixed a crash on start",
            "1. Faster search in long notes\n2. Fixed a crash on start",
            "## Changes\n\n- Faster search in long notes\n\n  \n- Fixed a crash on start",
            "- Fixed a crash on start",
        ] {
            assert!(!gains(old, corrected), "{corrected}");
        }
        for news in [
            "- Faster search in long notes\n- Fixed a crash on start\n- Dark theme",
            "- Faster search in long notes\n- Fixed a crash on start\n- Fixed a crash on exit",
            "- Faster search in long notes\n  - Also in titles\n- Fixed a crash on start",
            // The note gets shorter, but one of its bullets is new.
            "- Dark theme\n- Faster search in long notes",
            "- Faster search in long notes\n- Fixed a crash on start\n\nDark theme",
        ] {
            assert!(gains(old, news), "{news}");
        }
        // Text without spaces still has words.
        assert!(!gains(
            "- 長いノートの検索が速くなりました",
            "- 長いノートの検索がとても速くなりました"
        ));
        assert!(gains(
            "- 長いノートの検索が速くなりました",
            "- 起動時の不具合を修正"
        ));
        // Two pictures without words are not the same bullet.
        let picture = Wording::new("![](https://example.org/a.png)");
        assert_eq!(picture.alikeness(&picture), 0);
        let code = "- Run this:\n\n  ```\n  - one\n  ```";
        assert!(!gains(code, &code.replace("one", "one\n  - two")));
    }

    #[test]
    fn another_word_or_number_makes_another_post() {
        let text = "Fixed a crash when opening very large notes with many images on Windows 5.6.";
        let reworded = |now: &str| Wording::new(text).is_reworded(&Wording::new(now));
        for (from, to) in [
            ("very ", ""),
            ("crash", "rare crash"),
            ("images", "image"),
            ("Fixed a", "Fixed: a"),
            ("Fixed a", "+ Fixed a"),
            ("crash", "crashes"),
            ("crash", "crashed"),
            ("opening", "open"),
            ("large", "largely"),
        ] {
            assert!(reworded(&text.replace(from, to)), "{to}");
        }
        for (from, to) in [
            ("Windows", "Linux"),
            ("Windows", "Linux now"),
            ("opening", "closing"),
            ("5.6", "5.7"),
            ("5.6", "5.6.1"),
        ] {
            assert!(!reworded(&text.replace(from, to)), "{to}");
        }
        assert!(!reworded("Fixed a crash."));
    }

    #[test]
    fn names_that_begin_alike_are_different_words() {
        let post = |name: &str| {
            Wording::new(&format!(
                "Fixed a crash when opening very large notes with syntax highlighting on {name}."
            ))
        };
        for (one, other) in [
            ("C", "C++"),
            ("C", "C#"),
            ("C++", "C#"),
            ("C", "CS"),
            ("Mac", "macOS"),
            ("Java", "JavaScript"),
        ] {
            assert!(!post(one).is_reworded(&post(other)), "{one}, {other}");
            assert!(!post(other).is_reworded(&post(one)), "{other}, {one}");
        }
        for (one, other) in [("image", "images"), ("page", "paged"), ("#12", "12")] {
            assert!(post(one).is_reworded(&post(other)), "{one}, {other}");
            assert!(post(other).is_reworded(&post(one)), "{other}, {one}");
        }
    }

    #[test]
    fn huge_notes_are_compared_quickly() {
        let many = |word: &str, count: usize, mark: &str| -> String {
            (0..count)
                .map(|n| format!("{mark}same{n} {word}{n}"))
                .collect()
        };
        let start = std::time::Instant::now();
        for mark in [" ", "\n- "] {
            let (old, new) = (many("a", 100_000, mark), many("b", 100_000, mark));
            gains_bullet(Adapter::RssAtom, ("Day", &old), ("Day", &new));
        }
        // Comparing every word or bullet with every other takes minutes.
        assert!(start.elapsed().as_secs() < 20);
    }

    #[test]
    fn only_a_new_post_is_news_on_a_page() {
        let day = |posts: &[(&str, &str)]| {
            let posts = posts.iter().map(|(title, body)| Release {
                body_markdown: (*body).into(),
                ..post(title, 18)
            });
            let note = notes(posts.collect()).remove(0);
            (note.title, note.body_markdown)
        };
        let gains = |earlier: &(String, String), now: &(String, String)| {
            let [earlier, now] =
                [earlier, now].map(|(title, body)| (title.as_str(), body.as_str()));
            gains_bullet(Adapter::HtmlScraper, earlier, now)
        };
        let one = ("Privacy mode", "Hide your notes from others.");
        let two = ("Better estimates in Nova 5.6", "See how long a task takes.");
        let longer = (one.0, "Hide your notes from others.\n\n- On every device.");
        // A second post adds titles to the note, and moves the first.
        assert!(gains(&day(&[one]), &day(&[two, one])));
        assert!(!gains(&day(&[two, one]), &day(&[one])));
        assert!(!gains(&day(&[one]), &day(&[longer])));
        assert!(!gains(&day(&[one, two]), &day(&[two, longer])));
        // One that is left alone loses its heading, which can be most of its text.
        let brief = ("Better estimates in Nova 5.6", "Try it.");
        assert!(!gains(&day(&[one, brief]), &day(&[brief])));
        // A code block can show a shorter fence.
        let code = (one.0, "````\n```\n````");
        assert!(gains(
            &day(&[code, two]),
            &day(&[code, two, ("Dark theme", "At night.")])
        ));
        // A third post about the same version regroups the others.
        let launch = ("Nova 5.6", "Our best model yet.");
        assert!(gains(&day(&[one, two]), &day(&[launch, one, two])));
        assert!(!gains(&day(&[launch, one, two]), &day(&[one, two])));
    }

    fn post(title: &str, day: u8) -> Release {
        let date = format!("2026-12-{day:02}T00:00:00Z");
        Release {
            source_id: "a".into(),
            external_id: format!("/{title}"),
            version: None,
            channel: Default::default(),
            title: title.into(),
            published_at: date.parse().unwrap(),
            published_at_estimated: false,
            published_time_known: false,
            fetched_at: date.parse().unwrap(),
            url: "https://example.org/post".into(),
            body_markdown: format!("About {title}."),
            body_plain: format!("About {title}."),
            github_body_at_limit: false,
            content_hash: title.into(),
        }
    }

    fn notes(posts: Vec<Release>) -> Vec<Release> {
        daily_notes(posts, "https://example.org/news")
    }

    #[test]
    fn a_launch_leads_the_posts_about_it() {
        let rows = notes(vec![
            post("Duet lets you choose a model", 21),
            post("Better estimates in Nova 5.6 and Lyra 5.6", 21),
            post("Thinking is always on in Lyra 5.6", 21),
            post("Nova 5.6 and Lyra 5.6", 21),
            post("Privacy mode", 18),
        ]);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].external_id.as_str(), rows[0].title.as_str()),
            ("2026-12-21", "December 21, 2026")
        );
        let section = |level: &str, title: &str| {
            format!("{level} [{title}](https://example.org/post)\n\nAbout {title}.")
        };
        assert_eq!(
            rows[0].body_markdown,
            [
                section("##", "Nova 5.6 and Lyra 5.6"),
                section("###", "Better estimates in Nova 5.6 and Lyra 5.6"),
                section("###", "Thinking is always on in Lyra 5.6"),
                "## Also announced".into(),
                section("###", "Duet lets you choose a model"),
            ]
            .join("\n\n")
        );
        assert!(rows[0].body_plain.starts_with("Nova 5.6 and Lyra 5.6: "));
        // A day with one post keeps its title and link.
        assert_eq!(rows[1].title, "Privacy mode");
        assert_eq!(rows[1].external_id, "2026-12-18");
    }

    #[test]
    fn products_launched_with_one_version_belong_together() {
        let rows = notes(vec![
            post("Introducing Nova 5.6", 21),
            post("Privacy mode", 21),
            post("Introducing Lyra 5.6", 21),
        ]);
        let order: Vec<_> = rows[0]
            .body_markdown
            .lines()
            .filter(|line| line.starts_with('#'))
            .map(|line| line.split("](").next().unwrap_or(line))
            .collect();
        assert_eq!(
            order,
            [
                "## [Introducing Nova 5.6",
                "### [Introducing Lyra 5.6",
                "## Also announced",
                "### [Privacy mode"
            ]
        );
    }

    #[test]
    fn unrelated_posts_are_listed_in_order() {
        let rows = notes(vec![post("One [beta]", 18), post("Two 2.0 is out", 18)]);
        assert!(rows[0].body_markdown.starts_with(r"### [One \[beta\]]("));
        assert!(!rows[0].body_markdown.contains("Also announced"));
    }

    #[test]
    fn undated_posts_stay_separate() {
        let undated = |title| Release {
            published_at_estimated: true,
            ..post(title, 18)
        };
        let rows = notes(vec![undated("One"), undated("Two")]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].external_id, "/One");
    }
}
