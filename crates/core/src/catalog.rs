use crate::{AppError, Category, ProductFilter, Source, https_url};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub categories: Vec<Category>,
    pub sources: Vec<Source>,
}

#[derive(Debug, Copy, Clone, Deserialize, specta::Type)]
pub enum CatalogFormat {
    Toml,
    Json,
}
#[derive(Debug, Copy, Clone, Deserialize, specta::Type, PartialEq, Eq)]
pub enum ImportMode {
    Merge,
    Replace,
}

fn format_error(error: impl std::fmt::Display) -> AppError {
    AppError::Format(error.to_string())
}

impl Source {
    /// Whether the entries of one day form one note.
    pub fn groups_daily(&self) -> bool {
        self.product_filter
            .as_ref()
            .is_some_and(|filter| filter.group_daily)
    }

    /// Returns true when two sources describe the same fetch endpoint
    /// (adapter, url/repo, selectors, and product filter).
    pub fn same_endpoint(&self, other: &Self) -> bool {
        self.url == other.url && self.repo == other.repo && self.same_parsing(other)
    }

    /// Whether two sources would read the same releases from one page.
    pub fn same_parsing(&self, other: &Self) -> bool {
        fn normalize(filter: &Option<ProductFilter>) -> Option<&ProductFilter> {
            filter
                .as_ref()
                .filter(|value| **value != ProductFilter::default())
        }
        self.adapter == other.adapter
            && self.selectors == other.selectors
            && normalize(&self.product_filter) == normalize(&other.product_filter)
    }

    pub fn field_error(&self, field: &'static str, reason: impl Into<String>) -> AppError {
        AppError::SourceField {
            id: self.id.clone(),
            field,
            reason: reason.into(),
        }
    }
    pub fn validate(&self) -> Result<(), AppError> {
        if self.id.trim().is_empty() {
            return Err(AppError::Catalog("empty source id".into()));
        }
        if self.name.trim().is_empty() {
            return Err(AppError::Catalog(format!("source {} has no name", self.id)));
        }
        if self.vendor.trim().is_empty() {
            return Err(AppError::Catalog(format!(
                "source {} has no vendor",
                self.id
            )));
        }
        self.fetch_url()?;
        https_url(&self.official_web_url).map_err(|_| {
            self.field_error(
                "official_web_url",
                "Enter an absolute HTTPS URL without credentials.",
            )
        })?;
        let mut tags = HashSet::new();
        for tag in &self.categories {
            if !tags.insert(tag) {
                return Err(AppError::Catalog(format!(
                    "source {} repeats category {tag}",
                    self.id
                )));
            }
        }
        Ok(())
    }
}

impl Catalog {
    pub fn bundled() -> Result<Self, AppError> {
        Self::decode(include_str!("../assets/sources.toml"), CatalogFormat::Toml)
    }

    pub fn decode(input: &str, format: CatalogFormat) -> Result<Self, AppError> {
        let catalog: Self = match format {
            CatalogFormat::Toml => toml::from_str(input).map_err(format_error)?,
            CatalogFormat::Json => serde_json::from_str(input).map_err(format_error)?,
        };
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn encode(&self, format: CatalogFormat) -> Result<String, AppError> {
        self.validate()?;
        match format {
            CatalogFormat::Toml => toml::to_string_pretty(self).map_err(format_error),
            CatalogFormat::Json => serde_json::to_string_pretty(self).map_err(format_error),
        }
    }

    pub fn validate(&self) -> Result<(), AppError> {
        validate_categories(&self.categories)?;
        let tags: HashSet<_> = self
            .categories
            .iter()
            .map(|category| &category.id)
            .collect();
        let mut ids = HashSet::new();
        for source in &self.sources {
            source.validate()?;
            if !ids.insert(&source.id) {
                return Err(AppError::Catalog(format!("duplicate source {}", source.id)));
            }
            for tag in &source.categories {
                if !tags.contains(tag) {
                    return Err(AppError::Catalog(format!(
                        "source {} references unknown category {tag}",
                        source.id
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Categories are drawn inside each other, so their depth has to end somewhere.
const MAX_CATEGORY_DEPTH: usize = 16;

pub fn validate_categories(categories: &[Category]) -> Result<(), AppError> {
    let mut parents = HashMap::new();
    for category in categories {
        if category.id.trim().is_empty() {
            return Err(AppError::Catalog("empty category id".into()));
        }
        if category.label.trim().is_empty() {
            return Err(AppError::Catalog(format!(
                "category {} has no label",
                category.id
            )));
        }
        if parents
            .insert(category.id.as_str(), category.parent.as_deref())
            .is_some()
        {
            return Err(AppError::Catalog(format!(
                "duplicate category {}",
                category.id
            )));
        }
    }
    for category in categories {
        let mut path = HashSet::new();
        let mut next = Some(category.id.as_str());
        while let Some(id) = next {
            if !path.insert(id) {
                return Err(AppError::Catalog(format!("cycle at {id}")));
            }
            if path.len() > MAX_CATEGORY_DEPTH {
                return Err(AppError::Catalog(format!(
                    "categories can be nested at most {MAX_CATEGORY_DEPTH} deep"
                )));
            }
            next = *parents
                .get(id)
                .ok_or_else(|| AppError::Catalog(format!("unknown parent {id}")))?;
        }
    }
    Ok(())
}
