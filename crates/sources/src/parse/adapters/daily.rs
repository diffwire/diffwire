//! Feeds that export a dated heading as one item per bullet. The bullets of a day form one
//! note, and stay in it when the feed is full and drops its oldest items. So do the posts of
//! a scraped page that are organised by day.

use super::{Entry, web};
use crate::{Result, digest, parse::content};
use diffwire_core::{Adapter, Release, Source, Wording};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
};
use url::Url;

/// The most text to keep of one day, in its note and in its record. Real days have tens of KB.
const MAX_DAY_BYTES: usize = 1024 * 1024;
const MAX_DAY_POSTS: usize = 1_000;
/// What stays of each text in a post that is larger than a whole day may be. Escaping can make
/// it up to five times as long, and the post still has to fit.
const SHORTENED_BYTES: usize = MAX_DAY_BYTES / 8;

/// What a day's note can still take. Posts are offered newest first.
struct Room {
    bytes: usize,
    posts: usize,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            bytes: MAX_DAY_BYTES,
            posts: MAX_DAY_POSTS,
        }
    }
}

impl Room {
    /// Reserve space for a post. The first one that does not fit keeps out all older ones.
    fn take(&mut self, bytes: usize) -> bool {
        match self.bytes.checked_sub(bytes) {
            Some(left) if self.posts > 0 => {
                self.bytes = left;
                self.posts -= 1;
                true
            }
            _ => {
                self.posts = 0;
                false
            }
        }
    }
}

/// A post in the record of its day.
trait Post {
    /// How much text it adds to its day, besides its id.
    fn size(&self) -> usize;
    /// Whether both say exactly the same.
    fn is_same(&self, other: &Self) -> bool;
}

impl Post for String {
    fn size(&self) -> usize {
        self.len()
    }

    fn is_same(&self, other: &Self) -> bool {
        self == other
    }
}

impl Post for Release {
    fn is_same(&self, other: &Self) -> bool {
        self.title == other.title && self.body_markdown == other.body_markdown
    }

    fn size(&self) -> usize {
        self.title.len()
            + self.version.as_ref().map_or(0, String::len)
            + self.url.len()
            + self.body_markdown.len()
            + self.body_plain.len()
    }
}

fn shortened(text: &str) -> String {
    if text.len() <= SHORTENED_BYTES {
        return text.to_owned();
    }
    format!("{}…", &text[..text.floor_char_boundary(SHORTENED_BYTES)])
}

/// The identity of a feed's item in the record. Many items can link to one heading, so their
/// address does not tell them apart. As a digest it is never an address, which older records have.
fn item_id(entry: &Entry) -> String {
    digest(&entry.id)
}

/// How much of its day's room a feed's item takes.
fn item_size(entry: &Entry) -> usize {
    item_id(entry).len() + entry.body.size()
}

/// Cut a bullet that is too large for any day down to its first words.
fn shorten_entry(entry: &mut Entry) {
    if day(entry).is_some() && item_size(entry) > MAX_DAY_BYTES {
        let (_, plain) = content::words_only(&entry.body);
        let text = shortened(&plain).replace('&', "&amp;").replace('<', "&lt;");
        entry.body = format!("<p>{text}</p>");
    }
}

/// The same for a post on a page.
fn shorten_release(post: &mut Release) {
    if post.external_id.len() > content::MAX_URL_BYTES {
        post.external_id = digest(&post.external_id);
    }
    if post.size() > MAX_DAY_BYTES {
        post.title = shortened(&post.title);
        post.version = None;
        post.body_plain = shortened(&post.body_plain);
        post.body_markdown = content::literal_markdown(&post.body_plain);
    }
}

pub fn groups(source: &Source) -> bool {
    source.adapter == Adapter::RssAtom
        && source
            .product_filter
            .as_ref()
            .is_some_and(|filter| filter.group_daily)
}

/// The page and day of a dated heading's bullet.
fn day(entry: &Entry) -> Option<(&str, jiff::Timestamp)> {
    // A longer address is not usable as a link, or worth remembering.
    if entry.url.len() > content::MAX_URL_BYTES {
        return None;
    }
    let date = entry.date?;
    let (_, label) = entry.title.rsplit_once(" — ")?;
    let (page, _) = entry.url.split_once('#')?;
    (super::date(label) == Some(date)).then_some((page, date))
}

