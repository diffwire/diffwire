use crate::{Database, Result};
use diffwire_core::{
    Catalog, CatalogFormat, Category, ImportMode, ProductFilter, Source, validate_categories,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

fn library() -> Result<&'static Catalog> {
    static LIBRARY: OnceLock<Catalog> = OnceLock::new();
    if let Some(catalog) = LIBRARY.get() {
        return Ok(catalog);
    }
    let catalog = Catalog::bundled()?;
    Ok(LIBRARY.get_or_init(|| catalog))
}

/// Notes link to the website too, so a changed one could lead anywhere.
fn matches_official_entry(source: &Source) -> Result<bool> {
    Ok(library()?.sources.iter().any(|bundled| {
        bundled.id == source.id
            && bundled.official
            && source.same_endpoint(bundled)
            && source.official_web_url == bundled.official_web_url
    }))
}

/// Following and ordering are everyday choices. Only other changes count as edits, which
/// library upgrades then leave alone.
fn same_category(one: &Category, other: &Category) -> bool {
    one.id == other.id && one.label == other.label && one.parent == other.parent
}

fn same_source(one: &Source, other: &Source) -> bool {
    one.id == other.id
        && one.name == other.name
        && one.vendor == other.vendor
        && one.official_web_url == other.official_web_url
        && one.categories == other.categories
        && one.refresh_minutes == other.refresh_minutes
        && one.same_endpoint(other)
}

#[derive(Serialize, Deserialize)]
struct AdapterConfig {
    selectors: Option<diffwire_core::HtmlSelectors>,
    repo: Option<String>,
    product_filter: Option<ProductFilter>,
}