fn day_id(page: &str, date: jiff::Timestamp) -> String {
    format!("{page}#{}", date.strftime("%Y-%m-%d"))
}

/// The bullets share a page and title. Use the day as their identity even when only one
/// has been published yet.
pub(super) fn group(posts: Vec<Entry>, dropped: &BTreeMap<String, Vec<String>>) -> Vec<Entry> {
    let mut days = HashMap::new();
    let mut result: Vec<Entry> = Vec::new();
    // Posts without this source's category are left out later, and don't take its room.
    let mut rooms: HashMap<(String, bool), Room> = HashMap::new();
    for mut entry in posts {
        shorten_entry(&mut entry);
        if let Some((page, date)) = day(&entry) {
            let id = day_id(page, date);
            let room = rooms.entry((id.clone(), entry.tag.is_some())).or_default();
            if !room.take(item_size(&entry)) {
                continue;
            }
            let key = (page.to_owned(), entry.title.clone(), entry.tag.clone());
            if let Some(&index) = days.get(&key) {
                let previous: &mut Entry = &mut result[index];
                previous.body.push('\n');
                previous.body.push_str(&entry.body);
                continue;
            }
            let url = format!(
                "{page}#{}",
                date.strftime("%B-%-d-%Y").to_string().to_ascii_lowercase()
            );
            days.insert(key, result.len());
            entry.time_known = false;
            entry.id = id;
            entry.url = url;
        }
        result.push(entry);
    }
    for entry in &mut result {
        let Some(bodies) = dropped.get(&entry.id) else {
            continue;
        };
        // Notes of one day with different titles share its room.
        let room = rooms
            .entry((entry.id.clone(), entry.tag.is_some()))
            .or_default();
        for body in bodies.iter().take_while(|body| room.take(body.len())) {
            entry.body.push('\n');
            entry.body.push_str(body);
        }
    }
    result
}

/// What a source lists of its days, compared with what it listed before.
#[derive(Default)]
pub struct Window {
    /// Each day's posts by id, in listed order, to compare with the next time. A day whose
    /// earlier posts are unknown also has an entry under its `incomplete` key.
    pub seen: BTreeMap<String, String>,
    /// Posts that have left a feed, by day.
    pub(super) dropped: BTreeMap<String, Vec<String>>,
    /// Days that may be cut short without us knowing what is missing.
    pub partial: HashSet<String>,
}

/// Marks a day whose record may lack posts that were listed before it began.
fn incomplete(day: &str) -> String {
    format!("{day}:incomplete")
}

/// Find each known post among the listed ones, by position. Publishers can repeat an id, and then
/// only the same text shows which post it is: another one may have taken the place of a dropped one.
fn find_listed<'a, T: Post + 'a>(
    known: &[(String, T)],
    listed: impl Iterator<Item = (&'a str, &'a T)>,
) -> Vec<Option<usize>> {
    let mut by_id: HashMap<&str, Vec<(usize, &T)>> = HashMap::new();
    for (index, (id, post)) in listed.enumerate() {
        by_id.entry(id).or_default().push((index, post));
    }
    let repeated_when_listed: HashSet<&str> = by_id
        .iter()
        .filter(|(_, posts)| posts.len() > 1)
        .map(|(id, _)| *id)
        .collect();
    let mut times_known: HashMap<&str, usize> = HashMap::new();
    for (id, _) in known {
        *times_known.entry(id).or_default() += 1;
    }
    known
        .iter()
        .map(|(id, post)| {
            let id = id.as_str();
            let candidates = by_id.get_mut(id)?;
            let repeated = repeated_when_listed.contains(id)
                || times_known.get(id).is_some_and(|&times| times > 1);
            let found = candidates
                .iter()
                .position(|(_, candidate)| !repeated || candidate.is_same(post))?;
            Some(candidates.remove(found).0)
        })
        .collect()
}