fn categories(db: &Connection) -> Result<Vec<Category>> {
    Ok(db
        .prepare_cached(
            "SELECT id,label,parent_id,sort_order,followed FROM categories ORDER BY sort_order,id",
        )?
        .query_map([], |row| {
            Ok(Category {
                id: row.get(0)?,
                label: row.get(1)?,
                parent: row.get(2)?,
                sort_order: row.get(3)?,
                followed: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn sources(db: &Connection) -> Result<Vec<Source>> {
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    let mut query = db.prepare_cached(
        "SELECT source_id,category_id FROM source_categories ORDER BY source_id,sort_order",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        tags.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    let mut query = db.prepare_cached(
        "SELECT id,name,vendor,official,official_web_url,followed,refresh_minutes,
         adapter,adapter_config_json,fetch_url FROM sources ORDER BY name,id",
    )?;
    let mut rows = query.query([])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let config: AdapterConfig = serde_json::from_str(&row.get::<_, String>(8)?)?;
        result.push(Source {
            categories: tags.remove(&id).unwrap_or_default(),
            id,
            name: row.get(1)?,
            vendor: row.get(2)?,
            official: row.get(3)?,
            starter: false,
            official_web_url: row.get(4)?,
            followed: row.get(5)?,
            refresh_minutes: row
                .get::<_, Option<u16>>(6)?
                .and_then(std::num::NonZeroU16::new),
            adapter: row.get::<_, String>(7)?.parse()?,
            url: if config.repo.is_none() {
                Some(row.get(9)?)
            } else {
                None
            },
            selectors: config.selectors,
            repo: config.repo,
            product_filter: config.product_filter,
        });
    }
    Ok(result)
}

fn write_category(db: &Connection, category: &Category, bundled: bool) -> Result<()> {
    db.prepare_cached(include_str!("../queries/upsert_categories.sql"))?
        .execute(params![
            category.id,
            category.label,
            category.parent,
            category.sort_order,
            category.followed,
            bundled
        ])?;
    Ok(())
}

// All persisted configurations (library, save, import) pass through write_source.
// Compile with the same engines as the adapters without pulling them into core.
fn validate_parser(source: &Source) -> Result<()> {
    use diffwire_core::{Adapter, AppError};
    let invalid = |reason: &str| AppError::Catalog(format!("source {}: {reason}", source.id));
    let css = |field, value: &str| {
        scraper::Selector::parse(value).map_err(|error| {
            source.field_error(field, format!("Invalid CSS selector {value:?}: {error}"))
        })
    };
    if let Some(fields) = &source.selectors {
        let body = if fields.split_heading.is_none() || !fields.body.trim().is_empty() {
            Some(&fields.body)
        } else {
            None
        };
        for (name, field) in [
            ("entry", Some(&fields.entry)),
            ("title", Some(&fields.title)),
            ("body", body),
            ("date", fields.date.as_ref()),
            ("link", fields.link.as_ref()),
            ("version", fields.version.as_ref()),
            ("split_heading", fields.split_heading.as_ref()),
        ] {
            if let Some(value) = field {
                css(name, value)?;
            }
        }
    } else if source.adapter == Adapter::HtmlScraper {
        return Err(invalid("missing HTML selectors").into());
    }
    if let Some(filter) = &source.product_filter {
        if let Some(tag) = &filter.tag_selector {
            if source.adapter != Adapter::HtmlScraper {
                return Err(invalid("tag_selector requires html_scraper").into());
            }
            css("tag_selector", tag)?;
        }
        if let Some(category) = &filter.feed_category
            && (source.adapter != Adapter::RssAtom || category.trim().is_empty())
        {
            return Err(source
                .field_error("feed_category", "Use an RSS or Atom category name.")
                .into());
        }
        if let Some(pattern) = &filter.tag_regex {
            if source.adapter != Adapter::GithubReleases {
                return Err(invalid("tag_regex requires github_releases").into());
            }
            regex::Regex::new(pattern)
                .map_err(|error| source.field_error("tag_regex", error.to_string()))?;
        }
        if let Some(pattern) = &filter.heading_regex {
            regex::Regex::new(pattern)
                .map_err(|error| source.field_error("heading_regex", error.to_string()))?;
        }
        if let Some(articles) = &filter.article_expansion {
            if source.adapter != Adapter::RssAtom {
                return Err(invalid("article_expansion requires rss_atom").into());
            }
            let field = "article_expansion";
            bounded_text(source, field, [&articles.link_regex, &articles.teaser_text])?;
            bounded_text(source, field, &articles.skip_prefixes)?;
            bounded_text(source, field, &articles.stop_prefixes)?;
            bounded_text(source, field, articles.intro_prefix.iter())?;
            regex::Regex::new(&articles.link_regex)
                .map_err(|error| source.field_error(field, error.to_string()))?;
            css(field, &articles.container_selector)?;
            css(field, &articles.skip_selector)?;
        }
        if let Some(bulletin) = &filter.security_bulletin {
            if source.adapter != Adapter::RssAtom {
                return Err(invalid("security_bulletin requires rss_atom").into());
            }
            let field = "security_bulletin";
            bounded_text(source, field, [&bulletin.heading])?;
            bounded_text(source, field, &bulletin.stop_prefixes)?;
            bounded_text(source, field, &bulletin.skip_prefixes)?;
        }
    }
    Ok(())
}

const MAX_CONFIG_TEXTS: usize = 16;
const MAX_CONFIG_TEXT_CHARS: usize = 256;

/// Bound adapter text settings so a pasted config cannot grow without limit.
fn bounded_text<'a>(
    source: &Source,
    field: &'static str,
    texts: impl IntoIterator<Item = &'a String>,
) -> Result<()> {
    let texts: Vec<_> = texts.into_iter().collect();
    if texts.len() > MAX_CONFIG_TEXTS
        || texts
            .iter()
            .any(|t| t.trim().is_empty() || t.chars().count() > MAX_CONFIG_TEXT_CHARS)
    {
        return Err(source
            .field_error(
                field,
                format!(
                    "Use at most {MAX_CONFIG_TEXTS} non-empty texts of {MAX_CONFIG_TEXT_CHARS} characters."
                ),
            )
            .into());
    }
    Ok(())
}

fn write_source(db: &Connection, source: &Source, bundled: bool, official: bool) -> Result<()> {
    validate_parser(source)?;
    let url = source.fetch_url()?;
    let config = AdapterConfig {
        selectors: source.selectors.clone(),
        repo: source.repo.clone(),
        product_filter: source.product_filter.clone(),
    };
    let changed = db
        .prepare_cached(include_str!("../queries/upsert_sources.sql"))?
        .execute(params![
            source.id,
            source.name,
            source.vendor,
            official,
            source.official_web_url,
            source.url.as_deref().unwrap_or(url.as_str()),
            source.adapter.as_str(),
            serde_json::to_string(&config)?,
            source.followed,
            source.refresh_minutes.map(u16::from),
            bundled
        ])?;
    if changed != 0 {
        db.prepare_cached("DELETE FROM source_categories WHERE source_id=?")?
            .execute([&source.id])?;
        let mut link = db.prepare_cached(
            "INSERT INTO source_categories(source_id,category_id,sort_order) VALUES(?,?,?)",
        )?;
        for (position, tag) in (0_i64..).zip(&source.categories) {
            link.execute(params![source.id, tag, position])?;
        }
    }
    Ok(())
}

/// An entry identical to the library's is the library's, whatever happened to it before.
fn store_category(db: &Connection, saved: &[Category], category: &Category) -> Result<()> {
    if !saved.iter().any(|known| same_category(known, category)) {
        write_category(db, category, false)?;
    }
    let bundled = library()?
        .categories
        .iter()
        .any(|entry| same_category(entry, category));
    db.prepare_cached(
        "UPDATE categories SET followed=?1, sort_order=?2,
            origin=iif(?3,'bundled',origin), user_modified=iif(?3,0,user_modified) WHERE id=?4",
    )?
    .execute(params![
        category.followed,
        category.sort_order,
        bundled,
        category.id
    ])?;
    Ok(())
}

/// The same for sources, except that saving a hand-typed copy never makes it Official.
fn store_source(db: &Connection, saved: &[Source], source: &Source, official: bool) -> Result<()> {
    if !saved.iter().any(|known| same_source(known, source)) {
        write_source(db, source, false, official)?;
    }
    let entry = library()?
        .sources
        .iter()
        .find(|entry| entry.official == official && same_source(entry, source));
    db.prepare_cached(
        "UPDATE sources SET followed=?1, official=coalesce(?2,official),
            origin=iif(?2 IS NULL,origin,'bundled'),
            user_modified=iif(?2 IS NULL,user_modified,0) WHERE id=?3",
    )?
    .execute(params![
        source.followed,
        entry.map(|entry| entry.official),
        source.id
    ])?;
    Ok(())
}

impl Database {
    /// Fill an empty in-memory database with bundled entries.
    pub(crate) fn fill(&mut self, catalog: &Catalog) -> Result<()> {
        catalog.validate()?;
        let tx = self.0.transaction()?;
        for category in &catalog.categories {
            write_category(&tx, category, true)?;
        }
        for source in &catalog.sources {
            write_source(&tx, source, true, source.official)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Adds selected entries from the bundled source library (creating any missing
    /// categories and ancestor categories on demand) plus any custom sources, and
    /// optionally marks first-run onboarding complete in the same transaction.
    pub fn add_library_sources(
        &mut self,
        source_ids: &[String],
        custom_sources: &[Source],
        complete_onboarding: bool,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        Self::insert_library_sources(&tx, source_ids, custom_sources, complete_onboarding)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn insert_library_sources(
        tx: &rusqlite::Transaction<'_>,
        source_ids: &[String],
        custom_sources: &[Source],
        complete_onboarding: bool,
    ) -> Result<()> {
        let library = Catalog::bundled()?;
        let lib_categories: HashMap<&str, &Category> = library
            .categories
            .iter()
            .map(|cat| (cat.id.as_str(), cat))
            .collect();
        let lib_sources: HashMap<&str, &Source> = library
            .sources
            .iter()
            .map(|src| (src.id.as_str(), src))
            .collect();

        let mut selected = Vec::with_capacity(source_ids.len());
        let mut seen = HashSet::new();
        for id in source_ids {
            if !seen.insert(id.as_str()) {
                continue;
            }
            let source = lib_sources.get(id.as_str()).copied().ok_or_else(|| {
                diffwire_core::AppError::Catalog(format!("unknown library source {id}"))
            })?;
            selected.push(source);
        }
        for custom in custom_sources {
            custom.validate()?;
        }

        let mut occupied = tx
            .prepare_cached("SELECT id FROM sources")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        let mut live: HashSet<String> = categories(tx)?.into_iter().map(|cat| cat.id).collect();
        for source in &selected {
            // Skip before creating categories the user may have removed.
            if !occupied.insert(source.id.clone()) {
                continue;
            }
            for cat_id in &source.categories {
                // Gather missing ancestors from leaf to root, then insert top-down.
                let mut chain = Vec::new();
                let mut cursor = Some(cat_id.as_str());
                while let Some(id) = cursor {
                    if live.contains(id) {
                        break;
                    }
                    let Some(cat) = lib_categories.get(id).copied() else {
                        break;
                    };
                    chain.push(cat);
                    cursor = cat.parent.as_deref();
                }
                for cat in chain.into_iter().rev() {
                    write_category(tx, cat, true)?;
                    live.insert(cat.id.clone());
                }
            }
            let mut to_insert = (*source).clone();
            to_insert.categories.retain(|id| live.contains(id));
            write_source(tx, &to_insert, true, to_insert.official)?;
        }
        for custom in custom_sources {
            if !occupied.insert(custom.id.clone()) {
                return Err(diffwire_core::AppError::Catalog(format!(
                    "source {} already exists",
                    custom.id
                ))
                .into());
            }
            write_source(tx, custom, false, false)?;
        }
        if complete_onboarding {
            crate::sync_state::save_meta(tx, "onboarding_complete", "true")?;
        }

        Ok(())
    }

    pub fn catalog(&self) -> Result<Catalog> {
        let tx = self.0.unchecked_transaction()?;
        let catalog = Catalog {
            categories: categories(&tx)?,
            sources: sources(&tx)?,
        };
        tx.commit()?;
        Ok(catalog)
    }

    pub fn save_category(&mut self, category: &Category) -> Result<()> {
        let tx = self.0.transaction()?;
        store_category(&tx, &categories(&tx)?, category)?;
        validate_categories(&categories(&tx)?)?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_source(&mut self, source: &Source) -> Result<()> {
        source.validate()?;
        let tx = self.0.transaction()?;
        let existing: Option<(String, bool)> = tx
            .prepare_cached("SELECT origin, official FROM sources WHERE id=?")?
            .query_row([&source.id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let official = match existing {
            Some((origin, was_official)) if origin == "bundled" || was_official => {
                matches_official_entry(source)?
            }
            _ => false,
        };
        store_source(&tx, &sources(&tx)?, source, official)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_category(&mut self, id: &str) -> Result<bool> {
        Ok(self
            .0
            .prepare_cached("DELETE FROM categories WHERE id=?")?
            .execute([id])?
            != 0)
    }

    pub fn delete_source(&mut self, id: &str) -> Result<bool> {
        Ok(self
            .0
            .prepare_cached("DELETE FROM sources WHERE id=?")?
            .execute([id])?
            != 0)
    }

    pub fn export_catalog(&self, format: CatalogFormat) -> Result<String> {
        Ok(self.catalog()?.encode(format)?)
    }

    pub fn preview_catalog(input: &str, format: CatalogFormat) -> Result<Catalog> {
        let mut incoming = Catalog::decode(input, format)?;
        for source in &mut incoming.sources {
            validate_parser(source)?;
            source.official = matches_official_entry(source)?;
        }
        Ok(incoming)
    }

    pub fn reorder_categories(&mut self, ids: &[String]) -> Result<()> {
        let tx = self.0.transaction()?;
        let mut records = categories(&tx)?
            .into_iter()
            .map(|category| (category.id.clone(), category))
            .collect::<HashMap<_, _>>();
        {
            let mut update =
                tx.prepare_cached("UPDATE categories SET sort_order = ?1 WHERE id = ?2")?;
            for (position, id) in (0_i32..).zip(ids) {
                let Some(category) = records.remove(id) else {
                    return Err(diffwire_core::AppError::Catalog(
                        "Unknown or repeated category".into(),
                    )
                    .into());
                };
                if category.sort_order != position {
                    update.execute(params![position, id])?;
                }
            }
        }
        if !records.is_empty() {
            return Err(diffwire_core::AppError::Catalog("Missing categories".into()).into());
        }
        tx.commit()?;
        Ok(())
    }

    /// Merge overwrites matching IDs. Replace additionally removes absent records,
    /// preserving release history and read state for every retained source.
    /// Revalidate IPC data even when the caller has already previewed the file.
    pub fn apply_catalog(&mut self, catalog: &Catalog, mode: ImportMode) -> Result<()> {
        catalog.validate()?;
        let tx = self.0.transaction()?;
        let (saved_categories, saved_sources) = (categories(&tx)?, sources(&tx)?);
        if mode == ImportMode::Replace {
            let json = serde_json::to_string(catalog)?;
            tx.execute(
                "DELETE FROM sources WHERE id NOT IN
                (SELECT value->>'id' FROM json_each(?,'$.sources'))",
                [&json],
            )?;
            tx.execute(
                "DELETE FROM categories WHERE id NOT IN
                (SELECT value->>'id' FROM json_each(?,'$.categories'))",
                [&json],
            )?;
        }
        for category in &catalog.categories {
            store_category(&tx, &saved_categories, category)?;
        }
        // A merge can nest the file's categories and the saved ones in each other.
        validate_categories(&categories(&tx)?)?;
        for source in &catalog.sources {
            store_source(&tx, &saved_sources, source, matches_official_entry(source)?)?;
        }
        tx.commit()?;
        Ok(())
    }
}