/// Records once told a feed's items apart by address. Give those the ids that the feed has now.
/// One that is no longer listed gets an id of its own, so that it cannot pass for another.
fn with_item_ids<'a>(
    seen: &'a BTreeMap<String, String>,
    items: &[Entry],
) -> Result<Cow<'a, BTreeMap<String, String>>> {
    let mut updated = Vec::new();
    for (day, record) in seen {
        let Ok(mut known) = serde_json::from_str::<Vec<(String, String)>>(record) else {
            continue;
        };
        // The address of a dated heading's bullet always has a fragment.
        if !known.iter().any(|(id, _)| id.contains('#')) {
            continue;
        }
        let listed = items.iter().map(|item| (item.url.as_str(), &item.body));
        let places = find_listed(&known, listed);
        for ((id, _), place) in known.iter_mut().zip(places) {
            *id = place
                .and_then(|index| items.get(index))
                .map_or_else(|| digest(&id), item_id);
        }
        let record = serde_json::to_string(&known).map_err(crate::malformed)?;
        updated.push((day.clone(), record));
    }
    let mut seen = Cow::Borrowed(seen);
    if !updated.is_empty() {
        seen.to_mut().extend(updated);
    }
    Ok(seen)
}

/// The days listed last time. There is nothing to miss on a first sync.
pub type Seen<'a> = Option<&'a BTreeMap<String, String>>;

impl Window {
    /// Record a day's posts, and return those that a full list pushed out. Only a day that can
    /// be cut short has any. On every other day the source lists all posts, so one that is
    /// missing, or worded differently, is a correction. The oldest posts that are too much for
    /// one day are left out, starting with those no longer listed. `elsewhere` has the posts that
    /// are listed outside this day, where one can have moved.
    fn add<'a, T: Clone + Post + Serialize + DeserializeOwned + 'a>(
        &mut self,
        day: &str,
        posts: &'a [(String, T)],
        elsewhere: impl Iterator<Item = &'a (String, T)>,
        cut_short: bool,
        seen: Seen<'_>,
        text: impl Fn(&T) -> Result<String>,
    ) -> Result<Vec<T>> {
        let mut gone: Vec<(String, T)> = Vec::new();
        if cut_short && let Some(seen) = seen {
            let known = seen
                .get(day)
                .and_then(|posts| serde_json::from_str::<Vec<(String, T)>>(posts).ok());
            // Posts may be missing from before the record began. Those listed since are known.
            if known.is_none() || seen.contains_key(&incomplete(day)) {
                self.partial.insert(day.to_owned());
                self.seen.insert(incomplete(day), String::new());
            }
            let known = known.unwrap_or_default();
            let listed = posts.iter().chain(elsewhere);
            let places = find_listed(&known, listed.map(|(id, post)| (id.as_str(), post)));
            let today = |place: &Option<usize>| place.filter(|&index| index < posts.len());
            // A full list drops its last posts. One missing from between others was removed.
            let end = places
                .iter()
                .rposition(|place| today(place).is_some())
                .map_or(0, |last| last + 1);
            // One that got another id when it was reworded is still there, below the posts that
            // kept theirs. Dropping a post by mistake loses it, so only near-equal ones match.
            let below = places
                .iter()
                .filter_map(today)
                .max()
                .map_or(0, |last| last + 1);
            gone = known
                .into_iter()
                .zip(places)
                .skip(end)
                .filter(|(_, place)| place.is_none())
                .map(|(post, _)| post)
                .collect();
            let mut added: Vec<_> = posts[below..]
                .iter()
                .map(|(_, post)| Ok(Wording::new(&text(post)?)))
                .collect::<Result<_>>()?;
            if Wording::comparable(gone.len(), &added) {
                for (id, post) in std::mem::take(&mut gone) {
                    let wording = Wording::new(&text(&post)?);
                    let reworded = added.iter().position(|new| wording.is_reworded(new));
                    if let Some(index) = reworded {
                        added.swap_remove(index);
                    } else {
                        gone.push((id, post));
                    }
                }
            }
        }
        let mut room = Room::default();
        let mut record: Vec<_> = posts.iter().chain(&gone).collect();
        let all = record.len();
        record.retain(|(id, post)| room.take(id.len() + post.size()));
        let kept = record.len();
        let record = serde_json::to_string(&record).map_err(crate::malformed)?;
        self.seen.insert(day.to_owned(), record);
        if kept < all {
            gone.truncate(kept.saturating_sub(posts.len()));
            // The note has to be able to get shorter now.
            self.partial.remove(day);
            self.seen.remove(&incomplete(day));
        }
        Ok(gone.into_iter().map(|(_, post)| post).collect())
    }
}

/// Only a feed's oldest day can be cut short.
pub(super) fn window(source: &Source, base: &Url, raw: &str, seen: Seen<'_>) -> Result<Window> {
    let mut window = Window::default();
    if !groups(source) {
        return Ok(window);
    }
    let mut posts = web::posts(source, raw)?;
    posts.iter_mut().for_each(shorten_entry);
    let oldest = posts.iter().filter_map(|post| post.date).min();
    let seen = seen.map(|seen| with_item_ids(seen, &posts)).transpose()?;
    let mut days: BTreeMap<_, (_, Vec<(String, String)>)> = BTreeMap::new();
    let mut others = Vec::new();
    // Other categories' posts never become part of this source's note.
    let filtered = source
        .product_filter
        .as_ref()
        .is_some_and(|filter| filter.feed_category.is_some());
    for post in posts {
        let item = (item_id(&post), post.body.clone());
        match day(&post) {
            Some((page, date)) if !filtered || post.tag.is_some() => days
                .entry(day_id(page, date))
                .or_insert((date, Vec::new()))
                .1
                .push(item),
            _ => others.push(item),
        }
    }
    for (id, (date, posts)) in &days {
        let cut_short = oldest == Some(*date);
        let elsewhere = days
            .iter()
            .filter(|(other, _)| *other != id)
            .flat_map(|(_, (_, posts))| posts)
            .chain(&others);
        let gone = window.add(id, posts, elsewhere, cut_short, seen.as_deref(), |body| {
            // Markup and the addresses of links are not wording.
            content::clean(body, source.adapter, base).map(|(_, plain)| plain)
        })?;
        if !gone.is_empty() {
            window.dropped.insert(id.clone(), gone);
        }
    }
    Ok(window)
}

/// The days that a page may list only in part: the last one on it, and the oldest, which
/// differ when a page pins an old post.
pub(super) fn page_end(dates: impl Iterator<Item = jiff::Timestamp> + Clone) -> HashSet<String> {
    let ends = [dates.clone().last(), dates.min()];
    ends.into_iter()
        .flatten()
        .map(diffwire_core::day_id)
        .collect()
}

/// A page's posts with those that newer ones pushed off it.
pub(super) fn page(
    mut posts: Vec<Release>,
    end: &HashSet<String>,
    seen: Seen<'_>,
) -> Result<(Vec<Release>, Window)> {
    let mut window = Window::default();
    posts
        .iter_mut()
        .filter(|post| !post.published_at_estimated)
        .for_each(shorten_release);
    // Posts that link to one page still have to be told apart.
    let mut dated: Vec<_> = posts
        .iter()
        .filter(|post| !post.published_at_estimated)
        .cloned()
        .collect();
    super::separate_shared_ids(&mut dated);
    // `add` leaves the same posts out of the record.
    let mut rooms: HashMap<_, Room> = HashMap::new();
    let mut ids = dated.iter().map(|post| post.external_id.len());
    posts.retain(|post| {
        post.published_at_estimated || {
            let room = rooms
                .entry(diffwire_core::day_id(post.published_at.0))
                .or_default();
            room.take(ids.next().unwrap_or_default() + post.size())
        }
    });
    let mut days: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for post in dated {
        days.entry(diffwire_core::day_id(post.published_at.0))
            .or_default()
            .push((post.external_id.clone(), post));
    }
    for (day, listed_posts) in &days {
        let cut_short = end.contains(day);
        let elsewhere = days
            .iter()
            .filter(|(other, _)| *other != day)
            .flat_map(|(_, posts)| posts);
        posts.extend(
            window.add(day, listed_posts, elsewhere, cut_short, seen, |post| {
                Ok(format!("{}\n{}", post.title, post.body_markdown))
            })?,
        );
    }
    Ok((posts, window))
}
